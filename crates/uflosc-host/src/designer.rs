// SPDX-License-Identifier: AGPL-3.0-or-later
//! The designer for devices that link themselves to the cloud: what makes its certificate, on the host the management layer
//! runs on. Nobody outside reaches that name, so whoever makes certificates asks DNS (ACME, DNS-01). lego does that; what it
//! wants to be said there goes to the cloud with the next report, and from there into the zone.
//!
//! The web server itself is in `ways.rs`.

use std::{
    fs,
    io::ErrorKind,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};

use kernoid_core::Sha256Hash;
use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use uflosc_protocol::{Designer, WayProblem};

use crate::book::shorten;

/// Where lego keeps its account and the certificates. Only the web server can read it.
pub const KEPT: &str = "/var/lib/uflosc-designer";

/// Where the agent finds what is asked for, and what went wrong.
pub const RUN: &str = "/run/uflosc-designer";

const ASKED: &str = "challenge";
const PROBLEM: &str = "problem";

/// How long the answer may take to get to every name server, in seconds: others that fetch the zone may be slow.
const PATIENCE_S: u32 = 600;

/// A certificate and its key.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Files {
    /// The certificate with those above it.
    pub certificate: PathBuf,
    /// Its key.
    pub key: PathBuf,
    /// Another one for every certificate.
    pub mark: String,
}

/// Whether this can be the name of a file as well: what is not a domain name is none here.
fn name(designer: &Designer) -> Result<&str> {
    let name = designer.name.as_str();
    let known = |b: u8| b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'-' | b'.');
    let whole = name.len() <= 253 && name.starts_with(|c: char| c.is_ascii_alphanumeric()) && !name.contains("..");
    if whole && name.bytes().all(known) { Ok(name) } else { bail!("{name:?} is not a domain name") }
}

/// The certificate there is for the designer.
pub fn files(designer: &Designer, kept: &Path) -> Option<Files> {
    let at = |end: &str| Some(kept.join("certificates").join(format!("{}.{end}", name(designer).ok()?)));
    let (certificate, key) = (at("crt")?, at("key")?);
    let mark = Sha256Hash::of(&fs::read(&certificate).ok()?).to_string();
    key.is_file().then_some(Files { certificate, key, mark })
}

/// What lego is started with. Taking a web address or a designer into the plan accepts the terms of whoever makes the
/// certificates (`uflosc.ways.authority`).
fn arguments(designer: &Designer, authority: &str, kept: &Path) -> Result<Vec<String>> {
    let kept = kept.to_str().context("the folder of the certificates")?;
    let all = ["run", "--accept-tos", "--dns", "exec", "--no-random-sleep", "--path", kept, "--server", authority];
    Ok(all.into_iter().chain(["--domains", name(designer)?]).map(str::to_owned).collect())
}

/// What lego said last that is a reason, without the time and the level before it.
fn reason(said: &str) -> Option<String> {
    let line = said.lines().rev().map(str::trim).find(|line| !line.is_empty())?;
    Some(shorten(line))
}

/// Gets a certificate for the designer, or a new one if it is time. `hook` is the program that lego tells what to say in
/// DNS: [`say`]. What goes wrong is left for the agent.
pub fn certify(designer: &Designer, authority: &str, lego: &Path, hook: &Path, kept: &Path, run: &Path) -> Result<()> {
    forget(&run.join(ASKED))?;
    let mut command = Command::new(lego);
    command.args(arguments(designer, authority, kept)?);
    command.env("EXEC_PATH", hook).env("EXEC_PROPAGATION_TIMEOUT", PATIENCE_S.to_string());
    command.env("EXEC_POLLING_INTERVAL", "5").env("LEGO_LOG_FORMAT", "text");
    let output = command.stdin(Stdio::null()).output().context("lego")?;
    let said = [output.stdout, output.stderr].concat();
    let said = String::from_utf8_lossy(&said);
    eprint!("{said}");
    forget(&run.join(ASKED))?;
    if output.status.success() {
        return forget(&run.join(PROBLEM));
    }
    let reason = reason(&said).unwrap_or_else(|| "lego did not say why".into());
    fs::write(run.join(PROBLEM), &reason)?;
    bail!("no certificate for {}: {reason}", designer.name)
}

fn forget(file: &Path) -> Result<()> {
    match fs::remove_file(file) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error).context("what was left behind"),
        _ => Ok(()),
    }
}

/// For lego: has something said in DNS (`present`), or not any more (`cleanup`).
pub fn say(designer: &Designer, what: &str, at: &str, text: &str, run: &Path) -> Result<()> {
    if at.trim_end_matches('.') != uflosc_core::challenge(&designer.name) {
        bail!("{at} is not where the certificate of {} is asked for", designer.name);
    }
    match what {
        "present" => {
            let new = run.join("new");
            fs::write(&new, text)?;
            Ok(fs::rename(new, run.join(ASKED))?)
        }
        "cleanup" => forget(&run.join(ASKED)),
        _ => bail!("{what:?} is nothing lego asks for"),
    }
}

/// What is to be said in DNS now, for the cloud.
pub fn asked(run: &Path) -> Option<String> {
    fs::read_to_string(run.join(ASKED)).ok().map(|text| text.trim().to_owned()).filter(|text| !text.is_empty())
}

/// Why there is no certificate, or no new one.
pub fn problem(designer: &Designer, run: &Path) -> Option<WayProblem> {
    let file = run.join(PROBLEM);
    let problem = fs::read_to_string(&file).ok().filter(|text| !text.is_empty())?;
    let since = fs::metadata(file).ok()?.modified().ok()?.duration_since(std::time::UNIX_EPOCH).ok()?;
    let time_ms = u64::try_from(since.as_millis()).ok();
    Some(WayProblem { name: designer.name.clone(), problem: shorten(&problem), time_ms })
}

#[cfg(test)]
mod tests {
    use std::os::unix::fs::PermissionsExt;

    use super::*;

    fn designer(name: &str) -> Designer {
        Designer { name: name.into(), address: [10, 202, 0, 2].into(), to: ([127, 0, 0, 1], 18110).into() }
    }

    fn folder(name: &str) -> PathBuf {
        let folder = std::env::temp_dir().join(format!("uflosc-designer-{name}-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        fs::create_dir_all(&folder).unwrap();
        folder
    }

    #[test]
    fn only_its_own_name_is_said() {
        let (run, cloud) = (folder("say"), designer("cloud.example.org"));
        assert_eq!(asked(&run), None);
        say(&cloud, "present", "_acme-challenge.cloud.example.org.", "abc", &run).unwrap();
        assert_eq!(asked(&run).as_deref(), Some("abc"));
        assert!(say(&cloud, "present", "_acme-challenge.example.org.", "x", &run).is_err());
        assert!(say(&cloud, "other", "_acme-challenge.cloud.example.org.", "x", &run).is_err());
        for _ in 0..2 {
            say(&cloud, "cleanup", "_acme-challenge.cloud.example.org.", "abc", &run).unwrap();
            assert_eq!(asked(&run), None);
        }
        fs::remove_dir_all(run).unwrap();
    }

    #[test]
    fn what_goes_wrong_is_left_for_the_agent() {
        let (run, cloud) = (folder("certify"), designer("cloud.example.org"));
        let program = |text: &str| {
            let file = run.join("lego");
            let _ = fs::remove_file(&file);
            fs::write(&file, format!("#!/bin/sh\n{text}\n")).unwrap();
            fs::set_permissions(&file, fs::Permissions::from_mode(0o700)).unwrap();
            file
        };
        let _one = crate::PROGRAMS.write().unwrap();
        let get = |lego: &Path| certify(&cloud, "https://ca.example/dir", lego, Path::new("/hook"), &run, &run);
        fs::write(run.join(ASKED), "old").unwrap();
        assert!(get(&program("echo working; echo 'acme: no such zone' >&2; exit 1")).is_err());
        assert_eq!(problem(&cloud, &run).unwrap().problem, "acme: no such zone");
        assert_eq!((asked(&run), files(&cloud, &run)), (None, None));
        // It is called with what the plan says, and afterwards nothing is wrong.
        let good = "test \"$EXEC_PATH\" = /hook && mkdir -p certificates && echo \"$*\" > certificates/cloud.example.org.crt \
                    && touch certificates/cloud.example.org.key";
        get(&program(&format!("cd {} && {good}", run.display()))).unwrap();
        assert_eq!(problem(&cloud, &run), None);
        let files = files(&cloud, &run).unwrap();
        let said = fs::read_to_string(&files.certificate).unwrap();
        assert!(said.ends_with("--server https://ca.example/dir --domains cloud.example.org\n"), "{said}");
        fs::write(&files.certificate, "another").unwrap();
        assert_ne!(super::files(&cloud, &run).unwrap().mark, files.mark);
        for bad in ["../x", "--domains", "a b", ""] {
            assert!(arguments(&designer(bad), "x", &run).is_err() && super::files(&designer(bad), &run).is_none());
        }
        fs::remove_dir_all(run).unwrap();
    }
}
