// SPDX-License-Identifier: AGPL-3.0-or-later
//! The zones of DNS as the hosts answer them: every record in them, signed with DNSSEC. They are finished here, once for
//! all name servers of a zone: so these say the same, and one key is all the domain above has to know of – also when a
//! zone moves to another host. A host has no key and changes nothing.
//!
//! The key of a zone comes from the one of the cloud. OPEN: another key for a zone that is known already.

use std::{
    collections::BTreeMap,
    net::IpAddr,
    sync::{Mutex, PoisonError},
    time::Duration,
};

use aws_lc_rs::{
    agreement::{ECDH_P256, PrivateKey},
    hkdf::{HKDF_SHA256, Salt},
    signature::{ECDSA_P256_SHA256_FIXED_SIGNING, EcdsaKeyPair},
};
use hickory_proto::{
    ProtoError,
    dnssec::{
        Algorithm, DigestType, DnssecSigner, PublicKey, SigningKey,
        crypto::EcdsaSigningKey,
        rdata::{DNSKEY, DNSSECRData, NSEC, RRSIG},
    },
    rr::{
        DNSClass, Name, RData, Record, RecordSet, RecordType,
        rdata::{A, AAAA, CNAME, MX, NS, NULL, SOA, SRV, TLSA, TXT},
    },
    serialize::binary::{BinEncodable, BinEncoder, RDataEncoding},
};
use kernoid_codec::base64::STANDARD;
use kernoid_core::base64url;
use uflosc_core::{CaaTag, RecordData};
use uflosc_protocol::Signed;

/// How long others may remember an answer, and that there is none: a new web address should work soon.
const REMEMBERED_S: u32 = 300;
const MISSED_S: u32 = 60;
/// The same for an address that changes: until then others go to the one before.
const REPORTED_S: u32 = 60;

/// Signatures are good for 45 days and made anew after 7: that long a zone lives on without the management layer.
const GOOD_FOR: Duration = Duration::from_secs(45 * 24 * 3600);
const RENEWED_AFTER_S: u64 = 7 * 24 * 3600;
/// Clocks of others may be slow.
const BEFORE_S: u64 = 3600;
/// How far ahead a serial number may be for the next one to go on from there: not all of them for one host that is wrong.
const AHEAD_S: u64 = 366 * 24 * 3600;

/// What is wrong with a zone. What the domain lets through can always be signed.
type Result<T> = std::result::Result<T, ProtoError>;

/// What is in a zone, before it is signed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Content {
    /// The name servers and their addresses: one with two of them is there twice.
    pub servers: Vec<(String, IpAddr)>,
    /// Where the web addresses lead, likewise.
    pub ways: Vec<(String, IpAddr)>,
    /// What devices elsewhere reported.
    pub reported: Vec<(String, IpAddr)>,
    /// The names of web addresses and name servers whose address changes.
    pub moving: Vec<String>,
    /// What somebody wrote.
    pub written: Vec<(String, RecordData)>,
}

/// What the domain above has to know for others to trust the signatures.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Trust {
    /// The data of the `DS` record: tag, algorithm, digest type and digest.
    pub ds: String,
    /// The data of the `DNSKEY` record, for those who ask for that instead: flags, protocol, algorithm and key.
    pub dnskey: String,
}

#[derive(Debug)]
struct Kept {
    content: Content,
    at_s: u64,
    serial: u64,
    signed: Vec<Signed>,
}

/// The finished zones. They are kept: hosts ask every few seconds, and every signature is different.
#[derive(Debug, Default)]
pub(crate) struct Zones(Mutex<BTreeMap<String, Kept>>);

impl Zones {
    /// A zone as every name server of it gets it. Empty if it cannot be signed. `served` is the highest serial number the
    /// hosts answer with.
    pub fn signed(&self, seed: &[u8], zone: &str, content: Content, now_s: u64, served: Option<u32>) -> Vec<Signed> {
        self.signed_as(zone, seed, zone, content, now_s, served)
    }

    /// The same for another version of a zone, which is kept under a name of its own.
    pub fn signed_as(
        &self,
        version: &str,
        seed: &[u8],
        zone: &str,
        content: Content,
        now_s: u64,
        served: Option<u32>,
    ) -> Vec<Signed> {
        let served = served.map_or(0, u64::from);
        let served = if served <= now_s + AHEAD_S { served } else { 0 };
        let mut kept = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let before = kept.get(version);
        if let Some(before) = before
            && before.content == content
            && now_s < before.at_s + RENEWED_AFTER_S
            && served <= before.serial
        {
            return before.signed.clone();
        }
        // The serial has to grow with every change.
        let serial = now_s.max(served + 1).max(before.map_or(0, |before| before.serial + 1));
        let signed = signer(seed, zone).and_then(|signer| sign(&signer, zone, &content, now_s, serial));
        let signed = signed.unwrap_or_default();
        kept.insert(version.to_owned(), Kept { content, at_s: now_s, serial, signed: signed.clone() });
        signed
    }
}

#[cfg(test)]
impl Zones {
    pub(crate) fn serial(&self, zone: &str) -> Option<u64> {
        self.0.lock().unwrap().get(zone).map(|kept| kept.serial)
    }
}

/// A whole domain name.
pub(crate) fn name(text: &str) -> Result<Name> {
    let mut name = Name::from_ascii(text)?;
    name.set_fqdn(true);
    Ok(name)
}

/// The key of a zone: ECDSA on P-256 with SHA-256, which every resolver and registry knows.
fn key(seed: &[u8], zone: &str) -> Option<EcdsaKeyPair> {
    let secret = Salt::new(HKDF_SHA256, b"uflosc dnssec").extract(seed);
    // Of all 32 bytes, one in four billion is no key: then the next ones.
    (0..=u8::MAX).find_map(|number| {
        let mut private = [0; 32];
        secret.expand(&[zone.as_bytes(), &[0, number]], HKDF_SHA256).ok()?.fill(&mut private).ok()?;
        let public = PrivateKey::from_private_key(&ECDH_P256, &private).ok()?.compute_public_key().ok()?;
        EcdsaKeyPair::from_private_key_and_public_key(&ECDSA_P256_SHA256_FIXED_SIGNING, &private, public.as_ref()).ok()
    })
}

pub(crate) fn signer(seed: &[u8], zone: &str) -> Result<DnssecSigner> {
    let key = key(seed, zone).ok_or("no key for the zone")?;
    let key = EcdsaSigningKey::from_ecdsa(key, Algorithm::ECDSAP256SHA256);
    // The one key signs everything: it is the one the domain above names.
    let public = DNSKEY::new(true, true, false, key.to_public_key().map_err(|_| "no key for the zone")?);
    Ok(DnssecSigner::new(public, Box::new(key), name(zone)?, GOOD_FOR))
}

/// What to enter for a zone where the domain above it is managed.
pub(crate) fn trust(seed: &[u8], zone: &str) -> Option<Trust> {
    let signer = signer(seed, zone).ok()?;
    let key = signer.dnskey();
    let digest = key.to_digest(&name(zone).ok()?, DigestType::SHA256).ok()?;
    let digest: String = digest.as_ref().iter().map(|byte| format!("{byte:02X}")).collect();
    Some(Trust {
        ds: format!("{} 13 2 {digest}", signer.calculate_key_tag().ok()?),
        dnskey: format!("{} 3 13 {}", key.flags(), STANDARD.encode(key.public_key().public_bytes())),
    })
}

fn at(address: IpAddr) -> RData {
    match address {
        IpAddr::V4(address) => RData::A(A(address)),
        IpAddr::V6(address) => RData::AAAA(AAAA(address)),
    }
}

fn data(data: &RecordData) -> Result<RData> {
    Ok(match data {
        RecordData::A { address } => RData::A(A(*address)),
        RecordData::Aaaa { address } => RData::AAAA(AAAA(*address)),
        RecordData::Cname { target } => RData::CNAME(CNAME(name(target)?)),
        RecordData::Mx { preference, server } => RData::MX(MX::new(*preference, name(server)?)),
        // Strings of at most 255 characters, which count as one text.
        RecordData::Txt { text } => {
            RData::TXT(TXT::try_new(text.as_bytes().chunks(255)).map_err(|_| "a text that is too long")?)
        }
        RecordData::Srv { priority, weight, port, target } => {
            RData::SRV(SRV::new(*priority, *weight, *port, name(target)?))
        }
        RecordData::Caa { tag, value } => {
            let tag: &[u8] = match tag {
                CaaTag::Issue => b"issue",
                CaaTag::Issuewild => b"issuewild",
                CaaTag::Iodef => b"iodef",
            };
            let data = [&[0, tag.len() as u8], tag, value.as_bytes()].concat();
            RData::Unknown { code: RecordType::CAA, rdata: NULL::with(data) }
        }
        RecordData::Tlsa { usage, selector, matching, digest } => {
            let digit = |b: u8| char::from(b).to_digit(16).map(|digit| digit as u8);
            let byte = |pair: &[u8]| Some(digit(*pair.first()?)? << 4 | digit(*pair.get(1)?)?);
            let digest = digest.as_bytes().chunks(2).map(byte).collect::<Option<Vec<u8>>>();
            let digest = digest.ok_or("a digest that is not hexadecimal")?;
            RData::TLSA(TLSA::new((*usage).into(), (*selector).into(), (*matching).into(), digest))
        }
        RecordData::Ns { server } => RData::NS(NS(name(server)?)),
    })
}

/// A record as it goes over the wire, in the form that was signed.
fn finished(owner: &Name, ttl: u32, data: &RData) -> Result<Signed> {
    let mut bytes = Vec::new();
    data.emit(&mut BinEncoder::new(&mut bytes).with_rdata_behavior(RDataEncoding::Canonical))?;
    let name = owner.to_ascii().trim_end_matches('.').to_owned();
    Ok(Signed { name, ttl, kind: data.record_type().into(), data: base64url(&bytes) })
}

fn sign(signer: &DnssecSigner, zone: &str, content: &Content, at_s: u64, serial: u64) -> Result<Vec<Signed>> {
    let origin = name(zone)?;
    // By name, in the order DNSSEC goes by, and type.
    let mut sets: BTreeMap<Name, BTreeMap<u16, Vec<RData>>> = BTreeMap::new();
    let mut add = |owner: Name, data: RData| {
        let set = sets.entry(owner).or_default().entry(data.record_type().into()).or_default();
        if !set.contains(&data) {
            set.push(data);
        }
    };
    let first = content.servers.first().ok_or("a zone without a name server")?;
    let serial = u32::try_from(serial).unwrap_or(u32::MAX);
    let mail = name(&format!("hostmaster.{zone}"))?;
    add(origin.clone(), RData::SOA(SOA::new(name(&first.0)?, mail, serial, 3600, 600, 604_800, MISSED_S)));
    add(origin.clone(), RData::DNSSEC(DNSSECRData::DNSKEY(signer.to_dnskey())));
    for (server, address) in &content.servers {
        add(origin.clone(), RData::NS(NS(name(server)?)));
        add(name(server)?, at(*address));
    }
    for (way, address) in &content.ways {
        add(name(way)?, at(*address));
    }
    for (device, address) in &content.reported {
        add(name(device)?, at(*address));
    }
    for (owner, says) in &content.written {
        add(name(owner)?, data(says)?);
    }
    let changing = content.reported.iter().map(|(device, _)| device).chain(&content.moving);
    let changing = changing.map(|one| name(one)).collect::<Result<Vec<_>>>()?;

    // Names handed on to other name servers: what is there is not ours to sign, only that they are handed on.
    let ns = u16::from(RecordType::NS);
    let handed: Vec<Name> = sets
        .iter()
        .filter(|(owner, set)| **owner != origin && set.contains_key(&ns))
        .map(|(at, _)| at.clone())
        .collect();
    let below = |owner: &Name| handed.iter().any(|at| at != owner && at.zone_of(owner));
    let ours: Vec<Name> = sets.keys().filter(|owner| !below(owner)).cloned().collect();
    // Every name says which one is next, the last one leads back: so it is proven what there is not.
    for (at, owner) in ours.iter().enumerate() {
        let next = ours.get(at + 1).unwrap_or(&origin).clone();
        let Some(set) = sets.get_mut(owner) else { continue };
        let there = set.keys().copied().filter(|kind| !handed.contains(owner) || *kind == ns);
        let nsec = NSEC::new_cover_self(next, there.map(RecordType::from));
        set.insert(RecordType::NSEC.into(), vec![RData::DNSSEC(DNSSECRData::NSEC(nsec))]);
    }

    let since = i64::try_from(at_s.saturating_sub(BEFORE_S)).unwrap_or(i64::MAX);
    let since = time::OffsetDateTime::from_unix_timestamp(since).map_err(|_| "no such time")?;
    let mut all = Vec::new();
    for (owner, set) in &sets {
        for (kind, datas) in set {
            let kind = RecordType::from(*kind);
            let ttl = match kind {
                RecordType::NSEC => MISSED_S,
                RecordType::A | RecordType::AAAA if changing.contains(owner) => REPORTED_S,
                _ => REMEMBERED_S,
            };
            for data in datas {
                all.push(finished(owner, ttl, data)?);
            }
            if below(owner) || (handed.contains(owner) && kind != RecordType::NSEC) {
                continue;
            }
            let mut whole = RecordSet::with_ttl(owner.clone(), kind, ttl);
            whole.set_records(datas.iter().map(|data| Record::from_rdata(owner.clone(), ttl, data.clone())).collect());
            let signature = RRSIG::from_rrset(&whole, DNSClass::IN, since, signer)?;
            all.push(finished(owner, ttl, &RData::DNSSEC(DNSSECRData::RRSIG(signature)))?);
        }
    }
    Ok(all)
}

#[cfg(test)]
mod tests {
    use hickory_proto::dnssec::TBS;

    use super::*;

    fn content() -> Content {
        let ip = |last| std::net::Ipv4Addr::new(203, 0, 113, last);
        let v6 = || "2001:db8::8".parse().unwrap();
        let mail = || "mail.example.org".to_owned();
        let to = |name: &str, data: RecordData| (name.to_owned(), data);
        let text = |text: &str| RecordData::Txt { text: text.into() };
        Content {
            servers: vec![
                ("ns.example.org".into(), ip(7).into()),
                ("ns2.example.org".into(), ip(8).into()),
                ("ns2.example.org".into(), v6()),
            ],
            ways: vec![("www.example.org".into(), ip(7).into()), ("example.org".into(), ip(7).into())],
            reported: vec![("home.example.org".into(), ip(20).into())],
            moving: vec![],
            written: vec![
                to("example.org", RecordData::Mx { preference: 10, server: mail() }),
                to("no.example.org", RecordData::Mx { preference: 0, server: ".".into() }),
                to("mail.example.org", RecordData::A { address: ip(9) }),
                to("mail.example.org", RecordData::Aaaa { address: "2001:db8::7".parse().unwrap() }),
                to("example.org", text("v=spf1 mx -all")),
                to("q.example.org", text("a\"b\\c;$ (x) @")),
                to("s1._domainkey.example.org", text(&"k".repeat(700))),
                to("*.example.org", RecordData::Cname { target: mail() }),
                to("_imaps._tcp.example.org", RecordData::Srv { priority: 0, weight: 1, port: 993, target: mail() }),
                to("example.org", RecordData::Caa { tag: CaaTag::Issue, value: "letsencrypt.org".into() }),
                to(
                    "_25._tcp.mail.example.org",
                    RecordData::Tlsa { usage: 3, selector: 1, matching: 1, digest: "0af9".repeat(16) },
                ),
                to("sub.example.org", RecordData::Ns { server: "ns.sub.example.org".into() }),
                to("ns.sub.example.org", RecordData::A { address: ip(10) }),
                to("own.example.org", RecordData::Ns { server: "own.example.org".into() }),
                to("own.example.org", RecordData::A { address: ip(11) }),
            ],
        }
    }

    #[test]
    fn a_zone_is_signed_and_kept_until_something_changes() {
        let (zones, day) = (Zones::default(), 24 * 3600);
        let at = |content: Content, now_s| zones.signed(&[7; 32], "example.org", content, now_s, None);
        let first = at(content(), 1_800_000_000);
        assert!(!first.is_empty());
        assert_eq!(at(content(), 1_800_000_000 + 6 * day), first);
        let renewed = at(content(), 1_800_000_000 + 7 * day);
        assert_ne!(renewed, first);
        // Another change in the same second still has a serial of its own.
        let changed = at(Content { ways: vec![], ..content() }, 1_800_000_000 + 7 * day);
        let serial = |zone: &[Signed]| zone.iter().find(|record| record.kind == 6).unwrap().data.clone();
        assert!(serial(&changed) != serial(&renewed));
        assert!(!changed.iter().any(|record| record.name == "www.example.org"));
        // After a restart with a clock that is slow, it goes on above what the hosts have; not above nonsense.
        let number = |zone: &[Signed]| {
            let soa = kernoid_core::from_base64url(&serial(zone)).unwrap();
            u32::from_be_bytes(soa[soa.len() - 20..][..4].try_into().unwrap())
        };
        let anew = |served, now_s| {
            let zones = Zones::default();
            let first = number(&zones.signed(&[7; 32], "example.org", content(), now_s, Some(served)));
            assert_eq!(number(&zones.signed(&[7; 32], "example.org", content(), now_s, Some(first))), first);
            first
        };
        assert_eq!((anew(1000, 500), anew(1000, 5000), anew(u32::MAX, 5000)), (1001, 5000, 5000));

        let kinds = |name: &str| {
            let mut kinds: Vec<u16> = first.iter().filter(|r| r.name == name).map(|r| r.kind).collect();
            kinds.sort_unstable();
            kinds
        };
        // Handed on: only that it is, is signed.
        assert_eq!(kinds("sub.example.org"), [2, 46, 47]);
        assert_eq!(kinds("own.example.org"), [1, 2, 46, 47]);
        assert_eq!(kinds("ns.sub.example.org"), [1]);
        assert_eq!(kinds("*.example.org"), [5, 46, 46, 47]);
        assert_eq!(kinds("ns.example.org"), [1, 46, 46, 47]);
        assert_eq!(kinds("_25._tcp.mail.example.org"), [46, 46, 47, 52]);
        let tlsa = first.iter().find(|record| record.kind == 52).unwrap();
        assert_eq!(tlsa.data, base64url(&[&[3, 1, 1][..], &[0x0a, 0xf9].repeat(16)].concat()));
        assert_eq!(kinds("ns2.example.org"), [1, 28, 46, 46, 46, 47]);
        assert_eq!(first.iter().filter(|record| record.name == "example.org" && record.kind == 2).count(), 2);
        assert!(first.iter().all(|record| record.ttl == if record.kind == 47 { 60 } else { record.ttl }));
    }

    #[test]
    fn the_key_stays_and_is_another_for_every_zone_and_cloud() {
        let one = trust(&[7; 32], "example.org").unwrap();
        assert_eq!(trust(&[7; 32], "example.org").unwrap(), one);
        assert_ne!(trust(&[7; 32], "example.net").unwrap(), one);
        assert_ne!(trust(&[8; 32], "example.org").unwrap(), one);
        assert!(one.dnskey.starts_with("257 3 13 ") && one.ds.contains(" 13 2 "), "{one:?}");
        // Written down: with another one, every zone out there that names it would be gone.
        assert_eq!(one.ds, "19838 13 2 5B50BAEC335955F10C17FC8C53013D3493B8CC31A79C6E1305CAC586FF163353");
    }

    #[test]
    fn a_signature_holds_for_what_it_covers_only() {
        let signer = signer(&[7; 32], "example.org").unwrap();
        let mut set = RecordSet::with_ttl(name("www.example.org").unwrap(), RecordType::A, 300);
        let record =
            |last| Record::from_rdata(name("www.example.org").unwrap(), 300, RData::A(A::new(203, 0, 113, last)));
        set.set_records(vec![record(7)]);
        let now = time::OffsetDateTime::from_unix_timestamp(1_800_000_000).unwrap();
        let signature = RRSIG::from_rrset(&set, DNSClass::IN, now, &signer).unwrap();
        let holds = |record: &Record| {
            let tbs = TBS::from_input(set.name(), DNSClass::IN, signature.input(), [record].into_iter()).unwrap();
            signer.dnskey().public_key().verify(tbs.as_ref(), signature.sig()).is_ok()
        };
        assert!(holds(&record(7)) && !holds(&record(8)));
    }
}
