// SPDX-License-Identifier: AGPL-3.0-or-later
//! What keeps the machines of the hypervisor running while the agent comes and goes. **This is the only file that knows
//! systemd**; for another init system, write another [`Units`]. What the units do, the NixOS module says
//! (`nix/hypervisor.nix`): a machine's runs `uflosc-host vm run <id>`, a network's `uflosc-host net run <key>`.

use std::{
    collections::BTreeSet,
    fs,
    io::{ErrorKind, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::Command,
    time::SystemTime,
};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};

/// Starts and stops the machine with this id, as a process of its own.
pub trait Units: std::fmt::Debug + Send + Sync {
    /// Starts it and waits until it answers. If it does not, the error says what QEMU said.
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
    /// Takes up the names for devices of the link's orders; without `any` nobody answers them.
    fn names(&self, any: bool) -> Result<()>;
    /// Sees to a certificate for the designer of the link's orders, without waiting for it.
    fn certificate(&self) -> Result<()>;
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
const NAMES: &str = "uflosc-names.service";
const CERTIFICATE: &str = "uflosc-certificate.service";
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

/// Where the units of the machines have their folders while they run.
const RUN: &str = "/run/uflosc-vm";
/// In the folder of a machine: it did start.
const STARTED: &str = "started";
/// Who wrote a line in the journal: systemd takes the name of the program it started, QEMU's errors included.
const SELF: &str = "uflosc-host";
const CONSOLE: &str = "uflosc-console";

/// The journal, for the serial line of a machine, under a name of its own: whatever a machine writes there, nobody takes
/// it for what QEMU or this program says (sd_journal_stream_fd(3)).
pub fn console() -> Result<UnixStream> {
    let mut stream = UnixStream::connect("/run/systemd/journal/stdout").context("the journal")?;
    // The unit, which only root may say; the priority; no priorities in the lines; to nowhere else.
    stream.write_all(format!("{CONSOLE}\n\n6\n0\n0\n0\n0\n").as_bytes())?;
    Ok(stream)
}

/// Where [`keep_reason`] leaves why a machine did not start: beside its folder, which goes with the unit.
fn reason_file(id: &str) -> Result<PathBuf> {
    if id.is_empty() || !id.bytes().all(|b| b.is_ascii_hexdigit()) {
        bail!("{id:?} is not the id of a machine");
    }
    Ok(Path::new(RUN).join(format!("{id}.reason")))
}

/// What the file says, unless it is from an earlier start.
fn written_since(file: &Path, began: SystemTime) -> Option<String> {
    if fs::metadata(file).ok()?.modified().ok()? < began {
        return None;
    }
    Some(fs::read_to_string(file).ok()?.trim().to_owned()).filter(|reason| !reason.is_empty())
}

/// Why a machine did not start, in what QEMU and this program wrote: the last line of QEMU, or else of this program.
fn reason(said: &str) -> Option<String> {
    let of_qemu = |line: &str| {
        let (program, said) = line.trim_start_matches('.').split_once(": ")?;
        // It is ended after it failed, and says so too.
        let other =
            said.starts_with("warning: ") || said.starts_with("info: ") || said.starts_with("terminating on signal");
        (program.starts_with("qemu-system-") && !program.contains(' ') && !other).then(|| format!("QEMU: {said}"))
    };
    let lines = || said.lines().rev().map(str::trim);
    lines().find_map(of_qemu).or_else(|| lines().find_map(|line| line.strip_prefix("Error: ").map(str::to_owned)))
}

/// Writes down that the machine with this folder did start.
pub fn started(run: &Path) -> Result<()> {
    fs::write(run.join(STARTED), "").context("the folder of the machine")
}

/// Removes why a machine did not start the last time. As root.
pub fn forget_reason(id: &str) -> Result<()> {
    match fs::remove_file(reason_file(id)?) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error.into()),
        _ => Ok(()),
    }
}

/// Leaves for the agent, which may not read the journal, why a machine did not start. Its unit does this last, as root.
pub fn keep_reason(id: &str) -> Result<()> {
    let file = reason_file(id)?;
    if Path::new(RUN).join(id).join(STARTED).exists() {
        return Ok(());
    }
    let this = std::env::var("INVOCATION_ID").context("this is for the unit of a machine")?;
    // What was written a moment ago may still be on its way.
    let _ = Command::new("journalctl").arg("--sync").status();
    let output = Command::new("journalctl")
        .args(["--quiet", "--no-pager", "--output=cat", "--lines=1000"])
        .args([format!("_SYSTEMD_INVOCATION_ID={this}"), format!("SYSLOG_IDENTIFIER={SELF}")])
        .output()
        .context("journalctl")?;
    let reason = reason(&String::from_utf8_lossy(&output.stdout)).unwrap_or_default();
    fs::write(&file, reason)?;
    Ok(fs::set_permissions(&file, fs::Permissions::from_mode(0o644))?)
}

impl Units for Systemd {
    fn start(&self, id: &str) -> Result<()> {
        let file = reason_file(id)?;
        let began = SystemTime::now();
        let Err(error) = systemctl(&["start", &format!("{VM}{id}{SUFFIX}")]) else { return Ok(()) };
        // systemd only says that it did not work, and where to read on.
        match written_since(&file, began) {
            Some(reason) => bail!("{reason}"),
            None => Err(error),
        }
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

    fn names(&self, any: bool) -> Result<()> {
        systemctl(&[if any { "restart" } else { "stop" }, NAMES]).map(drop)
    }

    fn certificate(&self) -> Result<()> {
        systemctl(&["restart", "--no-block", CERTIFICATE]).map(drop)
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

    #[test]
    fn why_a_machine_did_not_start_is_what_qemu_said_last() {
        let said = |journal: &str| reason(journal).unwrap_or_default();
        let parameter = "qemu-system-x86_64: -name id: Invalid parameter 'id'\n";
        // Nobody answers then, which `vm wait` says later.
        let waited = format!("{parameter}Error: the machine does not answer: No such file or directory (os error 2)\n");
        assert_eq!(said(&waited), "QEMU: -name id: Invalid parameter 'id'");
        let ended = "Could not access KVM kernel module: Permission denied\nqemu-system-x86_64: warning: slow\n\
                     qemu-system-x86_64: failed to initialize kvm: Permission denied\n[  0.1] qemu-system-x: no\n\
                     qemu-system-x86_64: terminating on signal 15 from pid 1 (systemd)\n";
        assert_eq!(said(ended), "QEMU: failed to initialize kvm: Permission denied");
        // It did not come as far as QEMU.
        assert_eq!(said("Error: vm-0123456789ab is there already\n"), "vm-0123456789ab is there already");
        assert_eq!(said("login: \n"), "");
    }

    #[test]
    fn an_earlier_reason_does_not_count() {
        let file = std::env::temp_dir().join(format!("uflosc-reason-{}", std::process::id()));
        fs::write(&file, "QEMU: no\n").unwrap();
        let wrote = fs::metadata(&file).unwrap().modified().unwrap();
        assert_eq!(written_since(&file, wrote).as_deref(), Some("QEMU: no"));
        assert_eq!(written_since(&file, wrote + std::time::Duration::from_secs(1)), None);
        fs::write(&file, "").unwrap();
        assert_eq!(written_since(&file, wrote), None);
        fs::remove_file(&file).unwrap();
        assert!(reason_file("../x").is_err() && reason_file("").is_err() && reason_file("0a1b").is_ok());
    }
}
