// SPDX-License-Identifier: AGPL-3.0-or-later
//! Tells providers elsewhere where this host is, when that changed. The host does it itself, and not the management layer: that
//! one may only find it again by such a name.
//!
//! What providers ask of those who do this is kept: nothing is told that did not change, not more than once a minute, and
//! after a refusal not again until somebody has changed something.

use std::{
    collections::BTreeMap,
    net::{IpAddr, Ipv4Addr, Ipv6Addr, SocketAddr},
    path::{Path, PathBuf},
    time::Duration,
};

use hickory_proto::{
    op::{Message, ResponseCode, update_message},
    rr::{
        Name, RData, Record, TSigner,
        rdata::{A, AAAA, tsig::TsigAlgorithm},
    },
    serialize::binary::{BinDecodable, BinEncodable},
};
use kernoid_core::from_base64url;
use kernoid_crypt::pq::HybridKeys;
use kernoid_runtime::{
    bail,
    error::{Context, Error, Result},
};
use serde::{Deserialize, Serialize};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
    time::timeout,
};
use uflosc_agent::now_ms;
use uflosc_core::{on_the_internet, on_the_internet_v6};
use uflosc_protocol::{Announced, Announcement, SealedKey, Told, key_context};

use crate::{book::shorten, hypervisor::write, link::Link, whereabouts};

/// What was told, in the folder of the agent.
const FILE: &str = "told.json";

const EVERY: Duration = Duration::from_secs(5);
/// How long to wait before the next try, in milliseconds.
const PAUSE_MS: u64 = 60_000;
/// The same after something went wrong at the other side, as the protocol wants it.
const LONG_PAUSE_MS: u64 = 30 * 60_000;
/// Providers forget names nobody tells them about for a month.
const AGAIN_MS: u64 = 25 * 24 * 3_600_000;
const PATIENCE: Duration = Duration::from_secs(20);
/// For how long others may remember the address, in seconds.
const TTL_S: u32 = 60;

/// What is remembered of one name.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
struct Known {
    /// The version of the entry in the plan: with another one everything begins anew.
    revision: String,
    /// The addresses that were taken.
    addresses: Vec<IpAddr>,
    /// When they were.
    told_ms: Option<u64>,
    /// When it was tried last, and whether the other side asks for a long pause.
    tried_ms: u64,
    long: bool,
    /// Why it was not taken.
    problem: Option<String>,
    /// It is not tried again until somebody changes something.
    stopped: bool,
}

/// Why something was not taken.
#[derive(Debug, PartialEq, Eq)]
enum Refusal {
    /// It may be different the next time.
    Later(String),
    /// The other side has trouble, and does not want to be asked soon.
    MuchLater(String),
    /// It will be the same until somebody changes something.
    Never(String),
}

impl Known {
    /// Whether it is time to tell these addresses.
    fn due(&self, addresses: &[IpAddr], now_ms: u64) -> bool {
        let pause = if self.long { LONG_PAUSE_MS } else { PAUSE_MS };
        // A clock that was set back does not stop it for good.
        let rested = self.tried_ms == 0 || now_ms.abs_diff(self.tried_ms) >= pause;
        let old = self.told_ms.is_none_or(|told| now_ms.abs_diff(told) >= AGAIN_MS);
        !addresses.is_empty() && !self.stopped && rested && (self.addresses != addresses || old)
    }

    fn take(&mut self, addresses: Vec<IpAddr>, came: Result<(), Refusal>, now_ms: u64) {
        self.tried_ms = now_ms;
        (self.long, self.stopped) = (false, false);
        match came {
            Ok(()) => {
                (self.addresses, self.told_ms, self.problem) = (addresses, Some(now_ms), None);
            }
            Err(Refusal::Later(why)) => self.problem = Some(shorten(&why)),
            Err(Refusal::MuchLater(why)) => (self.problem, self.long) = (Some(shorten(&why)), true),
            Err(Refusal::Never(why)) => (self.problem, self.stopped) = (Some(shorten(&why)), true),
        }
    }
}

/// What the answer of a provider means (dyndns2).
fn meant(answer: &str) -> Result<(), Refusal> {
    let word = answer.split_whitespace().next().unwrap_or_default();
    let never = |why: &str| Err(Refusal::Never(format!("{why} ({word})")));
    match word {
        "good" | "nochg" => Ok(()),
        "badauth" => never("the provider does not take the user name or the password"),
        "nohost" | "notfqdn" | "numhost" | "!yours" => never("the provider has no such name for this user"),
        "abuse" => never("the provider has blocked the name: it was told too often"),
        "badagent" => never("the provider does not take this program"),
        "!donator" => never("the provider wants to be paid for that"),
        "911" | "dnserr" => Err(Refusal::MuchLater(format!("the provider has trouble ({word})"))),
        // It can be anything, also what was sent: it is not repeated.
        _ => Err(Refusal::Later("the provider answers something that is not of this protocol".into())),
    }
}

fn unreachable(error: impl Into<Error>) -> Refusal {
    Refusal::Later(format!("the provider cannot be reached: {:#}", error.into()))
}

/// Tells a provider over the web.
async fn over_web(url: &str, user: &str, password: &str, name: &str, at: &[IpAddr]) -> Result<(), Refusal> {
    let all = at.iter().map(ToString::to_string).collect::<Vec<_>>().join(",");
    let client = kernoid_http::Client::builder().timeout(PATIENCE);
    // Follows no redirect: the password is for this address. And providers want to know who asks.
    let client = client.user_agent(concat!("uflosc/", env!("CARGO_PKG_VERSION"))).build().map_err(unreachable)?;
    let question = format!("{url}?hostname={name}&myip={all}");
    let asked = client.get(question).basic_auth(user, password).send().await;
    let mut response = asked.map_err(unreachable)?;
    let status = response.status().as_u16();
    let (mut body, mut broken) = (Vec::new(), None);
    while body.len() < 1000 {
        match response.chunk().await {
            Ok(Some(chunk)) => body.extend_from_slice(&chunk),
            Ok(None) => break,
            // Some hang up without saying so. What they said before counts: otherwise they would be told again every minute.
            Err(error) => {
                broken = Some(error);
                break;
            }
        }
    }
    match (status, meant(&String::from_utf8_lossy(&body))) {
        (200, Err(Refusal::Later(_))) if let Some(error) = broken => Err(unreachable(error)),
        (200, said) => said,
        (_, Err(said @ (Refusal::Never(_) | Refusal::MuchLater(_)))) => Err(said),
        (401 | 403, _) => Err(Refusal::Never("the provider does not take the user name or the password".into())),
        (500.., _) => Err(Refusal::MuchLater(format!("the provider has trouble ({status})"))),
        _ => Err(Refusal::Later(format!("the provider answers {status}"))),
    }
}

/// An update of DNS: these are all addresses the name has.
fn update(zone: &str, name: &str, at: &[IpAddr]) -> Result<Message> {
    let absolute = |text: &str| Name::from_ascii(format!("{}.", text.trim_end_matches('.')));
    let (zone, name) = (absolute(zone)?, absolute(name)?);
    if !zone.zone_of(&name) {
        bail!("the name is not in the zone");
    }
    let old = |data| Record::from_rdata(name.clone(), 0, data);
    let mut message = update_message::delete_rrset(old(RData::A(A(Ipv4Addr::UNSPECIFIED))), zone.clone(), false);
    let six = update_message::delete_rrset(old(RData::AAAA(AAAA(Ipv6Addr::UNSPECIFIED))), zone, false);
    message.authorities.extend(six.authorities);
    let data = |at: &IpAddr| match at {
        IpAddr::V4(at) => RData::A(A(*at)),
        IpAddr::V6(at) => RData::AAAA(AAAA(*at)),
    };
    message.authorities.extend(at.iter().map(|at| Record::from_rdata(name.clone(), TTL_S, data(at))));
    Ok(message)
}

fn signer(key: &SealedKey, secret: &[u8]) -> Result<TSigner> {
    let algorithm = match key.algorithm.as_str() {
        "hmac-sha256" => TsigAlgorithm::HmacSha256,
        "hmac-sha384" => TsigAlgorithm::HmacSha384,
        "hmac-sha512" => TsigAlgorithm::HmacSha512,
        _ => bail!("a key of a kind this agent does not know"),
    };
    Ok(TSigner::new(secret.to_vec(), algorithm, Name::from_ascii(format!("{}.", key.name))?, 300)?)
}

/// Tells a name server. It has to show the key too: otherwise anybody in between could say that it was taken.
async fn over_dns(server: &str, zone: &str, signer: &TSigner, name: &str, at: &[IpAddr]) -> Result<(), Refusal> {
    let bad = |error: Error| Refusal::Never(format!("{error:#}"));
    let mut message = update(zone, name, at).map_err(bad)?;
    let verifier = message.finalize(signer, now_ms() / 1000).map_err(|error| bad(error.into()))?;
    let bytes = message.to_bytes().map_err(|error| bad(error.into()))?;
    let server = match server.parse::<IpAddr>() {
        Ok(address) => SocketAddr::new(address, 53),
        Err(_) => {
            let mut found = tokio::net::lookup_host((server, 53)).await.map_err(unreachable)?;
            found.next().ok_or_else(|| Refusal::Later("the name server has no address".into()))?
        }
    };
    let ask = async {
        let mut stream = TcpStream::connect(server).await?;
        stream
            .write_all(
                &[&u16::try_from(bytes.len()).map_err(std::io::Error::other)?.to_be_bytes(), &bytes[..]].concat(),
            )
            .await?;
        let mut answer = vec![0; stream.read_u16().await?.into()];
        stream.read_exact(&mut answer).await?;
        Ok::<_, std::io::Error>(answer)
    };
    let answer = timeout(PATIENCE, ask).await;
    let answer = answer.map_err(|_| Refusal::Later("the name server does not answer".into()))?.map_err(unreachable)?;
    let plain = Message::from_bytes(&answer).map_err(|_| Refusal::Later("the name server answers nonsense".into()))?;
    let genuine = verifier.is_some_and(|mut verifier| verifier.verify(&answer).is_ok());
    match (plain.metadata.response_code, genuine) {
        (ResponseCode::NoError, true) => Ok(()),
        (ResponseCode::NoError, false) => {
            Err(Refusal::Later("the answer of the name server is not signed with the key".into()))
        }
        // So it says that it does not know the key, or has another secret for it, or that the clocks are too far apart.
        (ResponseCode::NotAuth, _) => Err(Refusal::Later(
            "the name server does not take the key, or is not the one the zone is managed at".into(),
        )),
        (ResponseCode::Refused, _) => {
            Err(Refusal::Later("the name server refuses: this key may not change the name".into()))
        }
        (code, _) => Err(Refusal::Later(format!("the name server answers: {code}"))),
    }
}

/// Where this host is: what its own card says counts, before what the cloud knows.
fn here(known: &[IpAddr]) -> Vec<IpAddr> {
    let card = whereabouts::cards();
    let public = |at: &&IpAddr| match at {
        IpAddr::V4(at) => on_the_internet(*at),
        IpAddr::V6(at) => on_the_internet_v6(*at),
    };
    let one = |four: bool| {
        let of = move |at: &&IpAddr| at.is_ipv4() == four;
        // IPv6 only if the cloud says that others get in there.
        let wanted = four || known.iter().any(|at| of(&at));
        card.iter().filter(of).find(public).or_else(|| known.iter().find(of)).filter(|_| wanted).copied()
    };
    [one(true), one(false)].into_iter().flatten().collect()
}

/// Opens a secret that was sealed to this host.
fn open(keys: &HybridKeys, key: &SealedKey) -> Result<Vec<u8>> {
    let sealed = from_base64url(&key.sealed).context("a secret that cannot be read")?;
    let secret = keys.open(&key_context(&key.name, &key.algorithm), &sealed);
    secret.map_err(|_| Error::msg("the secret is not for this host"))
}

/// Tells one provider.
async fn tell(keys: &HybridKeys, one: &Announcement, at: &[IpAddr]) -> Result<(), Refusal> {
    let bad = |error: Error| Refusal::Never(format!("{error:#}"));
    match &one.to {
        Announced::Web { url, user, password } => {
            let password = open(keys, password).and_then(|bytes| Ok(String::from_utf8(bytes)?)).map_err(bad)?;
            over_web(url, user, &password, &one.name, at).await
        }
        Announced::Dns { server, zone, key } => {
            let signer = open(keys, key).and_then(|secret| signer(key, &secret)).map_err(bad)?;
            over_dns(server, zone, &signer, &one.name, at).await
        }
    }
}

/// What was told, in the folder of the agent.
fn file(folder: &Path) -> PathBuf {
    folder.join(FILE)
}

fn read(folder: &Path) -> BTreeMap<String, Known> {
    let read = std::fs::read(file(folder)).ok();
    read.and_then(|file| serde_json::from_slice(&file).ok()).unwrap_or_default()
}

/// How that is going, for the report.
pub(crate) fn told(folder: &Path) -> Vec<Told> {
    let told = |(id, known): (String, Known)| Told {
        id,
        addresses: known.addresses,
        told_ms: known.told_ms,
        problem: known.problem,
        stopped: known.stopped,
    };
    read(folder).into_iter().map(told).collect()
}

/// Tells every provider of the plan, for as long as the program runs, also while the management layer is not reached.
pub(crate) async fn keep(link: Link, folder: PathBuf, keys: HybridKeys) {
    let mut all = read(&folder);
    loop {
        // Orders that cannot be read are written anew with the next report.
        let wanted = link.orders().ok().flatten().map(|orders| orders.announcements).unwrap_or_default();
        let before = all.clone();
        all.retain(|id, _| wanted.iter().any(|one| one.id == *id));
        for one in &wanted {
            let known = all.entry(one.id.clone()).or_default();
            if known.revision != one.revision {
                *known = Known { revision: one.revision.clone(), ..Known::default() };
            }
            let at = here(&one.addresses);
            if known.due(&at, now_ms()) {
                let came = tell(&keys, one, &at).await;
                known.take(at, came, now_ms());
            }
        }
        if all != before
            && let Err(error) = write(&file(&folder), &all)
        {
            eprintln!("what was told to providers cannot be written down: {error:#}");
        }
        tokio::time::sleep(EVERY).await;
    }
}

#[cfg(test)]
mod tests {
    use hickory_proto::rr::RecordType;

    use super::*;

    fn at(text: &str) -> Vec<IpAddr> {
        vec![text.parse().unwrap()]
    }

    #[test]
    fn a_provider_is_told_what_changed_and_not_too_often() {
        let (mut known, start) = (Known::default(), 1_800_000_000_000);
        assert!(!known.due(&[], start) && known.due(&at("9.9.9.9"), start));
        known.take(at("9.9.9.9"), Ok(()), start);
        assert!(!known.due(&at("9.9.9.9"), start + 2 * LONG_PAUSE_MS));
        assert!(!known.due(&at("9.9.9.10"), start + 59_000) && known.due(&at("9.9.9.10"), start + 60_000));
        assert!(known.due(&at("9.9.9.9"), start + AGAIN_MS), "so that it is not forgotten there");
        known.take(at("9.9.9.10"), meant("911"), start);
        assert!(!known.due(&at("9.9.9.10"), start + 60_000) && known.due(&at("9.9.9.10"), start + LONG_PAUSE_MS));
        assert_eq!(known.addresses, at("9.9.9.9"), "the other one was not taken");
        known.take(at("9.9.9.10"), meant("badauth"), start);
        assert!(known.stopped && !known.due(&at("9.9.9.11"), start + AGAIN_MS));
    }

    #[test]
    fn answers_are_understood_and_strange_ones_not_repeated() {
        assert!(meant("good 9.9.9.9\n").is_ok() && meant("nochg").is_ok());
        assert!(matches!(meant("nohost"), Err(Refusal::Never(_))));
        for strange in ["", "<html>secret</html>", "GOOD"] {
            let Err(Refusal::Later(why)) = meant(strange) else { panic!("{strange}") };
            assert!(!why.contains("secret"));
        }
    }

    #[tokio::test]
    async fn who_hangs_up_too_early_was_told_if_they_said_so() {
        for (said, taken) in [("good 9.9.9.20", true), ("goo", false), ("", false)] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let url = format!("http://{}/nic/update", listener.local_addr().unwrap());
            let provider = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let _ = stream.read(&mut [0; 4096]).await.unwrap();
                // Less than announced.
                let answer = format!("HTTP/1.1 200 OK\r\ncontent-length: 100\r\n\r\n{said}");
                stream.write_all(answer.as_bytes()).await.unwrap();
            });
            let came = over_web(&url, "me", "secret", "gate.example.com", &at("9.9.9.20")).await;
            provider.await.unwrap();
            assert_eq!(came.is_ok(), taken, "{said:?}: {came:?}");
            assert!(
                taken || matches!(&came, Err(Refusal::Later(why)) if why.contains("cannot be reached")),
                "{came:?}"
            );
        }
    }

    #[test]
    fn an_update_replaces_both_kinds_and_is_signed() {
        let message = update("example.net", "home.example.net", &at("9.9.9.9")).unwrap();
        // First whatever there was of both kinds goes, then the new one comes.
        let kinds: Vec<_> = message.authorities.iter().map(|one| (one.record_type(), one.ttl)).collect();
        assert_eq!(kinds, [(RecordType::A, 0), (RecordType::AAAA, 0), (RecordType::A, 60)]);
        assert!(update("example.org", "home.example.net", &at("9.9.9.9")).is_err());
        let key = |algorithm: &str| SealedKey { name: "k".into(), algorithm: algorithm.into(), sealed: String::new() };
        assert!(signer(&key("hmac-sha256"), &[7; 32]).is_ok() && signer(&key("hmac-md5"), &[7; 32]).is_err());
    }
}
