// SPDX-License-Identifier: AGPL-3.0-or-later
//! Looks up what DNS out there says of the names in the plan (`uflosc_service::Question`). Where a web address leads, the
//! resolver of this computer is asked. What the domain above says of a zone, its own name servers are: a resolver would
//! say what the zone says of itself, and remember it. Nobody is asked for a name that was not written down.

use std::{
    net::{IpAddr, SocketAddr},
    time::Duration,
};

use hickory_proto::rr::RecordType;
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::{TcpStream, UdpSocket},
    time::timeout,
};
use uflosc_service::{Above, Answer, Question, now_ms};

use crate::{Server, foreign};

const LOOK_EVERY: Duration = Duration::from_secs(5);
const PATIENCE: Duration = Duration::from_secs(3);

/// How many resolvers, servers of a domain and addresses of one are tried at most.
const TRIED: usize = 3;

/// Looks up what it is time for, for as long as the server runs.
pub(crate) async fn keep(server: Server) {
    loop {
        let (ways, zones) = {
            let workspace = server.workspace();
            (workspace.ways_due(now_ms()), workspace.zones_due(now_ms()))
        };
        for zone in zones {
            look_zone(&server, &zone).await;
        }
        for way in ways {
            look_way(&server, &way).await;
        }
        tokio::time::sleep(LOOK_EVERY).await;
    }
}

/// Looks a web address up, and keeps what is found.
pub(crate) async fn look_way(server: &Server, name: &str) {
    let said = addresses(name).await;
    server.workspace().way_looked(name, said, now_ms());
}

/// Asks the domain above a zone, and keeps what it says.
pub(crate) async fn look_zone(server: &Server, zone: &str) {
    let said = above(zone).await;
    server.workspace().zone_looked(zone, said, now_ms());
}

/// The same with the name servers elsewhere of the zone.
pub(crate) async fn look_zone_whole(server: &Server, zone: &str) {
    look_zone(server, zone).await;
    let foreign = server.workspace().ask_foreign(zone, |_| true);
    for asked in foreign {
        foreign::look(server, &asked).await;
    }
}

/// The name servers of resolv.conf(5) that can be asked without naming an interface.
fn resolvers(resolv_conf: &str) -> Vec<SocketAddr> {
    let said = resolv_conf.lines().filter_map(|line| line.trim_start().strip_prefix("nameserver"));
    let said = said.filter_map(|address| address.trim().parse::<IpAddr>().ok());
    said.take(TRIED).map(|address| SocketAddr::new(address, 53)).collect()
}

/// Asks the resolver of this computer.
async fn resolve(name: &str, kind: RecordType) -> Option<Answer> {
    let question = Question::new(name, kind, true)?;
    let resolv_conf = std::fs::read_to_string("/etc/resolv.conf").ok()?;
    for at in resolvers(&resolv_conf) {
        if let Some(answer) = ask(&question, at).await.filter(Answer::tells) {
            return Some(answer);
        }
    }
    None
}

/// All addresses of a name; none: nobody could tell.
async fn addresses(name: &str) -> Option<Vec<IpAddr>> {
    let (four, six) = tokio::join!(resolve(name, RecordType::A), resolve(name, RecordType::AAAA));
    let mut found = four?.addresses();
    found.extend(six?.addresses());
    Some(found)
}

/// What the domain above says of a zone; none: nobody could tell.
async fn above(zone: &str) -> Option<Above> {
    let mut domain = zone;
    let servers = loop {
        domain = domain.split_once('.').map_or(".", |(_, above)| above);
        let servers = resolve(domain, RecordType::NS).await?.servers(domain);
        if !servers.is_empty() {
            break servers;
        }
        // Not a zone of its own: then the one above it.
        if domain == "." {
            return None;
        }
    };
    let (named, signed) = (Question::new(zone, RecordType::NS, false)?, Question::new(zone, RecordType::DS, false)?);
    for server in servers.iter().take(TRIED) {
        for address in addresses(server).await.unwrap_or_default().into_iter().take(TRIED) {
            let at = SocketAddr::new(address, 53);
            let Some(named) = ask(&named, at).await else { continue };
            let Some(signed) = ask(&signed, at).await else { continue };
            if let Some(above) = Above::read(zone, &named, &signed) {
                return Some(above);
            }
        }
    }
    None
}

/// Asks one server: over UDP, and over TCP when that did not get through or the answer did not fit.
async fn ask(question: &Question, at: SocketAddr) -> Option<Answer> {
    let quick = timeout(PATIENCE, over_udp(question, at)).await.ok().and_then(Result::ok).flatten();
    match quick {
        Some(answer) if !answer.cut() => Some(answer),
        _ => timeout(PATIENCE, over_tcp(question, at)).await.ok()?.ok()?,
    }
}

async fn over_udp(question: &Question, at: SocketAddr) -> std::io::Result<Option<Answer>> {
    let here: SocketAddr = if at.is_ipv4() { ([0; 4], 0).into() } else { ([0u16; 8], 0).into() };
    let socket = UdpSocket::bind(here).await?;
    socket.connect(at).await?;
    socket.send(&question.bytes).await?;
    let mut answer = vec![0; 4096];
    loop {
        let length = socket.recv(&mut answer).await?;
        // Something else that came to this port is no reason to stop waiting.
        if let Some(answer) = question.answer(&answer[..length]) {
            return Ok(Some(answer));
        }
    }
}

async fn over_tcp(question: &Question, at: SocketAddr) -> std::io::Result<Option<Answer>> {
    let mut stream = TcpStream::connect(at).await?;
    let length = u16::try_from(question.bytes.len()).map_err(std::io::Error::other)?;
    stream.write_all(&[&length.to_be_bytes()[..], &question.bytes].concat()).await?;
    let mut answer = vec![0; stream.read_u16().await?.into()];
    stream.read_exact(&mut answer).await?;
    Ok(question.answer(&answer))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_resolvers_of_this_computer_are_read() {
        let text = "# x\nnameserver 127.0.0.53\nnameserver fe80::1%en0\n nameserver 2001:db8::1\nsearch a\n";
        let found = resolvers(text);
        assert_eq!(found, ["127.0.0.53:53".parse().unwrap(), "[2001:db8::1]:53".parse().unwrap()]);
    }
}
