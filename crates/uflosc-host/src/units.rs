// SPDX-License-Identifier: AGPL-3.0-or-later
//! What keeps the machines of the hypervisor running while the agent comes and goes. **This is the only file that knows
//! systemd**; for another init system, write another [`Units`]. What a machine's unit does, the NixOS module says
//! (`nix/hypervisor.nix`): it runs `uflosc-host vm run <id>`.

use std::{collections::BTreeSet, process::Command};

use anyhow::{Context, bail};

/// Starts and stops the machine with this id, as a process of its own.
pub trait Units: std::fmt::Debug + Send + Sync {
    /// Starts it and waits until it answers.
    fn start(&self, id: &str) -> anyhow::Result<()>;
    /// Starts it without waiting: while the host itself is starting.
    fn start_soon(&self, id: &str) -> anyhow::Result<()>;
    /// Shuts it down and waits until it is off.
    fn stop(&self, id: &str) -> anyhow::Result<()>;
    /// The ids of the machines that run.
    fn running(&self) -> anyhow::Result<BTreeSet<String>>;
}

/// systemd, with the template unit `uflosc-vm@.service`.
#[derive(Debug, Clone, Copy, Default)]
pub struct Systemd;

const PREFIX: &str = "uflosc-vm@";
const SUFFIX: &str = ".service";

fn systemctl(arguments: &[&str]) -> anyhow::Result<String> {
    let output = Command::new("systemctl").args(arguments).output().context("there is no systemd here")?;
    if !output.status.success() {
        bail!("systemd: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The ids in the answer of `systemctl list-units --plain --no-legend`: the first word of a line is the unit.
fn ids(list: &str) -> BTreeSet<String> {
    let units = list.lines().filter_map(|line| line.split_whitespace().next());
    units.filter_map(|unit| Some(unit.strip_prefix(PREFIX)?.strip_suffix(SUFFIX)?.to_owned())).collect()
}

impl Units for Systemd {
    fn start(&self, id: &str) -> anyhow::Result<()> {
        systemctl(&["start", &format!("{PREFIX}{id}{SUFFIX}")]).map(drop)
    }

    fn start_soon(&self, id: &str) -> anyhow::Result<()> {
        systemctl(&["start", "--no-block", &format!("{PREFIX}{id}{SUFFIX}")]).map(drop)
    }

    fn stop(&self, id: &str) -> anyhow::Result<()> {
        systemctl(&["stop", &format!("{PREFIX}{id}{SUFFIX}")]).map(drop)
    }

    fn running(&self) -> anyhow::Result<BTreeSet<String>> {
        let states = "--state=active,activating,deactivating,reloading";
        Ok(ids(&systemctl(&["list-units", "--plain", "--no-legend", "--full", states, "uflosc-vm@*"])?))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn units_are_read_from_the_list() {
        let list = "uflosc-vm@0a1b.service loaded active running A virtual machine\nother.service loaded active\n";
        assert_eq!(ids(list), BTreeSet::from(["0a1b".to_owned()]));
        assert!(ids("").is_empty());
    }
}
