// SPDX-License-Identifier: AGPL-3.0-or-later
//! What DNS out there says of the names in the plan: where a web address leads for others, and which name servers the
//! domain above a zone names. Here are the questions and what the answers mean; `uflosc-api` carries them. What is found
//! is kept as it was said, and compared with the plan as it is when somebody looks: so a change in the plan counts at once.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::IpAddr,
};

use hickory_proto::{
    dnssec::rdata::{DNSSECRData, DS},
    op::{Edns, Message, MessageType, Query, ResponseCode},
    rr::{Name, RData, Record, RecordType},
};

use crate::{Workspace, zones};

/// How long an answer counts, in milliseconds: one that fits the plan, and one that should change soon.
const GOOD_MS: u64 = 60 * 60 * 1000;
const BAD_MS: u64 = 5 * 60 * 1000;

/// How soon the same may be looked up again because somebody asks for it, in milliseconds.
pub(crate) const AGAIN_MS: u64 = 10 * 1000;

/// The most addresses and names of one answer that are kept.
const KEPT: usize = 16;

/// A question of DNS.
#[derive(Debug, Clone)]
pub struct Question {
    id: u16,
    name: Name,
    kind: RecordType,
    /// As it goes over the wire.
    pub bytes: Vec<u8>,
}

impl Question {
    /// Asks for the records of one type at a name. A resolver is asked to find them wherever they are; any other server
    /// only for what it knows itself.
    pub fn new(name: &str, kind: RecordType, resolver: bool) -> Option<Self> {
        let name = if name == "." { Name::root() } else { zones::name(name).ok()? };
        let mut message = Message::query();
        message.metadata.recursion_desired = resolver;
        message.add_query(Query::query(name.clone(), kind));
        let mut edns = Edns::new();
        edns.set_dnssec_ok(!resolver).set_max_payload(1232);
        message.set_edns(edns);
        Some(Question { id: message.metadata.id, name, kind, bytes: message.to_vec().ok()? })
    }

    /// The answer to it, if it is one.
    pub fn answer(&self, bytes: &[u8]) -> Option<Answer> {
        let message = Message::from_vec(bytes).ok()?;
        let head = &message.metadata;
        let asked = message.queries.first().is_some_and(|asked| {
            asked.name() == &self.name && asked.query_type() == self.kind && message.queries.len() == 1
        });
        (head.id == self.id && head.message_type == MessageType::Response && asked).then_some(Answer(message))
    }
}

/// An answer of DNS.
#[derive(Debug, Clone)]
pub struct Answer(Message);

fn text(name: &Name) -> String {
    let text = name.to_ascii().to_lowercase();
    if text == "." { text } else { text.trim_end_matches('.').to_owned() }
}

fn addresses<'a>(records: impl IntoIterator<Item = &'a Record>) -> impl Iterator<Item = (&'a Name, IpAddr)> {
    records.into_iter().filter_map(|record| match &record.data {
        RData::A(address) => Some((&record.name, address.0.into())),
        RData::AAAA(address) => Some((&record.name, address.0.into())),
        _ => None,
    })
}

impl Answer {
    /// Whether it did not fit and has to be asked for again over TCP.
    pub fn cut(&self) -> bool {
        self.0.metadata.truncation
    }

    /// Whether it says what there is, or that there is nothing; otherwise whoever was asked could not tell.
    pub fn tells(&self) -> bool {
        matches!(self.0.metadata.response_code, ResponseCode::NoError | ResponseCode::NXDomain)
    }

    /// The addresses in it, also those an alias leads to.
    pub fn addresses(&self) -> Vec<IpAddr> {
        addresses(&self.0.answers).map(|(_, address)| address).take(KEPT).collect()
    }

    /// The name servers it says a zone has; none: it is no zone, or nothing is known of it.
    pub fn servers(&self, zone: &str) -> Vec<String> {
        self.named(zone, &self.0.answers)
    }

    fn named<'a>(&self, zone: &str, records: impl IntoIterator<Item = &'a Record>) -> Vec<String> {
        let here = |record: &&Record| text(&record.name) == zone;
        let named = records.into_iter().filter(here).filter_map(|record| match &record.data {
            RData::NS(server) => Some(text(&server.0)),
            _ => None,
        });
        named.take(KEPT).collect::<BTreeSet<_>>().into_iter().collect()
    }
}

/// What the domain above says of a zone.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Above {
    /// The name servers it names; none: it does not know the zone.
    servers: Vec<String>,
    /// The addresses it gives beside them.
    addresses: BTreeMap<String, BTreeSet<IpAddr>>,
    /// Which keys it says the zone has.
    ds: Vec<DS>,
}

impl Above {
    /// Reads what a server of the domain above answered when it was asked for the `NS` of the zone, and for its `DS`. None:
    /// it does not tell.
    pub fn read(zone: &str, servers: &Answer, ds: &Answer) -> Option<Self> {
        if !servers.tells() || !ds.tells() {
            return None;
        }
        // It hands the question on; or it answers itself, if it has the zone as well.
        let both = servers.0.answers.iter().chain(&servers.0.authorities);
        let named = servers.named(zone, both);
        let nothing = servers.0.authorities.iter().any(|record| matches!(record.data, RData::SOA(_)));
        if named.is_empty() && !nothing && servers.0.metadata.response_code == ResponseCode::NoError {
            // Handed on to somebody else, who would have to be asked.
            return None;
        }
        let mut beside: BTreeMap<String, BTreeSet<IpAddr>> = BTreeMap::new();
        for (name, address) in addresses(&servers.0.additionals) {
            let name = text(name);
            if named.contains(&name) {
                beside.entry(name).or_default().insert(address);
            }
        }
        let signed = ds.0.answers.iter().filter(|record| text(&record.name) == zone);
        let signed = signed.filter_map(|record| match &record.data {
            RData::DNSSEC(DNSSECRData::DS(ds)) => Some(ds.clone()),
            _ => None,
        });
        Some(Above { servers: named, addresses: beside, ds: signed.take(KEPT).collect() })
    }
}

/// What came of looking something up, and when that was.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct Looked<T> {
    at_ms: u64,
    /// None: nobody could be asked, or nobody could tell.
    said: Option<T>,
}

/// Whether a web address leads to its host for others.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Leads {
    /// To its host, and nowhere else.
    Here,
    /// Somewhere else, or also somewhere else.
    Elsewhere,
    /// Nowhere.
    Nowhere,
    /// Nobody was asked yet, or nobody could tell.
    Unknown,
}

/// Where a web address leads for others.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayLeads {
    /// When it was looked up, in milliseconds since 1970; none: not yet.
    pub checked_ms: Option<u64>,
    /// What came of it.
    pub leads: Leads,
    /// The addresses that were found.
    pub found: Vec<IpAddr>,
}

/// What the domain above a zone says of it, compared with the plan.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Handed {
    /// To exactly the name servers of the plan.
    Right,
    /// To others, or not to all.
    Other,
    /// To nobody.
    Nowhere,
    /// Nobody was asked yet, or nobody could tell.
    Unknown,
}

/// What the domain above says of the key of a zone.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Vouched {
    /// Nothing: the zone is not signed for others.
    None,
    /// The right one.
    Right,
    /// Another one: whoever checks signatures finds nothing in the zone.
    Wrong,
}

/// How a zone is entered where the domain above it is managed.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Delegation {
    /// When the domain above was asked, in milliseconds since 1970; none: not yet.
    pub checked_ms: Option<u64>,
    /// What came of it.
    pub handed: Handed,
    /// The name servers it names.
    pub found: Vec<String>,
    /// What it says of the key; none: it is not known.
    pub vouched: Option<Vouched>,
    /// What is wrong, for people.
    pub problem: Option<String>,
}

/// What is known of the names out there, and who asked for it again lately.
#[derive(Debug, Default)]
pub(crate) struct Lookups {
    ways: BTreeMap<String, Looked<Vec<IpAddr>>>,
    zones: BTreeMap<String, Looked<Above>>,
    again: BTreeMap<String, u64>,
}

fn due<T>(looked: Option<&Looked<T>>, good: bool, now_ms: u64) -> bool {
    looked.is_none_or(|looked| now_ms.saturating_sub(looked.at_ms) >= if good { GOOD_MS } else { BAD_MS })
}

impl Workspace {
    /// Where a web address of the plan leads for others.
    pub fn way_leads(&self, name: &str) -> WayLeads {
        let looked = self.lookups.ways.get(name);
        let checked_ms = looked.map(|looked| looked.at_ms);
        let Some(found) = looked.and_then(|looked| looked.said.clone()) else {
            return WayLeads { checked_ms, leads: Leads::Unknown, found: vec![] };
        };
        let way = self.cloud.vms.values().flat_map(|vm| &vm.ways).find(|way| way.name == name);
        let host = way.and_then(|way| self.cloud.hosts.get(&way.host));
        let here: Vec<IpAddr> = host.into_iter().flat_map(|host| host.addresses()).collect();
        let leads = match found.iter().all(|address| here.contains(address)) {
            _ if found.is_empty() => Leads::Nowhere,
            // A host that is reached at a name, not an address: nobody knows which are its own.
            _ if here.is_empty() => Leads::Unknown,
            true => Leads::Here,
            false => Leads::Elsewhere,
        };
        WayLeads { checked_ms, leads, found }
    }

    /// How a zone of the plan is entered above.
    pub fn delegation(&self, zone: &str) -> Delegation {
        let looked = self.lookups.zones.get(zone);
        let checked_ms = looked.map(|looked| looked.at_ms);
        let Some(above) = looked.and_then(|looked| looked.said.as_ref()) else {
            return Delegation { checked_ms, handed: Handed::Unknown, found: vec![], vouched: None, problem: None };
        };
        let ours: Vec<(String, Vec<IpAddr>)> =
            self.cloud.servers_of(zone).map(|(name, host)| (name, host.addresses().collect())).collect();
        let wanted = ours.iter().map(|(name, _)| name.as_str()).chain(self.cloud.foreign_servers(zone));
        let wanted: BTreeSet<&str> = wanted.collect();
        let found: BTreeSet<&str> = above.servers.iter().map(String::as_str).collect();
        let (missing, more) = (wanted.difference(&found).next(), found.difference(&wanted).next());
        // Names in the zone are found with the addresses beside them only.
        let astray = ours.iter().find_map(|(name, addresses)| {
            let beside = above.addresses.get(name).filter(|beside| !beside.is_empty());
            match beside {
                None => Some(format!("{name} is entered above without an address")),
                Some(beside) => {
                    let wrong = beside.iter().find(|address| !addresses.contains(address))?;
                    Some(format!("{name} is entered above with the address {wrong}, which is not that of its host"))
                }
            }
        });
        let (handed, problem) = match (missing, more, astray) {
            _ if found.is_empty() => (Handed::Nowhere, Some("the domain above does not know the zone".to_owned())),
            (Some(name), ..) => (Handed::Other, Some(format!("{name} is not entered above"))),
            (_, Some(name), _) => {
                (Handed::Other, Some(format!("{name} is entered above, and is none of its name servers")))
            }
            (_, _, Some(why)) => (Handed::Other, Some(why)),
            _ => (Handed::Right, None),
        };
        let key = zones::signer(&self.keys().seed()[..], zone).ok().map(|signer| signer.to_dnskey());
        let name = zones::name(zone).ok();
        let right = |ds: &DS| {
            let known = key.as_ref().zip(name.as_ref());
            known.is_some_and(|(key, name)| {
                key.calculate_key_tag().is_ok_and(|tag| tag == ds.key_tag()) && ds.covers(name, key).unwrap_or(false)
            })
        };
        let vouched = match above.ds.iter().any(right) {
            _ if above.ds.is_empty() => Vouched::None,
            true => Vouched::Right,
            false => Vouched::Wrong,
        };
        let wrong = "the entry DS above is for another key: whoever checks signatures finds nothing in the zone";
        // That is worse than a name server too many.
        let problem = if vouched == Vouched::Wrong { Some(wrong.to_owned()) } else { problem };
        let found = above.servers.clone();
        Delegation { checked_ms, handed, found, vouched: Some(vouched), problem }
    }

    /// The web addresses it is time to look up: every hour, and every five minutes while one does not lead where it should.
    pub fn ways_due(&self, now_ms: u64) -> Vec<String> {
        let names = self.cloud.vms.values().flat_map(|vm| &vm.ways).map(|way| &way.name);
        let due = |name: &&String| due(self.lookups.ways.get(*name), self.way_leads(name).leads == Leads::Here, now_ms);
        names.filter(due).cloned().collect()
    }

    /// The zones whose domain above it is time to ask, likewise.
    pub fn zones_due(&self, now_ms: u64) -> Vec<String> {
        let due = |zone: &&String| {
            let now = self.delegation(zone);
            due(self.lookups.zones.get(*zone), now.handed == Handed::Right && now.problem.is_none(), now_ms)
        };
        self.cloud.name_servers.keys().filter(due).cloned().collect()
    }

    /// Takes the addresses a web address was found at; none: nobody could tell.
    pub fn way_looked(&mut self, name: &str, said: Option<Vec<IpAddr>>, now_ms: u64) {
        self.lookups.ways.insert(name.to_owned(), Looked { at_ms: now_ms, said });
        let there: BTreeSet<&String> = self.cloud.vms.values().flat_map(|vm| &vm.ways).map(|way| &way.name).collect();
        self.lookups.ways.retain(|name, _| there.contains(name));
    }

    /// Takes what the domain above says of a zone; none: nobody could tell.
    pub fn zone_looked(&mut self, zone: &str, said: Option<Above>, now_ms: u64) {
        self.lookups.zones.insert(zone.to_owned(), Looked { at_ms: now_ms, said });
        self.lookups.zones.retain(|zone, _| self.cloud.name_servers.contains_key(zone));
    }

    /// Whether something may be looked up now because somebody asks for it: not twice within a few seconds.
    pub fn look_again(&mut self, what: &str, now_ms: u64) -> bool {
        self.lookups.again.retain(|_, at| now_ms.saturating_sub(*at) < AGAIN_MS);
        let free = !self.lookups.again.contains_key(what);
        if free {
            self.lookups.again.insert(what.to_owned(), now_ms);
        }
        free
    }
}

#[cfg(test)]
mod tests {
    use hickory_proto::rr::rdata::{A, NS, SOA};
    use uflosc_core::{Arch, Change, Driver, Host, HostSystem, Record as Written, RecordData};

    use super::*;
    use crate::Actor;

    const ZONE: &str = "example.org";

    fn named(text: &str) -> Name {
        zones::name(text).unwrap()
    }

    fn answer(question: &Question, change: impl FnOnce(&mut Message)) -> Option<Answer> {
        let mut message = Message::from_vec(&question.bytes).unwrap().into_response();
        change(&mut message);
        question.answer(&message.to_vec().unwrap())
    }

    /// What the domain above says when these servers and keys are entered there.
    fn above(servers: &[(&str, &str)], ds: &[DS]) -> Option<Above> {
        let question = |kind| Question::new(ZONE, kind, false).unwrap();
        let handed = answer(&question(RecordType::NS), |message| {
            for (name, address) in servers {
                message.add_authority(Record::from_rdata(named(ZONE), 300, RData::NS(NS(named(name)))));
                if !address.is_empty() {
                    let address = RData::A(A(address.parse().unwrap()));
                    message.add_additional(Record::from_rdata(named(name), 300, address));
                }
            }
            if servers.is_empty() {
                let soa = SOA::new(named("a.org"), named("a.org"), 1, 1, 1, 1, 1);
                message.add_authority(Record::from_rdata(named("org"), 300, RData::SOA(soa)));
                message.metadata.response_code = ResponseCode::NXDomain;
            }
        });
        let signed = answer(&question(RecordType::DS), |message| {
            let data = |ds: &DS| RData::DNSSEC(DNSSECRData::DS(ds.clone()));
            message.add_answers(ds.iter().map(|ds| Record::from_rdata(named(ZONE), 300, data(ds))));
        });
        Above::read(ZONE, &handed.unwrap(), &signed.unwrap())
    }

    fn cloud() -> Workspace {
        let mut workspace = Workspace::new();
        let gate = Host {
            id: "gate".into(),
            name: "gate".into(),
            system: HostSystem::Linux,
            arch: Arch::Aarch64,
            driver: Driver::Gateway,
            link: None,
            ipv6: None,
            zones: vec![ZONE.into()],
            name_servers: [(ZONE.to_owned(), vec!["ns1".to_owned(), "ns2".to_owned()])].into(),
        };
        workspace.set_host(&Actor::local(), gate, Some("203.0.113.7:51820".into()), None).unwrap();
        workspace
    }

    #[test]
    fn an_answer_is_one_to_its_question() {
        let question = Question::new("www.example.org", RecordType::A, true).unwrap();
        let good = answer(&question, |message| {
            let to = |name: &str| Record::from_rdata(named(name), 300, RData::A(A([203, 0, 113, 7].into())));
            message.add_answers([to("elsewhere.example.net")]);
        });
        assert_eq!(good.unwrap().addresses(), [IpAddr::from([203, 0, 113, 7])]);
        assert!(question.answer(&question.bytes).is_none() && question.answer(b"x").is_none());
        let other = Question::new("www.example.net", RecordType::A, true).unwrap();
        let mut stray = Message::from_vec(&other.bytes).unwrap().into_response();
        stray.metadata.id = question.id;
        assert!(question.answer(&stray.to_vec().unwrap()).is_none(), "of another name");
        let refused = answer(&question, |message| message.metadata.response_code = ResponseCode::ServFail);
        assert!(!refused.unwrap().tells());
    }

    #[test]
    fn what_is_entered_above_is_compared_with_the_plan() {
        let mut workspace = cloud();
        let both = [("ns1.example.org", "203.0.113.7"), ("ns2.example.org", "203.0.113.7")];
        let says = |workspace: &mut Workspace, servers: &[(&str, &str)], ds: &[DS]| {
            workspace.zone_looked(ZONE, Some(above(servers, ds).unwrap()), 5);
            workspace.delegation(ZONE)
        };
        assert_eq!(workspace.delegation(ZONE).handed, Handed::Unknown);
        assert_eq!(workspace.zones_due(0), [ZONE]);
        let right = says(&mut workspace, &both, &[]);
        assert_eq!((right.handed, right.vouched, right.problem), (Handed::Right, Some(Vouched::None), None));
        assert_eq!((right.checked_ms, right.found.len()), (Some(5), 2));
        assert!(workspace.zones_due(5 + BAD_MS).is_empty() && !workspace.zones_due(5 + GOOD_MS).is_empty());
        let wrong = [
            (&both[..1], "ns2.example.org is not entered above"),
            (&[both[0], ("ns2.example.org", "")], "ns2.example.org is entered above without an address"),
            (&[both[0], ("ns2.example.org", "203.0.113.8")], "which is not that of its host"),
            (&[both[0], both[1], ("ns.example.net", "")], "ns.example.net is entered above, and is none"),
        ];
        for (servers, why) in wrong {
            let said = says(&mut workspace, servers, &[]);
            assert_eq!(said.handed, Handed::Other, "{why}");
            assert!(said.problem.as_ref().unwrap().contains(why), "{:?}", said.problem);
        }
        assert!(!workspace.zones_due(5 + BAD_MS).is_empty());
        assert_eq!(says(&mut workspace, &[], &[]).handed, Handed::Nowhere);
        // The keys: ours, and that of another cloud.
        let ds = |seed: &[u8]| {
            let key = zones::signer(seed, ZONE).unwrap().to_dnskey();
            DS::from_key(key.public_key(), &named(ZONE), hickory_proto::dnssec::DigestType::SHA256).unwrap()
        };
        let (ours, other) = (ds(&workspace.keys().seed()[..]), ds(&[8; 32]));
        assert_eq!(says(&mut workspace, &both, &[other.clone(), ours]).vouched, Some(Vouched::Right));
        let wrong = says(&mut workspace, &both, &[other]);
        assert_eq!((wrong.handed, wrong.vouched), (Handed::Right, Some(Vouched::Wrong)));
        assert!(wrong.problem.unwrap().contains("another key"));
        // A name server elsewhere counts as soon as it is in the plan, without asking again.
        says(&mut workspace, &[both[0], both[1], ("ns.example.net", "")], &[]);
        let elsewhere = RecordData::Ns { server: "ns.example.net".into() };
        let record = Written { id: "ns".into(), name: ZONE.into(), data: elsewhere };
        workspace.change(&Actor::local(), Change::RecordSet { record }).unwrap();
        assert_eq!(workspace.delegation(ZONE).handed, Handed::Right);
        workspace.zone_looked(ZONE, None, 9);
        assert_eq!(
            (workspace.delegation(ZONE).handed, workspace.delegation(ZONE).checked_ms),
            (Handed::Unknown, Some(9))
        );
        // Who hands the question on to somebody else does not tell.
        let question = Question::new(ZONE, RecordType::NS, false).unwrap();
        let empty = answer(&question, |_| {}).unwrap();
        assert!(Above::read(ZONE, &empty, &empty).is_none());
        assert!(workspace.look_again("x", 0) && !workspace.look_again("x", AGAIN_MS - 1));
        assert!(workspace.look_again("y", 1) && workspace.look_again("x", AGAIN_MS));
    }
}
