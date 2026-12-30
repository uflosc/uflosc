// SPDX-License-Identifier: AGPL-3.0-or-later
//! The zones of DNS a host answers for. NSD does that, and only that: it looks up nothing for anybody. Here are its
//! configuration and its zone files; nothing that is not a name, a number or a quoted text gets into them.

use std::{fmt::Write, fs, net::Ipv4Addr, path::Path};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use uflosc_protocol::{NameServer, RecordData, Written, Zone};

use crate::network::{addresses, ip};

/// How long others may remember an answer, and that there is none: a new web address should work soon.
const REMEMBERED_S: u32 = 300;
const MISSED_S: u32 = 60;

/// The addresses to answer at: those of real cards. The bridges have a dnsmasq of their own, the link is for hosts.
fn outside(answer: &str) -> Result<Vec<Ipv4Addr>> {
    let ours = |card: &str| ["un-", "uflosc", "vm-"].iter().any(|start| card.starts_with(start));
    let found = addresses(answer)?.into_iter().filter(|(card, address, _)| !ours(card) && !address.is_loopback());
    Ok(found.map(|(_, address, _)| address).collect())
}

fn name(text: &str) -> Result<&str> {
    let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.');
    let whole = !text.is_empty() && text.len() <= 253 && !text.starts_with('.') && !text.contains("..");
    if whole && text.bytes().all(known) { Ok(text) } else { bail!("{text:?} is not a domain name") }
}

/// The name a record is for: its labels may have a `_`, the first one may be `*`.
fn owner(text: &str) -> Result<&str> {
    name(&text.strip_prefix("*.").unwrap_or(text).replace('_', "-"))?;
    Ok(text)
}

/// A server a record leads to; `.`: none.
fn server(text: &str) -> Result<String> {
    if text == "." { Ok(text.into()) } else { Ok(format!("{}.", name(text)?)) }
}

/// A text as NSD reads it: strings of at most 255 characters in quotes.
fn quoted(text: &str) -> Result<String> {
    if text.is_empty() || !text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
        bail!("{text:?} is not a text of printable ASCII");
    }
    let one = |part: &[u8]| {
        let plain = String::from_utf8_lossy(part).replace('\\', "\\\\").replace('"', "\\\"");
        format!("\"{plain}\"")
    };
    Ok(text.as_bytes().chunks(255).map(one).collect::<Vec<_>>().join(" "))
}

/// The line of a record somebody wrote.
fn written(record: &Written) -> Result<String> {
    let data = match &record.data {
        RecordData::A { address } => format!("A {address}"),
        RecordData::Aaaa { address } => format!("AAAA {address}"),
        RecordData::Cname { target } => format!("CNAME {}.", name(target)?),
        RecordData::Mx { preference, server: to } => format!("MX {preference} {}", server(to)?),
        RecordData::Txt { text } => format!("TXT {}", quoted(text)?),
        RecordData::Srv { priority, weight, port, target } => {
            format!("SRV {priority} {weight} {port} {}", server(target)?)
        }
        RecordData::Caa { tag, value } if ["issue", "issuewild", "iodef"].contains(&tag.as_str()) => {
            if value.len() > 255 {
                bail!("the value of a CAA record is too long");
            }
            format!("CAA 0 {tag} {}", quoted(value)?)
        }
        RecordData::Caa { tag, .. } => bail!("{tag:?} is not a tag of CAA"),
        RecordData::Ns { server } => format!("NS {}.", name(server)?),
    };
    Ok(format!("{}. {data}", owner(&record.name)?))
}

/// The file of a zone. `serial` has to grow with every change.
fn zone(zone: &Zone, serial: u64) -> Result<String> {
    let Zone { name: origin, address, servers, records, written: more } = zone;
    let origin = name(origin)?;
    let alone = [NameServer { name: format!("ns.{origin}"), address: *address }];
    let servers = if servers.is_empty() { &alone } else { servers.as_slice() };
    let mut text = format!(
        "$TTL {REMEMBERED_S}\n\
         {origin}. SOA {}. hostmaster.{origin}. {serial} 3600 600 604800 {MISSED_S}\n",
        name(&servers[0].name)?
    );
    for NameServer { name: server, address } in servers {
        let server = name(server)?;
        write!(text, "{origin}. NS {server}.\n{server}. A {address}\n")?;
    }
    for record in records {
        // The name servers keep their names.
        if servers.iter().all(|server| server.name != record.name) {
            let kind = if record.address.is_ipv4() { "A" } else { "AAAA" };
            writeln!(text, "{}. {kind} {}", name(&record.name)?, record.address)?;
        }
    }
    for record in more {
        writeln!(text, "{}", written(record)?)?;
    }
    Ok(text)
}

fn configuration(folder: &str, zones: &[Zone], at: &[Ipv4Addr]) -> Result<String> {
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
pub fn write(folder: &Path, zones: &[Zone]) -> Result<()> {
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
        let one = Zone {
            name: "cloud.example.org".into(),
            address: [203, 0, 113, 9].into(),
            servers: vec![],
            records,
            written: vec![],
        };
        let text = zone(&one, 7).unwrap();
        assert!(text.contains("cloud.example.org. SOA ns.cloud.example.org. hostmaster.cloud.example.org. 7 "));
        assert!(
            text.contains("\nns.cloud.example.org. A 203.0.113.9\n")
                && text.matches("ns.cloud.example.org. A").count() == 1
        );
        assert!(text.contains("\nwww.cloud.example.org. A 203.0.113.7\n"), "{text}");
        // With several, every one of them says the same.
        let server = |name: &str, last: u8| NameServer { name: name.into(), address: [203, 0, 113, last].into() };
        let servers = vec![server("ns2.cloud.example.org", 8), server("ns.cloud.example.org", 9)];
        let text = zone(&Zone { servers, ..one.clone() }, 7).unwrap();
        assert!(text.contains("SOA ns2.cloud.example.org. hostmaster"), "{text}");
        for line in ["NS ns.", "NS ns2.", "ns2.cloud.example.org. A 203.0.113.8", "ns.cloud.example.org. A 203.0.113.9"]
        {
            assert_eq!(text.matches(line).count(), 1, "{line}: {text}");
        }
        assert!(zone(&Zone { servers: vec![server("a b", 1)], ..one.clone() }, 1).is_err());
        for bad in ["a b", "a\n$INCLUDE /etc/passwd", "", "../x", "a\"b"] {
            assert!(zone(&Zone { records: vec![record(bad)], ..one.clone() }, 1).is_err(), "{bad:?}");
            assert!(configuration("/run/x", &[Zone { name: bad.into(), ..one.clone() }], &[]).is_err(), "{bad:?}");
        }
    }

    #[test]
    fn what_somebody_wrote_is_in_it_and_cannot_say_more_than_one_record() {
        let line = |name: &str, data: RecordData| written(&Written { name: name.into(), data });
        let text = |text: &str| RecordData::Txt { text: text.into() };
        let mail = || "mail.example.org".to_owned();
        let good = [
            ("example.org", RecordData::Mx { preference: 10, server: mail() }, "MX 10 mail.example.org."),
            ("no.example.org", RecordData::Mx { preference: 0, server: ".".into() }, "MX 0 ."),
            ("example.org", text("v=spf1 mx -all"), r#"TXT "v=spf1 mx -all""#),
            ("q.example.org", text(r#"a"b\c;$"#), r#"TXT "a\"b\\c;$""#),
            ("*.example.org", RecordData::Cname { target: mail() }, "CNAME mail.example.org."),
            ("v6.example.org", RecordData::Aaaa { address: "2001:db8::7".parse().unwrap() }, "AAAA 2001:db8::7"),
            (
                "_imaps._tcp.example.org",
                RecordData::Srv { priority: 0, weight: 1, port: 993, target: mail() },
                "SRV 0 1 993 mail.example.org.",
            ),
            (
                "example.org",
                RecordData::Caa { tag: "issue".into(), value: "letsencrypt.org".into() },
                r#"CAA 0 issue "letsencrypt.org""#,
            ),
            ("sub.example.org", RecordData::Ns { server: "ns.example.net".into() }, "NS ns.example.net."),
        ];
        for (name, data, says) in good {
            assert_eq!(line(name, data).unwrap(), format!("{name}. {says}"));
        }
        // A key is longer than one string may be.
        let long = line("s._domainkey.example.org", text(&"k".repeat(600))).unwrap();
        assert_eq!(long.matches('"').count(), 6);
        for bad in ["a\nb. A 203.0.113.1", "ä", "\t", ""] {
            assert!(line("example.org", text(bad)).is_err(), "{bad:?}");
            assert!(line(bad, text("x")).is_err(), "{bad:?}");
            assert!(line("a.org", RecordData::Cname { target: bad.into() }).is_err(), "{bad:?}");
            assert!(line("a.org", RecordData::Mx { preference: 1, server: bad.into() }).is_err(), "{bad:?}");
            assert!(line("a.org", RecordData::Caa { tag: bad.into(), value: "x".into() }).is_err(), "{bad:?}");
        }
        assert!(line("a.*.org", text("x")).is_err() && line("a b.org", text("x")).is_err());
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
