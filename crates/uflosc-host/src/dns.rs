// SPDX-License-Identifier: AGPL-3.0-or-later
//! The zones of DNS a host answers for. NSD does that, and only that: it looks up nothing for anybody. Here are its
//! configuration and its zone files; nothing that is not a name gets into them.

use std::{
    collections::BTreeSet,
    fmt::Write,
    fs,
    net::{IpAddr, Ipv4Addr},
    path::Path,
};

use kernoid_codec::base64::STANDARD;
use kernoid_core::from_base64url;
use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use uflosc_protocol::{Copied, SealedKey, Signed, Transfer, Zone};

use crate::{
    copies,
    network::{addresses, ip},
};

/// How long others may remember an answer, and that there is none: a new web address should work soon.
const REMEMBERED_S: u32 = 300;
const MISSED_S: u32 = 60;

/// Where NSD is asked how its zones are, in the folder only it can read.
pub(crate) const SOCKET: &str = "control";

/// How the files with zones from elsewhere end.
pub(crate) const COPY: &str = ".copy";

/// The most a zone from elsewhere may be, in bytes.
const COPY_MAX: u32 = 100_000_000;

/// What a key for fetching zones may be for.
const ALGORITHMS: [&str; 3] = ["hmac-sha256", "hmac-sha384", "hmac-sha512"];

/// A key for fetching zones, opened. It is not printed by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret {
    /// Its name.
    pub name: String,
    /// What it is for.
    pub algorithm: String,
    /// The secret itself.
    pub secret: Vec<u8>,
}

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Secret").field("name", &self.name).finish_non_exhaustive()
    }
}

fn key_name(text: &str) -> Result<&str> {
    name(&text.replace('_', "-"))?;
    Ok(text)
}

/// The keys as NSD reads them: a file of its own, which its configuration takes in.
pub fn secrets(keys: &[Secret]) -> Result<String> {
    let mut text = String::new();
    for Secret { name, algorithm, secret } in keys {
        let name = key_name(name)?;
        if !ALGORITHMS.contains(&algorithm.as_str()) {
            bail!("the key {name} is for {algorithm:?}, which is not taken");
        }
        let secret = STANDARD.encode(secret);
        write!(text, "key:\n  name: \"{name}\"\n  algorithm: {algorithm}\n  secret: \"{secret}\"\n")?;
    }
    Ok(text)
}

/// The names of the keys in such a file.
fn kept(secrets: &str) -> BTreeSet<&str> {
    secrets.lines().filter_map(|line| line.strip_prefix("  name: \"")?.strip_suffix('"')).collect()
}

/// Who may fetch a zone, and who is told that it is new. Without the keys it has to have, nobody: NSD would not even start.
fn handed(transfer: &Transfer, kept: &BTreeSet<&str>) -> Result<String> {
    let Transfer { addresses, notify, keys } = transfer;
    if (keys.is_empty() && addresses.is_empty()) || !keys.iter().all(|key| kept.contains(key.name.as_str())) {
        return Ok(String::new());
    }
    let names = keys.iter().map(|SealedKey { name, .. }| key_name(name)).collect::<Result<Vec<_>>>()?;
    let names = if names.is_empty() { vec!["NOKEY"] } else { names };
    let from = match addresses.is_empty() {
        true => vec!["0.0.0.0/0".to_owned(), "::/0".to_owned()],
        false => addresses.iter().map(ToString::to_string).collect(),
    };
    let mut text = String::new();
    for name in names {
        from.iter().try_for_each(|from| writeln!(text, "  provide-xfr: {from} {name}"))?;
        notify.iter().try_for_each(|to| writeln!(text, "  notify: {to} {name}"))?;
    }
    Ok(text)
}

/// How a zone that is managed elsewhere is fetched. Without the keys it has to have, not at all.
fn fetched(copy: &Copied, store: &str, kept: &BTreeSet<&str>) -> Result<String> {
    let mut text =
        format!("zone:\n  name: \"{}\"\n  zonefile: \"{store}/{}\"\n", name(&copy.zone)?, copies::file(copy)?);
    if !copy.keys.iter().all(|key| kept.contains(key.name.as_str())) {
        return Ok(text);
    }
    // Whatever is asked for elsewhere, nobody is asked without a break.
    write!(text, "  size-limit-xfr: {COPY_MAX}\n  min-refresh-time: 10\n  min-retry-time: 10\n")?;
    let names = copy.keys.iter().map(|key| key_name(&key.name)).collect::<Result<Vec<_>>>()?;
    for name in if names.is_empty() { vec!["NOKEY"] } else { names } {
        for from in &copy.from {
            write!(text, "  request-xfr: {from} {name}\n  allow-notify: {from} {name}\n")?;
        }
    }
    Ok(text)
}

/// The serial number of a finished zone.
pub fn serial(zone: &Zone) -> Option<u32> {
    let soa = from_base64url(&zone.signed.iter().find(|record| record.kind == 6)?.data)?;
    // Two names, and five numbers of four bytes.
    Some(u32::from_be_bytes(soa.get(soa.len().checked_sub(20)?..)?[..4].try_into().ok()?))
}

/// The addresses to answer at: those of real cards. The bridges have a dnsmasq of their own, the link is for hosts.
fn outside(answer: &str) -> Result<Vec<Ipv4Addr>> {
    let ours = |card: &str| ["un-", "uflosc", "vm-"].iter().any(|start| card.starts_with(start));
    let found = addresses(answer)?.into_iter().filter(|(card, address, _)| !ours(card) && !address.is_loopback());
    Ok(found.map(|(_, address, _)| address).collect())
}

pub(crate) fn name(text: &str) -> Result<&str> {
    let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.');
    let whole = !text.is_empty() && text.len() <= 253 && !text.starts_with('.') && !text.contains("..");
    if whole && text.bytes().all(known) { Ok(text) } else { bail!("{text:?} is not a domain name") }
}

/// The types a finished record may be of: A, NS, CNAME, SOA, MX, TXT, AAAA, SRV, RRSIG, NSEC, DNSKEY, TLSA and CAA.
const KINDS: [u16; 13] = [1, 2, 5, 6, 15, 16, 28, 33, 46, 47, 48, 52, 257];

/// What an NSEC record says, as text: which name is next, and what types there are. NSD 4.15 does not take it as numbers when
/// one of the types is above 255, such as CAA.
fn proof(data: &[u8]) -> Result<String> {
    let (mut next, mut rest) = (Vec::new(), data);
    loop {
        let (&length, after) = rest.split_first().context("an NSEC record without an end")?;
        if length == 0 {
            rest = after;
            break;
        }
        let (label, after) = after.split_at_checked(length.into()).context("an NSEC record without an end")?;
        next.push(std::str::from_utf8(label)?);
        rest = after;
    }
    let next = next.join(".");
    owner(&next)?;
    let mut text = format!("{next}.");
    while let [window, length, after @ ..] = rest {
        let (bits, after) = after.split_at_checked((*length).into()).context("an NSEC record without an end")?;
        for at in (0..bits.len() * 8).filter(|at| bits[at / 8] & (0x80 >> (at % 8)) != 0) {
            write!(text, " TYPE{}", usize::from(*window) * 256 + at)?;
        }
        rest = after;
    }
    if rest.is_empty() { Ok(text) } else { bail!("an NSEC record with too much in it") }
}

/// The name of a finished record: its labels may have a `_`, the first one may be `*`.
fn owner(text: &str) -> Result<&str> {
    name(&text.strip_prefix("*.").unwrap_or(text).replace('_', "-"))?;
    Ok(text)
}

/// The line of a finished record, as numbers only (RFC 3597): whatever it says, it is one record.
fn finished(origin: &str, record: &Signed) -> Result<String> {
    let Signed { name, ttl, kind, data } = record;
    let name = owner(name)?;
    if name != origin && !name.ends_with(&format!(".{origin}")) {
        bail!("{name} is not in the zone {origin}");
    }
    if !KINDS.contains(kind) {
        bail!("no record of the type {kind} is known here");
    }
    let data = from_base64url(data).context("a record that cannot be read")?;
    if *kind == 47 {
        return Ok(format!("{name}. {ttl} NSEC {}", proof(&data)?));
    }
    let mut line = format!("{name}. {ttl} TYPE{kind} \\# {} ", data.len());
    data.iter().try_for_each(|byte| write!(line, "{byte:02x}"))?;
    Ok(line)
}

/// The file of a zone. `serial` has to grow with every change; a finished zone has its own.
pub(crate) fn zone(zone: &Zone, serial: u64) -> Result<String> {
    let Zone { name: origin, address, records, signed, .. } = zone;
    let origin = name(origin)?;
    if !signed.is_empty() {
        let lines = signed.iter().map(|record| finished(origin, record)).collect::<Result<Vec<_>>>()?;
        return Ok(lines.join("\n") + "\n");
    }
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

fn configuration(
    (folder, store): (&str, &str),
    secrets: (&str, &str),
    (zones, copies): (&[Zone], &[Copied]),
    at: &[IpAddr],
) -> Result<String> {
    let state = if copies.is_empty() { String::new() } else { format!("{store}/xfrd.state") };
    // Not at every address: systemd-resolved and dnsmasq listen at others. One of IPv6 may come up later than this.
    let mut text = format!(
        "server:\n  username: \"\"\n  chroot: \"\"\n  zonesdir: \"{folder}\"\n  pidfile: \"\"\n  \
         xfrdfile: \"{state}\"\n  zonelistfile: \"{folder}/zones.list\"\n  hide-version: yes\n  hide-identity: yes\n  \
         refuse-any: yes\n  server-count: 1\n  ip-freebind: yes\n"
    );
    for address in at {
        writeln!(text, "  ip-address: {address}")?;
    }
    if copies.is_empty() {
        text.push_str("remote-control:\n  control-enable: no\n");
    } else {
        // What was fetched is written down at once, for the time without the others.
        write!(text, "  xfrdir: \"{store}\"\n  zonefiles-write: 5\n")?;
        write!(text, "remote-control:\n  control-enable: yes\n  control-interface: \"{store}/{SOCKET}\"\n")?;
    }
    let (file, kept) = (secrets.0, kept(secrets.1));
    if !kept.is_empty() {
        writeln!(text, "include: \"{file}\"")?;
    }
    for zone in zones {
        let name = name(&zone.name)?;
        write!(text, "zone:\n  name: \"{name}\"\n  zonefile: \"{name}.zone\"\n")?;
        zone.transfers.iter().try_for_each(|one| handed(one, &kept).map(|lines| text.push_str(&lines)))?;
    }
    for copy in copies {
        text.push_str(&fetched(copy, store, &kept)?);
    }
    Ok(text)
}

/// Writes what NSD needs into a folder. `secrets` is the file with the keys, if there are any, and `store` the folder where
/// NSD keeps the zones from elsewhere.
pub fn write(folder: &Path, store: &Path, secrets: &Path, zones: &[Zone], copies: &[Copied]) -> Result<()> {
    let at = outside(&ip(&["-json", "-4", "address", "show", "scope", "global"])?)?;
    if at.is_empty() {
        bail!("this host has no address yet");
    }
    let ipv6 = zones.iter().filter_map(|zone| zone.ipv6).chain(copies.iter().filter_map(|copy| copy.ipv6));
    let ipv6: BTreeSet<IpAddr> = ipv6.map(Into::into).collect();
    let at: Vec<IpAddr> = at.into_iter().map(Into::into).chain(ipv6).collect();
    let serial = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH)?.as_secs();
    for one in zones {
        fs::write(folder.join(format!("{}.zone", name(&one.name)?)), zone(one, serial)?)?;
    }
    let kept = fs::read_to_string(secrets).unwrap_or_default();
    let secrets = (secrets.to_str().context("the file of the keys")?, kept.as_str());
    let folders = (folder.to_str().context("the folder")?, store.to_str().context("the folder")?);
    let text = configuration(folders, secrets, (zones, copies), &at)?;
    fs::write(folder.join("nsd.conf"), text)?;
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
            ipv6: None,
            records,
            signed: vec![],
            transfers: vec![],
        };
        let text = zone(&one, 7).unwrap();
        assert!(text.contains("cloud.example.org. SOA ns.cloud.example.org. hostmaster.cloud.example.org. 7 "));
        assert!(
            text.contains("\nns.cloud.example.org. A 203.0.113.9\n")
                && text.matches("ns.cloud.example.org. A").count() == 1
        );
        assert!(text.contains("\nwww.cloud.example.org. A 203.0.113.7\n"), "{text}");
        for bad in ["a b", "a\n$INCLUDE /etc/passwd", "", "../x", "a\"b"] {
            assert!(zone(&Zone { records: vec![record(bad)], ..one.clone() }, 1).is_err(), "{bad:?}");
            assert!(
                configuration(("/run/x", "/x"), ("", ""), (&[Zone { name: bad.into(), ..one.clone() }], &[]), &[])
                    .is_err(),
                "{bad:?}"
            );
        }
    }

    #[test]
    fn a_finished_zone_is_written_as_it_is() {
        let record =
            |name: &str, kind: u16, data: &str| Signed { name: name.into(), ttl: 300, kind, data: data.into() };
        let one = |signed: Vec<Signed>| {
            let (name, address) = ("example.org".to_owned(), [203, 0, 113, 9].into());
            zone(&Zone { name, address, ipv6: None, records: vec![], signed, transfers: vec![] }, 7)
        };
        let good = vec![record("example.org", 1, "ywBxBw"), record("*._a.example.org", 16, "AngK")];
        assert_eq!(
            one(good).unwrap(),
            "example.org. 300 TYPE1 \\# 4 cb007107\n*._a.example.org. 300 TYPE16 \\# 3 02780a\n"
        );
        for (name, kind, data) in [
            ("example.net", 1, "ywBxBw"),
            ("notexample.org", 1, "ywBxBw"),
            ("a b.example.org", 1, "ywBxBw"),
            ("a\n.example.org", 1, "ywBxBw"),
            ("a.*.example.org", 1, "ywBxBw"),
            ("example.org", 39, "ywBxBw"),
            ("example.org", 1, "no data!"),
        ] {
            assert!(one(vec![record(name, kind, data)]).is_err(), "{name:?} {kind} {data:?}");
        }
        // The next name is `*.a.org`; NS and CAA.
        let nsec = b"\x01*\x01a\x03org\0\0\x01\x20\x01\x01\x40";
        assert_eq!(proof(nsec).unwrap(), "*.a.org. TYPE2 TYPE257");
        for end in 0..nsec.len() {
            assert!(proof(&nsec[..end]).is_err() || [9, 12].contains(&end), "{end}");
        }
        assert!(proof(b"\x03a\nb\0").is_err() && proof(b"\x03a b\0").is_err() && proof(b"\0").is_err());
    }

    #[test]
    fn only_those_named_fetch_a_zone() {
        let secret = |name: &str, algorithm: &str| Secret {
            name: name.into(),
            algorithm: algorithm.into(),
            secret: vec![7; 32],
        };
        let text = secrets(&[secret("a_1.example.org", "hmac-sha256"), secret("b", "hmac-sha512")]).unwrap();
        assert!(text.contains("  algorithm: hmac-sha512\n  secret: \"BwcHBwcH"), "{text}");
        assert!(!format!("{:?}", secret("a", "hmac-sha256")).contains('7'));
        assert!(secrets(&[secret("a", "hmac-md5")]).is_err() && secrets(&[secret("a\"\n", "hmac-sha256")]).is_err());
        let key = |name: &str| SealedKey { name: name.into(), algorithm: "hmac-sha256".into(), sealed: String::new() };
        let (at, other) = (IpAddr::from([203, 0, 113, 7]), "2001:db8::7".parse().unwrap());
        let told = |addresses: &[IpAddr], notify: &[IpAddr], keys: &[&str]| {
            let (addresses, notify) = (addresses.to_vec(), notify.to_vec());
            let keys = keys.iter().map(|name| key(name)).collect();
            handed(&Transfer { addresses, notify, keys }, &kept(&text)).unwrap()
        };
        assert_eq!(told(&[at], &[other], &[]), "  provide-xfr: 203.0.113.7 NOKEY\n  notify: 2001:db8::7 NOKEY\n");
        assert_eq!(told(&[at], &[], &["b"]), "  provide-xfr: 203.0.113.7 b\n");
        assert_eq!(told(&[], &[], &["b"]), "  provide-xfr: 0.0.0.0/0 b\n  provide-xfr: ::/0 b\n");
        assert_eq!(told(&[at], &[], &["a_1.example.org", "b"]).lines().count(), 2);
        // Never by the address alone if there should be a key, and never everybody.
        assert_eq!(told(&[at], &[at], &["b", "gone"]), "");
        assert_eq!(told(&[], &[at], &[]), "");
        let zone = Zone {
            name: "example.org".into(),
            address: [203, 0, 113, 9].into(),
            ipv6: None,
            records: vec![],
            signed: vec![],
            transfers: vec![Transfer { addresses: vec![at], notify: vec![], keys: vec![key("b")] }],
        };
        let of = |secrets, zones: &[Zone], copies: &[Copied]| {
            configuration(("/run/x", "/x"), secrets, (zones, copies), &[]).unwrap()
        };
        let written = of(("/s/tsig.conf", &text), std::slice::from_ref(&zone), &[]);
        assert!(written.contains("include: \"/s/tsig.conf\"\n") && written.ends_with("  provide-xfr: 203.0.113.7 b\n"));
        assert!(!written.contains("BwcHBwcH"));
        let without = of(("/s/tsig.conf", ""), &[zone], &[]);
        assert!(!without.contains("include") && !without.contains("provide-xfr"));
        assert!(without.contains("control-enable: no") && without.contains("xfrdfile: \"\""));

        // A zone from elsewhere comes from those named, with each of its keys, and goes to nobody.
        let copy = Copied {
            id: "c1".into(),
            zone: "example.net".into(),
            ipv6: None,
            from: vec![at, other],
            keys: vec![key("a_1.example.org"), key("b")],
        };
        let written = of(("/s/tsig.conf", &text), &[], std::slice::from_ref(&copy));
        assert!(written.contains("  name: \"example.net\"\n  zonefile: \"/x/c1.copy\"\n"), "{written}");
        assert!(written.contains("  request-xfr: 203.0.113.7 a_1.example.org\n"));
        assert!(written.ends_with("  request-xfr: 2001:db8::7 b\n  allow-notify: 2001:db8::7 b\n"));
        assert_eq!(written.matches("request-xfr").count(), 4);
        assert!(written.contains("control-interface: \"/x/control\"") && !written.contains("provide-xfr"));
        let without = of(("/s/tsig.conf", ""), &[], std::slice::from_ref(&copy));
        assert!(without.contains("c1.copy") && !without.contains("request-xfr") && !without.contains("notify"));
        let open = of(("", ""), &[], &[Copied { keys: vec![], from: vec![at], ..copy.clone() }]);
        assert!(open.ends_with("  request-xfr: 203.0.113.7 NOKEY\n  allow-notify: 203.0.113.7 NOKEY\n"));
        for bad in [Copied { zone: "a\"b".into(), ..copy.clone() }, Copied { id: "../c".into(), ..copy }] {
            assert!(configuration(("/run/x", "/x"), ("", ""), (&[], &[bad]), &[]).is_err());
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
