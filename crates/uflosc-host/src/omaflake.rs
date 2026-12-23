// SPDX-License-Identifier: AGPL-3.0-or-later
//! omaflake as the agent uses it: a few methods of its API (<https://omaflake.dev/api/>) over the socket of its
//! service. Answers are read as JSON, field by field, so that a newer omaflake with more fields fits as well.
//!
//! The socket reaches every virtual machine of the user. This file only knows how; which ones the agent may touch,
//! [`crate::book`] says.
//!
//! The connection is written here because the crate `omaflake-sdk` cannot be used so far: up to 0.9.7 it asks for
//! exactly serde 1.0.229, which was withdrawn from crates.io.

use std::{
    cell::RefCell,
    io::{BufRead, BufReader, Read, Write},
    os::unix::net::UnixStream,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use serde_json::{Value, json};
use uflosc_protocol::{Build, HOST_LIST_MAX, Recipe, Wanted};

use crate::book::{Doing, shorten};

/// Where omaflake's service is.
#[derive(Debug, Clone, Default)]
pub struct Omaflake {
    /// Its socket; none: `omaf service start` says it, and starts the service if it does not run.
    pub socket: Option<PathBuf>,
}

/// A connection to the service.
#[derive(Debug)]
pub struct Session {
    lines: RefCell<BufReader<UnixStream>>,
    /// The version of omaflake.
    pub version: String,
}

/// The longest answer read: lists of recipes are long.
const ANSWER_MAX: u64 = 64 * 1024 * 1024;

/// How long an answer may take. Building is a job and answers at once; shutting a machine down takes a minute.
const ANSWER_WITHIN: Duration = Duration::from_secs(300);

/// A virtual machine of omaflake, whoever made it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Vm {
    /// Its name: what the API's methods take.
    pub name: String,
    /// What it stays, whatever it is called: the words of its omaflake ID.
    pub identity: String,
    /// Whether it runs.
    pub running: bool,
}

fn text(value: &Value, field: &str) -> anyhow::Result<String> {
    let text = value[field].as_str().filter(|text| !text.is_empty());
    Ok(text.with_context(|| format!("omaflake's answer has no {field}"))?.to_owned())
}

/// A machine in an answer. The omaflake ID is `vm:<name>:<words>`: the name may change, the words do not.
fn vm(value: &Value) -> anyhow::Result<Vm> {
    let id = text(value, "omaflakeId")?;
    let identity = id.rsplit(':').next().unwrap_or_default().to_owned();
    if identity.is_empty() {
        bail!("omaflake's answer has no ID of the machine");
    }
    Ok(Vm { name: text(value, "name")?, identity, running: value["status"] == "running" })
}

impl Omaflake {
    fn socket(&self) -> anyhow::Result<PathBuf> {
        if let Some(socket) = &self.socket {
            return Ok(socket.clone());
        }
        // A service of the system finds few programs; omaflake's installer puts the command here.
        let installed = Path::new("/usr/local/bin/omaf");
        let program = if installed.exists() { installed } else { Path::new("omaf") };
        let output = std::process::Command::new(program).args(["service", "start", "--json"]).output();
        let output = output.context("omaflake is not installed: there is no command omaf")?;
        if !output.status.success() {
            bail!("omaflake's service does not start: {}", String::from_utf8_lossy(&output.stderr).trim());
        }
        let answer: Value = serde_json::from_slice(&output.stdout).context("the answer of omaf service start")?;
        Ok(text(&answer, "socket")?.into())
    }

    /// Connects.
    pub fn connect(&self) -> anyhow::Result<Session> {
        let stream = UnixStream::connect(self.socket()?).context("omaflake's service cannot be reached")?;
        stream.set_read_timeout(Some(ANSWER_WITHIN))?;
        stream.set_write_timeout(Some(ANSWER_WITHIN))?;
        let session = Session { lines: RefCell::new(BufReader::new(stream)), version: String::new() };
        let hello = json!({ "client": "uflosc", "clientVersion": env!("CARGO_PKG_VERSION"), "apiVersion": 1 });
        let answer = session.call("initialize", hello)?;
        Ok(Session { version: text(&answer, "omafVersion")?, ..session })
    }
}

impl Session {
    fn call(&self, method: &str, params: Value) -> anyhow::Result<Value> {
        // One request at a time, so one id is enough; what has none is an event nobody asked for.
        let mut lines = self.lines.borrow_mut();
        let request = json!({ "jsonrpc": "2.0", "id": 1, "method": method, "params": params });
        lines.get_mut().write_all(format!("{request}\n").as_bytes()).context("omaflake's service is gone")?;
        loop {
            let mut line = String::new();
            let read = lines.by_ref().take(ANSWER_MAX).read_line(&mut line);
            if read.with_context(|| format!("omaflake does not answer ({method})"))? == 0 {
                bail!("omaflake's service is gone");
            }
            let mut answer: Value = serde_json::from_str(&line).context("omaflake's answer cannot be read")?;
            if let Some(error) = answer.get("error") {
                // The message is omaflake's, for people; the method says where it came from.
                bail!("omaflake ({method}): {}", error["message"].as_str().unwrap_or("an error without a message"));
            }
            if answer["id"] == 1 {
                return Ok(answer["result"].take());
            }
        }
    }

    /// Every virtual machine of the user.
    pub fn vms(&self) -> anyhow::Result<Vec<Vm>> {
        let answer = self.call("vms.list", Value::Null)?;
        answer["vms"].as_array().context("omaflake's answer has no vms")?.iter().map(vm).collect()
    }

    fn all_recipes(&self) -> anyhow::Result<Vec<Value>> {
        let mut answer = self.call("recipes.list", Value::Null)?;
        match answer["recipes"].take() {
            Value::Array(recipes) => Ok(recipes.into_iter().filter(|recipe| recipe["runsHere"] == true).collect()),
            _ => bail!("omaflake's answer has no recipes"),
        }
    }

    /// What machines can be made from here: the recipes that are installed and run on this host.
    pub fn recipes(&self) -> anyhow::Result<Vec<Recipe>> {
        let mut recipes: Vec<_> = self
            .all_recipes()?
            .iter()
            .filter_map(|recipe| {
                let system = recipe["kind"].as_str()?.to_owned();
                Some(Recipe { id: recipe["base"].as_str()?.to_owned(), system, built: recipe["image"].is_string() })
            })
            .collect();
        recipes.sort_by(|a, b| a.id.cmp(&b.id));
        recipes.dedup_by(|a, b| a.id == b.id);
        recipes.truncate(HOST_LIST_MAX);
        Ok(recipes)
    }

    /// The image of a recipe, built if there is none; `say` hears how far that is.
    fn image(&self, recipe: &Value, say: &dyn Fn(Doing)) -> anyhow::Result<String> {
        if let Some(image) = recipe["image"].as_str() {
            return Ok(image.to_owned());
        }
        say("building the image".into());
        let job = self.call("images.build", json!({ "recipe": text(recipe, "id")? }))?;
        let id = text(&job, "id")?;
        // Told by what changes, not by omaflake's times: a clock that is set does not make a build look stuck.
        let (mut seen, mut since) = (Value::Null, Instant::now());
        loop {
            let jobs = self.call("jobs.list", Value::Null)?;
            let job = jobs.as_array().and_then(|jobs| jobs.iter().find(|job| job["id"] == id.as_str()));
            let job = job.context("the build is gone from omaflake's list")?;
            match job["state"].as_str() {
                Some("finished") => return text(&job["result"], "image"),
                Some("failed" | "cancelled") => {
                    bail!("the image was not built: {}", job["error"].as_str().unwrap_or("cancelled"))
                }
                Some("queued") => say("waiting for another build".into()),
                _ => {
                    let now = json!([job["state"], job["lastOutput"], job["logLines"], job["progress"]]);
                    if now != seen {
                        (seen, since) = (now, Instant::now());
                    }
                    say(building(job, since.elapsed()));
                }
            }
            std::thread::sleep(std::time::Duration::from_secs(2));
        }
    }

    /// Makes a machine, switched off. It shares no folder with the host and gets no microphone or camera, whatever
    /// the recipe says: a cloud does not reach into the computer it runs on.
    pub fn create(&self, wanted: &Wanted, say: &dyn Fn(Doing)) -> anyhow::Result<Vm> {
        let memory = whole_gib(wanted)?;
        let recipes = self.all_recipes()?;
        let named = |field: &str| recipes.iter().find(|recipe| recipe[field] == wanted.recipe.as_str());
        let recipe = named("id").or_else(|| named("base"));
        let recipe =
            recipe.with_context(|| format!("the recipe {} is not installed in omaflake here", wanted.recipe))?;
        if recipe["kind"] != wanted.system.as_str() {
            bail!("the recipe {} makes another system than {}", wanted.recipe, wanted.system);
        }
        // Before a build that takes long; omaflake checks again when it makes the machine.
        if self.vms()?.iter().any(|vm| vm.name == wanted.name) {
            bail!("omaflake has a virtual machine called {} that uflosc did not make – it stays as it is", wanted.name);
        }
        let image = self.image(recipe, say)?;
        say("making the machine".into());
        let settings = json!({
            "kind": wanted.system, "cpus": wanted.cpus, "memoryGB": memory, "diskGB": wanted.disk_gib,
            "network": "shared", "share": false, "ephemeral": false, "user": recipe["user"], "display": "none",
            "audio": false, "microphone": false, "clipboard": false, "camera": false, "midi": false,
        });
        let new = json!({ "name": wanted.name, "image": image, "settings": settings, "volumes": [], "start": false });
        vm(&self.call("vms.create", new)?)
    }

    /// Gives a machine that is off the size it should have. A disk only grows; omaflake refuses the rest.
    pub fn resize(&self, name: &str, wanted: &Wanted) -> anyhow::Result<()> {
        let size =
            json!({ "name": name, "cpus": wanted.cpus, "memoryGb": whole_gib(wanted)?, "diskGb": wanted.disk_gib });
        self.call("vms.set", size).map(drop)
    }

    /// Starts a machine, without a window.
    pub fn start(&self, name: &str) -> anyhow::Result<()> {
        self.call("vms.start", json!({ "name": name, "display": "none" })).map(drop)
    }

    /// Shuts a machine down.
    pub fn stop(&self, name: &str) -> anyhow::Result<()> {
        self.call("vms.stop", json!({ "name": name })).map(drop)
    }
}

/// How a build goes, that has said nothing new for so long.
fn building(job: &Value, quiet: Duration) -> Doing {
    let progress = &job["progress"];
    let title = progress["title"].as_str().unwrap_or_default();
    let done = progress["fraction"].as_f64().map_or(String::new(), |f| format!(" {:.0} %", f * 100.0));
    let build = Build {
        quiet_s: quiet.as_secs(),
        packages_done: progress["done"].as_u64().unwrap_or_default(),
        packages: progress["of"].as_u64().unwrap_or_default(),
        last_line: job["lastLine"].as_str().map(shorten).filter(|line| !line.trim().is_empty()),
    };
    let text = format!("building the image{done}{}{title}", if title.is_empty() { "" } else { ": " });
    Doing { text: shorten(&text), build: Some(build) }
}

/// omaflake counts memory in whole gigabytes. Never rounded: the machine would not be what the plan says.
fn whole_gib(wanted: &Wanted) -> anyhow::Result<u64> {
    if !wanted.memory_mib.is_multiple_of(1024) {
        bail!("omaflake gives memory in whole GiB, not {} MiB", wanted.memory_mib);
    }
    Ok(wanted.memory_mib / 1024)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_build_is_told_in_words_and_numbers() {
        // Fields as in omaflake's own test data for jobs.list.
        let job = json!({ "state": "running", "lastLine": "building\t'/nix/store/a.drv'",
            "progress": { "step": 2, "total": 4, "title": "Building packages", "done": 120, "of": 400, "fraction": 0.325 } });
        let doing = building(&job, Duration::from_millis(125_900));
        assert_eq!(doing.text, "building the image 32 %: Building packages");
        let last_line = Some("building '/nix/store/a.drv'".into());
        assert_eq!(doing.build, Some(Build { quiet_s: 125, packages_done: 120, packages: 400, last_line }));
        // Just begun, it has nothing to say yet.
        let doing = building(&json!({ "state": "running" }), Duration::ZERO);
        assert_eq!((doing.text.as_str(), doing.build), ("building the image", Some(Build::default())));
    }
}
