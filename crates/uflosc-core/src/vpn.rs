// SPDX-License-Identifier: AGPL-3.0-or-later
//! The way into the cloud for devices of people, such as a laptop: they link themselves to a gateway with WireGuard, and find
//! the designer there under a name nobody outside knows an address for. A device reaches that and the name server beside it;
//! networks and machines only where a [`Rule`](crate::Rule) says so, and nobody begins to talk to a device.
//!
//! The private key of a device is made where its configuration is shown, and never gets here.

use std::net::Ipv4Addr;

use serde::{Deserialize, Serialize};

use crate::{
    Change, Checked, Cidr, Cloud, DomainError, Host, Result, Side, domain, link_key,
    misfit::{At, misfit},
    missing, within,
};

/// The addresses of the devices, and of what they find there.
pub const DEVICES: &str = "10.202.0.0/16";

/// Where devices ask for names: at the gateway.
pub const VPN_NAMES: Ipv4Addr = Ipv4Addr::new(10, 202, 0, 1);

/// Where devices find the designer: at the host the management layer runs on.
pub const VPN_DESIGNER: Ipv4Addr = Ipv4Addr::new(10, 202, 0, 2);

/// How many devices a cloud has at most.
pub const DEVICES_MAX: usize = 1024;

/// The longest name of a device, in characters.
pub const DEVICE_NAME_MAX: usize = 63;

/// [`DEVICES`] as a network.
pub fn device_range() -> Cidr {
    DEVICES.parse().expect("a network")
}

/// Where devices get in, and what the designer is called there.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Vpn {
    /// The domain name of the designer, in a zone of the cloud. Only devices get an address for it.
    #[cfg_attr(feature = "schema", schema(example = "cloud.example.org"))]
    pub name: String,
    /// The host the devices link themselves to: one with an endpoint. It is in the configuration of every device.
    pub host: String,
}

/// A device of somebody that may link itself to the cloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Device {
    /// Unique in the cloud.
    pub id: String,
    /// What people call it, unique among the devices.
    #[cfg_attr(feature = "schema", schema(example = "MacBook"))]
    pub name: String,
    /// Its public key. Nobody but the device has the other half.
    pub key: String,
    /// Its address, of [`DEVICES`].
    #[cfg_attr(feature = "schema", schema(value_type = String, example = "10.202.1.0"))]
    pub address: Ipv4Addr,
}

/// Where a certificate for a name is asked for over DNS (RFC 8555, 8.4).
pub fn challenge(name: &str) -> String {
    format!("_acme-challenge.{name}")
}

/// Whether devices may have this address: the first 256 are for what they find there.
fn for_devices(address: Ipv4Addr) -> bool {
    device_range().usable(address) && address.octets()[2] > 0
}

impl Cloud {
    /// The first free address for a device.
    pub fn free_device(&self) -> Result<Ipv4Addr> {
        let taken = |address: &Ipv4Addr| self.devices.values().any(|device| device.address == *address);
        let range = device_range();
        let mut free = range.hosts().filter(|address| for_devices(*address) && !taken(address));
        free.next().ok_or_else(|| DomainError::Full(DEVICES.into()))
    }

    /// What in the way in for devices a name belongs to.
    pub(crate) fn entered(&self, name: &str) -> Option<String> {
        let vpn = self.vpn.as_ref()?;
        if vpn.name == name {
            return Some("the designer, for devices that are linked".into());
        }
        (challenge(&vpn.name) == name).then(|| format!("the certificate of {}", vpn.name))
    }

    /// Whom a public key of a link belongs to, other than the one with this id. Two with one key would take turns.
    pub(crate) fn linked_with(&self, key: &str, except: &str) -> Option<String> {
        let hosts = self.hosts.values().filter(|host| {
            host.id != except && host.link.as_ref().is_some_and(|link| link.key.as_deref() == Some(key))
        });
        let guests = self.guests.values().filter(|one| one.id != except && one.link_key.as_deref() == Some(key));
        let devices = self.devices.values().filter(|one| one.id != except && one.key == key);
        let hosts = hosts.map(|host| host.name.clone());
        hosts.chain(guests.map(|one| one.name.clone())).chain(devices.map(|one| one.name.clone())).next()
    }

    /// The networks and machines a device reaches by rules, as what its configuration sends into the link.
    pub fn device_routes(&self, device: &str) -> Vec<String> {
        let mut routes = Vec::new();
        for rule in self.rules.values().filter(|rule| matches!(&rule.from, Side::Device { id } if id == device)) {
            let route = match &rule.to {
                Side::Network { id } => self.networks.get(id).map(|network| network.cidr.to_string()),
                Side::Vm { id } => {
                    let first = self.vms.get(id).and_then(|vm| vm.interfaces.first());
                    first.map(|at| format!("{}/32", at.address))
                }
                Side::Device { .. } => None,
            };
            routes.extend(route.filter(|route| !routes.contains(route)));
        }
        routes
    }

    fn check_vpn(&self, vpn: &Vpn) -> Checked {
        let Vpn { name, host } = vpn;
        if !domain(name) {
            return misfit("name", DomainError::Domain(name.clone()));
        }
        let needs = |field, what| misfit(field, DomainError::Vpn(what));
        let Some((_, zone)) = self.zone_of(name) else {
            return needs(
                "name",
                "a name in a zone of the cloud: its certificate comes over DNS. Add the zone to a host first",
            );
        };
        if name == zone {
            return needs("name", "a name below the zone, such as cloud.example.org in example.org");
        }
        for name in [name, &challenge(name)] {
            self.check_free(name).at("name")?;
            if let Some(by) = self.addressed(name, None) {
                return misfit("name", DomainError::InUse(name.clone(), by));
            }
        }
        if self.updates.as_ref().is_some_and(|updates| updates.name == *name) {
            let by = "the place where devices report their address".to_owned();
            return misfit("name", DomainError::InUse(name.clone(), by));
        }
        if !missing(self.hosts.get(host), "host", host).at("host")?.open() {
            return needs("host", "a host that is reached from everywhere, such as a gateway");
        }
        if let Some(network) = self.networks.values().find(|network| network.cidr.overlaps(&device_range())) {
            return misfit("name", DomainError::Overlap(network.name.clone()));
        }
        // It is in the configuration of every device, and nobody can change that from here.
        if let (Some(before), Some(device)) = (&self.vpn, self.devices.values().next())
            && before.host != *host
        {
            let what = "the host the devices link themselves to".to_owned();
            return misfit("host", DomainError::InUse(what, device.name.clone()));
        }
        Ok(())
    }

    fn check_device(&self, device: &Device) -> Checked {
        let Device { id, name, key, address } = device;
        if self.vpn.is_none() {
            return Err(DomainError::Vpn("a name and a host first: where devices get in").into());
        }
        let long = name.chars().count();
        if !(1..=DEVICE_NAME_MAX).contains(&long) || name.trim() != name || name.chars().any(char::is_control) {
            return misfit("name", DomainError::Size("a device has a name of 1 to 63 characters on one line"));
        }
        let others = || self.devices.values().filter(|other| other.id != *id);
        if others().any(|other| other.name == *name) {
            return misfit("name", DomainError::NameTaken(name.clone()));
        }
        if !link_key(key) {
            return misfit("key", DomainError::DeviceKey);
        }
        if let Some(other) = self.linked_with(key, id) {
            return misfit("key", DomainError::InUse("the key".into(), other));
        }
        if !for_devices(*address) || others().any(|other| other.address == *address) {
            return Err(DomainError::Address(*address, DEVICES.into()).into());
        }
        if self.devices.len() >= DEVICES_MAX && !self.devices.contains_key(id) {
            return Err(DomainError::Size("a cloud has at most 1024 devices").into());
        }
        Ok(())
    }

    /// Whether the name of the designer would still be in a zone and free, with `host` as it is to be.
    pub(crate) fn check_entered(&self, id: &str, host: Option<&Host>) -> Checked {
        let Some(vpn) = &self.vpn else { return Ok(()) };
        let answers = |host: &&Host| host.zones.iter().any(|zone| within(&vpn.name, zone));
        let (before, after) = (self.hosts.get(id).filter(answers), host.filter(answers));
        let names = |host: &'_ Host| (host.zones.clone(), host.name_servers.clone());
        if before.map(names) == after.map(names) {
            return Ok(());
        }
        let mut then = self.clone();
        then.apply(host.map_or(Change::HostRemoved { id: id.into() }, |host| Change::HostSet { host: host.clone() }));
        let used = || DomainError::InUse("a zone that changes".into(), vpn.name.clone());
        then.check_vpn(vpn).or_else(|_| misfit("zones", used()))
    }

    pub(crate) fn check_vpn_change(&self, change: &Change) -> Checked {
        match change {
            Change::VpnSet { vpn: Some(vpn) } => self.check_vpn(vpn),
            Change::VpnSet { vpn: None } => match self.devices.values().next() {
                Some(device) => Err(DomainError::InUse("the way in".into(), device.name.clone()).into()),
                None => Ok(()),
            },
            Change::DeviceSet { device } => self.check_device(device),
            Change::DeviceRemoved { id } => Ok(missing(self.devices.get(id), "device", id).map(drop)?),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Network, Record, RecordData, Rule, Service};

    /// A cloud with a gateway `g` that answers for `example.org`, a host nobody reaches, and two networks.
    fn cloud() -> Cloud {
        let mut cloud = Cloud::default();
        for host in [
            r#"{"id": "g", "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway", "zones": ["example.org"],
                "link": {"address": "10.201.0.2", "endpoint": "203.0.113.7:51820"}}"#,
            r#"{"id": "g2", "name": "other", "system": "linux", "arch": "x86_64", "driver": "gateway",
                "link": {"address": "10.201.0.3", "endpoint": "203.0.113.8:51820"}}"#,
            r#"{"id": "h", "name": "metal", "system": "linux", "arch": "x86_64", "driver": "hypervisor"}"#,
        ] {
            cloud.apply(Change::HostSet { host: serde_json::from_str(host).unwrap() });
        }
        for (id, cidr) in [("n1", "10.10.0.0/24"), ("n2", "10.10.1.0/24")] {
            cloud.apply(Change::NetworkSet { network: network(id, cidr) });
        }
        cloud
    }

    fn network(id: &str, cidr: &str) -> Network {
        let cidr = cidr.parse().unwrap();
        Network { id: id.into(), name: id.into(), cidr, closed: false, outside: Default::default() }
    }

    fn vpn(name: &str, host: &str) -> Change {
        Change::VpnSet { vpn: Some(Vpn { name: name.into(), host: host.into() }) }
    }

    fn device(id: &str, letter: char, last: u8) -> Device {
        let key = format!("{}=", letter.to_string().repeat(43));
        Device { id: id.into(), name: format!("{id}'s MacBook"), key, address: [10, 202, 1, last].into() }
    }

    fn take(cloud: &mut Cloud, change: Change) {
        cloud.check(&change).unwrap();
        cloud.apply(change);
    }

    #[test]
    fn the_name_of_the_designer_is_in_a_zone_and_free() {
        let mut cloud = cloud();
        let data = RecordData::A { address: [203, 0, 113, 9].into() };
        take(&mut cloud, Change::RecordSet { record: Record { id: "r".into(), name: "www.example.org".into(), data } });
        for (name, host) in [
            ("cloud.example.net", "g"),
            ("example.org", "g"),
            ("www.example.org", "g"),
            ("ns.example.org", "g"),
            ("cloud", "g"),
            ("cloud.example.org", "h"),
            ("cloud.example.org", "gone"),
        ] {
            assert!(cloud.check(&vpn(name, host)).is_err(), "{name} {host}");
        }
        take(&mut cloud, vpn("cloud.example.org", "g"));
        // Nobody outside learns an address for it, and nothing else gets the name or takes its zone away.
        assert!(cloud.web_names().next().is_none());
        let data = RecordData::A { address: [203, 0, 113, 9].into() };
        let record = Record { id: "r2".into(), name: "cloud.example.org".into(), data };
        assert!(cloud.check(&Change::RecordSet { record }).is_err());
        let bare = Host { zones: vec![], ..cloud.hosts["g"].clone() };
        assert!(cloud.check(&Change::HostSet { host: bare }).is_err());
        let shut = Host { link: None, zones: vec![], ..cloud.hosts["g"].clone() };
        assert!(cloud.check(&Change::HostSet { host: shut }).is_err());
        assert!(cloud.check(&Change::HostRemoved { id: "g".into() }).is_err());
        cloud.check(&Change::HostSet { host: cloud.hosts["g"].clone() }).unwrap();
        // The addresses of the devices are theirs, whether there is a way in or not.
        assert!(cloud.check(&Change::NetworkSet { network: network("n3", "10.202.7.0/24") }).is_err());
    }

    #[test]
    fn a_device_has_its_own_key_and_address() {
        let mut cloud = cloud();
        let set = |device: Device| Change::DeviceSet { device };
        assert!(cloud.check(&set(device("a", 'A', 0))).is_err(), "nobody knows where it gets in");
        take(&mut cloud, vpn("cloud.example.org", "g"));
        assert_eq!(cloud.free_device().unwrap(), Ipv4Addr::new(10, 202, 1, 0));
        take(&mut cloud, set(device("a", 'A', 0)));
        assert_eq!(cloud.free_device().unwrap(), Ipv4Addr::new(10, 202, 1, 1));
        let good = device("b", 'B', 1);
        cloud.check(&set(good.clone())).unwrap();
        for bad in [
            Device { key: cloud.devices["a"].key.clone(), ..good.clone() },
            Device { address: [10, 202, 1, 0].into(), ..good.clone() },
            Device { address: VPN_DESIGNER, ..good.clone() },
            Device { address: [10, 10, 0, 2].into(), ..good.clone() },
            Device { name: cloud.devices["a"].name.clone(), ..good.clone() },
            Device { name: "a\nb".into(), ..good.clone() },
            Device { name: " ".into(), ..good.clone() },
            Device { key: "x".into(), ..good },
        ] {
            assert!(cloud.check(&set(bad.clone())).is_err(), "{bad:?}");
        }
        // A host does not get the key of a device either.
        let mut host = cloud.hosts["g"].clone();
        host.link.as_mut().unwrap().key = Some(cloud.devices["a"].key.clone());
        assert!(cloud.check(&Change::HostSet { host }).is_err());
        // What is in the configuration of a device stays.
        assert!(cloud.check(&vpn("cloud.example.org", "g2")).is_err());
        cloud.check(&vpn("designer.example.org", "g")).unwrap();
        assert!(cloud.check(&Change::VpnSet { vpn: None }).is_err());
        take(&mut cloud, Change::DeviceRemoved { id: "a".into() });
        cloud.check(&vpn("cloud.example.org", "g2")).unwrap();
        take(&mut cloud, Change::VpnSet { vpn: None });
    }

    #[test]
    fn rules_let_a_device_in_and_nobody_reaches_one() {
        let mut cloud = cloud();
        take(&mut cloud, vpn("cloud.example.org", "g"));
        take(&mut cloud, Change::DeviceSet { device: device("a", 'A', 0) });
        let side = || Side::Device { id: "a".into() };
        let net = |id: &str| Side::Network { id: id.into() };
        let rule = |from, to| {
            let rule = Rule { id: "r".into(), from, to, services: vec![Service::All], note: String::new() };
            Change::RuleSet { rule }
        };
        assert!(cloud.check(&rule(net("n1"), side())).is_err() && cloud.check(&rule(side(), side())).is_err());
        assert!(cloud.check(&rule(Side::Device { id: "b".into() }, net("n1"))).is_err());
        assert!(cloud.device_routes("a").is_empty());
        take(&mut cloud, rule(side(), net("n2")));
        assert_eq!(cloud.device_routes("a"), ["10.10.1.0/24"]);
        assert_eq!(cloud.rule_name(&cloud.rules["r"]), "a's MacBook → n2");
        // As text and back, it is the same.
        let text = cloud.describe();
        assert_eq!(text.rule[0].from, "device.a's MacBook");
        let text: crate::Description = text.to_string().parse().unwrap();
        assert!(cloud.steps_to(&cloud.planned(&text, &Default::default(), 0, || "new".into()).unwrap()).is_empty());
        // A device that is put out takes its rules along.
        take(&mut cloud, Change::DeviceRemoved { id: "a".into() });
        assert!(cloud.rules.is_empty());
    }
}
