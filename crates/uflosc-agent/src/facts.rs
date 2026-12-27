// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the agent sees of its machine: read from files and with the system's own programs, nothing that names a person.

use std::{net::UdpSocket, path::PathBuf, process::Command};

use uflosc_protocol::Facts;

/// The home folder of the user the agent runs as.
pub fn home() -> Option<PathBuf> {
    std::env::var_os("HOME").filter(|home| !home.is_empty()).map(PathBuf::from)
}

fn output(program: &str, arguments: &[&str]) -> Option<String> {
    let output = Command::new(program).args(arguments).output().ok()?;
    let text = String::from_utf8(output.stdout).ok()?.trim().to_owned();
    (output.status.success() && !text.is_empty()).then_some(text)
}

/// What the machine calls itself.
pub fn hostname() -> String {
    let linux = std::fs::read_to_string("/proc/sys/kernel/hostname").ok().map(|name| name.trim().to_owned());
    linux.or_else(|| output("/bin/hostname", &["-s"])).unwrap_or_else(|| "unknown".into())
}

/// The value of `PRETTY_NAME` in os-release(5).
fn pretty_name(os_release: &str) -> Option<String> {
    let value = os_release.lines().find_map(|line| line.strip_prefix("PRETTY_NAME="))?;
    Some(value.trim().trim_matches(['"', '\'']).to_owned())
}

fn system() -> String {
    let linux = || pretty_name(&std::fs::read_to_string("/etc/os-release").ok()?);
    let macos = || Some(format!("macOS {}", output("/usr/bin/sw_vers", &["-productVersion"])?));
    linux().or_else(macos).unwrap_or_else(|| std::env::consts::OS.into())
}

/// The address of this machine on the way to `url`: the one the system would send from. Nothing is sent.
fn address(url: &kernoid_http::Url) -> Option<String> {
    let socket = UdpSocket::bind(if url.host_str()?.starts_with('[') { "[::]:0" } else { "0.0.0.0:0" }).ok()?;
    let to = url.socket_addrs(|| None).ok()?;
    socket.connect(&to[..]).ok()?;
    Some(socket.local_addr().ok()?.ip().to_string())
}

/// What there is to say about this machine. `vm` and `host` are what omaflake said when it set the agent up.
pub fn gather(url: &kernoid_http::Url, vm: Option<String>, host: Option<String>) -> Facts {
    Facts {
        vm,
        host,
        hostname: hostname(),
        system: system(),
        arch: std::env::consts::ARCH.into(),
        address: address(url),
        agent: env!("CARGO_PKG_VERSION").into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_machine_is_described() {
        assert_eq!(pretty_name("ID=nixos\nPRETTY_NAME=\"NixOS 26.11\"\n").as_deref(), Some("NixOS 26.11"));
        let facts = gather(&"http://127.0.0.1:1".parse().unwrap(), Some("web".into()), None);
        assert_eq!((facts.name(), facts.address.as_deref()), ("web", Some("127.0.0.1")));
        assert!(facts.is_short() && !facts.hostname.is_empty() && !facts.system.is_empty());
    }
}
