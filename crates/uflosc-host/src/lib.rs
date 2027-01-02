// SPDX-License-Identifier: AGPL-3.0-or-later
//! The parts of the agent on a host: joining, and one round of reporting and taking up what the cloud wants.
//! `main.rs` is the program.

use std::{
    collections::BTreeMap,
    io,
    path::{Path, PathBuf},
    time::{Duration, Instant},
};

use kernoid_core::{Sha256Hash, base64url, from_base64url};
use kernoid_crypt::pq::HybridKeys;
use kernoid_runtime::{
    bail,
    error::{Context, Error, Result},
};
use serde::{Deserialize, Serialize};
use uflosc_agent::{ask, facts, now_ms, retry_after, settings::write_private};
use uflosc_protocol::{
    Certificate, CopyState, Envelope, HOST, HOST_JOIN_PATH, HOST_REPORT_EVERY_S, HOST_REPORT_PATH, Here, HostFacts,
    HostJoin, HostOrders, HostReport, HostWelcome, Invite, LinkOrders, Machine, PortProblem, Recipe, SealedKey, Seen,
    Told, Tried, WayProblem, key_context,
};

mod announce;
pub mod book;
mod certificates;
pub mod console;
pub mod copies;
pub mod designer;
pub mod dns;
pub mod driver;
pub mod hypervisor;
pub mod link;
pub mod network;
pub mod omaflake;
pub mod ports;
pub mod resolver;
mod room;
pub mod rules;
pub mod serial;
pub mod units;
pub mod ways;
pub mod whereabouts;

/// A program that one test starts has, until it runs, a copy of every socket the other tests have open: a port closed in that
/// moment stays taken for some milliseconds. So a test that starts programs writes here, and one that closes a port and
/// opens it again reads. The program that has the ports (`uflosc-host ports`) starts no others.
#[cfg(test)]
static PROGRAMS: std::sync::RwLock<()> = std::sync::RwLock::new(());

use book::{Book, Task, shorten};
use dns::Secret;
use driver::{Driver, Vm};
use link::Gateway;
use room::Room;
use whereabouts::Whereabouts;

/// How long the list of recipes is good for: reading it is more work for the driver than the machines.
const RECIPES_FOR: Duration = Duration::from_secs(120);

/// How long what the web server of the host shows is good for.
const CERTIFICATES_FOR: Duration = Duration::from_secs(30);

/// How long to wait for the cloud at the other end of a new link.
const LINK_WAIT: Duration = Duration::from_secs(60);

/// A host that has joined: which cloud, who it is there, and its key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Host {
    /// Where the cloud is.
    pub url: String,
    /// The identity of the cloud's key: nobody else is obeyed.
    pub cloud: Sha256Hash,
    /// The host it is.
    pub host: String,
    /// The seed of its key, base64url.
    seed: String,
}

impl std::fmt::Debug for Host {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Host").field("url", &self.url).field("host", &self.host).finish_non_exhaustive()
    }
}

fn file(folder: &Path) -> PathBuf {
    folder.join("host.json")
}

impl Host {
    /// The host kept in this folder, if it has joined.
    pub fn load(folder: &Path) -> Result<Option<Self>> {
        match std::fs::read(file(folder)) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            read => Ok(Some(serde_json::from_slice(&read?).context("the agent's state cannot be read")?)),
        }
    }

    /// Keeps the host, readable by its user only.
    pub fn save(&self, folder: &Path) -> Result<()> {
        write_private(&file(folder), &serde_json::to_vec_pretty(self)?).context("the agent's state")
    }

    /// Joins the cloud of an invite. A host belongs to one cloud: `before` has to be of the same.
    pub async fn join(before: Option<Host>, invite: &str, link: &Gateway) -> Result<Host> {
        let invite = Invite::decode(invite)?;
        if before.as_ref().is_some_and(|before| before.cloud != invite.cloud) {
            bail!("this host belongs to another cloud – use another folder with --state");
        }
        let keys = before.as_ref().map_or_else(|| Ok(HybridKeys::generate(HOST)), Host::keys)?;
        let join = HostJoin { invite: invite.id, time_ms: now_ms() };
        let message = Envelope::seal(&join, &keys).with_proof(&invite.secret);
        let mut answer = ask(&invite.url, HOST_JOIN_PATH, &message, &invite.cloud).await;
        if let Some(orders) = &invite.link
            && answer.is_err()
        {
            // The cloud is behind a link, and learns of this host with its next report only.
            link.link.take_up(orders, &*link.units)?;
            let until = Instant::now() + LINK_WAIT;
            while answer.is_err() && Instant::now() < until {
                tokio::time::sleep(Duration::from_secs(2)).await;
                answer = ask(&invite.url, HOST_JOIN_PATH, &message, &invite.cloud).await;
            }
        }
        let welcome: HostWelcome = answer?;
        if welcome.answers_ms != join.time_ms {
            bail!("the answer is to another question");
        }
        Ok(Host { url: invite.url, cloud: invite.cloud, host: welcome.host, seed: base64url(&keys.seed()) })
    }

    fn keys(&self) -> Result<HybridKeys> {
        let seed = from_base64url(&self.seed).and_then(|seed| seed.try_into().ok()).context("the agent's key")?;
        Ok(HybridKeys::from_seed(HOST, seed))
    }

    /// Reports once and returns what the cloud wants here.
    pub async fn report(&self, facts: HostFacts, machines: Vec<Machine>) -> Result<HostOrders> {
        self.report_with(facts, machines, More::default()).await
    }

    /// The same, with what there is to say of zones of DNS.
    async fn report_with(
        &self,
        facts: HostFacts,
        machines: Vec<Machine>,
        More { takes_secrets, serials, copies, here, seen, tried, told, consoles, challenge }: More,
    ) -> Result<HostOrders> {
        let key = base64url(&self.keys()?.receiving().0);
        let (receiving, consoles) = (takes_secrets.then(|| key.clone()), consoles.then_some(key));
        let (host, time_ms) = (self.host.clone(), now_ms());
        let report = HostReport {
            host,
            time_ms,
            facts,
            machines,
            receiving,
            serials,
            copies,
            here,
            seen,
            tried,
            told,
            consoles,
            challenge,
        };
        let message = Envelope::seal(&report, &self.keys()?);
        let orders: HostOrders = ask(&self.url, HOST_REPORT_PATH, &message, &self.cloud).await?;
        if orders.host != self.host || orders.answers_ms != report.time_ms {
            bail!("the answer is to another question");
        }
        Ok(orders)
    }
}

/// What a host says of its zones of DNS, and of where it and others are.
#[derive(Default)]
struct More {
    takes_secrets: bool,
    serials: BTreeMap<String, u32>,
    copies: Option<Vec<CopyState>>,
    here: Option<Here>,
    seen: Vec<Seen>,
    tried: Vec<Tried>,
    told: Vec<Told>,
    /// Whether the consoles of its machines can be opened.
    consoles: bool,
    /// What the name of the designer is to say in DNS.
    challenge: Option<String>,
}

/// The keys in these orders, opened with the one of this host.
fn opened(keys: &HybridKeys, orders: &LinkOrders) -> Result<Vec<Secret>> {
    let transfers = orders.zones.iter().flat_map(|zone| &zone.transfers);
    let open = |key: &SealedKey| {
        let sealed = from_base64url(&key.sealed).context("a key that cannot be read")?;
        let secret = keys.open(&key_context(&key.name, &key.algorithm), &sealed);
        let secret = secret.map_err(|_| Error::msg(format!("the key {} is not for this host", key.name)))?;
        Ok(Secret { name: key.name.clone(), algorithm: key.algorithm.clone(), secret })
    };
    let copies = orders.copies.iter().flat_map(|copy| &copy.keys);
    transfers.flat_map(|transfer| &transfer.keys).chain(copies).map(open).collect()
}

/// What the driver says at one moment.
struct Look {
    is: String,
    vms: Vec<Vm>,
    recipes: Option<Vec<Recipe>>,
    link_key: Option<String>,
    ways: Vec<WayProblem>,
    certificates: Option<Vec<Certificate>>,
    ports: Vec<PortProblem>,
    zones: Vec<String>,
    ruled: Option<String>,
    room: Room,
    takes_secrets: bool,
    serials: BTreeMap<String, u32>,
    copies: Option<Vec<CopyState>>,
}

/// The agent at work.
#[derive(Debug)]
pub struct Agent {
    host: Host,
    book: Book,
    driver: Driver,
    recipes: Option<(Instant, Vec<Recipe>)>,
    certificates: Option<(Instant, Vec<Certificate>)>,
    /// Why the link to the other hosts is not as it should be.
    link_problem: Option<String>,
    /// Why the rules of the cloud are not in force.
    rule_problem: Option<String>,
    /// The file that is written whenever the cloud has answered.
    heard: Option<PathBuf>,
    /// Where the host is, if its address changes.
    whereabouts: Whereabouts,
    /// What the agent keeps.
    folder: PathBuf,
}

impl Agent {
    /// The agent of a host that has joined, with what it keeps in `folder`.
    pub fn new(host: Host, folder: &Path, driver: impl Into<Driver>) -> Result<Self> {
        Ok(Agent {
            host,
            book: Book::open(folder)?,
            driver: driver.into(),
            recipes: None,
            certificates: None,
            link_problem: None,
            rule_problem: None,
            heard: None,
            whereabouts: Whereabouts::default(),
            folder: folder.to_owned(),
        })
    }

    /// Writes `heard` into this folder, anew with every answer of the cloud: others on the host see from its age whether the
    /// two work, and need no login for it. It says the time in milliseconds and nothing of the cloud.
    pub fn note_answers(&mut self, folder: &Path) {
        self.heard = Some(folder.join("heard"));
    }

    async fn look(&mut self) -> Result<Look> {
        let fresh = self.recipes.as_ref().is_some_and(|(at, _)| at.elapsed() < RECIPES_FOR);
        let seen = self.certificates.as_ref().is_some_and(|(at, _)| at.elapsed() < CERTIFICATES_FOR);
        let driver = self.driver.clone();
        let look = tokio::task::spawn_blocking(move || {
            let session = driver.connect()?;
            let recipes = if fresh { None } else { Some(session.recipes()?) };
            Ok::<_, Error>(Look {
                vms: session.vms()?,
                recipes,
                is: session.describe(),
                link_key: session.link_key(),
                ways: session.ways(),
                certificates: (!seen).then(|| session.certificates()),
                ports: session.ports(),
                zones: session.zones(),
                ruled: session.ruled().map(|rules| rules.revision()),
                takes_secrets: session.takes_secrets(),
                serials: session.serials(),
                copies: session.copies(),
                room: Room::of(session.disks().as_deref()),
            })
        });
        let mut look = look.await??;
        if let Some(recipes) = look.recipes.take() {
            self.recipes = Some((Instant::now(), recipes));
        }
        if let Some(certificates) = look.certificates.take() {
            self.certificates = Some((Instant::now(), certificates));
        }
        Ok(look)
    }

    /// Reports how things are and begins what is new. Work goes on in the background. Returns whether there
    /// is more to say soon: something was being worked on, or is now.
    pub async fn round(&mut self) -> Result<bool> {
        let doing = self.book.doing();
        let look = self.look().await;
        let url = kernoid_http::Url::parse(&self.host.url)?;
        let mut facts = HostFacts {
            machine: facts::gather(&url, None, None),
            lets_out: cfg!(target_os = "linux"),
            // The rules that keep them to what they may come with this program (`nix/link.nix`).
            takes_devices: self.driver.link().is_some(),
            ..HostFacts::default()
        };
        let mut more = More::default();
        let vms = match look {
            Ok(Look { is, vms, link_key, ways, ports, zones, ruled, room, takes_secrets, serials, copies, .. }) => {
                more = More { takes_secrets, serials, copies, ..More::default() };
                (facts.cpus, facts.memory_mib, facts.disk_free_gib) = (room.cpus, room.memory_mib, room.disk_free_gib);
                facts.rules = ruled;
                facts.ways = ways;
                facts.certificates = self.certificates.as_ref().map(|(_, shown)| shown.clone()).unwrap_or_default();
                facts.ports = ports;
                facts.zones = zones;
                facts.link_key = link_key;
                facts.problem = self.link_problem.clone().or(self.rule_problem.clone());
                facts.driver = Some(shorten(&is));
                facts.recipes = self.recipes.as_ref().map(|(_, recipes)| recipes.clone()).unwrap_or_default();
                Some(vms)
            }
            Err(error) => {
                facts.problem = Some(shorten(&format!("{error:#}")));
                None
            }
        };
        if let Some(orders) = self.driver.link().and_then(|link| link.orders().ok().flatten()) {
            more.here = self.whereabouts.here(&orders).await;
            more.tried = self.whereabouts.tried(&orders).await;
            more.told = announce::told(&self.folder);
            more.seen = whereabouts::seen(&orders, Path::new(whereabouts::STATE));
        }
        // Without the driver nobody knows how the machines are, and "missing" would be wrong.
        let machines = vms.as_ref().map(|vms| self.book.machines(vms, &doing)).unwrap_or_default();
        more.consoles = self.driver.consoles();
        more.challenge = self.driver.link().and_then(|link| link.challenge());
        let orders = self.host.report_with(facts, machines, more).await?;
        if let Some(heard) = &self.heard
            && let Err(error) = std::fs::write(heard, now_ms().to_string())
        {
            eprintln!("{} cannot be written: {error}", heard.display());
        }
        if vms.is_none() {
            // Nothing is taken up that would fail at once: it waits until the driver is there.
            return Ok(false);
        }
        if let Some(link) = orders.link {
            let (driver, keys) = (self.driver.clone(), self.host.keys()?);
            let linked = tokio::task::spawn_blocking(move || {
                let session = driver.connect()?;
                if session.takes_secrets() {
                    session.secrets(&opened(&keys, &link)?)?;
                }
                session.link(&link)
            });
            let linked = linked.await?;
            self.link_problem = linked.err().map(|error| shorten(&format!("{error:#}")));
        }
        if let Some(rules) = orders.rules {
            let (driver, machines) = (self.driver.clone(), self.book.identities(&orders.machines));
            let taken = tokio::task::spawn_blocking(move || driver.connect()?.rules(&rules, machines)).await?;
            self.rule_problem = taken.err().map(|error| shorten(&format!("{error:#}")));
        }
        for task in self.book.take_up(&orders.machines)? {
            self.begin(task);
        }
        Ok(!doing.is_empty() || self.busy())
    }

    fn begin(&self, task: Task) {
        let (book, driver) = (self.book.clone(), self.driver.clone());
        // A thread of its own: building an image takes long, and must not hold up the end of the program.
        std::thread::spawn(move || book.work(&task, &driver));
    }

    /// Whether something is being worked on.
    pub fn busy(&self) -> bool {
        !self.book.doing().is_empty()
    }
}

/// Reports and works until interrupted.
pub async fn run(folder: &Path, driver: Driver) -> Result<()> {
    let host = Host::load(folder)?.context("not in a cloud yet – use `uflosc-host join` first")?;
    eprintln!("host {} of the cloud at {}", host.host, host.url);
    if let Some(link) = driver.link() {
        link.clone().keep();
        tokio::spawn(announce::keep(link.clone(), folder.to_owned(), host.keys()?));
    }
    let mut agent = Agent::new(host, folder, driver)?;
    // A folder of systemd that is there as long as the service runs.
    if let Some(folder) = std::env::var_os("RUNTIME_DIRECTORY") {
        agent.note_answers(Path::new(&folder));
    }
    if agent.driver.consoles() {
        let consoles = console::Consoles::new(agent.host.clone(), agent.book.clone(), agent.driver.clone())?;
        tokio::spawn(consoles.run());
    }
    let (mut failures, mut said) = (0, String::new());
    loop {
        let wait = match agent.round().await {
            Ok(soon) => {
                (failures, said) = (0, String::new());
                if soon { 2 } else { HOST_REPORT_EVERY_S }
            }
            Err(error) => {
                let text = format!("{error:#}");
                if text != said {
                    eprintln!("{text}");
                    said = text;
                }
                failures += 1;
                retry_after(failures, HOST_REPORT_EVERY_S)
            }
        };
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(wait)) => {}
            signal = tokio::signal::ctrl_c() => return Ok(signal?),
        }
    }
}
