// SPDX-License-Identifier: AGPL-3.0-or-later
//! What machines reach outside the cloud. Each network says it for the way through it; [`Cloud::leaves`] says what follows
//! for a machine.

use std::net::{Ipv4Addr, Ipv6Addr};

use serde::{Deserialize, Serialize};

use crate::{Cloud, Driver, Probe, Result, Vm, Why, links, missing};

/// What the machines of a network reach outside the cloud.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Outside {
    /// Everything, also the network their host is in. What a network from before this could be chosen has.
    #[default]
    All,
    /// Only what everybody on the internet reaches: no private addresses.
    Internet,
    /// Nothing.
    Nothing,
}

/// The addresses that are not on the internet, with the length of their networks: those the registry of IANA for special
/// purposes does not call globally reachable, and all for groups.
pub const INSIDE: [(Ipv4Addr, u8); 14] = [
    (Ipv4Addr::new(0, 0, 0, 0), 8),
    (Ipv4Addr::new(10, 0, 0, 0), 8),
    (Ipv4Addr::new(100, 64, 0, 0), 10),
    (Ipv4Addr::new(127, 0, 0, 0), 8),
    (Ipv4Addr::new(169, 254, 0, 0), 16),
    (Ipv4Addr::new(172, 16, 0, 0), 12),
    (Ipv4Addr::new(192, 0, 0, 0), 24),
    (Ipv4Addr::new(192, 0, 2, 0), 24),
    (Ipv4Addr::new(192, 168, 0, 0), 16),
    (Ipv4Addr::new(198, 18, 0, 0), 15),
    (Ipv4Addr::new(198, 51, 100, 0), 24),
    (Ipv4Addr::new(203, 0, 113, 0), 24),
    (Ipv4Addr::new(224, 0, 0, 0), 4),
    (Ipv4Addr::new(240, 0, 0, 0), 4),
];

/// Whether an address is one of the internet.
pub fn on_the_internet(address: Ipv4Addr) -> bool {
    !INSIDE.iter().any(|(base, length)| (address.to_bits() ^ base.to_bits()) >> (32 - length) == 0)
}

/// The same for IPv6: one that is given out, and not for examples, tunnels or protocols.
pub fn on_the_internet_v6(address: Ipv6Addr) -> bool {
    let inside = |base: u16, next: u16, length: u32| {
        let base = Ipv6Addr::new(base, next, 0, 0, 0, 0, 0, 0);
        (address.to_bits() ^ base.to_bits()) >> (128 - length) == 0
    };
    inside(0x2000, 0, 3)
        && !inside(0x2001, 0, 23)
        && !inside(0x2001, 0xdb8, 32)
        && !inside(0x2002, 0, 16)
        && !inside(0x3fff, 0, 20)
}

impl Cloud {
    /// The network whose [`Outside`] counts for a machine: its first, the way it leaves by. None: nobody asks, because it
    /// is in no network, or because it leaves through a computer whose network is not uflosc's.
    pub fn way_out(&self, vm: &Vm) -> Option<&crate::Network> {
        let host = vm.host.as_ref().and_then(|host| self.hosts.get(host));
        if host.is_some_and(|host| host.driver != Driver::Hypervisor) {
            return None;
        }
        self.networks.get(&vm.interfaces.first()?.network)
    }

    /// Whether the plan lets a machine begin to talk to an address outside the cloud. For that of a machine it is
    /// [`Cloud::may`] that answers.
    pub fn leaves(&self, from: &str, to: Ipv4Addr, probe: Probe) -> Result<Why> {
        let vm = missing(self.vms.get(from), "machine", from)?;
        if let Some(other) = self.vms.values().find(|vm| vm.interfaces.iter().any(|at| at.address == to)) {
            return self.may(from, &other.id, probe);
        }
        if links().touches(to, 32) || self.networks.values().any(|network| network.cidr.touches(to, 32)) {
            return Ok(Why::NoRule);
        }
        let Some(network) = self.way_out(vm) else { return Ok(Why::Outside { id: None }) };
        let goes = match network.outside {
            Outside::All => true,
            Outside::Internet => on_the_internet(to),
            Outside::Nothing => false,
        };
        let id = network.id.clone();
        Ok(if goes { Why::Outside { id: Some(id) } } else { Why::NotOutside { id } })
    }
}
