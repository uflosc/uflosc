// SPDX-License-Identifier: AGPL-3.0-or-later
//! Names at providers elsewhere that are to lead to a host whose address changes: the host tells the provider each new one.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::{
    Change, Checked, Cloud, DomainError, Host, TsigKey,
    changing::web,
    domain,
    misfit::{At, misfit},
    missing,
    transfers::reachable,
    within,
};

/// How many of them a cloud has at most.
pub const ANNOUNCEMENTS_MAX: usize = 64;

/// A name at a provider elsewhere that leads to a host.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Announcement {
    /// Unique in the cloud.
    pub id: String,
    /// The host, whose address changes. It tells the provider itself.
    pub host: String,
    /// The whole domain name.
    pub name: String,
    /// Who is told, and how.
    pub to: Provider,
}

/// How a provider is told of a new address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "lowercase")]
pub enum Provider {
    /// Over the web, in the protocol all providers of changing addresses speak (dyndns2).
    Web {
        /// Where, such as `https://dyn.example.net/nic/update`.
        url: String,
        /// The user name there.
        user: String,
        /// The password, encrypted with the key of the cloud. Nothing else of it is ever written down.
        sealed: String,
    },
    /// By a dynamic update of DNS (RFC 2136).
    Dns {
        /// The name server that takes them: an address or a name.
        server: String,
        /// The zone the name is in.
        zone: String,
        /// The key it knows this cloud by.
        key: TsigKey,
    },
}

impl Cloud {
    fn check_announcement(&self, announcement: &Announcement) -> Checked {
        let Announcement { id, host, name, to } = announcement;
        let wrong = |field: &str, text| misfit(field, DomainError::Size(text));
        if missing(self.hosts.get(host), "host", host).at("host")?.changing.is_none() {
            return wrong("host", "a host whose address changes by itself");
        }
        if !domain(name) {
            return misfit("name", DomainError::Domain(name.clone()));
        }
        if self.hosts.values().flat_map(|host| &host.zones).any(|zone| within(name, zone)) {
            return wrong(
                "name",
                "a name that somebody else answers for: in the zones of the cloud it follows by itself",
            );
        }
        if let Some(other) = self.announcements.values().find(|other| other.id != *id && other.name == *name) {
            return misfit("name", DomainError::NameTaken(other.name.clone()));
        }
        match to {
            Provider::Web { url, user, .. } => {
                if !web(url) || url.contains(['?', '#']) {
                    return wrong("web.url", "an address that starts with https://, without a user name or questions");
                }
                // A colon ends the user name on its way.
                if user.is_empty() || user.len() > 255 || user.contains(':') || user.chars().any(char::is_control) {
                    return wrong("web.user", "a user name of 1 to 255 characters, without a colon");
                }
            }
            Provider::Dns { server, zone, key } => {
                let address = server.parse::<IpAddr>();
                if !address.map_or_else(|_| domain(server), |address| reachable(&address)) {
                    return wrong("dns.server", "the address or the name of a name server");
                }
                if !domain(zone) || !within(name, zone) {
                    return wrong("dns.zone", "the zone the name is in");
                }
                if !crate::transfers::key_name(&key.name) {
                    let text = "a key is called like a domain in lower case, such as uflosc.example.org";
                    return wrong("dns.key.name", text);
                }
            }
        }
        if self.announcements.len() >= ANNOUNCEMENTS_MAX && !self.announcements.contains_key(id) {
            return Err(DomainError::Size("a cloud tells at most 64 addresses elsewhere").into());
        }
        Ok(())
    }

    /// Whether a host as it is to be, or its going, gets along with what it tells others.
    pub(crate) fn check_announced(&self, id: &str, host: Option<&Host>) -> Checked {
        if host.is_some_and(|host| host.changing.is_some()) {
            return Ok(());
        }
        let Some(one) = self.announcements.values().find(|one| one.host == id) else { return Ok(()) };
        let what = self.name_of(id).unwrap_or_else(|| id.to_owned());
        let error = DomainError::InUse(what, format!("the name {}, which it tells its address for", one.name));
        if host.is_some() { misfit("changing", error) } else { Err(error.into()) }
    }

    pub(crate) fn check_announcement_change(&self, change: &Change) -> Checked {
        match change {
            Change::AnnouncementSet { announcement } => self.check_announcement(announcement),
            Change::AnnouncementRemoved { id } => {
                Ok(missing(self.announcements.get(id), "announcement", id).map(drop)?)
            }
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Arch, Changing, Driver, HostSystem, Link, TsigAlgorithm};

    #[test]
    fn only_a_host_that_moves_tells_others() {
        let mut cloud = Cloud::default();
        let host = Host {
            id: "h".into(),
            name: "home".into(),
            system: HostSystem::Linux,
            arch: Arch::X86_64,
            driver: Driver::Gateway,
            link: Some(Link { address: [10, 201, 0, 2].into(), key: None, endpoint: Some("9.9.9.9:51820".into()) }),
            ipv6: None,
            zones: vec!["example.org".into()],
            name_servers: Default::default(),
            changing: Some(Changing::default()),
        };
        let web = |url: &str, user: &str| Provider::Web { url: url.into(), user: user.into(), sealed: "x".into() };
        let key = |name: &str| TsigKey { name: name.into(), algorithm: TsigAlgorithm::Sha256, sealed: "x".into() };
        let dns = |server: &str, zone: &str, name: &str| Provider::Dns {
            server: server.into(),
            zone: zone.into(),
            key: key(name),
        };
        let set = |name: &str, to: Provider| Change::AnnouncementSet {
            announcement: Announcement { id: "a".into(), host: "h".into(), name: name.into(), to },
        };
        let good = set("home.example.net", web("https://dyn.example.net/nic/update", "me"));
        cloud.apply(Change::HostSet { host: Host { changing: None, ..host.clone() } });
        assert!(cloud.check(&good).is_err(), "it stays where it is");
        cloud.apply(Change::HostSet { host: host.clone() });
        cloud.check(&good).unwrap();
        cloud.check(&set("home.example.net", dns("203.0.113.5", "example.net", "k"))).unwrap();
        cloud.check(&set("home.example.net", dns("ns.example.net", "example.net", "k"))).unwrap();
        for bad in [
            set("home.example.org", web("https://dyn.example.net/nic/update", "me")),
            set("nonsense name", web("https://dyn.example.net/nic/update", "me")),
            set("home.example.net", web("http://dyn.example.net/nic/update", "me")),
            set("home.example.net", web("https://dyn.example.net/?hostname=x", "me")),
            set("home.example.net", web("https://dyn.example.net/nic/update", "a:b")),
            set("home.example.net", dns("127.0.0.1", "example.net", "k")),
            set("home.example.net", dns("203.0.113.5", "example.com", "k")),
            set("home.example.net", dns("203.0.113.5", "example.net", "Not a key")),
        ] {
            assert!(cloud.check(&bad).is_err(), "{bad:?}");
        }
        cloud.apply(good);
        // Without saying so it does not stop.
        assert!(cloud.check(&Change::HostSet { host: Host { changing: None, ..host.clone() } }).is_err());
        assert!(cloud.check(&Change::HostRemoved { id: "h".into() }).is_err());
        cloud.check(&Change::HostSet { host }).unwrap();
        cloud.apply(Change::AnnouncementRemoved { id: "a".into() });
        cloud.check(&Change::HostRemoved { id: "h".into() }).unwrap();
    }
}
