// SPDX-License-Identifier: AGPL-3.0-or-later
//! Zones of DNS that are managed elsewhere: hosts of the cloud fetch them from there (AXFR, IXFR) and answer for them as
//! they are. uflosc neither signs them nor writes anything into them.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::{
    Change, Checked, Cloud, DomainError, Host, NAME_SERVERS_MAX, TsigKey, domain,
    misfit::{At, misfit},
    missing,
    transfers::{ADDRESSES_MAX, KEYS_MAX, key_name, reachable},
    within,
};

/// How many of them a cloud has at most.
pub const COPIES_MAX: usize = 64;

/// A zone that is managed elsewhere.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Copied {
    /// Unique in the cloud.
    pub id: String,
    /// The zone.
    pub zone: String,
    /// The hosts that answer for it, by id.
    pub hosts: Vec<String>,
    /// The name servers it is fetched from. They alone may say that it is new.
    pub from: Vec<IpAddr>,
    /// What the hosts show themselves with, and the others too. None: the addresses are believed.
    pub keys: Vec<TsigKey>,
}

impl Cloud {
    /// The zone managed elsewhere that a name is in, if the cloud does not answer for it itself.
    pub fn copied(&self, name: &str) -> Option<&Copied> {
        let inside = self.copies.values().filter(|copy| within(name, &copy.zone));
        inside.max_by_key(|copy| copy.zone.len()).filter(|_| self.zone_of(name).is_none())
    }

    /// Why nothing can be entered at this name: its zone is managed elsewhere.
    pub(crate) fn elsewhere(&self, name: &str) -> Option<DomainError> {
        let Copied { zone, from, .. } = self.copied(name)?;
        let from = from.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ");
        Some(DomainError::Elsewhere(name.to_owned(), zone.clone(), from))
    }

    /// Whether the keys of something are still free: name servers find a key by its name alone.
    pub(crate) fn check_keys(&self, id: &str, keys: &[TsigKey]) -> Checked {
        if keys.len() > KEYS_MAX {
            let text = "at most two keys: the second one is for changing from one to the other";
            return misfit("keys", DomainError::Size(text));
        }
        let transfers = self.transfers.values().filter(|other| other.id != id).flat_map(|other| &other.keys);
        let copies = self.copies.values().filter(|other| other.id != id).flat_map(|other| &other.keys);
        let taken: Vec<&str> = transfers.chain(copies).map(|key| key.name.as_str()).collect();
        for (at, key) in keys.iter().enumerate() {
            let field = format!("keys.{at}.name");
            if !key_name(&key.name) {
                let text = "a key is called like a domain in lower case, such as uflosc.example.org";
                return misfit(field, DomainError::Size(text));
            }
            if taken.contains(&key.name.as_str()) || keys[..at].iter().any(|other| other.name == key.name) {
                return misfit(field, DomainError::NameTaken(key.name.clone()));
            }
        }
        Ok(())
    }

    fn check_copy(&self, copy: &Copied) -> Checked {
        let Copied { id, zone, hosts, from, keys } = copy;
        let wrong = |field: &str, text| misfit(field, DomainError::Size(text));
        if !domain(zone) {
            return misfit("zone", DomainError::Domain(zone.clone()));
        }
        // One inside a zone of the cloud would need to be handed on from there.
        let mut own = self.hosts.values().flat_map(|host| &host.zones);
        let mut others = self.copies.values().filter(|other| other.id != *id).map(|other| &other.zone);
        if let Some(taken) = own.find(|own| within(zone, own)).or_else(|| others.find(|other| *other == zone)) {
            return misfit("zone", DomainError::NameTaken(taken.clone()));
        }
        let mut then = self.clone();
        then.copies.insert(id.clone(), copy.clone());
        let lost = |name: &str| within(name, zone) && then.copied(name).is_some_and(|there| there.id == *id);
        let way = |vm: &&crate::Vm| vm.ways.iter().any(|way| lost(&way.name));
        if let Some(vm) = self.vms.values().find(way) {
            let by = format!("a web address of {}, which is then entered where the zone is managed", vm.name);
            return misfit("zone", DomainError::InUse(zone.clone(), by));
        }
        if let Some(redirect) = self.redirects.values().find(|redirect| redirect.names.iter().any(|name| lost(name))) {
            let by =
                format!("the redirect to {}, whose names are then entered where the zone is managed", redirect.target);
            return misfit("zone", DomainError::InUse(zone.clone(), by));
        }
        if let Some(updates) = self.updates.as_ref().filter(|updates| lost(&updates.name)) {
            let by = format!("{}, where devices report their address", updates.name);
            return misfit("zone", DomainError::InUse(zone.clone(), by));
        }
        if let Some(vpn) = self.vpn.as_ref().filter(|vpn| lost(&vpn.name)) {
            let by = format!("{}, where devices find the designer", vpn.name);
            return misfit("zone", DomainError::InUse(zone.clone(), by));
        }
        if hosts.is_empty() || hosts.len() > NAME_SERVERS_MAX {
            return wrong("hosts", "1 to 4 hosts answer for a zone");
        }
        let mut there: Vec<&Host> = Vec::new();
        for (at, host) in hosts.iter().enumerate() {
            let field = format!("hosts.{at}");
            let host = missing(self.hosts.get(host), "host", host).at(&field)?;
            if host.public().is_none() {
                return misfit(field, DomainError::Zone(zone.clone()));
            }
            if let Some(other) = there.iter().find(|other| other.public() == host.public()) {
                return misfit(field, DomainError::InUse("the address it answers at".into(), other.name.clone()));
            }
            there.push(host);
        }
        if from.is_empty() || from.len() > ADDRESSES_MAX {
            return wrong("from", "1 to 8 addresses of the name servers it is fetched from");
        }
        if let Some(at) = from.iter().position(|address| !reachable(address)) {
            return wrong(&format!("from.{at}"), "an address of another computer, such as 203.0.113.7");
        }
        self.check_keys(id, keys)?;
        if self.copies.len() >= COPIES_MAX && !self.copies.contains_key(id) {
            return Err(DomainError::Size("a cloud fetches at most 64 zones").into());
        }
        Ok(())
    }

    /// Whether the zones that are fetched get along with a host as it is to be, or with its going.
    pub(crate) fn check_copies(&self, id: &str, host: Option<&Host>) -> Checked {
        for copy in self.copies.values() {
            if copy.hosts.iter().any(|there| there == id) && host.is_none_or(|host| host.public().is_none()) {
                let error = DomainError::InUse(
                    self.name_of(id).unwrap_or_else(|| id.to_owned()),
                    format!("the zone {}, which it fetches", copy.zone),
                );
                return if host.is_some() { misfit("endpoint", error) } else { Err(error.into()) };
            }
            let Some(host) = host else { continue };
            if let Some(at) = host.zones.iter().position(|zone| within(&copy.zone, zone)) {
                let error = DomainError::InUse(copy.zone.clone(), "the zone that is fetched from elsewhere".into());
                return misfit(format!("zones.{at}"), error);
            }
            let along = || copy.hosts.iter().filter(|there| *there != id).filter_map(|there| self.hosts.get(there));
            if copy.hosts.iter().any(|there| there == id)
                && let Some(other) = along().find(|other| other.public() == host.public())
            {
                let error = DomainError::InUse("the address it answers at".into(), other.name.clone());
                return misfit("endpoint", error);
            }
            // A web address may have been in a zone of the cloud, and be in one managed elsewhere after that.
            let gone = |way: &&crate::Way| {
                let before = self.hosts.get(id).is_some_and(|host| host.zones.iter().any(|z| within(&way.name, z)));
                let others = self.hosts.values().filter(|other| other.id != id);
                let kept = others.chain([host]).any(|host| host.zones.iter().any(|zone| within(&way.name, zone)));
                before && !kept && within(&way.name, &copy.zone)
            };
            if let Some(way) = self.vms.values().flat_map(|vm| &vm.ways).find(gone) {
                let by = format!("the web address {}", way.name);
                return misfit("zones", DomainError::InUse("the zone that is taken out".into(), by));
            }
        }
        Ok(())
    }

    pub(crate) fn check_copy_change(&self, change: &Change) -> Checked {
        match change {
            Change::CopySet { copy } => self.check_copy(copy),
            Change::CopyRemoved { id } => Ok(missing(self.copies.get(id), "zone from elsewhere", id).map(drop)?),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Driver, HostSystem, Link, TsigAlgorithm, Vm, Way};

    fn host(id: &str, at: u8, zones: &[&str]) -> Host {
        Host {
            id: id.into(),
            name: id.into(),
            system: HostSystem::Linux,
            arch: Arch::X86_64,
            driver: Driver::Gateway,
            link: Some(Link {
                address: [10, 201, 0, at + 10].into(),
                endpoint: Some(format!("203.0.113.{at}:51820")),
                key: None,
            }),
            ipv6: None,
            zones: zones.iter().map(|zone| (*zone).to_owned()).collect(),
            name_servers: Default::default(),
            changing: None,
        }
    }

    #[test]
    fn a_zone_managed_elsewhere_takes_nothing_from_here() {
        let mut cloud = Cloud::default();
        cloud.apply(Change::HostSet { host: host("gate", 1, &["cloud.example.org", "example.com"]) });
        cloud.apply(Change::HostSet { host: host("second", 2, &[]) });
        let inside = Host { link: None, ..host("inside", 3, &[]) };
        cloud.apply(Change::HostSet { host: inside });
        let key = |name: &str| TsigKey { name: name.into(), algorithm: TsigAlgorithm::Sha256, sealed: "x".into() };
        let good = Copied {
            id: "c".into(),
            zone: "example.org".into(),
            hosts: vec!["gate".into(), "second".into()],
            from: vec![[198, 51, 100, 7].into()],
            keys: vec![key("one.example.org")],
        };
        let wrong = |cloud: &Cloud, copy: Copied| {
            let misfit = cloud.look_over(&Change::CopySet { copy }).unwrap_err();
            misfit.field.unwrap_or_default()
        };
        let hosts = |ids: &[&str]| Copied { hosts: ids.iter().map(|id| (*id).to_owned()).collect(), ..good.clone() };
        assert!(cloud.check(&Change::CopySet { copy: good.clone() }).is_ok());
        for zone in ["cloud.example.org", "a.cloud.example.org", "example.com", "org.", ""] {
            assert_eq!(wrong(&cloud, Copied { zone: zone.into(), ..good.clone() }), "zone", "{zone}");
        }
        assert_eq!(wrong(&cloud, hosts(&[])), "hosts");
        assert_eq!(wrong(&cloud, hosts(&["gate", "gate"])), "hosts.1");
        assert_eq!(wrong(&cloud, hosts(&["gate", "inside"])), "hosts.1");
        assert_eq!(wrong(&cloud, hosts(&["nobody"])), "hosts.0");
        assert_eq!(wrong(&cloud, Copied { from: vec![], ..good.clone() }), "from");
        assert_eq!(wrong(&cloud, Copied { from: vec![[127, 0, 0, 1].into()], ..good.clone() }), "from.0");
        assert_eq!(wrong(&cloud, Copied { keys: vec![key("A")], ..good.clone() }), "keys.0.name");

        // With a web address in it, that one has to go first; one in a zone of the cloud stays.
        let way = |name: &str| Way { name: name.into(), host: "gate".into(), port: 80 };
        let vm = |ways: Vec<Way>| Vm { ways, ..crate::tests::vm("web", "web") };
        cloud.apply(Change::VmSet { vm: vm(vec![way("www.example.org")]) });
        assert_eq!(wrong(&cloud, good.clone()), "zone");
        cloud.apply(Change::VmSet { vm: vm(vec![way("www.cloud.example.org")]) });
        // The same with the names of a redirect.
        let redirect = |names: &[&str]| crate::Redirect {
            id: "r".into(),
            names: names.iter().map(ToString::to_string).collect(),
            target: "https://example.net".into(),
            host: "gate".into(),
            path: true,
            permanent: false,
        };
        cloud.apply(Change::RedirectSet { redirect: redirect(&["old.cloud.example.org", "old.example.org"]) });
        assert_eq!(wrong(&cloud, good.clone()), "zone");
        cloud.apply(Change::RedirectSet { redirect: redirect(&["old.cloud.example.org"]) });
        cloud.apply({
            let change = Change::CopySet { copy: good.clone() };
            cloud.check(&change).unwrap();
            change
        });
        assert_eq!(wrong(&cloud, Copied { id: "d".into(), ..good.clone() }), "zone");
        let other = Copied { id: "d".into(), zone: "example.net".into(), ..good.clone() };
        assert_eq!(wrong(&cloud, other), "keys.0.name");
        assert_eq!(cloud.copied("www.example.org").map(|copy| copy.id.as_str()), Some("c"));
        assert!(cloud.copied("www.cloud.example.org").is_none() && cloud.copied("example.net").is_none());

        // Nothing is entered here any more, and it is said where.
        let record = crate::Record {
            id: "r".into(),
            name: "mail.example.org".into(),
            data: crate::RecordData::A { address: [203, 0, 113, 9].into() },
        };
        let said = cloud.check(&Change::RecordSet { record }).unwrap_err().to_string();
        assert!(said.contains("198.51.100.7") && said.contains("managed elsewhere"), "{said}");
        let said = cloud.check_ways_recorded(&vm(vec![way("www.example.org")])).unwrap_err();
        assert_eq!(said.field.as_deref(), Some("ways.0.name"));
        let said = cloud.look_over(&Change::RedirectSet { redirect: redirect(&["old.example.org"]) }).unwrap_err();
        assert_eq!(said.field.as_deref(), Some("names.0"));
        assert!(said.error.to_string().contains("managed elsewhere"), "{said}");

        // A host keeps its address and is there as long as it answers, and no zone of the cloud comes above.
        let field = |host: Host| cloud.look_over(&Change::HostSet { host }).unwrap_err().field.unwrap_or_default();
        assert_eq!(field(Host { link: None, ..host("second", 2, &[]) }), "endpoint");
        assert_eq!(field(host("second", 2, &["example.org"])), "zones.0");
        assert!(cloud.check(&Change::HostSet { host: host("second", 4, &["example.net"]) }).is_ok());
        assert!(cloud.check(&Change::HostRemoved { id: "second".into() }).is_err());
        // Without its own zone, the web address would be in the one from elsewhere.
        let misfit = cloud.look_over(&Change::HostSet { host: host("gate", 1, &["example.com"]) }).unwrap_err();
        assert_eq!(misfit.field.as_deref(), Some("zones"), "{misfit}");
        cloud.apply(Change::CopyRemoved { id: "c".into() });
        assert!(cloud.check(&Change::HostRemoved { id: "second".into() }).is_ok());
        assert!(cloud.check(&Change::CopyRemoved { id: "c".into() }).is_err());
    }
}
