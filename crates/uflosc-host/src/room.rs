// SPDX-License-Identifier: AGPL-3.0-or-later
//! How much room a host has for machines: processors, memory, and what is free where their disks are.

use std::path::Path;

/// What a host has. What cannot be found out is none.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Room {
    /// Processors.
    pub cpus: Option<u32>,
    /// Memory, in MiB.
    pub memory_mib: Option<u64>,
    /// Free where the disks are, in GiB.
    pub disk_free_gib: Option<u64>,
}

/// The whole memory of a meminfo, as proc(5) has it, in MiB.
fn memory(meminfo: &str) -> Option<u64> {
    let line = meminfo.lines().find_map(|line| line.strip_prefix("MemTotal:"))?;
    Some(line.trim().strip_suffix("kB")?.trim().parse::<u64>().ok()? / 1024)
}

/// The whole memory of macOS, in MiB.
fn macos_memory() -> Option<u64> {
    let said = std::process::Command::new("/usr/sbin/sysctl").args(["-n", "hw.memsize"]).output().ok()?;
    Some(std::str::from_utf8(&said.stdout).ok()?.trim().parse::<u64>().ok()? >> 20)
}

/// What somebody who is not root can still write there, in GiB.
fn free(folder: &Path) -> Option<u64> {
    let at = rustix::fs::statvfs(folder).ok()?;
    Some(at.f_bavail.checked_mul(at.f_frsize)? >> 30)
}

impl Room {
    /// That of this host, with its disks there; without a folder it has none.
    pub fn of(disks: Option<&Path>) -> Self {
        let memory_mib = match std::fs::read_to_string("/proc/meminfo") {
            Ok(meminfo) => memory(&meminfo),
            Err(_) => macos_memory(),
        };
        let cpus = std::thread::available_parallelism().ok().and_then(|cpus| u32::try_from(cpus.get()).ok());
        Room { cpus, memory_mib, disk_free_gib: disks.and_then(free) }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_host_knows_its_room() {
        // On macOS it starts a program.
        let _alone = crate::PROGRAMS.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        assert_eq!(memory("MemTotal:       65711384 kB\nMemFree: 1 kB\n"), Some(64171));
        assert_eq!(memory("nothing"), None);
        let here = Room::of(Some(&std::env::temp_dir()));
        assert!(here.cpus.unwrap() > 0 && here.memory_mib.unwrap() > 0 && here.disk_free_gib.is_some(), "{here:?}");
        assert_eq!(Room::of(Some(Path::new("/not/there"))).disk_free_gib, None);
    }
}
