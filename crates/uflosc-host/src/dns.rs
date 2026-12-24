// SPDX-License-Identifier: AGPL-3.0-or-later
//! The zones of DNS a host answers for. NSD does that, and only that: it looks up nothing for anybody. Here are its
//! configuration and its zone files; nothing that is not a name gets into them.

use std::{fmt::Write, fs, net::Ipv4Addr, path::Path};

use anyhow::{Context, bail};
use uflosc_protocol::Zone;

use crate::network::{addresses, ip};

/// How long others may remember an answer, and that there is none: a new web address should work soon.
const REMEMBERED_S: u32 = 300;
const MISSED_S: u32 = 60;

/// The addresses to answer at: those of real cards. The bridges have a dnsmasq of their own, the link is for hosts.
fn outside(answer: &str) -> anyhow::Result<Vec<Ipv4Addr>> {
    let ours = |card: &str| ["un-", "uflosc", "vm-"].iter().any(|start| card.starts_with(start));
    let found = addresses(answer)?.into_iter().filter(|(card, address, _)| !ours(card) && !address.is_loopback());
    Ok(found.map(|(_, address, _)| address).collect())
}

fn name(text: &str) -> anyhow::Result<&str> {
    let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.');
    let whole = !text.is_empty() && text.len() <= 253 && !text.starts_with('.') && !text.contains("..");
    if whole && text.bytes().all(known) { Ok(text) } else { bail!("{text:?} is not a domain name") }
}

/// The file of a zone. `serial` has to grow with every change.
fn zone(zone: &Zone, serial: u64) -> anyhow::Result<String> {
    let Zone { name: origin, address, records } = zone;
    let origin = name(origin)?;
    let mut text = format!(
        "$TTL {REMEMBERED_S}\n\
         {origin}. SOA ns.{origin}. hostmaster.{origin}. {serial} 3600 600 604800 {MISSED_S}\n\
         {origin}. NS ns.{origin}.\n\
         ns.{origin}. A {address}\n"
    );
    for record in records {
        // The name server keeps its name.
        if record.name != format!("ns.{origin}") {
            let kind = if record.address.is_ipv4() { "A" } else { "AAAA" };
            writeln!(text, "{}. {kind} {}", name(&record.name)?, record.address)?;
        }
    }
    Ok(text)
}

fn configuration(folder: &str, zones: &[Zone], at: &[Ipv4Addr]) -> anyhow::Result<String> {
    // Not at every address: systemd-resolved and dnsmasq listen at others.
    let mut text = format!(
        "server:\n  username: \"\"\n  chroot: \"\"\n  zonesdir: \"{folder}\"\n  pidfile: \"\"\n  \
         xfrdfile: \"\"\n  zonelistfile: \"{folder}/zones.list\"\n  hide-version: yes\n  hide-identity: yes\n  \
         refuse-any: yes\n  server-count: 1\n"
    );
    for address in at {
        writeln!(text, "  ip-address: {address}")?;
    }
    text.push_str("remote-control:\n  control-enable: no\n");
    for zone in zones {
        let name = name(&zone.name)?;
        write!(text, "zone:\n  name: \"{name}\"\n  zonefile: \"{name}.zone\"\n")?;
    }
    Ok(text)
}

/// Writes what NSD needs into a folder.
pub fn write(folder: &Path, zones: &[Zone]) -> anyhow::Result<()> {
    let at = outside(&ip(&["-json", "-4", "address", "show", "scope", "global"])?)?;
    if at.is_empty() {
        bail!("this host has no address yet");
    }
    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    for one in zones {
        fs::write(folder.join(format!("{}.zone", name(&one.name)?)), zone(one, serial)?)?;
    }
    fs::write(folder.join("nsd.conf"), configuration(folder.to_str().context("the folder")?, zones, &at)?)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use uflosc_protocol::Record;

    use super::*;

    #[test]
    fn a_zone_holds_its_names_and_nothing_else() {
        let record = |name: &str| Record { name: name.into(), address: Ipv4Addr::new(203, 0, 113, 7).into() };
        let records =
            vec![record("cloud.example.org"), record("www.cloud.example.org"), record("ns.cloud.example.org")];
        let one = Zone { name: "cloud.example.org".into(), address: [203, 0, 113, 9].into(), records };
        let text = zone(&one, 7).unwrap();
        assert!(text.contains("cloud.example.org. SOA ns.cloud.example.org. hostmaster.cloud.example.org. 7 "));
        assert!(
            text.contains("\nns.cloud.example.org. A 203.0.113.9\n")
                && text.matches("ns.cloud.example.org. A").count() == 1
        );
        assert!(text.contains("\nwww.cloud.example.org. A 203.0.113.7\n"), "{text}");
        for bad in ["a b", "a\n$INCLUDE /etc/passwd", "", "../x", "a\"b"] {
            assert!(zone(&Zone { records: vec![record(bad)], ..one.clone() }, 1).is_err(), "{bad:?}");
            assert!(configuration("/run/x", &[Zone { name: bad.into(), ..one.clone() }], &[]).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn it_answers_outside_only() {
        let card = |name: &str, address: &str| {
            format!(r#"{{"ifname":"{name}","addr_info":[{{"local":"{address}","prefixlen":24}}]}}"#)
        };
        let cards = [card("ens6", "203.0.113.7"), card("un-5e", "10.10.0.1"), card("uflosc-wg", "10.201.0.3")];
        assert_eq!(outside(&format!("[{}]", cards.join(","))).unwrap(), [Ipv4Addr::new(203, 0, 113, 7)]);
    }
}
