// SPDX-License-Identifier: AGPL-3.0-or-later
//! The ports of this host that lead to machines: whoever connects to one is connected to its machine, over IPv4 or IPv6, and
//! what goes back and forth is passed on as it is; a machine that wants to know who comes hears it first. A program of its own does that (`uflosc-host ports`), without any rights
//! but to listen, and the firewall opens exactly what it listens at (`nix/link.nix`): a port something else on this host has
//! stays with that, and closed.

use std::{
    collections::BTreeMap,
    fs,
    io::{self, ErrorKind},
    net::{Ipv4Addr, Ipv6Addr, SocketAddr},
    path::Path,
    time::Duration,
};

use kernoid_runtime::error::Result;
use socket2::{Domain, SockRef, Socket, TcpKeepalive, Type};
use tokio::{
    io::AsyncWriteExt,
    net::{TcpListener, TcpStream},
    task::JoinSet,
    time::{sleep, timeout},
};
use uflosc_protocol::{Port, PortProblem};

use crate::link::Link;

/// What it says about the ports it cannot listen at, for the agent.
pub const PROBLEMS: &str = "/run/uflosc-ports/problems";

/// How many connections one port has at a time. The next ones wait, and the other ports do not notice.
const CONNECTIONS_MAX: usize = 1024;

/// How often the orders are read, and a port tried again.
const LOOK_EVERY: Duration = Duration::from_secs(1);

/// How long a machine has to answer.
const CONNECT_FOR: Duration = Duration::from_secs(10);

/// After how much silence the system asks whether the other side is still there. Otherwise those that vanished would stay.
const SILENCE: Duration = Duration::from_secs(60);

/// The ports that are open, each with where it leads. Dropping one closes it and ends its connections.
#[derive(Debug, Default)]
struct Ports(BTreeMap<u16, (Port, JoinSet<()>)>);

/// Listens at a port for everybody, over IPv6 and IPv4, or over IPv4 alone where there is no IPv6.
fn listen(port: u16) -> io::Result<TcpListener> {
    let at = |domain, address: SocketAddr| {
        let socket = Socket::new(domain, Type::STREAM, None)?;
        if domain == Domain::IPV6 {
            socket.set_only_v6(false)?;
        }
        socket.set_reuse_address(true)?;
        socket.bind(&address.into())?;
        socket.listen(1024)?;
        socket.set_nonblocking(true)?;
        TcpListener::from_std(socket.into())
    };
    match at(Domain::IPV6, (Ipv6Addr::UNSPECIFIED, port).into()) {
        Err(error) if error.kind() != ErrorKind::AddrInUse => at(Domain::IPV4, (Ipv4Addr::UNSPECIFIED, port).into()),
        done => done,
    }
}

/// Who connects from where to where, in the words of the PROXY protocol, version 1:
/// <https://www.haproxy.org/download/3.4/doc/proxy-protocol.txt>.
fn introduction(from: SocketAddr, to: SocketAddr) -> String {
    // A socket for both writes an address of IPv4 as one of IPv6.
    let (here, there) = (from.ip().to_canonical(), to.ip().to_canonical());
    let family = if here.is_ipv4() { "TCP4" } else { "TCP6" };
    format!("PROXY {family} {here} {there} {} {}\r\n", from.port(), to.port())
}

/// Connects somebody to the machine, until either is done.
async fn pass(mut outside: TcpStream, to: SocketAddr, proxy: bool) -> io::Result<()> {
    let introduction = if proxy { introduction(outside.peer_addr()?, outside.local_addr()?) } else { String::new() };
    let mut inside = timeout(CONNECT_FOR, TcpStream::connect(to)).await??;
    for stream in [&outside, &inside] {
        stream.set_nodelay(true)?;
        SockRef::from(stream).set_tcp_keepalive(&TcpKeepalive::new().with_time(SILENCE))?;
    }
    inside.write_all(introduction.as_bytes()).await?;
    tokio::io::copy_bidirectional(&mut outside, &mut inside).await.map(drop)
}

async fn take(listener: TcpListener, to: SocketAddr, proxy: bool) {
    let mut connections = JoinSet::new();
    loop {
        tokio::select! {
            Some(_) = connections.join_next() => {}
            came = listener.accept(), if connections.len() < CONNECTIONS_MAX => match came {
                // What goes wrong with one is told to nobody but the one who sees it end.
                Ok((outside, _)) => drop(connections.spawn(async move { drop(pass(outside, to, proxy).await) })),
                // No more files, say: that passes.
                Err(_) => sleep(Duration::from_millis(100)).await,
            },
        }
    }
}

impl Ports {
    /// Opens what is new, closes what is gone, and leaves the others and their connections alone. Returns what cannot be
    /// opened; asked again, it tries again.
    async fn follow(&mut self, wanted: &[Port], reserved: &[u16]) -> Vec<PortProblem> {
        let stays = |port: &Port| wanted.contains(port) && !reserved.contains(&port.outside);
        let gone: Vec<u16> = self.0.values().filter(|(port, _)| !stays(port)).map(|(port, _)| port.outside).collect();
        for port in gone {
            if let Some((_, mut tasks)) = self.0.remove(&port) {
                // Waits, because the port may be wanted again at once, for another machine.
                tasks.shutdown().await;
            }
        }
        let mut problems = Vec::new();
        for port in wanted {
            if self.0.contains_key(&port.outside) {
                continue;
            }
            let opened = match reserved.contains(&port.outside) {
                true => Err("this host keeps it for itself, for SSH or something else it offers".to_owned()),
                false => listen(port.outside).map_err(|error| match error.kind() {
                    ErrorKind::AddrInUse => "something else on this host listens there".to_owned(),
                    _ => error.to_string(),
                }),
            };
            match opened {
                Ok(listener) => {
                    let mut tasks = JoinSet::new();
                    tasks.spawn(take(listener, (port.address, port.inside).into(), port.proxy));
                    self.0.insert(port.outside, (port.clone(), tasks));
                }
                Err(problem) => problems.push(PortProblem { port: port.outside, problem }),
            }
        }
        problems
    }
}

/// Follows the orders for as long as the program runs; ends at once if there is no port in them.
pub async fn run(link: &Link, reserved: &[u16]) -> Result<()> {
    let mut wanted = link.orders()?.map(|orders| orders.ports).unwrap_or_default();
    if wanted.is_empty() {
        return Ok(());
    }
    let (mut ports, mut said) = (Ports::default(), None);
    loop {
        let problems = ports.follow(&wanted, reserved).await;
        if said.as_ref() != Some(&problems) {
            for PortProblem { port, problem } in &problems {
                eprintln!("port {port}: {problem}");
            }
            write(Path::new(PROBLEMS), &problems)?;
            said = Some(problems);
        }
        sleep(LOOK_EVERY).await;
        // What cannot be read now does not close what is open.
        if let Ok(orders) = link.orders() {
            wanted = orders.map(|orders| orders.ports).unwrap_or_default();
        }
    }
}

fn write(path: &Path, problems: &[PortProblem]) -> Result<()> {
    crate::hypervisor::write(path, &problems)
}

/// The ports that cannot be opened, as the program says; none: it does not run, or all are open.
pub fn problems(wanted: &[Port]) -> Vec<PortProblem> {
    let said: Option<Vec<PortProblem>> = fs::read(PROBLEMS).ok().and_then(|said| serde_json::from_slice(&said).ok());
    let mut said = said.unwrap_or_default();
    said.retain(|said| wanted.iter().any(|port| port.outside == said.port));
    said
}

#[cfg(test)]
mod tests {
    // Each test has a runtime of its own, so nothing else in it waits for the lock.
    #![allow(clippy::await_holding_lock)]

    use std::sync::{
        PoisonError, RwLockReadGuard,
        atomic::{AtomicU16, Ordering},
    };

    use tokio::io::AsyncReadExt;

    use super::*;

    /// No program is started as long as this is held, see [`crate::PROGRAMS`].
    fn no_programs() -> RwLockReadGuard<'static, ()> {
        crate::PROGRAMS.read().unwrap_or_else(PoisonError::into_inner)
    }

    /// A machine that says its name to everybody and then repeats what it hears.
    async fn machine(name: &'static str) -> u16 {
        let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
        let port = listener.local_addr().unwrap().port();
        tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                tokio::spawn(async move {
                    stream.write_all(name.as_bytes()).await.unwrap();
                    let (mut from, mut to) = stream.split();
                    let _ = tokio::io::copy(&mut from, &mut to).await;
                });
            }
        });
        port
    }

    /// A port nobody has. Not one the system would give next to whoever asks for any: another test or program may be the next.
    fn free() -> u16 {
        static NEXT: AtomicU16 = AtomicU16::new(0);
        // Programs started one after the other begin far from each other.
        let from = u16::try_from(std::process::id() % 500 * 20).unwrap();
        loop {
            let port = 20_000 + (from + NEXT.fetch_add(1, Ordering::Relaxed) % 10_000) % 10_000;
            if listen(port).is_ok() {
                return port;
            }
        }
    }

    async fn hears(stream: &mut TcpStream, text: &str) {
        let mut heard = vec![0; text.len()];
        stream.read_exact(&mut heard).await.unwrap();
        assert_eq!(heard, text.as_bytes());
    }

    #[tokio::test]
    async fn a_port_leads_to_its_machine_until_it_is_taken_back() {
        let _quiet = no_programs();
        let (one, two) = (machine("one").await, machine("two").await);
        let (first, second) = (free(), free());
        let to = |outside, inside| Port { outside, address: Ipv4Addr::LOCALHOST, inside, proxy: false };
        let mut ports = Ports::default();
        assert_eq!(ports.follow(&[to(first, one)], &[]).await, []);
        let mut held = TcpStream::connect(("127.0.0.1", first)).await.unwrap();
        hears(&mut held, "one").await;
        held.write_all(b"hello").await.unwrap();
        hears(&mut held, "hello").await;
        // Another one does not interrupt it.
        assert_eq!(ports.follow(&[to(first, one), to(second, two)], &[]).await, []);
        hears(&mut TcpStream::connect(("127.0.0.1", second)).await.unwrap(), "two").await;
        held.write_all(b"still").await.unwrap();
        hears(&mut held, "still").await;
        // Who says that it is done still hears the rest.
        held.shutdown().await.unwrap();
        assert_eq!(held.read(&mut [0; 8]).await.unwrap(), 0);
        // To another machine: what goes on to the first one ends.
        let mut held = TcpStream::connect(("127.0.0.1", first)).await.unwrap();
        hears(&mut held, "one").await;
        assert_eq!(ports.follow(&[to(first, two)], &[]).await, []);
        assert!(!matches!(held.read(&mut [0; 8]).await, Ok(1..)));
        hears(&mut TcpStream::connect(("127.0.0.1", first)).await.unwrap(), "two").await;
        assert_eq!(ports.follow(&[], &[]).await, []);
        assert!(TcpStream::connect(("127.0.0.1", first)).await.is_err());
    }

    #[tokio::test]
    async fn a_machine_that_wants_to_hears_first_who_connects() {
        let _quiet = no_programs();
        let (one, first) = (machine("one").await, free());
        let port = |proxy| Port { outside: first, address: Ipv4Addr::LOCALHOST, inside: one, proxy };
        let mut ports = Ports::default();
        assert_eq!(ports.follow(&[port(true)], &[]).await, []);
        let mut held = TcpStream::connect(("127.0.0.1", first)).await.unwrap();
        let from = held.local_addr().unwrap().port();
        held.write_all(b"hello").await.unwrap();
        // The machine repeats what it hears.
        hears(&mut held, &format!("onePROXY TCP4 127.0.0.1 127.0.0.1 {from} {first}\r\nhello")).await;
        // Switched off, it is another port: what goes on ends, and the next is passed on as it is.
        assert_eq!(ports.follow(&[port(false)], &[]).await, []);
        assert!(!matches!(held.read(&mut [0; 8]).await, Ok(1..)));
        let mut held = TcpStream::connect(("127.0.0.1", first)).await.unwrap();
        held.write_all(b"hello").await.unwrap();
        hears(&mut held, "onehello").await;
    }

    #[test]
    fn an_introduction_names_addresses_of_one_family() {
        let at = |text: &str| text.parse::<SocketAddr>().unwrap();
        let both = introduction(at("[::ffff:203.0.113.7]:40000"), at("[::ffff:198.51.100.2]:25"));
        assert_eq!(both, "PROXY TCP4 203.0.113.7 198.51.100.2 40000 25\r\n");
        let six = introduction(at("[2001:db8::7]:40000"), at("[2001:db8::2]:25"));
        assert_eq!(six, "PROXY TCP6 2001:db8::7 2001:db8::2 40000 25\r\n");
    }

    #[tokio::test]
    async fn what_the_host_has_itself_stays_with_it() {
        let _quiet = no_programs();
        let taken = listen(0).unwrap();
        let port = |outside| Port { outside, address: Ipv4Addr::LOCALHOST, inside: 1, proxy: false };
        let (used, kept) = (taken.local_addr().unwrap().port(), free());
        let mut ports = Ports::default();
        let problems = ports.follow(&[port(used), port(kept)], &[kept]).await;
        assert_eq!(problems.iter().map(|problem| problem.port).collect::<Vec<_>>(), [used, kept]);
        assert!(problems[0].problem.contains("listens there") && problems[1].problem.contains("for itself"));
        // Once it is free, it is opened.
        drop(taken);
        let problems = ports.follow(&[port(used), port(kept)], &[kept]).await;
        assert_eq!(problems.iter().map(|problem| problem.port).collect::<Vec<_>>(), [kept], "{problems:?}");
    }
}
