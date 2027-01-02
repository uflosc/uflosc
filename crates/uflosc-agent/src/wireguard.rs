// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the links of hosts and of machines have in common: WireGuard's own programs, and texts for them in which nothing
//! gets that is not a key or an address.

use std::{
    io::Write,
    net::{Ipv4Addr, UdpSocket},
    process::{Command, Stdio},
    time::Duration,
};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use uflosc_protocol::Peer;

/// How often whoever nobody can reach says something, so that the way back stays open.
const KEEPALIVE_S: u32 = 25;

/// The largest packet in a link.
pub const MTU: &str = "1420";

/// How often to [`probe`].
pub const PROBE_EVERY: Duration = Duration::from_secs(10);

/// The port for what nobody has to read ("discard").
const DISCARD: u16 = 9;

/// Says something to somebody behind a link, from the address of this end.
///
/// Whoever starts anew has forgotten its sessions, and one that does not know the way to this machine cannot begin another.
/// WireGuard here does when nothing comes back for 15 seconds, but only after something was sent: its own keepalives do
/// not count, and with them alone a link was gone for minutes. Nobody has to answer, WireGuard at the other end does.
pub fn probe(from: Ipv4Addr, to: Ipv4Addr) -> std::io::Result<()> {
    UdpSocket::bind((from, 0))?.send_to(&[], (to, DISCARD)).map(drop)
}

/// The text, if it is a key.
pub fn key(text: &str) -> Result<&str> {
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'=');
    if text.len() == 44 && text.bytes().all(known) { Ok(text) } else { bail!("{text:?} is not a key of WireGuard") }
}

fn endpoint(text: &str) -> Result<&str> {
    let known = |b: u8| b.is_ascii_alphanumeric() || matches!(b, b'.' | b'-' | b':' | b'[' | b']');
    if !text.is_empty() && text.bytes().all(known) { Ok(text) } else { bail!("{text:?} is not an address with a port") }
}

/// What `wg syncconf` is given. Without a port the system picks one. `outside`: the key of the peer behind which the internet
/// is, for who leaves through it.
pub fn configuration(private: &str, port: Option<u16>, peers: &[Peer], outside: Option<&str>) -> Result<String> {
    let mut text = format!("[Interface]\nPrivateKey = {}\n", key(private)?);
    if let Some(port) = port {
        text.push_str(&format!("ListenPort = {port}\n"));
    }
    for Peer { key: public, endpoint: at, addresses } in peers {
        let mut addresses: Vec<String> = addresses.iter().map(|address| format!("{address}/32")).collect();
        if outside == Some(public.as_str()) {
            addresses.push("0.0.0.0/0".into());
        }
        text.push_str(&format!("\n[Peer]\nPublicKey = {}\n", key(public)?));
        // `wg` takes no empty list: whoever is alone in its network reaches nobody yet.
        if !addresses.is_empty() {
            text.push_str(&format!("AllowedIPs = {}\n", addresses.join(", ")));
        }
        if let Some(at) = at {
            text.push_str(&format!("Endpoint = {}\nPersistentKeepalive = {KEEPALIVE_S}\n", endpoint(at)?));
        }
    }
    Ok(text)
}

/// Runs a program with something to read. What it reads may be secret and is not in what is said when it fails.
pub fn feed(program: &str, arguments: &[&str], text: &str) -> Result<String> {
    let mut command = Command::new(program);
    command.args(arguments).stdin(Stdio::piped()).stdout(Stdio::piped()).stderr(Stdio::piped());
    let mut child = command.spawn().with_context(|| format!("{program} is not installed"))?;
    child.stdin.take().context("standard input")?.write_all(text.as_bytes())?;
    let output = child.wait_with_output()?;
    if !output.status.success() {
        bail!("{program} {}: {}", arguments.join(" "), String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

/// The private key in `folder`, made if there is none, with the public one next to it for everybody.
pub fn private(folder: &std::path::Path) -> Result<String> {
    let path = folder.join("key");
    let private = match std::fs::read_to_string(&path) {
        Ok(text) => key(text.trim())?.to_owned(),
        // Never made anew because it cannot be read: the others know the old one.
        Err(error) if error.kind() != std::io::ErrorKind::NotFound => return Err(error).context("the key of the link"),
        Err(_) => {
            let made = feed("wg", &["genkey"], "")?;
            crate::settings::write_private(&path, key(&made)?.as_bytes())?;
            made
        }
    };
    readable(&folder.join("public"), &feed("wg", &["pubkey"], &private)?)?;
    Ok(private)
}

/// Writes a file everybody may read.
pub fn readable(path: &std::path::Path, text: &str) -> std::io::Result<()> {
    std::fs::write(path, text)?;
    #[cfg(unix)]
    std::fs::set_permissions(path, std::os::unix::fs::PermissionsExt::from_mode(0o644))?;
    Ok(())
}

/// The public key in `folder`; none: there is no link.
pub fn public(folder: &std::path::Path) -> Option<String> {
    let text = std::fs::read_to_string(folder.join("public")).ok()?;
    key(text.trim()).ok().map(str::to_owned)
}

#[cfg(test)]
mod tests {
    use super::*;

    const KEY: &str = "AAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAAA=";

    #[test]
    fn a_configuration_carries_nothing_else() {
        let peer = Peer {
            key: KEY.into(),
            endpoint: Some("[2001:db8::1]:51820".into()),
            addresses: vec![[10, 201, 0, 3].into(), [10, 10, 0, 2].into()],
        };
        let text = configuration(KEY, Some(51820), std::slice::from_ref(&peer), None).unwrap();
        for part in [
            "ListenPort = 51820\n",
            "AllowedIPs = 10.201.0.3/32, 10.10.0.2/32\n",
            "Endpoint = [2001:db8::1]:51820\nPersistentKeepalive",
        ] {
            assert!(text.contains(part), "{part} in {text}");
        }
        let quiet = configuration(KEY, None, &[Peer { endpoint: None, ..peer.clone() }], None).unwrap();
        assert!(!["Endpoint", "Keepalive", "ListenPort"].iter().any(|part| quiet.contains(part)));
        let out = configuration(KEY, None, std::slice::from_ref(&peer), Some(KEY)).unwrap();
        assert!(out.contains("10.10.0.2/32, 0.0.0.0/0\n"));
        let alone = configuration(KEY, None, &[Peer { addresses: vec![], ..peer.clone() }], None).unwrap();
        assert!(alone.contains("Endpoint") && !alone.contains("AllowedIPs"));
        for bad in [
            Peer { key: format!("{KEY}\n[Peer]"), ..peer.clone() },
            Peer { endpoint: Some("a:1\nPostUp = x".into()), ..peer },
        ] {
            assert!(configuration(KEY, None, &[bad], None).is_err());
        }
    }
}
