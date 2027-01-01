// SPDX-License-Identifier: AGPL-3.0-or-later
//! Name servers of a zone that are not hosts of the cloud, such as those of a registrar. Whether the domain above may say
//! that the zone is signed depends on them too: one that answers without our signatures is not believed any more then,
//! and the zone is gone for everybody it answered. So they are asked, and nobody else is: only who was written down.

use hickory_proto::{
    dnssec::{
        DnssecSigner, Verifier,
        rdata::{DNSKEY, DNSSECRData},
    },
    op::{Edns, Message, MessageType, Query, ResponseCode},
    rr::{DNSClass, Name, RData, Record, RecordType},
};

use crate::zones;

/// What a server is asked for: who the zone belongs to, and its key.
pub const ASKED: [RecordType; 2] = [RecordType::DNSKEY, RecordType::SOA];

/// How long an answer counts, in milliseconds: a good one, and one that should change soon.
const GOOD_MS: u64 = 10 * 60 * 1000;
const BAD_MS: u64 = 60 * 1000;

/// What is known of a name server elsewhere.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Foreign {
    /// When it was asked, in milliseconds since 1970.
    pub asked_ms: u64,
    /// Why its answers would not be believed; none: they would.
    pub problem: Option<String>,
}

impl Foreign {
    /// Whether it is time to ask again.
    pub(crate) fn due(&self, now_ms: u64) -> bool {
        now_ms.saturating_sub(self.asked_ms) >= if self.problem.is_some() { BAD_MS } else { GOOD_MS }
    }
}

/// One question to a name server elsewhere.
#[derive(Debug, Clone)]
pub struct Asked {
    /// The zone.
    pub zone: String,
    /// The name of the server.
    pub server: String,
    key: DNSKEY,
    origin: Name,
}

impl Asked {
    pub(crate) fn new(signer: &DnssecSigner, zone: &str, server: &str) -> Option<Self> {
        let origin = zones::name(zone).ok()?;
        Some(Asked { zone: zone.into(), server: server.into(), key: signer.to_dnskey(), origin })
    }

    /// The question for records of one type, as it goes over the wire, and its number.
    pub fn question(&self, kind: RecordType) -> Option<(u16, Vec<u8>)> {
        let mut message = Message::query();
        message.add_query(Query::query(self.origin.clone(), kind));
        let mut edns = Edns::new();
        edns.set_dnssec_ok(true).set_max_payload(1232);
        message.set_edns(edns);
        Some((message.metadata.id, message.to_vec().ok()?))
    }

    /// Whether an answer is one others would believe; else why not. What the server says is never repeated.
    pub fn judge(&self, kind: RecordType, id: u16, answer: &[u8], now_s: u64) -> Result<(), &'static str> {
        let message = Message::from_vec(answer).map_err(|_| "its answer cannot be read")?;
        let head = &message.metadata;
        if head.id != id || head.message_type != MessageType::Response {
            return Err("its answer is to another question");
        }
        if head.response_code != ResponseCode::NoError || !head.authoritative {
            return Err("it does not answer for this zone");
        }
        let here = |record: &&Record| record.name == self.origin && record.dns_class == DNSClass::IN;
        let set: Vec<&Record> =
            message.answers.iter().filter(here).filter(|record| record.data.record_type() == kind).collect();
        if set.is_empty() {
            return Err(match kind {
                RecordType::DNSKEY => "it answers without signatures",
                _ => "it does not answer for this zone",
            });
        }
        let ours =
            |record: &&Record| matches!(&record.data, RData::DNSSEC(DNSSECRData::DNSKEY(key)) if *key == self.key);
        if kind == RecordType::DNSKEY && !set.iter().any(ours) {
            return Err("it signs with another key than this cloud");
        }
        let now = u32::try_from(now_s).unwrap_or(u32::MAX);
        let signed = message.answers.iter().filter(here).any(|record| {
            let RData::DNSSEC(DNSSECRData::RRSIG(signature)) = &record.data else { return false };
            let says = signature.input();
            says.type_covered == kind
                && says.signer_name == self.origin
                && (says.sig_inception.get()..=says.sig_expiration.get()).contains(&now)
                && self.key.verify_rrsig(&self.origin, DNSClass::IN, signature, set.iter().copied()).is_ok()
        });
        if signed { Ok(()) } else { Err("it answers without a signature of this cloud that is good now") }
    }
}

#[cfg(test)]
mod tests {
    use hickory_proto::dnssec::rdata::RRSIG;
    use hickory_proto::rr::{RecordSet, rdata::SOA};

    use super::*;

    const NOW: u64 = 1_800_000_000;

    fn set(signer: &DnssecSigner, asked: &Asked, kind: RecordType) -> Vec<Record> {
        let origin = asked.origin.clone();
        let data = match kind {
            RecordType::DNSKEY => RData::DNSSEC(DNSSECRData::DNSKEY(signer.to_dnskey())),
            _ => RData::SOA(SOA::new(origin.clone(), origin.clone(), 7, 1, 1, 1, 1)),
        };
        let record = Record::from_rdata(origin.clone(), 300, data);
        let mut whole = RecordSet::with_ttl(origin.clone(), kind, 300);
        whole.set_records(vec![record.clone()]);
        let since = time::OffsetDateTime::from_unix_timestamp(NOW as i64 - 60).unwrap();
        let signature = RRSIG::from_rrset(&whole, DNSClass::IN, since, signer).unwrap();
        vec![record, Record::from_rdata(origin, 300, RData::DNSSEC(DNSSECRData::RRSIG(signature)))]
    }

    #[test]
    fn only_our_signatures_count() {
        let ours = zones::signer(&[7; 32], "example.org").unwrap();
        let other = zones::signer(&[8; 32], "example.org").unwrap();
        let asked = Asked::new(&ours, "example.org", "ns.example.net").unwrap();
        for kind in ASKED {
            let (id, question) = asked.question(kind).unwrap();
            let answer = |records: Vec<Record>, change: &dyn Fn(&mut Message)| {
                let mut message = Message::from_vec(&question).unwrap().into_response();
                message.metadata.authoritative = true;
                message.add_answers(records);
                change(&mut message);
                message.to_vec().unwrap()
            };
            let good = answer(set(&ours, &asked, kind), &|_| {});
            assert_eq!(asked.judge(kind, id, &good, NOW), Ok(()), "{kind}");
            let bad = |bytes: &[u8], now| assert!(asked.judge(kind, id, bytes, now).is_err(), "{kind}");
            bad(&good, NOW - 3600);
            bad(&good, NOW + 46 * 24 * 3600);
            assert!(asked.judge(kind, id.wrapping_add(1), &good, NOW).is_err());
            bad(&answer(set(&other, &asked, kind), &|_| {}), NOW);
            bad(&answer(set(&ours, &asked, kind)[..1].to_vec(), &|_| {}), NOW);
            bad(&answer(vec![], &|_| {}), NOW);
            bad(&answer(set(&ours, &asked, kind), &|message| message.metadata.authoritative = false), NOW);
            bad(
                &answer(set(&ours, &asked, kind), &|message| message.metadata.response_code = ResponseCode::Refused),
                NOW,
            );
            bad(&question, NOW);
            bad(b"no answer", NOW);
        }
        let known = |problem: Option<&str>| Foreign { asked_ms: 0, problem: problem.map(Into::into) };
        assert!(known(Some("x")).due(BAD_MS) && !known(None).due(BAD_MS) && known(None).due(GOOD_MS));
    }
}
