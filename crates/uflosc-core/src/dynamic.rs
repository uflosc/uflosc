// SPDX-License-Identifier: AGPL-3.0-or-later
//! Names in the zones of the cloud whose address changes: a device elsewhere, such as a router at home, reports a new one
//! by itself. The plan says which names these are and who may report for them; the addresses are no part of it – they
//! are measured, change often, and are kept beside the journal.

use serde::{Deserialize, Serialize};

use crate::{
    Change, Checked, Cloud, DomainError, Host, RecordData, domain,
    misfit::{At, misfit},
    missing,
    vpn::challenge,
    within,
};

/// How many of them a cloud has at most.
pub const DYNAMICS_MAX: usize = 256;

/// A name whose address somebody reports, and who may.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Dynamic {
    /// Unique in the cloud.
    pub id: String,
    /// The whole domain name, in a zone of a host.
    pub name: String,
    /// The user name the device shows. It is made up, and may report for this name alone.
    pub user: String,
    /// The SHA-256 of its password, base64url. The password itself is random and nobody keeps it.
    pub hash: String,
}

/// Where the devices report: a web address of its own at a host, which passes on that and nothing else.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Updates {
    /// The domain name.
    #[cfg_attr(feature = "schema", schema(example = "dyn.example.org"))]
    pub name: String,
    /// The host that takes the reports: one with an endpoint.
    pub host: String,
}

impl Cloud {
    /// What has this name already, in the way of addresses. `but`: the name whose address changes with this id does not count.
    pub(crate) fn addressed(&self, name: &str, but: Option<&str>) -> Option<String> {
        if let Some(vm) = self.vms.values().find(|vm| vm.ways.iter().any(|way| way.name == name)) {
            return Some(vm.name.clone());
        }
        if let Some(redirect) = self.redirected(name) {
            return Some(redirect);
        }
        let meets = |data: &RecordData| data.is_address() || matches!(data, RecordData::Cname { .. });
        if let Some(record) = self.records.values().find(|record| record.name == name && meets(&record.data)) {
            return Some(format!("the {} record there", record.data.kind()));
        }
        let other = self.dynamics.values().any(|other| other.name == name && Some(other.id.as_str()) != but);
        other.then(|| "another device that reports its address".into())
    }

    /// Why a web address or a record cannot have this name: it is one of those here.
    pub(crate) fn reported(&self, name: &str) -> Option<String> {
        if self.updates.as_ref().is_some_and(|updates| updates.name == name) {
            return Some("the place where devices report their address".into());
        }
        if let Some(by) = self.entered(name) {
            return Some(by);
        }
        self.dynamics.values().any(|other| other.name == name).then(|| "a device that reports its address".into())
    }

    /// The names here that are at or below another one.
    pub(crate) fn reported_below<'a>(&'a self, above: &'a str) -> impl Iterator<Item = String> + 'a {
        let names = self.dynamics.values().map(|one| &one.name).chain(self.updates.iter().map(|updates| &updates.name));
        let vpn = self.vpn.iter().flat_map(|vpn| [vpn.name.clone(), challenge(&vpn.name)]);
        names.cloned().chain(vpn).filter(move |name| within(name, above))
    }

    /// Whether a name can have an address of its own in the zones of the cloud.
    pub(crate) fn check_free(&self, name: &str) -> Result<(), DomainError> {
        let taken = |by: String| Err(DomainError::InUse(name.to_owned(), by));
        if let Some(error) = self.elsewhere(name) {
            return Err(error);
        }
        let Some((_, zone)) = self.zone_of(name) else { return Ok(()) };
        if self.reserved(name, zone) {
            return taken(format!("the name servers of {zone}"));
        }
        let above = self.records.values().find(|record| self.hands_on(record) && within(name, &record.name));
        above.map_or(Ok(()), |record| taken(format!("the NS record of {}", record.name)))
    }

    fn check_dynamic(&self, dynamic: &Dynamic) -> Checked {
        let Dynamic { id, name, user, hash } = dynamic;
        if !domain(name) {
            return misfit("name", DomainError::Domain(name.clone()));
        }
        self.check_free(name).at("name")?;
        if self.zone_of(name).is_none() {
            let needs = "a host that answers for its domain: add the zone there first";
            return misfit("name", DomainError::Record(name.clone(), "A", needs));
        }
        let place = self.updates.as_ref().filter(|updates| updates.name == *name);
        let place = place.map(|_| "the place where devices report their address".to_owned());
        if let Some(by) = place.or_else(|| self.entered(name)).or_else(|| self.addressed(name, Some(id))) {
            return misfit("name", DomainError::InUse(name.clone(), by));
        }
        let plain = |text: &str| text.bytes().all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_');
        if user.is_empty() || user.len() > 64 || !plain(user) || hash.len() != 43 || !plain(hash) {
            return Err(DomainError::Size("a device needs a user name and the hash of its password").into());
        }
        if self.dynamics.values().any(|other| other.id != *id && other.user == *user) {
            return Err(DomainError::NameTaken(user.clone()).into());
        }
        if self.dynamics.len() >= DYNAMICS_MAX && !self.dynamics.contains_key(id) {
            return Err(DomainError::Size("a cloud has at most 256 names whose address changes").into());
        }
        Ok(())
    }

    fn check_updates(&self, updates: &Updates) -> Checked {
        let Updates { name, host } = updates;
        if !domain(name) {
            return misfit("name", DomainError::Domain(name.clone()));
        }
        self.check_free(name).at("name")?;
        if let Some(by) = self.entered(name).or_else(|| self.addressed(name, None)) {
            return misfit("name", DomainError::InUse(name.clone(), by));
        }
        if !missing(self.hosts.get(host), "host", host).at("host")?.open() {
            let needs = "a host that is reached from everywhere, such as a gateway";
            return misfit("host", DomainError::Way(name.clone(), needs));
        }
        Ok(())
    }

    /// Whether the names here would still be in a zone and free, with `host` as it is to be.
    pub(crate) fn check_reported(&self, host: &Host) -> Checked {
        let Some(before) = self.hosts.get(&host.id) else { return Ok(()) };
        if before.zones == host.zones && before.name_servers == host.name_servers {
            return Ok(());
        }
        let mut then = self.clone();
        then.apply(Change::HostSet { host: host.clone() });
        let first = then.dynamics.values().map(|one| (&one.name, then.check_dynamic(one)));
        let place = then.updates.iter().map(|updates| (&updates.name, then.check_updates(updates)));
        match first.chain(place).find_map(|(name, checked)| Some((name, checked.err()?))) {
            Some((name, _)) => misfit("zones", DomainError::InUse("a zone that changes".into(), name.clone())),
            None => Ok(()),
        }
    }

    pub(crate) fn check_dynamic_change(&self, change: &Change) -> Checked {
        match change {
            Change::DynamicSet { dynamic } => self.check_dynamic(dynamic),
            Change::DynamicRemoved { id } => {
                Ok(missing(self.dynamics.get(id), "name whose address changes", id).map(drop)?)
            }
            Change::UpdatesSet { updates: Some(updates) } => self.check_updates(updates),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Driver, HostSystem, Link, Record, Way};

    fn host(id: &str, zones: &[&str]) -> Host {
        let link = Link { address: [10, 201, 0, 11].into(), endpoint: Some("203.0.113.1:51820".into()), key: None };
        Host {
            id: id.into(),
            name: id.into(),
            system: HostSystem::Linux,
            arch: Arch::X86_64,
            driver: Driver::Gateway,
            link: Some(link),
            ipv6: None,
            zones: zones.iter().map(|zone| (*zone).to_owned()).collect(),
            name_servers: Default::default(),
            changing: None,
        }
    }

    #[test]
    fn a_name_that_changes_has_nothing_else_for_an_address() {
        let mut cloud = Cloud::default();
        cloud.apply(Change::HostSet { host: host("gate", &["example.org", "example.net"]) });
        let inside = Host { link: None, ..host("inside", &[]) };
        cloud.apply(Change::HostSet { host: inside });
        let way = Way { name: "www.example.org".into(), host: "gate".into(), port: 80 };
        cloud.apply(Change::VmSet { vm: crate::Vm { ways: vec![way.clone()], ..crate::tests::vm("web", "web") } });
        let record = |name: &str, data| Record { id: name.into(), name: name.into(), data };
        let a = || RecordData::A { address: [203, 0, 113, 9].into() };
        let ns = || RecordData::Ns { server: "ns.example.com".into() };
        for record in [record("mail.example.org", a()), record("sub.example.org", ns())] {
            let change = Change::RecordSet { record };
            cloud.check(&change).unwrap();
            cloud.apply(change);
        }
        let dynamic =
            |name: &str| Dynamic { id: "d".into(), name: name.into(), user: "u1".into(), hash: "h".repeat(43) };
        let set = |name: &str| Change::DynamicSet { dynamic: dynamic(name) };
        for bad in [
            "www.example.org",
            "mail.example.org",
            "a.sub.example.org",
            "ns.example.org",
            "example.com",
            "*.example.org",
        ] {
            let field = cloud.look_over(&set(bad)).unwrap_err().field;
            assert_eq!(field.as_deref(), Some("name"), "{bad}");
        }
        cloud.check(&set("example.net")).unwrap();
        cloud.check(&set("home.example.org")).unwrap();
        cloud.apply(set("home.example.org"));
        cloud.check(&set("home.example.org")).unwrap();
        let other = Dynamic { id: "e".into(), user: "u2".into(), ..dynamic("home.example.org") };
        assert!(cloud.check(&Change::DynamicSet { dynamic: other }).is_err());
        let same = Dynamic { id: "e".into(), ..dynamic("other.example.org") };
        assert!(cloud.check(&Change::DynamicSet { dynamic: same }).is_err(), "one user, one name");

        // Where they report: a name of its own, at a host that is reached.
        let at = |name: &str, host: &str| Change::UpdatesSet {
            updates: Some(Updates { name: name.into(), host: host.into() }),
        };
        let field = |change: Change| cloud.look_over(&change).unwrap_err().field.unwrap();
        assert_eq!(field(at("home.example.org", "gate")), "name");
        assert_eq!(field(at("dyn.example.org", "inside")), "host");
        cloud.check(&at("dyn.example.com", "gate")).unwrap();
        cloud.check(&at("dyn.example.org", "gate")).unwrap();
        cloud.apply(at("dyn.example.org", "gate"));
        assert_eq!(cloud.web_names().count(), 2);

        // Nothing else takes these names, or hands them on. What is no address gets along with them.
        for (name, data) in [
            ("home.example.org", a()),
            ("dyn.example.org", a()),
            ("home.example.org", ns()),
            ("home.example.org", RecordData::Cname { target: "example.com".into() }),
        ] {
            assert!(cloud.check(&Change::RecordSet { record: record(name, data) }).is_err(), "{name}");
        }
        let text = RecordData::Txt { text: "x".into() };
        cloud.check(&Change::RecordSet { record: record("home.example.org", text) }).unwrap();
        let way = Way { name: "home.example.org".into(), ..way };
        let vm = crate::Vm { ways: vec![way], ..crate::tests::vm("web", "web") };
        assert!(cloud.check_ways_recorded(&vm).is_err());
        // Neither does a redirect, nor the other way round.
        let redirect = |name: &str| {
            let (id, target, host) = ("r".into(), "https://example.com".into(), "gate".into());
            let names = vec![name.to_owned()];
            Change::RedirectSet { redirect: crate::Redirect { id, names, target, host, path: true, permanent: false } }
        };
        assert!(
            cloud.check(&redirect("home.example.org")).is_err() && cloud.check(&redirect("dyn.example.org")).is_err()
        );
        let mut sent_on = cloud.clone();
        sent_on.apply(redirect("old.example.org"));
        assert!(sent_on.check(&at("old.example.org", "gate")).is_err());
        let moved = Dynamic { name: "old.example.org".into(), ..cloud.dynamics["d"].clone() };
        assert!(cloud.check(&Change::DynamicSet { dynamic: moved.clone() }).is_ok());
        assert!(sent_on.check(&Change::DynamicSet { dynamic: moved }).is_err());
        let change = |zones: &[&str]| Change::HostSet { host: host("gate", zones) };
        assert!(cloud.check(&change(&["example.net"])).is_err(), "it would be in no zone");
        assert!(cloud.check(&Change::HostRemoved { id: "gate".into() }).is_err());
        cloud.apply(Change::DynamicRemoved { id: "d".into() });
        cloud.apply(Change::UpdatesSet { updates: None });
        assert!(cloud.dynamics.is_empty() && cloud.updates.is_none());
    }
}
