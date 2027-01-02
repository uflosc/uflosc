// SPDX-License-Identifier: AGPL-3.0-or-later
//! The consoles of the machines on this host: what somebody types in the designer goes to the serial line of a machine, and
//! what it writes goes back. This host opens no port for that: it keeps a question open at the cloud, and learns so at once
//! when somebody wants one. Nothing in the network of the machine is needed.

use std::{
    collections::BTreeSet,
    path::Path,
    sync::{Arc, Mutex},
    time::Duration,
};

use kernoid_core::{base64url, from_base64url, random};
use kernoid_crypt::{
    pq::HybridKeys,
    seal::{self, Key},
};
use kernoid_runtime::error::{Context, Error, Result};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::UnixStream,
    sync::Notify,
};
use uflosc_agent::{ask_with, client, now_ms, retry_after};
use uflosc_protocol::{
    CONSOLE_PIECE_MAX, ConsoleAbout, ConsoleAnswer, ConsoleAsk, ConsoleOpen, Direction, Envelope, HOST_CONSOLE_PATH,
    HOST_REPORT_EVERY_S, console_context, piece_context,
};

use crate::{Host, book::Book, driver::Driver};

/// How much is kept of what a machine writes faster than it can be sent. The machine itself never waits for that.
const WAITING_MAX: usize = 256 * 1024;

/// How often a piece is sent again, a second apart, until the session is given up.
const TRIES: u32 = 30;

/// The consoles of a host.
pub struct Consoles {
    host: Host,
    keys: HybridKeys,
    book: Book,
    driver: Driver,
    client: kernoid_http::Client,
    /// The sessions that go on here.
    open: Mutex<BTreeSet<String>>,
}

impl std::fmt::Debug for Consoles {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Consoles").field("host", &self.host).finish_non_exhaustive()
    }
}

/// What a machine wrote and was not sent yet.
#[derive(Default)]
struct Written {
    bytes: Mutex<(Vec<u8>, bool)>,
    more: Notify,
}

impl Written {
    fn add(&self, new: &[u8]) {
        let mut waiting = self.bytes.lock().expect("what was written");
        if waiting.0.len() + new.len() > WAITING_MAX {
            waiting.0 = b"\r\n[uflosc: too much at once, some of it is not shown]\r\n".to_vec();
        }
        waiting.0.extend_from_slice(new);
        self.more.notify_one();
    }

    fn end(&self) {
        self.bytes.lock().expect("what was written").1 = true;
        self.more.notify_one();
    }

    /// The next piece; none: the machine is off, and everything was sent.
    async fn next(&self) -> Option<Vec<u8>> {
        loop {
            {
                let mut waiting = self.bytes.lock().expect("what was written");
                let most = waiting.0.len().min(CONSOLE_PIECE_MAX);
                if most > 0 {
                    return Some(waiting.0.drain(..most).collect());
                }
                if waiting.1 {
                    return None;
                }
            }
            self.more.notified().await;
            // What comes right after belongs to it.
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
    }
}

/// How a session came to its end.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum End {
    /// The cloud says so.
    Over,
    /// The machine is off.
    Off,
}

impl Consoles {
    /// The consoles of the machines in this book.
    pub fn new(host: Host, book: Book, driver: Driver) -> Result<Arc<Self>> {
        let (keys, client) = (host.keys()?, client()?);
        Ok(Arc::new(Consoles { host, keys, book, driver, client, open: Mutex::default() }))
    }

    async fn ask(&self, about: ConsoleAbout) -> Result<ConsoleAnswer> {
        let ask = base64url(&random::<16>());
        let message = ConsoleAsk { host: self.host.host.clone(), ask: ask.clone(), time_ms: now_ms(), about };
        let message = Envelope::seal(&message, &self.keys);
        let answer: ConsoleAnswer =
            ask_with(&self.client, &self.host.url, HOST_CONSOLE_PATH, &message, &self.host.cloud).await?;
        if answer.ask == ask { Ok(answer) } else { Err(Error::msg("the answer is to another question")) }
    }

    /// The same, again and again for a while: a session outlives a short trouble of the network.
    async fn insist(&self, about: ConsoleAbout) -> Result<ConsoleAnswer> {
        let mut tries = 0;
        loop {
            match self.ask(about.clone()).await {
                Err(_) if tries < TRIES => tokio::time::sleep(Duration::from_secs(1)).await,
                answer => return answer,
            }
            tries += 1;
        }
    }

    /// Opens what somebody wants to have opened, without end. A cloud from before knows no consoles: it is asked now and
    /// then, and nothing else comes of it.
    pub async fn run(self: Arc<Self>) {
        let mut failures = 0;
        loop {
            let known = self.open.lock().expect("the sessions").iter().cloned().collect();
            match self.ask(ConsoleAbout::Wait { known }).await {
                Ok(answer) => {
                    failures = 0;
                    for open in answer.open {
                        if self.open.lock().expect("the sessions").insert(open.session.clone()) {
                            tokio::spawn(self.clone().session(open));
                        }
                    }
                }
                Err(_) => {
                    failures += 1;
                    tokio::time::sleep(Duration::from_secs(retry_after(failures, HOST_REPORT_EVERY_S))).await;
                }
            }
        }
    }

    async fn session(self: Arc<Self>, open: ConsoleOpen) {
        let end = self.carry(&open).await;
        if let Err(error) = &end {
            eprintln!("the console of the machine {}: {error:#}", open.vm);
        }
        if !matches!(end, Ok(End::Over)) {
            let off = matches!(end, Ok(End::Off));
            let _ = self.insist(ConsoleAbout::End { session: open.session.clone(), off }).await;
        }
        self.open.lock().expect("the sessions").remove(&open.session);
    }

    async fn carry(&self, open: &ConsoleOpen) -> Result<End> {
        let sealed = from_base64url(&open.key).context("a key that cannot be read")?;
        let key = self.keys.open(&console_context(&open.session, &open.vm), &sealed);
        let key = key.ok().and_then(|key| Key::from_slice(&key)).context("the key is not for this host")?;
        let identity = self.book.identity(&open.vm).context("it is not on this host")?;
        let socket = self.driver.console(&identity).context("it has none")?;
        self.between(&open.session, &key, &socket).await
    }

    /// Carries what is typed and written between the cloud and a socket.
    async fn between(&self, session: &str, key: &Key, socket: &Path) -> Result<End> {
        let (mut from, mut to) = UnixStream::connect(socket).await?.into_split();
        let written = Written::default();
        let reading = async {
            let mut buffer = vec![0; 16 * 1024];
            // Always, and at once: otherwise the machine would wait for whoever looks.
            while let Ok(read @ 1..) = from.read(&mut buffer).await {
                written.add(&buffer[..read]);
            }
            written.end();
            std::future::pending::<Result<End>>().await
        };
        let output = async {
            let mut at = 0;
            while let Some(piece) = written.next().await {
                let sealed = seal::seal(key, &piece_context(session, Direction::Out, at), &piece);
                let data = base64url(&sealed.map_err(|_| Error::msg("nothing can be encrypted here"))?);
                let answer = self.insist(ConsoleAbout::Output { session: session.into(), at, data }).await?;
                if answer.over {
                    return Ok(End::Over);
                }
                at += 1;
            }
            Ok(End::Off)
        };
        let input = async {
            let mut next = 0;
            loop {
                let answer = self.insist(ConsoleAbout::Input { session: session.into(), next }).await?;
                for piece in &answer.input {
                    let sealed = from_base64url(piece).context("a piece that cannot be read")?;
                    let piece = seal::open(key, &piece_context(session, Direction::In, next), &sealed);
                    let piece = piece.map_err(|_| Error::msg("a piece that is not of this session"))?;
                    // If nobody is there any more, the other direction knows, too.
                    let _ = to.write_all(&piece).await;
                    next += 1;
                }
                if answer.over {
                    return Ok(End::Over);
                }
            }
        };
        tokio::select! {
            end = reading => end,
            end = output => end,
            end = input => end,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test]
    async fn a_machine_never_waits_for_whoever_looks() {
        let written = Written::default();
        written.add(b"login: ");
        written.add(b"ada");
        assert_eq!(written.next().await.unwrap(), b"login: ada");
        for _ in 0..40 {
            written.add(&[b'x'; 16 * 1024]);
        }
        written.end();
        let mut all = Vec::new();
        while let Some(piece) = written.next().await {
            assert!(piece.len() <= CONSOLE_PIECE_MAX);
            all.extend(piece);
        }
        assert!(all.len() <= WAITING_MAX && all.starts_with(b"\r\n[uflosc: too much"), "{}", all.len());
    }
}
