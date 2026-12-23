// SPDX-License-Identifier: AGPL-3.0-or-later
//! A private IPv4 network. IPv6 inside the cloud: OPEN.

use std::{fmt, net::Ipv4Addr, str::FromStr};

use serde::{Deserialize, Deserializer, Serialize, Serializer, de};

use crate::DomainError;

/// A private IPv4 network (RFC 1918) from /16 to /29, written `10.10.0.0/24`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct Cidr {
    base: u32,
    length: u8,
}

impl Cidr {
    fn last(&self) -> u32 {
        self.base | (u32::MAX >> self.length)
    }

    /// Whether two networks have addresses in common.
    pub fn overlaps(&self, other: &Cidr) -> bool {
        self.base <= other.last() && other.base <= self.last()
    }

    /// Whether it has addresses in common with the network of `length` that `address` is in.
    pub fn touches(&self, address: Ipv4Addr, length: u8) -> bool {
        let rest = u32::MAX.checked_shr(length.into()).unwrap_or(0);
        let base = u32::from(address) & !rest;
        self.base <= (base | rest) && base <= self.last()
    }

    /// The address of the network itself.
    pub fn base(&self) -> Ipv4Addr {
        Ipv4Addr::from(self.base)
    }

    /// How many bits all its addresses share.
    pub fn length(&self) -> u8 {
        self.length
    }

    /// The same as a mask, such as `255.255.255.0`.
    pub fn mask(&self) -> Ipv4Addr {
        Ipv4Addr::from(!(u32::MAX >> self.length))
    }

    /// The first address: the network's own, for its gateway and names.
    pub fn gateway(&self) -> Ipv4Addr {
        Ipv4Addr::from(self.base + 1)
    }

    /// The addresses machines may have: all but the network's, the gateway's and the broadcast address.
    pub fn hosts(&self) -> impl Iterator<Item = Ipv4Addr> {
        (self.base + 2..self.last()).map(Ipv4Addr::from)
    }

    /// Whether a machine may have this address.
    pub fn usable(&self, address: Ipv4Addr) -> bool {
        (self.base + 2..self.last()).contains(&u32::from(address))
    }
}

impl fmt::Display for Cidr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{}/{}", Ipv4Addr::from(self.base), self.length)
    }
}

impl FromStr for Cidr {
    type Err = DomainError;

    fn from_str(text: &str) -> Result<Self, DomainError> {
        let parse = || {
            let (address, length) = text.split_once('/')?;
            let address: Ipv4Addr = address.parse().ok()?;
            let length: u8 = length.parse().ok()?;
            let cidr = Cidr { base: address.into(), length };
            let whole = (16..=29).contains(&length) && cidr.base & (u32::MAX >> length) == 0;
            (whole && address.is_private() && Ipv4Addr::from(cidr.last()).is_private()).then_some(cidr)
        };
        parse().ok_or_else(|| DomainError::Cidr(text.to_owned()))
    }
}

impl Serialize for Cidr {
    fn serialize<S: Serializer>(&self, serializer: S) -> Result<S::Ok, S::Error> {
        serializer.collect_str(self)
    }
}

impl<'de> Deserialize<'de> for Cidr {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        String::deserialize(deserializer)?.parse().map_err(de::Error::custom)
    }
}
