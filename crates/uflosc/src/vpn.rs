// SPDX-License-Identifier: AGPL-3.0-or-later
//! The way in for devices of people, at a command line: `vpn`, `enroll` and `revoke`. The key of a device is made here, and
//! only its public half goes to the management layer.

use std::{fmt::Write as _, io::Write as _, path::Path};

use aws_lc_rs::{
    agreement::{PrivateKey, X25519},
    encoding::{AsBigEndian, Curve25519SeedBin},
};
use kernoid_codec::qr::QrCode;
use kernoid_http::Method;
use kernoid_runtime::{
    bail,
    error::{Context, Result},
    format_err,
};
use serde::{Serialize, de::DeserializeOwned};
use uflosc_api::{CloudView, DeviceSetup, DeviceSystem, NewDevice, NewVpn, PRIVATE_KEY, VpnLacks};
use uflosc_core::Device;

use crate::{
    client::{Client, harmless},
    say,
};

const JSON: &str = "application/json";

/// What a device can run on.
pub const SYSTEMS: &[&str] = &["phone", "mac", "linux", "windows"];

async fn get<T: DeserializeOwned>(client: &mut Client, path: &str) -> Result<T> {
    let answer = client.ask(path, JSON, None).await?;
    serde_json::from_str(&answer).context("not an answer of this version of uflosc")
}

async fn send(client: &mut Client, method: Method, path: &str, body: &impl Serialize) -> Result<String> {
    client.send(method, path, JSON, Some((JSON, serde_json::to_string(body)?)), None).await
}

fn lacks(lacks: VpnLacks) -> &'static str {
    match lacks {
        VpnLacks::Login => "the management layer has no login, without which no device gets to it",
        VpnLacks::Home => "the management layer runs on no host of the cloud that has a link",
        VpnLacks::Link => "the host they go to has no link yet",
        VpnLacks::Agent => "the agent of the host they go to is too old, or was not heard of yet",
    }
}

fn state(cloud: &CloudView) -> String {
    let Some(vpn) = &cloud.vpn else { return "No device is let in: uflosc vpn NAME --host HOST".into() };
    let host = cloud.hosts.iter().find(|host| host.id == vpn.host).map_or(&vpn.host, |host| &host.name);
    let mut text = format!("https://{} for devices, through host.{host}", vpn.name);
    let mut add = |line: String| write!(text, "\n  {line}").expect("a text");
    if let Some(missing) = vpn.lacks {
        add(format!("not yet: {}", lacks(missing)));
    } else if vpn.certificate.is_none() {
        add("no certificate yet".into());
    }
    if let Some(problem) = &vpn.problem {
        add(format!("the certificate: {}", problem.text));
    }
    for device in &cloud.devices {
        add(format!("device.{} {}", device.name, device.address));
    }
    for name in &vpn.still_in {
        add(format!("device.{name} is put out, but the host has not said yet that it let go of it"));
    }
    text
}

/// Says how the way in is, or changes it: to a name and a host, or `off`.
pub async fn vpn(server: &str, new: Option<(String, String)>, off: bool) -> Result<()> {
    let mut client = Client::new(server)?;
    if off {
        client.send(Method::DELETE, "vpn", JSON, None, None).await?;
    } else if let Some((name, host)) = new {
        let cloud: CloudView = get(&mut client, "cloud").await?;
        let found = cloud.hosts.iter().find(|one| one.name == host);
        let host = found.with_context(|| format!("there is no host {} in the plan", harmless(&host)))?.id.clone();
        send(&mut client, Method::PUT, "vpn", &NewVpn { name, host }).await?;
    }
    Ok(say(&harmless(&state(&get(&mut client, "cloud").await?)))?)
}

/// A new key for WireGuard: the private half and the public one.
fn key() -> Result<(String, String)> {
    let no_key = |_| format_err!("no key can be made here");
    let private = PrivateKey::generate(&X25519).map_err(no_key)?;
    let public = private.compute_public_key().map_err(no_key)?;
    let seed: Curve25519SeedBin<'_> = private.as_be_bytes().map_err(no_key)?;
    let text = |half: &[u8]| kernoid_codec::base64::STANDARD.encode(half);
    Ok((text(seed.as_ref()), text(public.as_ref())))
}

/// A code to scan, black on white whatever the colours of the terminal are, with the margin it needs.
fn scanned(text: &str) -> Result<String> {
    let code = QrCode::encode(text.as_bytes()).map_err(|_| format_err!("this is too long for a code to scan"))?;
    let margin = 4;
    let side = code.size() + 2 * margin;
    let dark = |x: usize, y: usize| {
        let inside = |at: usize| at.checked_sub(margin).filter(|at| *at < code.size());
        inside(x).zip(inside(y)).is_some_and(|(x, y)| code.dark(x, y))
    };
    let half = |x, y| match (dark(x, y), dark(x, y + 1)) {
        (true, true) => '█',
        (true, false) => '▀',
        (false, true) => '▄',
        (false, false) => ' ',
    };
    let line = |y| format!("\x1b[30;107m{}\x1b[0m\n", (0..side).map(|x| half(x, y)).collect::<String>());
    Ok((0..side).step_by(2).map(line).collect())
}

fn write_new(file: &Path, text: &str) -> std::io::Result<()> {
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(file)?.write_all(text.as_bytes())
}

/// Lets a device in and says how it is set up.
pub async fn enroll(server: &str, name: &str, system: &str, file: Option<&Path>, public: Option<&str>) -> Result<()> {
    let system: DeviceSystem = serde_json::from_value(system.into())?;
    if let Some(file) = file.filter(|file| file.exists()) {
        bail!("{} is there already", file.display());
    }
    let (private, public) = match public {
        Some(public) => (None, public.to_owned()),
        None => key().map(|(private, public)| (Some(private), public))?,
    };
    let mut client = Client::new(server)?;
    let answer = send(&mut client, Method::POST, "devices", &NewDevice { name: name.into(), key: public }).await?;
    let device: Device = serde_json::from_str(&answer).context("not an answer of this version of uflosc")?;
    // Its key is lost with this command: without a configuration the device is of no use to anybody.
    let done = set_up(&mut client, &device, system, file, private.as_deref()).await;
    if done.is_err() {
        let _ = client.send(Method::DELETE, &format!("devices/{}", device.id), JSON, None, None).await;
    }
    done
}

async fn set_up(
    client: &mut Client,
    device: &Device,
    system: DeviceSystem,
    file: Option<&Path>,
    private: Option<&str>,
) -> Result<()> {
    let setup: DeviceSetup = get(client, &format!("devices/{}/setup", device.id)).await?;
    let found = setup.systems.into_iter().find(|one| one.system == system);
    let found = found.context("the management layer does not know this system")?;
    let text = harmless(&found.configuration);
    let text = private.map_or_else(|| text.clone(), |private| text.replace(PRIVATE_KEY, private));
    if let Some(file) = file {
        write_new(file, &text).with_context(|| format!("cannot write {}", file.display()))?;
        say(&format!("The configuration for WireGuard is in {}.", file.display()))?;
    } else if system == DeviceSystem::Phone && private.is_some() {
        say(&scanned(&text)?)?;
        say("Scan this with the app of WireGuard. It is shown this once.")?;
    } else {
        say(&text)?;
    }
    if let Some(command) = &found.command {
        say(&format!("\nRun this there once, so that it finds the name:\n\n{}", harmless(command)))?;
    }
    Ok(say(&harmless(&format!("\nThen open {} – within seconds {} is let in.", setup.url, device.name)))?)
}

/// Puts a device out.
pub async fn revoke(server: &str, name: &str) -> Result<()> {
    let mut client = Client::new(server)?;
    let cloud: CloudView = get(&mut client, "cloud").await?;
    let found = cloud.devices.iter().find(|device| device.name == name);
    let device = found.with_context(|| format!("there is no device {}", harmless(name)))?;
    client.send(Method::DELETE, &format!("devices/{}", device.id), JSON, None, None).await?;
    Ok(say(&harmless(&format!(
        "{name} is put out: its host lets go of it within seconds. uflosc vpn says when it has."
    )))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_key_is_one_of_wireguard() {
        let (private, public) = key().unwrap();
        assert!(private.len() == 44 && public.len() == 44 && private != public && private.ends_with('='));
        let seed = kernoid_codec::base64::STANDARD.decode(&private).unwrap();
        let again = PrivateKey::from_private_key(&X25519, &seed).unwrap();
        assert_eq!(kernoid_codec::base64::STANDARD.encode(again.compute_public_key().unwrap().as_ref()), public);
    }

    #[test]
    fn a_configuration_fits_into_a_code() {
        let shown = scanned(&"x".repeat(400)).unwrap();
        let widths: Vec<usize> = shown.lines().map(|line| line.chars().count()).collect();
        assert!(widths.iter().all(|width| *width == widths[0]) && widths.len() > 20);
        assert!(scanned(&"x".repeat(5000)).is_err());
    }
}
