// SPDX-License-Identifier: AGPL-3.0-or-later
//! The way in for devices of people: what the host they link themselves to is told, and the one the management layer runs on.
//! Devices are peers of a link and nobody trusts them: they get to the name server and the designer, and where a rule says so.

use std::net::Ipv4Addr;

use uflosc_core::{DEVICES, Device, Side, VPN_DESIGNER, VPN_NAMES, Vm, Vpn, challenge, within};
use uflosc_protocol::{Attached, Designer, Devices, Placed, Zone};

use crate::{Actor, Addresses, AppError, Change, Result, Workspace, now_ms};

/// Why there is no way in.
pub(crate) const NO_LOGIN: &str =
    "devices get to the designer only with a login: without one, each of them could change everything (docs/server.md)";

/// What the network of the devices is called where machines have theirs. Nothing in the plan has such an id.
const NETWORK: &str = "devices";

/// How a device links itself: what its configuration has besides the key only it knows.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct WayIn {
    /// The public key of the host it goes to.
    pub key: String,
    /// Where that is, with the port.
    pub endpoint: String,
    /// What goes into the link: the name server, the designer, and what rules let the device reach.
    pub routes: Vec<String>,
}

/// A device that was put out, and may still get in for a moment.
#[derive(Debug)]
pub(crate) struct PutOut {
    name: String,
    host: String,
    /// Whether the host has orders without it. With its next report it has taken them up.
    told: bool,
}

/// What is still missing for devices to get in.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Lacks {
    /// The management layer has no login.
    Login,
    /// The management layer runs on no host of the cloud, or that has no link.
    Home,
    /// The host they go to has no link yet, or nobody knows where it is.
    Link,
    /// Its agent is older than devices, or was not heard of yet.
    Agent,
}

impl Workspace {
    /// Makes a device with the public half of its key, or calls one something else: key and address stay then.
    pub fn set_device(&mut self, actor: &Actor, id: &str, name: &str, key: Option<&str>) -> Result<Device> {
        let name = name.trim().to_owned();
        let device = match (self.cloud.devices.get(id), key) {
            (Some(before), None) => Device { name, ..before.clone() },
            (None, Some(key)) => {
                Device { id: id.to_owned(), name, key: key.trim().to_owned(), address: self.cloud.free_device()? }
            }
            (Some(_), Some(_)) => return Err(AppError::Conflict("another key is another device: make a new one")),
            (None, None) => return Err(uflosc_core::DomainError::Missing("device", id.to_owned()).into()),
        };
        self.change(actor, Change::DeviceSet { device: device.clone() })?;
        Ok(device)
    }

    /// Notes the devices a change puts out. Before it is applied.
    pub(crate) fn put_out(&mut self, change: &Change) {
        match change {
            Change::DeviceRemoved { id } => {
                let (Some(vpn), Some(device)) = (&self.cloud.vpn, self.cloud.devices.get(id)) else { return };
                self.put_out.push(PutOut { name: device.name.clone(), host: vpn.host.clone(), told: false });
            }
            Change::Many { changes } => changes.iter().for_each(|change| self.put_out(change)),
            _ => {}
        }
    }

    /// A host reports: what it was told the last time it has done, if nothing is wrong there, and now it is told the rest.
    pub(crate) fn let_go(&mut self, host: &str, well: bool) {
        self.put_out.retain(|one| one.host != host || !one.told || !well);
        self.put_out.iter_mut().filter(|one| one.host == host).for_each(|one| one.told = true);
    }

    /// The devices that were put out, as they were called, which their host did not say it has let go of yet. Without that it
    /// may still let them in: while nobody hears from it.
    pub fn still_in(&self) -> impl Iterator<Item = &str> {
        self.put_out.iter().map(|one| one.name.as_str())
    }

    /// Whether the agent of a host keeps devices to what they may.
    pub(crate) fn takes_devices(&self, host: &str) -> bool {
        self.hosts.get(host).is_some_and(|said| said.facts.takes_devices)
    }

    /// What keeps devices from getting in.
    pub fn entry_lacks(&self, vpn: &Vpn) -> Option<Lacks> {
        let linked = |id: &str| {
            let link = self.cloud.hosts.get(id)?.link.as_ref()?;
            link.key.as_ref().map(drop)
        };
        if self.designer.is_none() {
            return Some(Lacks::Login);
        }
        if self.cloud.home.as_deref().and_then(linked).is_none() {
            return Some(Lacks::Home);
        }
        if linked(&vpn.host).is_none() || self.cloud.hosts.get(&vpn.host).and_then(|at| self.endpoint(at)).is_none() {
            return Some(Lacks::Link);
        }
        (!self.takes_devices(&vpn.host)).then_some(Lacks::Agent)
    }

    /// How a device links itself; none: there is no way in, or not yet.
    pub fn device_entry(&self, device: &Device) -> Option<WayIn> {
        let host = self.cloud.hosts.get(&self.cloud.vpn.as_ref()?.host)?;
        let mut routes = vec![format!("{VPN_NAMES}/32"), format!("{VPN_DESIGNER}/32")];
        routes.extend(self.cloud.device_routes(&device.id));
        Some(WayIn { key: host.link.as_ref()?.key.clone()?, endpoint: self.endpoint(host)?, routes })
    }

    /// The addresses others reach through this host besides its own and those of its machines.
    pub(crate) fn behind(&self, host: &str) -> Vec<Ipv4Addr> {
        let Some(vpn) = &self.cloud.vpn else { return Vec::new() };
        let mut behind = Vec::new();
        if self.cloud.home.as_deref() == Some(host) {
            behind.push(VPN_DESIGNER);
        }
        if vpn.host == host {
            behind.extend(self.cloud.devices.values().map(|device| device.address));
        }
        behind
    }

    /// What devices find at a host, if it is the one they go to.
    pub(crate) fn devices_at(&self, host: &str) -> Option<Devices> {
        let vpn = self.cloud.vpn.as_ref().filter(|vpn| vpn.host == host && self.takes_devices(host))?;
        let (_, zone) = self.cloud.zone_of(&vpn.name)?;
        let Addresses { ipv4: Some(address), .. } = self.located(self.cloud.hosts.get(host)?) else { return None };
        let mut content = self.content(zone);
        content.ways.push((vpn.name.clone(), VPN_DESIGNER.into()));
        let version = format!("{zone} for devices");
        let signed = self.zones.signed_as(&version, &self.keys().seed()[..], zone, content, now_ms() / 1000, None);
        let zone = Zone { name: zone.to_owned(), address, ipv6: None, records: vec![], signed, transfers: vec![] };
        Some(Devices { names: VPN_NAMES, zone })
    }

    /// The designer, for the host the management layer runs on. Without a login there is none.
    pub(crate) fn designer_at(&self, host: &str) -> Option<Designer> {
        let (vpn, to) = (self.cloud.vpn.as_ref()?, self.designer?);
        let here = self.cloud.home.as_deref() == Some(host);
        here.then(|| Designer { name: vpn.name.clone(), address: VPN_DESIGNER, to })
    }

    /// What the designer's name has to say in a zone for its certificate. Only the host it is on is asked, and whatever that
    /// says gets to this one name.
    pub(crate) fn challenged(&self, zone: &str) -> Option<(String, uflosc_core::RecordData)> {
        let vpn = self.cloud.vpn.as_ref().filter(|vpn| within(&vpn.name, zone))?;
        let text = self.hosts.get(self.cloud.home.as_ref()?)?.challenge.clone()?;
        // A SHA-256 in base64url (RFC 8555, 8.4).
        let known = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
        let whole = text.len() == 43 && text.bytes().all(known);
        whole.then(|| (challenge(&vpn.name), uflosc_core::RecordData::Txt { text }))
    }

    /// Whether some rule lets a device reach this machine.
    pub(crate) fn reaches(&self, device: &Device, vm: &Vm) -> bool {
        let first = vm.interfaces.first().map(|at| at.network.as_str());
        let from = |side: &Side| matches!(side, Side::Device { id } if *id == device.id);
        self.cloud.rules.values().filter(|rule| from(&rule.from)).any(|rule| match &rule.to {
            Side::Vm { id } => *id == vm.id,
            Side::Network { id } => first == Some(id),
            Side::Device { .. } => false,
        })
    }

    /// The devices rules mean, for a host that has a way to them: like machines that link themselves.
    pub(crate) fn placed_devices(&self, host: &str) -> Vec<Placed> {
        let Some(vpn) = &self.cloud.vpn else { return Vec::new() };
        let linked_here = vpn.host == host;
        let reached =
            || self.cloud.peers(host).iter().any(|peer| peer.reaches.iter().any(|there| there.id == vpn.host));
        if !linked_here && !reached() {
            return Vec::new();
        }
        let ruled = |device: &&Device| {
            let named = |side: &Side| matches!(side, Side::Device { id } if *id == device.id);
            self.cloud.rules.values().any(|rule| named(&rule.from))
        };
        let placed = |device: &Device| Placed {
            id: device.id.clone(),
            name: device.name.clone(),
            networks: vec![Attached {
                id: NETWORK.into(),
                name: NETWORK.into(),
                cidr: DEVICES.into(),
                address: device.address,
            }],
            linked_here,
        };
        self.cloud.devices.values().filter(ruled).map(placed).collect()
    }
}
