// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the agent made on this host. It touches nothing else: a machine is its own only if its driver still gives it
//! the identity written down when it was made – the name alone proves nothing.

use std::{
    collections::{BTreeMap, BTreeSet},
    io,
    path::PathBuf,
    sync::{Arc, Mutex, MutexGuard},
};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use serde::{Deserialize, Serialize};
use uflosc_agent::{facts, settings::write_private};
use uflosc_protocol::{Build, Machine, Phase, Wanted};

use crate::driver::{Driver, Machines, Vm};

/// Stands in the book while a wish is worked on, and is what remains if the agent ends in between.
const INTERRUPTED: &str = "the agent ended before this was done – ask again";

/// A machine the agent made, or was asked to make.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
struct Made {
    /// What the cloud calls it.
    name: String,
    /// Its identity in the driver; none: it was not made (yet).
    identity: Option<String>,
    /// The last wish taken up.
    answered: u64,
    /// Why it did not come true.
    problem: Option<String>,
    /// It is not in the plan any more, and was stopped for that.
    #[serde(default)]
    let_go: bool,
}

/// What is being done with a machine right now.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Doing {
    /// In words.
    pub text: String,
    /// The build of its image, while that goes on.
    pub build: Option<Build>,
}

impl From<&str> for Doing {
    fn from(text: &str) -> Self {
        Doing { text: text.into(), build: None }
    }
}

#[derive(Debug, Default)]
struct Pages {
    made: BTreeMap<String, Made>,
    /// What is being worked on, with what is done right now.
    doing: BTreeMap<String, Doing>,
}

/// The book, shared with the work that is going on.
#[derive(Debug, Clone)]
pub struct Book {
    path: PathBuf,
    pages: Arc<Mutex<Pages>>,
}

/// Something to do, taken from the cloud's orders.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Task {
    /// Bring a machine to what was asked.
    Reach(Wanted),
    /// Stop a machine that is not in the plan any more.
    LetGo(String),
}

impl Book {
    /// The book in this folder.
    pub fn open(folder: &std::path::Path) -> Result<Self> {
        let path = folder.join("machines.json");
        let made = match std::fs::read(&path) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => BTreeMap::new(),
            // Never begun anew: without it the agent would not know its own machines.
            read => serde_json::from_slice(&read?).context("the list of machines cannot be read")?,
        };
        Ok(Book { path, pages: Arc::new(Mutex::new(Pages { made, doing: BTreeMap::new() })) })
    }

    fn pages(&self) -> MutexGuard<'_, Pages> {
        self.pages.lock().expect("the book")
    }

    fn write(&self, id: &str, change: impl FnOnce(&mut Made)) -> Result<()> {
        let mut pages = self.pages();
        change(pages.made.get_mut(id).context("a machine that is not in the book")?);
        write_private(&self.path, &serde_json::to_vec_pretty(&pages.made)?).context("the list of machines")
    }

    /// What is being worked on, with what is done right now.
    pub fn doing(&self) -> BTreeMap<String, Doing> {
        self.pages().doing.clone()
    }

    /// How the agent's machines are, given all the driver's and what was being worked on **before** the driver was
    /// asked: what was finished since may look in `vms` as it was before.
    pub fn machines(&self, vms: &[Vm], doing: &BTreeMap<String, Doing>) -> Vec<Machine> {
        let pages = self.pages();
        let machine = |(id, made): (&String, &Made)| {
            let vm = made.identity.as_ref().and_then(|identity| vms.iter().find(|vm| vm.identity == *identity));
            let doing = doing.get(id).cloned();
            let phase = match vm {
                _ if doing.is_some() => Phase::Working,
                None => Phase::Missing,
                Some(vm) if vm.running => Phase::Running,
                Some(_) => Phase::Stopped,
            };
            Machine {
                id: id.clone(),
                name: vm.map_or(&made.name, |vm| &vm.name).clone(),
                phase,
                answered: made.answered,
                problem: made.problem.clone().filter(|_| doing.is_none()),
                build: doing.as_ref().and_then(|doing| doing.build.clone()),
                doing: doing.map(|doing| doing.text),
                console: vm.is_some_and(|vm| vm.running && vm.console),
            }
        };
        pages.made.iter().map(machine).collect()
    }

    /// What a machine is to the driver, if it was made.
    pub fn identity(&self, id: &str) -> Option<String> {
        self.pages().made.get(id)?.identity.clone()
    }

    /// The machines of the orders that were made: what they are to the driver, by their ids in the cloud.
    pub fn identities(&self, orders: &[Wanted]) -> BTreeMap<String, String> {
        let pages = self.pages();
        let made = |wanted: &Wanted| Some((wanted.id.clone(), pages.made.get(&wanted.id)?.identity.clone()?));
        orders.iter().filter_map(made).collect()
    }

    /// Takes up what is new in the orders. Every wish is taken up once: what happens to a machine afterwards, by
    /// hand or by a failure, is reported and not undone.
    pub fn take_up(&self, orders: &[Wanted]) -> Result<Vec<Task>> {
        let mut pages = self.pages();
        let mut tasks = Vec::new();
        for wanted in orders {
            let known = pages.made.get(&wanted.id);
            if pages.doing.contains_key(&wanted.id) || known.is_some_and(|made| made.answered >= wanted.asked) {
                continue;
            }
            let identity = known.and_then(|made| made.identity.clone());
            let made = Made {
                name: wanted.name.clone(),
                identity,
                answered: wanted.asked,
                problem: Some(INTERRUPTED.into()),
                let_go: false,
            };
            pages.made.insert(wanted.id.clone(), made);
            pages.doing.insert(wanted.id.clone(), if wanted.on { "starting" } else { "stopping" }.into());
            tasks.push(Task::Reach(wanted.clone()));
        }
        let planned: BTreeSet<_> = orders.iter().map(|wanted| wanted.id.as_str()).collect();
        let Pages { made, doing } = &mut *pages;
        for (id, made) in made.iter_mut() {
            if planned.contains(id.as_str()) || made.let_go || doing.contains_key(id) {
                continue;
            }
            made.let_go = true;
            made.problem = None;
            if made.identity.is_some() {
                made.problem = Some(INTERRUPTED.into());
                doing.insert(id.clone(), "stopping: it is not in the plan any more".into());
                tasks.push(Task::LetGo(id.clone()));
            }
        }
        if !tasks.is_empty() {
            write_private(&self.path, &serde_json::to_vec_pretty(&pages.made)?).context("the list of machines")?;
        }
        Ok(tasks)
    }

    /// Does a task and writes down what came of it. Blocks, for as long as building an image takes.
    pub fn work(&self, task: &Task, driver: &Driver) {
        let (id, done) = match task {
            Task::Reach(wanted) => (&wanted.id, self.reach(wanted, driver)),
            Task::LetGo(id) => (id, self.stop(id, driver)),
        };
        let problem = done.err().map(|error| shorten(&format!("{error:#}")));
        if let Err(error) = self.write(id, |made| made.problem = problem) {
            eprintln!("{error:#}");
        }
        self.pages().doing.remove(id);
    }

    /// The agent's machine; none: it was never made.
    fn mine(&self, id: &str, session: &dyn Machines, driver: &Driver) -> Result<Option<Vm>> {
        let identity = self.pages().made.get(id).and_then(|made| made.identity.clone());
        let Some(identity) = identity else { return Ok(None) };
        match session.vms()?.into_iter().find(|vm| vm.identity == identity) {
            Some(vm) => Ok(Some(vm)),
            // Making it anew would hide that its data is gone.
            None => bail!("the machine is gone from {}: somebody removed it there", driver.name()),
        }
    }

    fn reach(&self, wanted: &Wanted, driver: &Driver) -> Result<()> {
        if !wanted.on {
            return self.stop(&wanted.id, driver);
        }
        let session = driver.connect()?;
        let vm = match self.mine(&wanted.id, &*session, driver)? {
            Some(vm) if vm.running => return Ok(()),
            Some(vm) => {
                session.resize(&vm, wanted)?;
                vm
            }
            None => {
                let say = |doing: Doing| drop(self.pages().doing.insert(wanted.id.clone(), doing));
                let vm = session.create(wanted, &say)?;
                self.write(&wanted.id, |made| made.identity = Some(vm.identity.clone()))?;
                say("starting".into());
                vm
            }
        };
        session.start(&vm)
    }

    fn stop(&self, id: &str, driver: &Driver) -> Result<()> {
        let session = driver.connect()?;
        match self.mine(id, &*session, driver)? {
            Some(vm) if vm.running => session.stop(&vm),
            _ => Ok(()),
        }
    }
}

/// The text with `~` for the home folder: its path says who the user is, and everyone in the cloud may read a report.
fn without_home(text: &str, home: &str) -> String {
    let home = home.trim_end_matches('/');
    if home.is_empty() {
        return text.into();
    }
    let mut parts = text.split(home);
    let mut said = parts.next().unwrap_or_default().to_owned();
    for part in parts {
        // `/home/ada` is not the beginning of `/home/adam` or `/home/ada-old`; a point may end a sentence.
        let longer = part.starts_with(|c: char| c.is_alphanumeric() || matches!(c, '-' | '_'));
        said.push_str(if longer { home } else { "~" });
        said.push_str(part);
    }
    said
}

/// A text as it may be reported: one line, not too long, without the path of the home folder.
pub(crate) fn shorten(text: &str) -> String {
    let home = facts::home().unwrap_or_default();
    let text = without_home(text, &home.to_string_lossy());
    let mut line = String::new();
    for c in text.chars().map(|c| if c.is_control() { ' ' } else { c }) {
        if line.len() + c.len_utf8() > 250 {
            break;
        }
        line.push(c);
    }
    line
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wanted(asked: u64, on: bool) -> Wanted {
        Wanted {
            id: "1".into(),
            name: "web".into(),
            recipe: "omaflake.nixos.small".into(),
            system: "nixos".into(),
            cpus: 1,
            memory_mib: 1024,
            disk_gib: 10,
            ssh_keys: vec![],
            networks: vec![],
            on,
            asked,
        }
    }

    #[test]
    fn a_wish_is_taken_up_once_and_survives_a_restart() {
        let folder = std::env::temp_dir().join(format!("uflosc-book-{}", uflosc_agent::now_ms()));
        let book = Book::open(&folder).unwrap();
        assert_eq!(book.take_up(&[wanted(1, true)]).unwrap().len(), 1);
        assert!(
            !book.doing().is_empty() && book.take_up(&[wanted(2, false)]).unwrap().is_empty(),
            "one thing at a time"
        );
        let vms = [Vm { name: "web".into(), identity: "other".into(), running: true, console: true }];
        assert_eq!(book.machines(&vms, &book.doing())[0].phase, Phase::Working);
        // The agent ends in the middle: the wish is not repeated, and what happened is said.
        let book = Book::open(&folder).unwrap();
        assert!(book.take_up(&[wanted(1, true)]).unwrap().is_empty());
        assert_eq!(book.machines(&vms, &book.doing())[0].problem.as_deref(), Some(INTERRUPTED));
        assert_eq!(book.take_up(&[wanted(2, true)]).unwrap().len(), 1);
        std::fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn the_home_folder_is_not_told() {
        let said = |text| without_home(text, "/home/ada");
        assert_eq!(said("path:/home/ada/.omaflake/a and /home/ada"), "path:~/.omaflake/a and ~");
        assert_eq!(said("/home/adam /home/ada-old /home/ada."), "/home/adam /home/ada-old ~.");
        assert_eq!(without_home("/home/ada/x", "/home/ada/"), "~/x");
        // Without a home folder, or with the root as one, nothing is replaced.
        assert_eq!((without_home("/a", ""), without_home("/a", "/")), ("/a".into(), "/a".into()));
        let home = facts::home().unwrap();
        assert_eq!(shorten(&format!("{}/x", home.display())), "~/x");
    }

    #[test]
    fn texts_are_one_short_line() {
        assert_eq!(shorten("a\nb"), "a b");
        assert!(shorten(&"ä".repeat(500)).len() <= 250);
    }
}
