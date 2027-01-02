// SPDX-License-Identifier: AGPL-3.0-or-later
//! Names for the devices of people that link themselves to this host. Unbound answers them, and only them: for the zone with
//! the designer it has a version with one address more, and it looks up everything else, because some systems ask one server
//! for all names while a link is up. Nobody else gets an answer.

use std::{fs, net::Ipv4Addr, path::Path};

use kernoid_runtime::error::{Context, Result};
use uflosc_core::DEVICES;
use uflosc_protocol::Devices;

use crate::dns;

/// The configuration of Unbound. The zone comes from the cloud and is not proven once more: what a domain above has wrong
/// must not keep anybody from the designer.
fn configuration(folder: &str, anchor: &str, names: Ipv4Addr, zone: &str) -> Result<String> {
    let zone = dns::name(zone)?;
    Ok(format!(
        "server:\n  username: \"\"\n  chroot: \"\"\n  directory: \"{folder}\"\n  pidfile: \"\"\n  use-syslog: no\n  \
         do-daemonize: no\n  interface: {names}\n  ip-freebind: yes\n  access-control: 0.0.0.0/0 refuse\n  \
         access-control: {DEVICES} allow\n  hide-identity: yes\n  hide-version: yes\n  \
         trust-anchor-file: \"{anchor}\"\n  domain-insecure: \"{zone}\"\n\
         remote-control:\n  control-enable: no\n\
         auth-zone:\n  name: \"{zone}\"\n  zonefile: \"{folder}/zone\"\n  for-downstream: no\n  for-upstream: yes\n  \
         fallback-enabled: no\n"
    ))
}

/// Writes what Unbound needs into a folder. `anchor` is the file with the key of the root of DNS.
pub fn write(folder: &Path, anchor: &Path, devices: &Devices) -> Result<()> {
    let text = |path: &Path| path.to_str().map(str::to_owned).context("a folder with another name");
    let told = configuration(&text(folder)?, &text(anchor)?, devices.names, &devices.zone.name)?;
    // Signed, it has a serial number of its own.
    fs::write(folder.join("zone"), dns::zone(&devices.zone, 1)?)?;
    Ok(fs::write(folder.join("unbound.conf"), told)?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn it_answers_devices_only() {
        let told = configuration("/run/x", "/root.key", [10, 202, 0, 1].into(), "example.org").unwrap();
        for line in ["interface: 10.202.0.1\n", "access-control: 0.0.0.0/0 refuse\n", "10.202.0.0/16 allow\n"] {
            assert!(told.contains(line), "{told}");
        }
        assert_eq!(told.matches("example.org").count(), 2);
        assert!(configuration("/run/x", "/root.key", [10, 202, 0, 1].into(), "x\"\n  a: b").is_err());
    }
}
