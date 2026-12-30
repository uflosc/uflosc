// SPDX-License-Identifier: AGPL-3.0-or-later
//! What keeps the machines of the hypervisor running while the agent comes and goes. **This is the only file that knows
//! systemd**; for another init system, write another [`Units`]. What the units do, the NixOS module says
//! (`nix/hypervisor.nix`): a machine's runs `uflosc-host vm run <id>`, a network's `uflosc-host net run <key>`.

use std::{collections::BTreeSet, process::Command};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};

/// Starts and stops the machine with this id, as a process of its own.
pub trait Units: std::fmt::Debug + Send + Sync {
    /// Starts it and waits until it answers.
    fn start(&self, id: &str) -> Result<()>;
    /// Starts it without waiting: while the host itself is starting.
    fn start_soon(&self, id: &str) -> Result<()>;
    /// Shuts it down and waits until it is off.
    fn stop(&self, id: &str) -> Result<()>;
    /// The ids of the machines that run.
    fn running(&self) -> Result<BTreeSet<String>>;
    /// Starts the network with this key, or starts it anew: machines on it stay on it.
    fn serve(&self, key: &str) -> Result<()>;
    /// Stops a network.
    fn unserve(&self, key: &str) -> Result<()>;
    /// Makes the link to other hosts as its orders say now.
    fn link(&self) -> Result<()>;
    /// Takes up the web addresses of the link's orders; without `any` there are none, and nobody listens for them.
    fn ways(&self, any: bool) -> Result<()>;
    /// Makes sure that somebody listens at the ports of the link's orders, and follows them; without `any` nobody does.
    fn ports(&self, any: bool) -> Result<()>;
    /// Takes up the zones of DNS of the link's orders; without `any` nobody answers.
    fn dns(&self, any: bool) -> Result<()>;
    /// Makes the firewall take up the rules as they are written down now.
    fn rules(&self) -> Result<()>;
    /// The keys of the networks that run.
    fn served(&self) -> Result<BTreeSet<String>>;
}

/// systemd, with the template units `uflosc-vm@.service` and `uflosc-net@.service`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Systemd;

const VM: &str = "uflosc-vm@";
const NET: &str = "uflosc-net@";
const LINK: &str = "uflosc-link.service";
const WAYS: &str = "uflosc-ways.service";
const PORTS: &str = "uflosc-ports.service";
const DNS: &str = "uflosc-dns.service";
const GUARD: &str = "uflosc-guard.service";
const SUFFIX: &str = ".service";

fn systemctl(arguments: &[&str]) -> Result<String> {
    let output = Command::new("systemctl").args(arguments).output().context("there is no systemd here")?;
    if !output.status.success() {
        bail!("systemd: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The ids in the answer of `systemctl list-units --plain --no-legend`: the first word of a line is the unit.
fn ids(list: &str, prefix: &str) -> BTreeSet<String> {
    let units = list.lines().filter_map(|line| line.split_whitespace().next());
    units.filter_map(|unit| Some(unit.strip_prefix(prefix)?.strip_suffix(SUFFIX)?.to_owned())).collect()
}

/// The ids of the units of a template that are not off.
fn active(prefix: &str) -> Result<BTreeSet<String>> {
    let states = "--state=active,activating,deactivating,reloading";
    let list = systemctl(&["list-units", "--plain", "--no-legend", "--full", states, &format!("{prefix}*")])?;
    Ok(ids(&list, prefix))
}

impl Units for Systemd {
    fn start(&self, id: &str) -> Result<()> {
        systemctl(&["start", &format!("{VM}{id}{SUFFIX}")]).map(drop)
    }

    fn start_soon(&self, id: &str) -> Result<()> {
        systemctl(&["start", "--no-block", &format!("{VM}{id}{SUFFIX}")]).map(drop)
    }

    fn stop(&self, id: &str) -> Result<()> {
        systemctl(&["stop", &format!("{VM}{id}{SUFFIX}")]).map(drop)
    }

    fn running(&self) -> Result<BTreeSet<String>> {
        active(VM)
    }

    fn serve(&self, key: &str) -> Result<()> {
        systemctl(&["restart", &format!("{NET}{key}{SUFFIX}")]).map(drop)
    }

    fn unserve(&self, key: &str) -> Result<()> {
        systemctl(&["stop", &format!("{NET}{key}{SUFFIX}")]).map(drop)
    }

    fn link(&self) -> Result<()> {
        systemctl(&["restart", LINK]).map(drop)
    }

    fn ways(&self, any: bool) -> Result<()> {
        systemctl(&[if any { "reload-or-restart" } else { "stop" }, WAYS]).map(drop)
    }

    fn ports(&self, any: bool) -> Result<()> {
        // It reads the orders itself: a new port is no reason to end the connections of the others.
        systemctl(&[if any { "start" } else { "stop" }, PORTS]).map(drop)
    }

    fn dns(&self, any: bool) -> Result<()> {
        systemctl(&[if any { "restart" } else { "stop" }, DNS]).map(drop)
    }

    fn rules(&self) -> Result<()> {
        systemctl(&["reload-or-restart", GUARD]).map(drop)
    }

    fn served(&self) -> Result<BTreeSet<String>> {
        active(NET)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_read_from_the_list() {
        let list = "uflosc-vm@0a1b.service loaded active running A virtual machine\nother.service loaded active\n";
        assert_eq!(ids(list, VM), BTreeSet::from(["0a1b".to_owned()]));
        assert!(ids("", VM).is_empty() && ids(list, NET).is_empty());
    }
}
