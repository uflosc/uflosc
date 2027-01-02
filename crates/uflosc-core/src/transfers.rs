// SPDX-License-Identifier: AGPL-3.0-or-later
//! Who else may fetch the zones the hosts of the cloud answer for, as a whole (AXFR): name servers elsewhere. Nobody may,
//! unless it is written here. They show who they are with a key (TSIG, RFC 8945), or are believed by their address.

use std::net::IpAddr;

use serde::{Deserialize, Serialize};

use crate::{
    Change, Checked, Cloud, DomainError, NAME_MAX,
    misfit::{At, misfit},
    missing,
};

/// How many others a cloud hands zones to at most.
pub const TRANSFERS_MAX: usize = 128;

/// How many addresses each of them has at most, and how many are told.
pub const ADDRESSES_MAX: usize = 8;

/// How many keys: a second one while it changes from one to the other.
pub const KEYS_MAX: usize = 2;

/// Somebody elsewhere who may fetch a zone.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Transfer {
    /// Unique in the cloud.
    pub id: String,
    /// The zone.
    pub zone: String,
    /// What people call them, such as the name of their company.
    pub name: String,
    /// From where they fetch it; with a key there may be none: from everywhere.
    pub addresses: Vec<IpAddr>,
    /// Whom to tell of changes (NOTIFY).
    pub notify: Vec<IpAddr>,
    /// Any one of them shows that it is them. None: whoever has one of the addresses is believed.
    pub keys: Vec<TsigKey>,
}

impl Transfer {
    /// What to call it: `example.org → Registrar`.
    pub fn called(&self) -> String {
        format!("{} → {}", self.zone, self.name)
    }
}

/// A key two name servers know.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct TsigKey {
    /// Its name, the same at both.
    pub name: String,
    /// What is computed with it.
    pub algorithm: TsigAlgorithm,
    /// The secret, encrypted with the key of the cloud. Nothing else of it is ever written down.
    pub sealed: String,
}

/// What a key is for. Nothing older: MD5 and SHA-1 are not taken.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub enum TsigAlgorithm {
    /// HMAC with SHA-256, which everybody has.
    #[default]
    #[serde(rename = "hmac-sha256")]
    Sha256,
    /// HMAC with SHA-384.
    #[serde(rename = "hmac-sha384")]
    Sha384,
    /// HMAC with SHA-512.
    #[serde(rename = "hmac-sha512")]
    Sha512,
}

impl TsigAlgorithm {
    /// As name servers call it.
    pub fn name(self) -> &'static str {
        match self {
            TsigAlgorithm::Sha256 => "hmac-sha256",
            TsigAlgorithm::Sha384 => "hmac-sha384",
            TsigAlgorithm::Sha512 => "hmac-sha512",
        }
    }

    /// How many bytes a secret for it should have: as many as the hash.
    pub fn bytes(self) -> usize {
        match self {
            TsigAlgorithm::Sha256 => 32,
            TsigAlgorithm::Sha384 => 48,
            TsigAlgorithm::Sha512 => 64,
        }
    }
}

/// Whether `text` can name a key: a domain name in lower case, also of one label, with `_` in it where somebody has one.
pub fn key_name(text: &str) -> bool {
    let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'_');
    let label = |label: &str| (1..=NAME_MAX).contains(&label.len()) && label.bytes().all(known);
    text.len() <= 253 && text.split('.').all(label)
}

/// Whether somebody can have this address.
fn reachable(address: &IpAddr) -> bool {
    let broadcast = matches!(address, IpAddr::V4(address) if address.is_broadcast());
    !(address.is_unspecified() || address.is_multicast() || address.is_loopback() || broadcast)
}

impl Cloud {
    /// Who may fetch a zone.
    pub fn transfers_of<'a>(&'a self, zone: &'a str) -> impl Iterator<Item = &'a Transfer> {
        self.transfers.values().filter(move |transfer| transfer.zone == zone)
    }

    fn check_transfer(&self, transfer: &Transfer) -> Checked {
        let Transfer { id, zone, name, addresses, notify, keys } = transfer;
        let wrong = |field: &str, text| misfit(field, DomainError::Size(text));
        if !self.name_servers.contains_key(zone) {
            return Err(DomainError::Missing("zone", zone.clone())).at("zone");
        }
        if name.is_empty() || name.len() > 100 || name.chars().any(char::is_control) {
            return wrong("name", "a name of 1 to 100 characters on one line says who it is");
        }
        let mut others = self.transfers.values().filter(|other| other.id != *id);
        if others.clone().any(|other| other.zone == *zone && other.name == *name) {
            return Err(DomainError::NameTaken(name.clone())).at("name");
        }
        for (field, list) in [("addresses", addresses), ("notify", notify)] {
            if list.len() > ADDRESSES_MAX {
                return wrong(field, "at most 8 addresses");
            }
            if let Some(at) = list.iter().position(|address| !reachable(address)) {
                return wrong(&format!("{field}.{at}"), "an address of another computer, such as 203.0.113.7");
            }
        }
        if keys.len() > KEYS_MAX {
            return wrong("keys", "at most two keys: the second one is for changing from one to the other");
        }
        if keys.is_empty() && addresses.is_empty() {
            return wrong("addresses", "without a key, the addresses it is fetched from have to be named");
        }
        for (at, key) in keys.iter().enumerate() {
            let field = format!("keys.{at}.name");
            if !key_name(&key.name) {
                return wrong(&field, "a key is called like a domain in lower case, such as uflosc.example.org");
            }
            // Name servers find a key by its name alone.
            let same = |other: &TsigKey| other.name == key.name;
            if keys[..at].iter().any(same) || others.any(|other| other.keys.iter().any(same)) {
                return Err(DomainError::NameTaken(key.name.clone())).at(&field);
            }
        }
        if self.transfers.len() >= TRANSFERS_MAX && !self.transfers.contains_key(id) {
            return Err(DomainError::Size("a cloud hands zones to at most 128 others").into());
        }
        Ok(())
    }

    pub(crate) fn check_transfer_change(&self, change: &Change) -> Checked {
        match change {
            Change::TransferSet { transfer } => self.check_transfer(transfer),
            Change::TransferRemoved { id } => Ok(missing(self.transfers.get(id), "transfer", id).map(drop)?),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn who_may_fetch_a_zone_is_written_down() {
        let mut cloud = Cloud::default();
        cloud.name_servers.insert("example.org".into(), [(1, "gate".to_owned())].into());
        let key = |name: &str| TsigKey { name: name.into(), algorithm: TsigAlgorithm::Sha256, sealed: "x".into() };
        let good = Transfer {
            id: "a".into(),
            zone: "example.org".into(),
            name: "Registrar".into(),
            addresses: vec![[203, 0, 113, 7].into()],
            notify: vec![[203, 0, 113, 8].into()],
            keys: vec![key("one.example.org"), key("two")],
        };
        let wrong = |cloud: &Cloud, transfer: Transfer| {
            let misfit = cloud.look_over(&Change::TransferSet { transfer }).unwrap_err();
            (misfit.field.unwrap_or_default(), misfit.error.to_string())
        };
        let set = |transfer: &Transfer| Change::TransferSet { transfer: transfer.clone() };
        assert!(cloud.check(&set(&good)).is_ok());
        assert!(cloud.check(&set(&Transfer { addresses: vec![], ..good.clone() })).is_ok());
        assert!(cloud.check(&set(&Transfer { keys: vec![], ..good.clone() })).is_ok());
        let none = Transfer { keys: vec![], addresses: vec![], ..good.clone() };
        assert!(wrong(&cloud, none).1.contains("without a key"));
        assert_eq!(wrong(&cloud, Transfer { zone: "example.net".into(), ..good.clone() }).0, "zone");
        assert_eq!(wrong(&cloud, Transfer { name: "a\nb".into(), ..good.clone() }).0, "name");
        for address in ["0.0.0.0", "::", "127.0.0.1", "224.0.0.1", "255.255.255.255"] {
            let notify = vec![[203, 0, 113, 8].into(), address.parse().unwrap()];
            assert_eq!(wrong(&cloud, Transfer { notify, ..good.clone() }).0, "notify.1", "{address}");
        }
        for name in ["", "A", "a b", "a..b", "a\"", "a.", "a\n"] {
            assert_eq!(wrong(&cloud, Transfer { keys: vec![key(name)], ..good.clone() }).0, "keys.0.name", "{name:?}");
        }
        assert_eq!(wrong(&cloud, Transfer { keys: vec![key("a"), key("a")], ..good.clone() }).0, "keys.1.name");
        let three = vec![key("a"), key("b"), key("c")];
        assert_eq!(wrong(&cloud, Transfer { keys: three, ..good.clone() }).0, "keys");
        cloud.apply(set(&good));
        // Every one has keys of its own.
        let other = Transfer { id: "b".into(), name: "Other".into(), ..good.clone() };
        assert_eq!(wrong(&cloud, other.clone()).0, "keys.0.name");
        assert_eq!(wrong(&cloud, Transfer { name: "Registrar".into(), ..other }).0, "name");
        assert_eq!(cloud.transfers_of("example.org").count(), 1);
        cloud.apply(Change::TransferRemoved { id: "a".into() });
        assert!(cloud.check(&Change::TransferRemoved { id: "a".into() }).is_err());
    }
}
