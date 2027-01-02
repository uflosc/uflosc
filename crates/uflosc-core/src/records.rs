// SPDX-License-Identifier: AGPL-3.0-or-later
//! Records of DNS somebody wrote, in the zones hosts of the cloud answer for: where mail goes, what proves a domain, names
//! that lead elsewhere. The web addresses of machines need none: their hosts answer for them by themselves.

use std::{
    collections::BTreeMap,
    net::{Ipv4Addr, Ipv6Addr},
};

use serde::{Deserialize, Serialize};

use crate::{
    Change, Checked, Cloud, DomainError, Host, NAME_MAX, Result, Vm, check_name, domain,
    misfit::{At, misfit},
    missing, within,
};

/// How many records a cloud has at most.
pub const RECORDS_MAX: usize = 1024;

/// The longest text of a record: a DKIM key of 4096 bits has a good 700 characters.
pub const TEXT_MAX: usize = 4000;

/// How many hosts answer for one zone at most, and how many names each of them has in it.
pub const NAME_SERVERS_MAX: usize = 4;

/// The usual name of a name server in its zone: `ns`, `ns2`, `ns3`, `ns4`.
fn server_name(number: u8, zone: &str) -> String {
    if number == 1 { format!("ns.{zone}") } else { format!("ns{number}.{zone}") }
}

/// Whether a name is one a host gets by itself as a name server of the zone.
fn usual(name: &str, zone: &str) -> bool {
    (1..=NAME_SERVERS_MAX as u8).any(|number| name == server_name(number, zone))
}

/// The names that were chosen for a host as the name server of a zone.
fn chosen<'a>(host: &'a Host, zone: &'a str) -> impl Iterator<Item = String> + 'a {
    host.name_servers.get(zone).into_iter().flatten().map(move |label| format!("{label}.{zone}"))
}

/// One record of DNS.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Record {
    /// Unique in the cloud.
    pub id: String,
    /// The whole domain name, in a zone of a host: `example.org`, `_dmarc.example.org`, or `*.example.org` for every name
    /// that has nothing of its own.
    #[cfg_attr(feature = "schema", schema(example = "example.org"))]
    pub name: String,
    /// What it says.
    pub data: RecordData,
}

/// What a record says.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(tag = "type", rename_all = "UPPERCASE")]
pub enum RecordData {
    /// An address of IPv4.
    A {
        /// The address.
        #[cfg_attr(feature = "schema", schema(value_type = String, example = "203.0.113.7"))]
        address: Ipv4Addr,
    },
    /// An address of IPv6.
    Aaaa {
        /// The address.
        #[cfg_attr(feature = "schema", schema(value_type = String, example = "2001:db8::7"))]
        address: Ipv6Addr,
    },
    /// Another name for a name: everything is looked up there.
    Cname {
        /// The other name.
        target: String,
    },
    /// The server that takes the mail for the name.
    Mx {
        /// Lower ones are tried first.
        preference: u16,
        /// Its name; `.`: the name takes no mail.
        server: String,
    },
    /// A text, such as who may send mail for the name (SPF), a key (DKIM) or a proof that the domain is yours.
    Txt {
        /// The text in printable ASCII, without quotes around it.
        text: String,
    },
    /// Where a service of the name is, such as `_imaps._tcp.example.org`.
    Srv {
        /// Lower ones are tried first.
        priority: u16,
        /// Among those of one priority, higher ones are asked more often.
        weight: u16,
        /// The port.
        port: u16,
        /// The server's name; `.`: there is no such service.
        target: String,
    },
    /// Who may make certificates for the name.
    Caa {
        /// What `value` is about.
        tag: CaaTag,
        /// The authority, such as `letsencrypt.org`; `;` alone: nobody.
        value: String,
    },
    /// Which certificate a server has (DANE), at `_<port>._tcp.<server>`. Others only go by it in a zone whose signatures the
    /// domain above vouches for.
    Tlsa {
        /// 3: the server's own. 2: that of an authority above it. 0 and 1: the same, and the usual checks count too.
        #[cfg_attr(feature = "schema", schema(minimum = 0, maximum = 3))]
        usage: u8,
        /// 1: of the public key. 0: of the whole certificate.
        #[cfg_attr(feature = "schema", schema(minimum = 0, maximum = 1))]
        selector: u8,
        /// 1: SHA-256. 2: SHA-512.
        #[cfg_attr(feature = "schema", schema(minimum = 1, maximum = 2))]
        matching: u8,
        /// The digest in hexadecimal.
        digest: String,
    },
    /// Another name server answers for the name and everything below it.
    Ns {
        /// Its name.
        server: String,
    },
}

/// What a `CAA` record is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum CaaTag {
    /// Who may make certificates.
    Issue,
    /// Who may make certificates for all names below.
    Issuewild,
    /// Where to report others that were asked.
    Iodef,
}

impl RecordData {
    /// Its type, as DNS writes it.
    pub fn kind(&self) -> &'static str {
        match self {
            RecordData::A { .. } => "A",
            RecordData::Aaaa { .. } => "AAAA",
            RecordData::Cname { .. } => "CNAME",
            RecordData::Mx { .. } => "MX",
            RecordData::Txt { .. } => "TXT",
            RecordData::Srv { .. } => "SRV",
            RecordData::Caa { .. } => "CAA",
            RecordData::Tlsa { .. } => "TLSA",
            RecordData::Ns { .. } => "NS",
        }
    }

    pub(crate) fn is_address(&self) -> bool {
        matches!(self, RecordData::A { .. } | RecordData::Aaaa { .. })
    }

    /// The name it leads to, where another name of its own must not stand.
    fn server(&self) -> Option<&str> {
        match self {
            RecordData::Mx { server, .. } | RecordData::Ns { server } => Some(server),
            RecordData::Srv { target, .. } => Some(target),
            _ => None,
        }
    }
}

/// Whether `text` can own a record: a domain name whose labels may begin with `_`, the first one may be `*`.
fn owner(text: &str) -> bool {
    let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_');
    let label = |label: &str| {
        (1..=NAME_MAX).contains(&label.len())
            && label.bytes().all(known)
            && !label.starts_with('-')
            && !label.ends_with('-')
    };
    text.len() <= 253 && text.strip_prefix("*.").unwrap_or(text).split('.').all(label)
}

/// Whether `text` names a port of a server, as `TLSA` records need it: `_25._tcp.mail.example.org`, `*` for every port.
fn port(text: &str) -> bool {
    let mut labels = text.splitn(3, '.');
    let number = |label: &str| {
        let digits = label.strip_prefix('_').filter(|digits| !digits.starts_with(['0', '+']));
        digits.is_some_and(|digits| digits.parse::<u16>().is_ok())
    };
    labels.next().is_some_and(|label| label == "*" || number(label))
        && matches!(labels.next(), Some("_tcp" | "_udp" | "_sctp"))
        && labels.next().is_some()
}

fn printable(text: &str) -> bool {
    text.bytes().all(|b| (b' '..=b'~').contains(&b))
}

impl Cloud {
    /// The zone a name is in, and its host.
    pub fn zone_of(&self, name: &str) -> Option<(&Host, &str)> {
        let zone = |host: &'_ Host| host.zones.iter().position(|zone| within(name, zone));
        self.hosts.values().find_map(|host| Some((host, host.zones[zone(host)?].as_str())))
    }

    /// The name servers of a zone: the names they have in it, and the hosts they are. A host may have several.
    pub fn servers_of(&self, zone: &str) -> impl Iterator<Item = (String, &Host)> {
        let hosts = self.name_servers.get(zone).into_iter().flatten();
        let hosts = hosts.filter_map(|(number, host)| Some((*number, self.hosts.get(host)?)));
        hosts.flat_map(move |(number, host)| {
            let mut names: Vec<String> = chosen(host, zone).collect();
            if names.is_empty() {
                names.push(server_name(number, zone));
            }
            names.into_iter().map(move |name| (name, host))
        })
    }

    /// The name servers of a zone that are no hosts of the cloud: others that answer for it as well.
    pub fn foreign_servers<'a>(&'a self, zone: &'a str) -> impl Iterator<Item = &'a str> {
        self.records.values().filter(move |record| record.name == zone).filter_map(|record| match &record.data {
            RecordData::Ns { server } => Some(server.as_str()),
            _ => None,
        })
    }

    /// Whether a name was handed on to other name servers. The zone itself never is: others answer for it as well.
    pub(crate) fn hands_on(&self, record: &Record) -> bool {
        matches!(record.data, RecordData::Ns { .. })
            && self.zone_of(&record.name).is_none_or(|(_, zone)| zone != record.name)
    }

    /// Whether a name belongs to the name servers of its zone: one they have, or one the next host would get by itself.
    pub(crate) fn reserved(&self, name: &str, zone: &str) -> bool {
        usual(name, zone) || self.servers_of(zone).any(|(server, _)| server == name)
    }

    /// Gives a host the lowest free number in every zone that is new to it, and takes back those of the others. A number
    /// whose name was chosen for another host is not free.
    pub(crate) fn number_servers(&mut self, host: &str, zones: &[String]) {
        self.name_servers.retain(|zone, servers| {
            servers.retain(|_, server| server != host || zones.contains(zone));
            !servers.is_empty()
        });
        for zone in zones {
            let others = self.hosts.values().filter(|other| other.id != host);
            let taken: Vec<String> = others.flat_map(|other| chosen(other, zone)).collect();
            let servers = self.name_servers.entry(zone.clone()).or_default();
            let free = |number: &u8| !servers.contains_key(number) && !taken.contains(&server_name(*number, zone));
            if !servers.values().any(|server| server == host)
                && let Some(free) = (1..=u8::MAX).find(free)
            {
                servers.insert(free, host.to_owned());
            }
        }
    }

    pub(crate) fn check_record(&self, record: &Record) -> Checked {
        let Record { id, name, data } = record;
        let needs = |field, what| misfit(field, DomainError::Record(name.clone(), data.kind(), what));
        if !owner(name) {
            return needs("name", "a domain name in lower case, such as www.example.org or _dmarc.example.org");
        }
        let Some((_, zone)) = self.zone_of(name) else {
            if let Some(error) = self.elsewhere(name) {
                return misfit("name", error);
            }
            return needs("name", "a host that answers for its domain: add the zone there first");
        };
        if self.reserved(name, zone) {
            return needs("name", "another name: this one is kept for the name servers of the zone");
        }
        let at = |target: &str| domain(target) || target == ".";
        match data {
            RecordData::Mx { server: target, .. } | RecordData::Srv { target, .. } if !at(target) => {
                return needs(
                    if matches!(data, RecordData::Mx { .. }) { "data.server" } else { "data.target" },
                    "the name of a server, such as mail.example.org, or . for none",
                );
            }
            RecordData::Cname { target: name } | RecordData::Ns { server: name } if !domain(name) => {
                return needs(
                    if matches!(data, RecordData::Ns { .. }) { "data.server" } else { "data.target" },
                    "a whole domain name to lead to, such as www.example.org",
                );
            }
            RecordData::Srv { port: 0, target, .. } if target != "." => {
                return needs("data.port", "a port from 1 to 65535");
            }
            RecordData::Txt { text } if text.is_empty() || text.len() > TEXT_MAX || !printable(text) => {
                return needs("data.text", "a text of 1 to 4000 printable characters of ASCII");
            }
            RecordData::Caa { value, .. } if value.is_empty() || value.len() > 255 || !printable(value) => {
                return needs("data.value", "an authority, such as letsencrypt.org");
            }
            RecordData::Tlsa { .. } if !port(name) => {
                return needs("name", "the port in front of the server's name, such as _25._tcp.mail.example.org");
            }
            RecordData::Tlsa { usage, .. } if *usage < 2 && name.starts_with("_25.") => {
                return needs("data.usage", "3 or 2 at first: mail servers do not go by 0 and 1");
            }
            RecordData::Tlsa { usage, selector, matching, digest } => {
                let length = match matching {
                    1 => 64,
                    2 => 128,
                    _ => 0,
                };
                let known = |b: u8| b.is_ascii_digit() || (b'a'..=b'f').contains(&b);
                if *usage > 3 || *selector > 1 || length == 0 || digest.len() != length || !digest.bytes().all(known) {
                    return needs(
                        "data.digest",
                        "a digest, such as 3 1 1 and the 64 digits of SHA-256, or 3 1 2 and the 128 of SHA-512",
                    );
                }
            }
            RecordData::Cname { .. } if name == zone => {
                return needs(
                    "name",
                    "a name below the zone: the zone itself has a name server and cannot be an alias",
                );
            }
            RecordData::Ns { server } if name == zone && within(server, zone) => {
                return needs(
                    "data.server",
                    "a name server elsewhere: those in the zone are its hosts, and are named there",
                );
            }
            RecordData::Ns { .. } if name.starts_with("*.") => return needs("name", "a name without *"),
            _ => {}
        }
        if self.records.len() >= RECORDS_MAX && !self.records.contains_key(id) {
            return Err(DomainError::Size("a cloud has at most 1024 records of DNS").into());
        }
        let others = || self.records.values().filter(|other| other.id != *id);
        if others().any(|other| other.name == *name && other.data == *data) {
            return needs("data", "to say something new: there is the same one already");
        }
        let way = self.vms.values().flat_map(|vm| &vm.ways).any(|way| way.name == *name);
        let alias = |data: &RecordData| matches!(data, RecordData::Cname { .. });
        if way && (data.is_address() || alias(data)) {
            return needs("name", "another name: a machine has this web address, and its host answers for it");
        }
        if let Some(by) = self.redirected(name).filter(|_| data.is_address() || alias(data)) {
            return misfit("name", DomainError::InUse(name.clone(), by));
        }
        if let Some(by) = self.reported(name).filter(|_| data.is_address() || alias(data)) {
            return misfit("name", DomainError::InUse(name.clone(), by));
        }
        if others().any(|other| other.name == *name && (alias(data) || alias(&other.data))) {
            return needs("name", "a name of its own: a CNAME stands alone");
        }
        let aliased = |target: &str| others().any(|other| other.name == target && alias(&other.data));
        if data.server().is_some_and(aliased) {
            return needs("data.server", "a server with an address: the one named is a CNAME itself");
        }
        if alias(data) && others().any(|other| other.data.server() == Some(name)) {
            return needs("name", "another name: a record leads to this one as a server, which has to have an address");
        }
        // Handed on to another server, nothing is asked here any more – but for the addresses of that server.
        let handed = others().filter(|other| self.hands_on(other)).filter_map(|other| match &other.data {
            RecordData::Ns { server } => Some((&other.name, server)),
            _ => None,
        });
        let handed: Vec<_> = handed.collect();
        let asked_there = handed.iter().any(|(above, _)| within(name, above));
        let glue = data.is_address() && handed.iter().any(|(_, server)| *server == name);
        let same = matches!(data, RecordData::Ns { .. }) && handed.iter().any(|(above, _)| *above == name);
        if asked_there && !glue && !same {
            return needs("name", "another name: this one was handed on to another name server");
        }
        if let RecordData::Ns { server } = data
            && !same
            && name != zone
        {
            let left =
                |other: &&Record| within(&other.name, name) && !(other.data.is_address() && other.name == *server);
            let ways = self.web_names().any(|(way, _)| within(way, name)) || self.reported_below(name).next().is_some();
            if ways || others().any(|other| left(&other)) {
                return needs(
                    "name",
                    "a name with nothing at it or below it: what is there would not be found any more",
                );
            }
        }
        Ok(())
    }

    /// Whether the web addresses of a machine get along with the records.
    pub(crate) fn check_ways_recorded(&self, vm: &Vm) -> Checked {
        for (at, way) in vm.ways.iter().enumerate() {
            if let Some(error) = self.elsewhere(&way.name) {
                return misfit(format!("ways.{at}.name"), error);
            }
            if let Some(by) = self.recorded(&way.name) {
                return misfit(format!("ways.{at}.name"), DomainError::InUse(way.name.clone(), by));
            }
        }
        Ok(())
    }

    /// What in the zones of the cloud keeps a name from being led to a host: a name server, a record, or a device.
    pub(crate) fn recorded(&self, name: &str) -> Option<String> {
        if let Some((_, zone)) = self.zone_of(name)
            && self.reserved(name, zone)
        {
            return Some(format!("the name servers of {zone}"));
        }
        let meets = |record: &&Record| match &record.data {
            RecordData::Ns { .. } => self.hands_on(record) && within(name, &record.name),
            RecordData::A { .. } | RecordData::Aaaa { .. } | RecordData::Cname { .. } => record.name == name,
            _ => false,
        };
        let record = self.records.values().find(meets);
        let record = record.map(|record| format!("the {} record of {}", record.data.kind(), record.name));
        record.or_else(|| self.reported(name))
    }

    /// Whether the names a host is to have as a name server can be, and are still free.
    pub(crate) fn check_servers(&self, host: &Host) -> Checked {
        for (zone, labels) in &host.name_servers {
            let field = format!("name_servers.{zone}");
            if !host.zones.contains(zone) {
                return misfit(field, DomainError::Size("a name server is named in a zone its host answers for"));
            }
            if labels.is_empty() || labels.len() > NAME_SERVERS_MAX {
                return misfit(field, DomainError::Size("a host has 1 to 4 names as the name server of a zone"));
            }
            labels.iter().try_for_each(|label| check_name(label)).at(&field)?;
            if let Some(long) = chosen(host, zone).find(|name| !domain(name)) {
                return misfit(field, DomainError::Domain(long));
            }
        }
        let mut then = self.clone();
        then.apply(Change::HostSet { host: host.clone() });
        for zone in &host.zones {
            let field = format!("name_servers.{zone}");
            let mut seen = BTreeMap::new();
            for (name, server) in then.servers_of(zone) {
                if let Some(other) = seen.insert(name.clone(), server) {
                    let other = if other.id == host.id { server } else { other };
                    return misfit(field, DomainError::InUse(name, format!("the name server {}", other.name)));
                }
            }
            // The usual names were always kept free of records, and a web address from before goes on beside them.
            let known = |name: &String| self.servers_of(zone).any(|(before, _)| before == *name);
            let asked = |name: &String| chosen(host, zone).any(|chosen| chosen == *name) || !usual(name, zone);
            for name in seen.keys().filter(|name| !known(name) && asked(name)) {
                let way = |vm: &&Vm| vm.ways.iter().any(|way| way.name == *name);
                if let Some(vm) = self.vms.values().find(way) {
                    return misfit(field, DomainError::InUse(name.clone(), vm.name.clone()));
                }
                if let Some(by) = self.redirected(name) {
                    return misfit(field, DomainError::InUse(name.clone(), by));
                }
                if let Some(record) = self.records.values().find(|record| record.name == *name) {
                    return misfit(
                        field,
                        DomainError::InUse(name.clone(), format!("the {} record there", record.data.kind())),
                    );
                }
            }
        }
        Ok(())
    }

    /// Whether every record would still be in a zone, with `host` as it is to be, or without it.
    pub(crate) fn check_recorded(&self, id: &str, host: Option<&Host>) -> Result<()> {
        let Some(before) = self.hosts.get(id) else { return Ok(()) };
        let gone = |zone: &&String| host.is_none_or(|host| !host.zones.contains(zone));
        // Another host that answers for it keeps it, and everything in it.
        let elsewhere = |zone: &&String| self.hosts.values().any(|other| other.id != id && other.zones.contains(zone));
        for zone in before.zones.iter().filter(gone).filter(|zone| !elsewhere(zone)) {
            let kept = |name: &str| host.is_some_and(|host| host.zones.iter().any(|zone| within(name, zone)));
            let left = |record: &&Record| within(&record.name, zone) && !kept(&record.name);
            if let Some(record) = self.records.values().find(left) {
                let by = format!("the {} record of {}", record.data.kind(), record.name);
                return Err(DomainError::InUse(format!("the zone {zone}"), by));
            }
            if let Some(one) = self.dynamics.values().find(|one| within(&one.name, zone) && !kept(&one.name)) {
                return Err(DomainError::InUse(format!("the zone {zone}"), format!("the device at {}", one.name)));
            }
            if let Some(transfer) = self.transfers_of(zone).next() {
                let by = format!("{}, who may fetch it", transfer.name);
                return Err(DomainError::InUse(format!("the zone {zone}"), by));
            }
        }
        // Another cut of the zones may put the name server, or a zone itself, where a record is.
        let Some(host) = host.filter(|host| host.zones != before.zones) else { return Ok(()) };
        let mut then = self.clone();
        then.hosts.insert(host.id.clone(), host.clone());
        let inside = |record: &&Record| host.zones.iter().any(|zone| within(&record.name, zone));
        let mut inside = self.records.values().filter(inside);
        inside.try_for_each(|record| then.check_record(record)).map_err(|misfit| misfit.error)
    }

    pub(crate) fn check_record_change(&self, change: &Change) -> Checked {
        match change {
            Change::RecordSet { record } => self.check_record(record),
            Change::RecordRemoved { id } => Ok(missing(self.records.get(id), "record", id).map(drop)?),
            _ => Ok(()),
        }
    }
}
