// SPDX-License-Identifier: AGPL-3.0-or-later
//! The serial line of a machine, between QEMU and who opens its console. What the machine writes while it starts goes to the
//! journal of the host. From the first time somebody opens the console nothing does any more, until the machine is started
//! anew: a shell repeats what is typed, and goes on when its window is closed.

use std::{
    io::{ErrorKind, Read, Write, copy},
    os::{
        fd::OwnedFd,
        unix::net::{UnixListener, UnixStream},
    },
    path::Path,
    process::{Command, Stdio},
    sync::{Arc, Mutex, MutexGuard, PoisonError},
    time::{Duration, Instant},
};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};

use crate::hypervisor::CONSOLE;

/// Where QEMU brings the serial line of its machine.
pub const SERIAL: &str = "serial.sock";

/// How long the machine waits for somebody who does not read, before it goes on without them.
const PATIENCE: Duration = Duration::from_secs(5);

/// Starts what is between, as a process of its own beside QEMU, and waits until QEMU can be started. `journal` is for what the
/// machine writes.
pub fn start(run: &Path, journal: UnixStream) -> Result<()> {
    let program = std::env::current_exe()?;
    let mut child = Command::new(program)
        .args(["vm", "line", "--run"])
        .arg(run)
        .stdin(Stdio::null())
        .stdout(OwnedFd::from(journal))
        .spawn()?;
    let began = Instant::now();
    while !run.join(SERIAL).exists() {
        if child.try_wait()?.is_some() || began.elapsed() > Duration::from_secs(10) {
            bail!("the serial line cannot be made");
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

/// Who is at the console, and whether anybody ever was.
#[derive(Default)]
struct Reader {
    opened: bool,
    now: Option<UnixStream>,
}

fn lock(reader: &Mutex<Reader>) -> MutexGuard<'_, Reader> {
    reader.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Carries what is written in both directions until QEMU ends. `journal` is where the machine writes as long as nobody opened
/// its console.
pub fn relay(run: &Path, mut journal: impl Write) -> Result<()> {
    let listen = |name| UnixListener::bind(run.join(name)).context("the socket of the serial line");
    // QEMU starts as soon as the second is there.
    let (consoles, lines) = (listen(CONSOLE)?, listen(SERIAL)?);
    let (mut line, _) = lines.accept()?;
    let (reader, mut typed) = (Arc::new(Mutex::<Reader>::default()), line.try_clone()?);
    let shared = reader.clone();
    std::thread::spawn(move || {
        // One after the other.
        for mut console in consoles.incoming().map_while(Result::ok) {
            let Ok(writes) = console.set_write_timeout(Some(PATIENCE)).and_then(|()| console.try_clone()) else {
                continue;
            };
            // Before anything of theirs reaches the machine.
            *lock(&shared) = Reader { opened: true, now: Some(writes) };
            let _ = copy(&mut console, &mut typed);
            lock(&shared).now = None;
        }
    });
    let mut piece = [0; 4096];
    loop {
        let read = match line.read(&mut piece) {
            Ok(0) => return Ok(()),
            Err(error) if error.kind() == ErrorKind::Interrupted => continue,
            read => read?,
        };
        let mut reader = lock(&reader);
        if let Some(console) = &mut reader.now {
            if console.write_all(&piece[..read]).is_err() {
                let _ = console.shutdown(std::net::Shutdown::Both);
                reader.now = None;
            }
        } else if !reader.opened {
            // The machine does not care whether that works.
            let _ = journal.write_all(&piece[..read]).and_then(|()| journal.flush());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[derive(Clone, Default)]
    struct Journal(Arc<Mutex<Vec<u8>>>);

    impl Write for Journal {
        fn write(&mut self, bytes: &[u8]) -> std::io::Result<usize> {
            self.0.lock().unwrap().extend_from_slice(bytes);
            Ok(bytes.len())
        }

        fn flush(&mut self) -> std::io::Result<()> {
            Ok(())
        }
    }

    #[test]
    fn nothing_is_written_down_once_somebody_was_there() {
        // Short: the path of a socket may have about a hundred characters.
        let run = std::env::temp_dir().join(format!("uf-line-{}", std::process::id()));
        std::fs::create_dir_all(&run).unwrap();
        let (journal, folder) = (Journal::default(), run.clone());
        let shared = journal.clone();
        let relay = std::thread::spawn(move || relay(&folder, shared));
        let connect = |name: &str| {
            (0..500)
                .find_map(|_| {
                    std::thread::sleep(Duration::from_millis(5));
                    UnixStream::connect(run.join(name)).ok()
                })
                .expect("a socket")
        };
        // What was on its way from before may come first.
        let hears = |stream: &mut UnixStream, wanted: &str| {
            let mut heard = String::new();
            stream.set_read_timeout(Some(Duration::from_secs(10))).unwrap();
            while !heard.contains(wanted) {
                let mut byte = [0];
                stream.read_exact(&mut byte).unwrap();
                heard.push(byte[0].into());
            }
        };
        let mut machine = connect(SERIAL);
        machine.write_all(b"it starts\n").unwrap();
        while journal.0.lock().unwrap().is_empty() {
            std::thread::sleep(Duration::from_millis(5));
        }

        for round in ["first", "second"] {
            let mut console = connect(CONSOLE);
            console.write_all(round.as_bytes()).unwrap();
            hears(&mut machine, round);
            machine.write_all(format!("answer to the {round}").as_bytes()).unwrap();
            hears(&mut console, &format!("answer to the {round}"));
            drop(console);
            // The shell goes on without them.
            machine.write_all(b"still secret").unwrap();
        }
        // QEMU ends.
        drop(machine);
        relay.join().unwrap().unwrap();
        assert_eq!(*journal.0.lock().unwrap(), b"it starts\n");
        std::fs::remove_dir_all(&run).unwrap();
    }
}
