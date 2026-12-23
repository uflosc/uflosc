// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the agent needs of whatever runs the machines of its host. [`crate::book`] uses this and nothing else, so it
//! does not matter to it whether that is omaflake or uflosc itself.

use uflosc_protocol::{Recipe, Wanted};

use crate::{book::Doing, hypervisor::Hypervisor, omaflake::Omaflake};

/// A virtual machine on the host, whoever made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vm {
    /// Its name.
    pub name: String,
    /// What it stays, whatever it is called.
    pub identity: String,
    /// Whether it runs.
    pub running: bool,
}

/// What a driver can do. It knows how; which machines the agent may touch, [`crate::book`] says. Everything blocks.
pub trait Machines {
    /// What it is, with its version, for people.
    fn describe(&self) -> String;
    /// Every machine it knows.
    fn vms(&self) -> anyhow::Result<Vec<Vm>>;
    /// What machines can be made from here.
    fn recipes(&self) -> anyhow::Result<Vec<Recipe>>;
    /// Makes a machine, switched off; `say` hears how far that is.
    fn create(&self, wanted: &Wanted, say: &dyn Fn(Doing)) -> anyhow::Result<Vm>;
    /// Gives a machine that is off the size it should have. A disk only grows.
    fn resize(&self, vm: &Vm, wanted: &Wanted) -> anyhow::Result<()>;
    /// Starts a machine.
    fn start(&self, vm: &Vm) -> anyhow::Result<()>;
    /// Shuts a machine down.
    fn stop(&self, vm: &Vm) -> anyhow::Result<()>;
}

/// What runs the machines of this host.
#[derive(Debug, Clone)]
pub enum Driver {
    /// omaflake, on a computer that also does other things.
    Omaflake(Omaflake),
    /// uflosc itself, with QEMU and KVM.
    Hypervisor(Hypervisor),
}

impl Driver {
    /// What it is called in a sentence.
    pub fn name(&self) -> &'static str {
        match self {
            Driver::Omaflake(_) => "omaflake",
            Driver::Hypervisor(_) => "the hypervisor",
        }
    }

    /// Makes sure it is there and can run machines.
    pub fn connect(&self) -> anyhow::Result<Box<dyn Machines>> {
        match self {
            Driver::Omaflake(omaflake) => Ok(Box::new(omaflake.connect()?)),
            Driver::Hypervisor(hypervisor) => Ok(Box::new(hypervisor.connect()?)),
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
