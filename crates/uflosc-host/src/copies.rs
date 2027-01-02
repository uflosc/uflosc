// SPDX-License-Identifier: AGPL-3.0-or-later
//! The zones of DNS that are managed elsewhere. NSD fetches them and answers for them as they are; this runs it, listens to
//! what it complains about, and asks it how the zones are. That is written down for the agent, which has no other way to NSD:
//! who can talk to it could also change what it does.

use std::{
    collections::BTreeMap,
    fs,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::Path,
    process::{Command, ExitStatus, Stdio},
    sync::mpsc::{RecvTimeoutError, channel},
    time::{Duration, Instant},
};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use time::{Date, Month, Time};
use tokio::signal::unix::{SignalKind, signal};
use uflosc_agent::now_ms;
use uflosc_protocol::{Copied, CopyState};

use crate::{book::shorten, dns, hypervisor::write};

/// The folder of the name server. The agent may read there.
pub const FOLDER: &str = "/run/uflosc-dns";

/// How the zones are, in that folder.
pub const STATE: &str = "copies.json";

const EVERY: Duration = Duration::from_secs(5);
/// How long a zone may go without an answer before that is said.
const PATIENCE: Duration = Duration::from_secs(60);

/// Runs NSD until it ends. `folder` has its configuration, `store` what it fetched.
pub async fn run(program: &Path, folder: &Path, store: &Path, copies: Vec<Copied>) -> Result<ExitStatus> {
    // systemd tells everybody in the unit to stop. NSD then writes down how its zones are, and this one waits for that.
    let stays = signal(SignalKind::terminate())?;
    let mut command = Command::new(program);
    command.arg("-d").arg("-c").arg(folder.join("nsd.conf")).stdin(Stdio::null()).stderr(Stdio::piped());
    let (state, socket) = (folder.join(STATE), store.join(dns::SOCKET));
    let ended = tokio::task::spawn_blocking(move || watch(command, &state, &socket, &copies)).await?;
    drop(stays);
    ended
}

fn watch(mut command: Command, state: &Path, socket: &Path, copies: &[Copied]) -> Result<ExitStatus> {
    let mut child = command.spawn().context("NSD cannot be started")?;
    let said = child.stderr.take().context("what NSD says")?;
    let (says, told) = channel();
    std::thread::spawn(move || {
        for line in BufReader::new(said).split(b'\n').map_while(Result::ok) {
            let line = String::from_utf8_lossy(&line).into_owned();
            eprintln!("{line}");
            if says.send(line).is_err() {
                return;
            }
        }
    });
    let mut watched = Watched::default();
    let mut next = Instant::now();
    // It remembers how long it wanted to wait after the last failures, but it was started because something is different now.
    let mut fetch: Vec<&str> = copies.iter().map(|copy| copy.zone.as_str()).collect();
    loop {
        match told.recv_timeout(next.saturating_duration_since(Instant::now())) {
            Ok(line) => watched.hear(&line, now_ms()),
            Err(RecvTimeoutError::Disconnected) => break,
            Err(RecvTimeoutError::Timeout) => {}
        }
        if Instant::now() >= next {
            next = Instant::now() + EVERY;
            fetch.retain(|zone| tell(socket, "transfer", zone).is_err());
            let ask = |copy: &Copied| tell(socket, "zonestatus", &copy.zone).unwrap_or_default();
            let states: Vec<_> = copies.iter().map(|copy| watched.state(copy, &ask(copy), Instant::now())).collect();
            if let Err(error) = write(state, &states) {
                eprintln!("how the zones from elsewhere are cannot be written down: {error:#}");
            }
        }
    }
    Ok(child.wait()?)
}

/// Tells NSD to do something about a zone, and returns what it says.
fn tell(socket: &Path, what: &str, zone: &str) -> Result<String> {
    let mut stream = UnixStream::connect(socket)?;
    stream.set_read_timeout(Some(Duration::from_secs(2)))?;
    stream.set_write_timeout(Some(Duration::from_secs(2)))?;
    stream.write_all(format!("NSDCT1 {what} {zone}\n").as_bytes())?;
    let mut answer = String::new();
    stream.take(10_000).read_to_string(&mut answer)?;
    Ok(answer)
}

#[derive(Default)]
struct Watched {
    /// Why fetching a zone failed last, and when, by the name of the zone.
    failed: BTreeMap<String, (u64, String)>,
    /// Since when a zone is not as it should be.
    waiting: BTreeMap<String, Instant>,
}

impl Watched {
    fn hear(&mut self, line: &str, now: u64) {
        let Some((zone, why)) = failure(line) else { return };
        // It says this after every other reason that has to do with the key.
        let again = why.is_none() && self.failed.get(zone).is_some_and(|(at, _)| now.saturating_sub(*at) < 2000);
        if !again {
            let why = why.unwrap_or_else(|| "the answer is not signed with the key".into());
            self.failed.insert(zone.to_owned(), (now, shorten(&why)));
        }
    }

    fn state(&mut self, copy: &Copied, answer: &str, now: Instant) -> CopyState {
        let says = |what: &str| answer.lines().find_map(|line| line.trim().strip_prefix(what)).map(str::trim);
        let at = |what| numbered(says(what)?);
        // The first is what it knows of, the second what it has: after a loss these are not the same.
        let (served, state) = (at("served-serial:"), says("state:").unwrap_or_default());
        let serial = at("commit-serial:").map(|(serial, _)| serial);
        let checked_ms = served.filter(|_| serial.is_some()).map(|(_, at)| at);
        let well = state == "ok" && serial.is_some();
        let problem = if well {
            self.waiting.remove(&copy.id);
            None
        } else {
            let since = *self.waiting.entry(copy.id.clone()).or_insert(now);
            let failed = self.failed.get(&copy.zone).filter(|(at, _)| *at >= checked_ms.unwrap_or_default());
            let silent = || match answer.is_empty() {
                true => "the name server of this host does not say how it is".to_owned(),
                false => "nobody answers where it is managed".to_owned(),
            };
            let patient = now.saturating_duration_since(since) < PATIENCE;
            failed.map(|(_, why)| why.clone()).or_else(|| (!patient).then(silent))
        };
        CopyState { id: copy.id.clone(), serial, checked_ms, expired: state == "expired", problem }
    }
}

/// `"5 since 2027-01-02T00:59:48"`, as the number and the time in milliseconds since 1970. NSD runs with the time of UTC.
fn numbered(text: &str) -> Option<(u32, u64)> {
    let (serial, since) = text.trim_matches('"').split_once(" since ")?;
    let (date, clock) = since.split_once('T')?;
    let mut date = date.splitn(3, '-').map(str::parse::<u16>);
    let mut clock = clock.splitn(3, ':').map(str::parse::<u8>);
    let (year, month, day) = (date.next()?.ok()?, date.next()?.ok()?, date.next()?.ok()?);
    let month = Month::try_from(u8::try_from(month).ok()?).ok()?;
    let date = Date::from_calendar_date(year.into(), month, day.try_into().ok()?).ok()?;
    let time = Time::from_hms(clock.next()?.ok()?, clock.next()?.ok()?, clock.next()?.ok()?).ok()?;
    let at = date.with_time(time).assume_utc().unix_timestamp();
    Some((serial.parse().ok()?, u64::try_from(at).ok()? * 1000))
}

/// Which zone could not be fetched, in what NSD says, and why; no reason: the answer was not signed as it should be.
fn failure(line: &str) -> Option<(&str, Option<String>)> {
    let said = line.split_once("error: ")?.1;
    if let Some((zone, rest)) = said.split_once(": Could not tcp connect to ") {
        let (at, why) = rest.split_once(": ").unwrap_or((rest, "no connection"));
        return Some((zone, Some(format!("{at} cannot be reached: {why}"))));
    }
    let said = said.strip_prefix("xfrd: zone ")?;
    let (zone, said) = said.split_at(said.find([',', ' '])?);
    let why = if said == " has expired" {
        return None;
    } else if let Some((code, from)) = said.strip_prefix(" received error code ").and_then(|s| s.rsplit_once(" from "))
    {
        match code {
            "REFUSED" => format!("{from} refuses: this host or its key has to be named there"),
            "SERVER NOT AUTHORITATIVE FOR ZONE" => format!("{from} does not answer for this zone"),
            code => format!("{from} says {code}"),
        }
    } else if let Some((from, error)) = said.strip_prefix(", from ").and_then(|said| said.split_once(": ")) {
        match error {
            "bad tsig signature" => return Some((zone, None)),
            "tsig error (Bad Key)" => format!("{from} does not know the key"),
            "tsig error (Bad Signature)" => format!("{from} has another secret for the key"),
            "tsig error (Bad Time)" => format!("the clocks of this host and of {from} are apart"),
            error => format!("{from}: {error}"),
        }
    } else {
        said.trim_start_matches([',', ' ']).to_owned()
    };
    Some((zone, Some(why)))
}

/// How the zones are, as it was written down; none of them is left out.
pub fn states(copies: &[Copied], folder: &Path) -> Vec<CopyState> {
    let known = fs::read(folder.join(STATE)).ok();
    let found = known.as_deref().and_then(|file| serde_json::from_slice::<Vec<CopyState>>(file).ok());
    let unknown = |copy: &Copied| CopyState {
        id: copy.id.clone(),
        serial: None,
        checked_ms: None,
        expired: false,
        problem: known.is_none().then(|| "the name server of this host does not run".into()),
    };
    let state = |copy: &Copied| found.iter().flatten().find(|state| state.id == copy.id).cloned();
    copies.iter().map(|copy| state(copy).unwrap_or_else(|| unknown(copy))).collect()
}

/// Takes away what was fetched of zones that are not wanted any more.
pub fn forget(copies: &[Copied], store: &Path) -> Result<()> {
    for file in fs::read_dir(store)? {
        let path = file?.path();
        let id = path.file_name().and_then(|name| name.to_str()).and_then(|name| name.strip_suffix(dns::COPY));
        if id.is_some_and(|id| copies.iter().all(|copy| copy.id != id)) {
            fs::remove_file(&path)?;
        }
    }
    Ok(())
}

/// The name of the file a zone is kept in: another one of the same name begins anew, whatever its serial number.
pub(crate) fn file(copy: &Copied) -> Result<String> {
    let known = |b: u8| b.is_ascii_alphanumeric() || b == b'-' || b == b'_';
    if copy.id.is_empty() || copy.id.len() > 100 || !copy.id.bytes().all(known) {
        bail!("{:?} is not the id of a zone", copy.id);
    }
    Ok(format!("{}{}", copy.id, dns::COPY))
}

#[cfg(test)]
mod tests {
    use super::*;

    fn copy(id: &str) -> Copied {
        let from = vec![[203, 0, 113, 9].into()];
        Copied { id: id.into(), zone: "example.org".into(), ipv6: None, from, keys: vec![] }
    }

    #[test]
    fn it_says_why_a_zone_does_not_come() {
        let line = |text: &str| format!("[2027-01-02 00:59:09.874] nsd[1073121]: error: {text}");
        let why = |text: &str| {
            let line = line(text);
            let (zone, why) = failure(&line).unwrap();
            assert_eq!(zone, "example.org");
            why.unwrap_or_default()
        };
        assert_eq!(
            why("example.org: Could not tcp connect to 203.0.113.9: Connection refused"),
            "203.0.113.9 cannot be reached: Connection refused"
        );
        let refused = why("xfrd: zone example.org received error code REFUSED from 203.0.113.9");
        assert!(refused.starts_with("203.0.113.9 refuses"), "{refused}");
        let key = why("xfrd: zone example.org, from 203.0.113.9: tsig error (Bad Key)");
        assert_eq!(key, "203.0.113.9 does not know the key");
        assert_eq!(why("xfrd: zone example.org, from 203.0.113.9: bad tsig signature"), "");
        assert!(failure(&line("xfrd: zone example.org has expired")).is_none());
        assert!(failure("[x] nsd[1]: notice: nsd starting (NSD 4.15.4)").is_none());
    }

    #[test]
    fn how_a_zone_is_follows_what_nsd_answers() {
        let (mut watched, now) = (Watched::default(), Instant::now());
        let answer = |state: &str, served: &str, commit: &str| {
            format!("zone:\texample.org\n\tstate: {state}\n\tserved-serial: {served}\n\tcommit-serial: {commit}\n")
        };
        let (five, at) = ("\"5 since 2027-01-02T00:59:48\"", 1_798_851_588_000);
        let none = answer("refreshing", "none", "none");
        assert_eq!(watched.state(&copy("c"), &none, now).problem, None, "it has only just begun");
        let late = watched.state(&copy("c"), &none, now + PATIENCE);
        assert_eq!(late.problem.as_deref(), Some("nobody answers where it is managed"));
        watched.hear("x error: xfrd: zone example.org, from 203.0.113.9: tsig error (Bad Signature)", at - 9000);
        watched.hear("x error: xfrd: zone example.org, from 203.0.113.9: bad tsig signature", at - 9000);
        let wrong = watched.state(&copy("c"), &none, now);
        assert_eq!(wrong.problem.as_deref(), Some("203.0.113.9 has another secret for the key"));
        let good = watched.state(&copy("c"), &answer("ok", five, five), now);
        let expected =
            CopyState { id: "c".into(), serial: Some(5), checked_ms: Some(at), expired: false, problem: None };
        assert_eq!(good, expected);
        // What failed before the last success does not count any more.
        assert_eq!(watched.state(&copy("c"), &answer("refreshing", five, five), now).problem, None);
        watched.hear("x error: example.org: Could not tcp connect to 203.0.113.9: Connection refused", at + 9000);
        let gone = watched.state(&copy("c"), &answer("expired", five, five), now);
        assert!(gone.expired && gone.serial == Some(5) && gone.problem.is_some());
        // It remembers the number, and has lost the zone.
        let lost = watched.state(&copy("c"), &answer("ok", five, "none"), now);
        assert!(lost.serial.is_none() && lost.checked_ms.is_none() && lost.problem.is_some());
        assert!(numbered("none").is_none() && numbered("\"5 since 2027-13-02T00:59:48\"").is_none());
    }

    #[test]
    fn only_zones_that_are_wanted_are_kept() {
        let folder = std::env::temp_dir().join(format!("uflosc-copies-{}", std::process::id()));
        fs::create_dir_all(&folder).unwrap();
        for name in ["a.copy", "b.copy", "xfrd.state"] {
            fs::write(folder.join(name), "").unwrap();
        }
        forget(&[copy("a")], &folder).unwrap();
        assert!(folder.join("a.copy").exists() && folder.join("xfrd.state").exists());
        assert!(!folder.join("b.copy").exists());
        assert!(states(&[copy("a")], &folder)[0].problem.is_some(), "nobody runs");
        let known = CopyState { id: "a".into(), serial: Some(7), checked_ms: None, expired: false, problem: None };
        write(&folder.join(STATE), &vec![known.clone()]).unwrap();
        let states = states(&[copy("a"), copy("new")], &folder);
        assert!(states[0] == known && states[1].id == "new" && states[1].problem.is_none());
        fs::remove_dir_all(&folder).unwrap();
        assert!(file(&copy("../x")).is_err() && file(&copy("")).is_err() && file(&copy("a-1")).is_ok());
    }
}
