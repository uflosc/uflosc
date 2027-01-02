// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the agent needs of whatever runs the machines of its host. [`crate::book`] uses this and nothing else, so it
//! does not matter to it whether that is omaflake or uflosc itself.

use std::{collections::BTreeMap, path::PathBuf};

use kernoid_runtime::error::Result;

use uflosc_protocol::{Certificate, CopyState, LinkOrders, PortProblem, Recipe, Rules, Wanted, WayProblem};

use crate::{
    book::Doing,
    dns::Secret,
    hypervisor::Hypervisor,
    link::{Gateway, Link},
    omaflake::Omaflake,
};

/// A virtual machine on the host, whoever made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vm {
    /// Its name.
    pub name: String,
    /// What it stays, whatever it is called.
    pub identity: String,
    /// Whether it runs.
    pub running: bool,
    /// Whether its console can be opened.
    pub console: bool,
}

/// What a driver can do. It knows how; which machines the agent may touch, [`crate::book`] says. Everything blocks.
pub trait Machines {
    /// What it is, with its version, for people.
    fn describe(&self) -> String;
    /// Every machine it knows.
    fn vms(&self) -> Result<Vec<Vm>>;
    /// What machines can be made from here.
    fn recipes(&self) -> Result<Vec<Recipe>>;
    /// Makes a machine, switched off; `say` hears how far that is.
    fn create(&self, wanted: &Wanted, say: &dyn Fn(Doing)) -> Result<Vm>;
    /// Gives a machine that is off the size it should have. A disk only grows.
    fn resize(&self, vm: &Vm, wanted: &Wanted) -> Result<()>;
    /// Starts a machine.
    fn start(&self, vm: &Vm) -> Result<()>;
    /// Shuts a machine down.
    fn stop(&self, vm: &Vm) -> Result<()>;
    /// The public key of the host's link to others; none: it has no link.
    fn link_key(&self) -> Option<String> {
        None
    }
    /// The web addresses that lead through this host and have no certificate.
    fn ways(&self) -> Vec<WayProblem> {
        Vec::new()
    }
    /// The certificates the host has for the web addresses that lead through it. It asks its own web server.
    fn certificates(&self) -> Vec<Certificate> {
        Vec::new()
    }
    /// The ports of the host that lead to machines and that it cannot listen at.
    fn ports(&self) -> Vec<PortProblem> {
        Vec::new()
    }
    /// The zones of DNS the host answers for with signatures.
    fn zones(&self) -> Vec<String> {
        Vec::new()
    }
    /// Where the disks of its machines are; none: it has none.
    fn disks(&self) -> Option<PathBuf> {
        None
    }
    /// Whether the host has a place for secrets that only the service they are for can read.
    fn takes_secrets(&self) -> bool {
        false
    }
    /// Keeps the keys for fetching zones, and no others. Before [`Machines::link`], whose orders name them.
    fn secrets(&self, _keys: &[Secret]) -> Result<()> {
        Ok(())
    }
    /// The serial numbers of the zones the host answers for.
    fn serials(&self) -> BTreeMap<String, u32> {
        BTreeMap::new()
    }
    /// How the host is doing with the zones it fetches from elsewhere; none: it cannot.
    fn copies(&self) -> Option<Vec<CopyState>> {
        None
    }
    /// Links the host to the others as the cloud says. Called with every report: only what is new is to be done.
    fn link(&self, _orders: &LinkOrders) -> Result<()> {
        Ok(())
    }
    /// Enforces the rules of the cloud. `machines` are those of the plan that are here: what they are to the driver, by
    /// their ids in the cloud. Called with every report: only what is new is to be done.
    fn rules(&self, _orders: &Rules, _machines: BTreeMap<String, String>) -> Result<()> {
        Ok(())
    }
    /// The rules in force; none: it enforces none.
    fn ruled(&self) -> Option<Rules> {
        None
    }
}

/// What runs the machines of this host.
#[derive(Debug, Clone)]
pub enum Driver {
    /// omaflake, on a computer that also does other things.
    Omaflake(Omaflake),
    /// uflosc itself, with QEMU and KVM.
    Hypervisor(Hypervisor),
    /// Nothing: the host only connects others.
    Gateway(Gateway),
}

impl Driver {
    /// What it is called in a sentence.
    pub fn name(&self) -> &'static str {
        match self {
            Driver::Omaflake(_) => "omaflake",
            Driver::Hypervisor(_) => "the hypervisor",
            Driver::Gateway(_) => "the gateway",
        }
    }

    /// The host's link to the others, if it can have one.
    pub fn link(&self) -> Option<&Link> {
        match self {
            Driver::Omaflake(_) => None,
            Driver::Hypervisor(hypervisor) => Some(&hypervisor.link),
            Driver::Gateway(gateway) => Some(&gateway.link),
        }
    }

    /// Whether the consoles of its machines can be opened at all.
    pub fn consoles(&self) -> bool {
        matches!(self, Driver::Hypervisor(_))
    }

    /// Where the console of a machine is, by what it is to the driver.
    pub fn console(&self, identity: &str) -> Option<PathBuf> {
        match self {
            Driver::Hypervisor(hypervisor) => hypervisor.console(identity),
            Driver::Omaflake(_) | Driver::Gateway(_) => None,
        }
    }

    /// Makes sure it is there and can run machines.
    pub fn connect(&self) -> Result<Box<dyn Machines>> {
        match self {
            Driver::Omaflake(omaflake) => Ok(Box::new(omaflake.connect()?)),
            Driver::Hypervisor(hypervisor) => Ok(Box::new(hypervisor.connect()?)),
            Driver::Gateway(gateway) => Ok(Box::new(gateway.clone())),
        }
    }
}

impl From<Omaflake> for Driver {
    fn from(omaflake: Omaflake) -> Self {
        Driver::Omaflake(omaflake)
    }
}

impl From<Hypervisor> for Driver {
    fn from(hypervisor: Hypervisor) -> Self {
        Driver::Hypervisor(hypervisor)
    }
}

impl From<Gateway> for Driver {
    fn from(gateway: Gateway) -> Self {
        Driver::Gateway(gateway)
    }
}
