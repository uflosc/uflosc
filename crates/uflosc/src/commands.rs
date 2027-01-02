// SPDX-License-Identifier: AGPL-3.0-or-later
//! What is in the cloud, and its machines, at a command line: `list`, `show`, `start`, `stop`, `remove`, `reach`, `since` and
//! `history`. All of it goes through the API. And the description of these commands (`uflosc commands`), which the web app is
//! built with, so that its terminal knows the same ones: they stand here once.

use std::io::{IsTerminal, Write};

use kernoid_http::Method;
use kernoid_runtime::{
    bail,
    cli::{Arg, Command, program},
    error::{Context, Result},
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use crate::{
    Cli,
    client::{Client, harmless},
    say,
};
use uflosc_api::{CertificateView, ChangeView, CloudView, DelegationState, NewPower, ReachView, WayDnsState};
use uflosc_core::{Difference, Host, Preview, Reach, Side, Vm, Why};
use uflosc_protocol::Phase;

const JSON: &str = "application/json";
/// What runs at a command line alone: the web app has no use for it.
const HERE: [&str; 10] =
    ["tui", "serve", "vpn", "enroll", "revoke", "login", "logout", "openapi", "commands", "licenses"];

/// What can be listed.
pub const LISTS: &[&str] = &["machines", "networks", "rules", "hosts", "domains"];

/// A command, as the web app reads it.
#[derive(Debug, Serialize)]
struct CommandView {
    name: String,
    help: String,
    /// The role it needs: `viewer`, `operator` or `admin`.
    role: &'static str,
    args: Vec<ArgView>,
    options: Vec<ArgView>,
}

/// An argument of it, or an option.
#[derive(Debug, Serialize)]
struct ArgView {
    /// As it is written: `vm`, or `--json`.
    name: String,
    help: String,
    /// What it takes; none: nothing, it is given or not.
    #[serde(skip_serializing_if = "Option::is_none")]
    kind: Option<&'static str>,
    /// The only values there are.
    #[serde(skip_serializing_if = "Option::is_none")]
    values: Option<&'static [&'static str]>,
    required: bool,
    /// Takes more than one, with commas between them.
    several: bool,
}

/// What an argument is, by its name: a machine, a text in TOML … Every one needs a word here.
fn kind(arg: &Arg) -> Option<&'static str> {
    Some(match arg.id {
        "vm" | "from" | "remove" | "start" => "vm",
        // A machine, or an address outside the cloud.
        "to" => "target",
        "file" => "file",
        "kind" => "choice",
        "name" => "any",
        "service" => "service",
        "preview" => "code",
        "wait" | "limit" | "before" => "number",
        _ => return None,
    })
}

fn view(command: &Command) -> CommandView {
    let help = |lines: &[String]| lines.first().cloned().unwrap_or_default();
    let arg = |arg: &Arg| ArgView {
        name: arg.long.as_ref().map_or(arg.id.to_owned(), |long| format!("--{long}")),
        help: help(&arg.help),
        kind: if arg.switch { None } else { kind(arg) },
        values: arg.values,
        required: arg.required,
        several: arg.repeated,
    };
    // Where to ask is a question for the command line alone.
    let all = || command.args.iter().filter(|arg| arg.id != "server" && !arg.hidden);
    let role = match command.name.as_str() {
        "apply" | "start" | "stop" | "remove" => "operator",
        _ => "viewer",
    };
    CommandView {
        name: command.name.clone(),
        help: help(&command.help),
        role,
        args: all().filter(|arg| arg.long.is_none()).map(arg).collect(),
        options: all().filter(|arg| arg.long.is_some()).map(arg).collect(),
    }
}

fn views() -> Vec<CommandView> {
    let all = program::<Cli>("uflosc").subcommands;
    all.iter().filter(|command| !HERE.contains(&command.name.as_str())).map(view).collect()
}

/// The commands as `api/commands.json` has them.
pub fn description() -> Result<String> {
    Ok(serde_json::to_string_pretty(&views())?)
}

async fn get<T: DeserializeOwned>(client: &mut Client, path: &str) -> Result<T> {
    let answer = client.ask(path, JSON, None).await?;
    serde_json::from_str(&answer).context("not an answer of this version of uflosc")
}

/// A table with a line of titles.
fn table(titles: &[&str], rows: &[Vec<String>]) -> String {
    let rows: Vec<Vec<String>> = rows.iter().map(|row| row.iter().map(|cell| line(cell)).collect()).collect();
    let titles: Vec<String> = titles.iter().map(|title| title.to_uppercase()).collect();
    let wide = |at: usize| rows.iter().chain([&titles]).map(|row| row[at].chars().count()).max().unwrap_or(0);
    let widths: Vec<usize> = (0..titles.len()).map(wide).collect();
    let print = |row: &Vec<String>| {
        let cells: Vec<String> = row.iter().zip(&widths).map(|(cell, width)| format!("{cell:<width$}")).collect();
        cells.join("  ").trim_end().to_owned()
    };
    [&titles].into_iter().chain(&rows).map(print).collect::<Vec<_>>().join("\n")
}

/// Something of somebody else on one line.
fn line(text: &str) -> String {
    harmless(text).replace('\n', " ")
}

fn or_dash(text: String) -> String {
    if text.is_empty() { "–".to_owned() } else { text }
}

/// A moment, in UTC.
fn moment(time_ms: u64) -> String {
    let time = kernoid_codec::time::Time::from_unix(i64::try_from(time_ms / 1000).unwrap_or(i64::MAX / 2));
    let time = time.civil();
    format!("{}-{:02}-{:02} {:02}:{:02}", time.year, time.month, time.day, time.hour, time.minute)
}

/// Where a name leads for others.
fn leads(state: WayDnsState) -> &'static str {
    match state {
        WayDnsState::Here => "leads here",
        WayDnsState::Elsewhere => "leads elsewhere",
        WayDnsState::Missing => "has no address",
        WayDnsState::Unknown => "not known",
    }
}

/// Until when a certificate is good.
fn certified(known: Option<&CertificateView>) -> String {
    or_dash(known.map(|known| format!("until {}", &moment(known.not_after_ms)[..10])).unwrap_or_default())
}

/// The same with who made it.
fn certificate(known: Option<&CertificateView>) -> String {
    let said = known.map(|known| format!("of {}, until {} UTC", known.issuer, moment(known.not_after_ms)));
    said.unwrap_or_else(|| "none".into())
}

/// The cloud, with what it takes to say names.
struct There(CloudView);

impl There {
    async fn ask(client: &mut Client) -> Result<Self> {
        get(client, "cloud").await.map(There)
    }

    fn vm(&self, name: &str) -> Result<&Vm> {
        let found = self.0.vms.iter().find(|vm| vm.name == name);
        found.with_context(|| format!("there is no machine {} in the plan", line(name)))
    }

    fn vm_name(&self, id: &str) -> String {
        self.0.vms.iter().find(|vm| vm.id == id).map_or(id, |vm| &vm.name).to_owned()
    }

    fn network(&self, id: &str) -> String {
        self.0.networks.iter().find(|network| network.id == id).map_or(id, |network| &network.name).to_owned()
    }

    fn host(&self, id: &str) -> String {
        self.0.hosts.iter().find(|host| host.id == id).map_or(id, |host| &host.name).to_owned()
    }

    fn side(&self, side: &Side) -> String {
        match side {
            Side::Network { id } => format!("network.{}", self.network(id)),
            Side::Vm { id } => format!("vm.{}", self.vm_name(id)),
            Side::Device { id } => {
                let name = self.0.devices.iter().find(|device| device.id == *id).map_or(id, |device| &device.name);
                format!("device.{name}")
            }
        }
    }

    /// How a machine is, in the words of the web app, and why.
    fn state(&self, vm: &Vm) -> (&'static str, Option<String>) {
        let guest = self.0.guests.iter().find(|guest| guest.vm.as_ref() == Some(&vm.id));
        let problem = guest.and_then(|guest| guest.problem.clone());
        let Some(power) = &vm.power else {
            return match guest {
                None => ("planned", None),
                Some(guest) if !guest.online => ("offline", None),
                Some(_) if problem.is_some() => ("problem", problem),
                Some(_) => ("online", None),
            };
        };
        let agent = self.0.host_agents.iter().find(|agent| Some(&agent.host) == vm.host.as_ref() && agent.online);
        let Some(agent) = agent else { return ("host offline", None) };
        let made = agent.machines.iter().find(|machine| machine.id == vm.id);
        let Some(made) = made.filter(|made| made.answered >= power.asked && made.phase != Phase::Working) else {
            return ("working", made.and_then(|made| made.doing.clone()));
        };
        match made.phase {
            _ if made.problem.is_some() || problem.is_some() => ("problem", made.problem.clone().or(problem)),
            Phase::Missing => ("problem", Some("it is not there any more".to_owned())),
            Phase::Running => ("running", None),
            _ => ("stopped", None),
        }
    }

    /// Where a host is, and whether that changes.
    fn reached(&self, host: &Host) -> String {
        let listed = |texts: Vec<String>| texts.join(", ");
        let Some(now) = self.0.changing.iter().find(|one| one.host == host.id) else {
            return listed(host.addresses().map(|address| address.to_string()).collect());
        };
        let addresses = [now.ipv4.map(|at| at.to_string()), now.ipv6.map(|at| at.to_string())];
        let at = listed(addresses.into_iter().flatten().collect());
        let problem = now.problem.as_ref().map(|problem| format!(": {}", harmless(problem)));
        format!("{at} (changes{})", problem.unwrap_or_default())
    }

    fn host_state(&self, host: &Host) -> (&'static str, Option<String>) {
        let agent = self.0.host_agents.iter().find(|agent| agent.host == host.id);
        let Some(agent) = agent else { return ("planned", None) };
        let problem = agent.facts.as_ref().and_then(|facts| facts.problem.clone());
        match (agent.online, problem) {
            (false, _) => ("offline", None),
            (true, None) => ("online", None),
            (true, problem) => ("problem", problem),
        }
    }

    fn addresses(&self, vm: &Vm) -> String {
        vm.interfaces.iter().map(|one| one.address.to_string()).collect::<Vec<_>>().join(", ")
    }

    /// The domains, with where they lead and their certificates.
    fn domains(&self) -> Vec<Vec<String>> {
        let zones = self.0.zones.iter().map(|zone| {
            let said = match zone.delegation.state {
                DelegationState::Right => "entered above",
                DelegationState::Other => "entered above in another way",
                DelegationState::Missing => "not entered above",
                DelegationState::Unknown => "not known",
            };
            vec![zone.name.clone(), "zone".into(), said.into(), "–".into()]
        });
        let ways = self.0.ways.iter().map(|way| {
            let to = format!("vm.{}", self.vm_name(&way.vm));
            vec![way.name.clone(), to, leads(way.dns.state).into(), certified(way.certificate.as_ref())]
        });
        let sent = self.0.redirects.iter().flat_map(|one| {
            one.web.iter().map(|web| {
                let to = format!("→ {}", one.redirect.target);
                vec![web.name.clone(), to, leads(web.dns.state).into(), certified(web.certificate.as_ref())]
            })
        });
        let copies = self.0.copies.iter().map(|copy| {
            let here = copy.hosts.iter().filter(|host| host.serial.is_some() && !host.expired).count();
            let said = format!("at {here} of {} hosts", copy.hosts.len());
            vec![copy.zone.clone(), "zone from elsewhere".into(), said, "–".into()]
        });
        let devices = self.0.dynamics.iter().map(|one| {
            let addresses = [one.ipv4.map(|at| at.to_string()), one.ipv6.map(|at| at.to_string())];
            let at = addresses.into_iter().flatten().collect::<Vec<_>>().join(", ");
            let said = if at.is_empty() { "nothing reported yet".into() } else { at };
            vec![one.name.clone(), "device that reports".into(), said, "–".into()]
        });
        let place = self.0.updates.iter().map(|place| {
            let host = format!("host.{}", self.host(&place.host));
            vec![place.name.clone(), "where devices report".into(), host, certified(place.certificate.as_ref())]
        });
        zones.chain(copies).chain(ways).chain(sent).chain(devices).chain(place).collect()
    }

    fn list(&self, kind: &str) -> String {
        let cloud = &self.0;
        let host = |vm: &Vm| or_dash(vm.host.as_deref().map(|host| self.host(host)).unwrap_or_default());
        match kind {
            "networks" => {
                let inside = |closed| if closed { "closed" } else { "open" }.to_owned();
                let rows = cloud
                    .networks
                    .iter()
                    .map(|one| vec![one.name.clone(), one.cidr.to_string(), inside(one.closed), word(&one.outside)]);
                table(&["Name", "Addresses", "Inside", "Outside"], &rows.collect::<Vec<_>>())
            }
            "rules" => {
                let services = |rule: &uflosc_core::Rule| {
                    rule.services.iter().map(ToString::to_string).collect::<Vec<_>>().join(", ")
                };
                let rows = cloud
                    .rules
                    .iter()
                    .map(|rule| vec![self.side(&rule.from), self.side(&rule.to), services(rule), rule.note.clone()]);
                table(&["From", "To", "With what", "What for"], &rows.collect::<Vec<_>>())
            }
            "hosts" => {
                let rows = cloud.hosts.iter().map(|host| {
                    let machines = cloud.vms.iter().filter(|vm| vm.host.as_ref() == Some(&host.id)).count();
                    vec![host.name.clone(), self.host_state(host).0.into(), word(&host.driver), machines.to_string()]
                });
                table(&["Name", "Agent", "Does", "Machines"], &rows.collect::<Vec<_>>())
            }
            "domains" => table(&["Name", "What", "DNS", "Certificate"], &self.domains()),
            _ => {
                let rows = cloud.vms.iter().map(|vm| {
                    let size = format!("{} CPU, {} MiB", vm.cpus, vm.memory_mib);
                    vec![vm.name.clone(), self.state(vm).0.into(), host(vm), size, or_dash(self.addresses(vm))]
                });
                table(&["Name", "State", "Host", "Size", "Addresses"], &rows.collect::<Vec<_>>())
            }
        }
    }

    /// Everything of this name; empty: there is nothing.
    fn show(&self, name: &str) -> Vec<String> {
        let cloud = &self.0;
        let lines = |title: String, fields: Vec<(&str, String)>| {
            let fields = fields.into_iter().filter(|(_, value)| !value.is_empty());
            let fields = fields.map(|(name, value)| format!("  {name:<10} {}", line(&value)));
            [line(&title)].into_iter().chain(fields).collect::<Vec<_>>().join("\n")
        };
        let all = |texts: Vec<String>| texts.join(", ");
        let said = |(state, why): (&str, Option<String>)| why.map_or(state.to_owned(), |why| format!("{state}: {why}"));
        let mut found = Vec::new();
        for vm in cloud.vms.iter().filter(|vm| vm.name == name) {
            let place = |one: &uflosc_core::Interface| format!("{} {}", self.network(&one.network), one.address);
            found.push(lines(
                format!("vm.{name}"),
                vec![
                    ("state", said(self.state(vm))),
                    ("host", vm.host.as_deref().map(|host| self.host(host)).unwrap_or_else(|| "none yet".into())),
                    ("size", format!("{} CPU, {} MiB of memory, {} GiB of disk", vm.cpus, vm.memory_mib, vm.disk_gib)),
                    ("system", format!("{}, {}", word(&vm.system), word(&vm.arch))),
                    ("made from", vm.recipe.clone().unwrap_or_default()),
                    ("networks", all(vm.interfaces.iter().map(place).collect())),
                    ("reached at", all(vm.ways.iter().map(|way| way.name.clone()).collect())),
                ],
            ));
        }
        for network in cloud.networks.iter().filter(|network| network.name == name) {
            let there = |vm: &&Vm| vm.interfaces.iter().any(|one| one.network == network.id);
            found.push(lines(
                format!("network.{name}"),
                vec![
                    ("addresses", network.cidr.to_string()),
                    ("inside", if network.closed { "closed: only what a rule allows" } else { "open" }.into()),
                    ("outside", word(&network.outside)),
                    ("machines", all(cloud.vms.iter().filter(there).map(|vm| vm.name.clone()).collect())),
                ],
            ));
        }
        for host in cloud.hosts.iter().filter(|host| host.name == name) {
            let here = cloud.vms.iter().filter(|vm| vm.host.as_ref() == Some(&host.id));
            found.push(lines(
                format!("host.{name}"),
                vec![
                    ("agent", said(self.host_state(host))),
                    ("does", word(&host.driver)),
                    ("reached at", self.reached(host)),
                    ("zones", all(host.zones.clone())),
                    ("machines", all(here.map(|vm| vm.name.clone()).collect())),
                ],
            ));
        }
        for zone in cloud.zones.iter().filter(|zone| zone.name == name) {
            let servers = zone.servers.iter().map(|server| format!("{} {}", server.name, server.address));
            let foreign = zone.foreign.iter().map(|server| server.name.clone());
            found.push(lines(
                format!("zone {name}"),
                vec![
                    ("servers", all(servers.chain(foreign).collect())),
                    ("changing", all(zone.changing.iter().map(|id| format!("host.{}", self.host(id))).collect())),
                    ("DS", zone.ds.clone().unwrap_or_else(|| "not yet".into())),
                    (
                        "above",
                        self.domains()
                            .into_iter()
                            .find(|row| row[0] == name)
                            .map(|row| row[2].clone())
                            .unwrap_or_default(),
                    ),
                    ("problem", zone.delegation.problem.clone().unwrap_or_default()),
                    (
                        "fetched by",
                        all(cloud
                            .transfers
                            .iter()
                            .filter(|one| one.zone == name)
                            .map(|one| one.name.clone())
                            .collect()),
                    ),
                ],
            ));
        }
        for copy in cloud.copies.iter().filter(|copy| copy.zone == name) {
            let host = |host: &uflosc_api::CopyHostView| {
                let serial = host.serial.map_or_else(|| "nothing yet".into(), |serial| format!("serial {serial}"));
                let checked = host.checked_ms.map(|at| format!(", checked {} UTC", moment(at))).unwrap_or_default();
                let expired = if host.expired { ", too old to answer with" } else { "" };
                let problem = host.problem.as_ref().map(|problem| format!(" – {problem}")).unwrap_or_default();
                format!("{}: {serial}{checked}{expired}{problem}", self.host(&host.host))
            };
            found.push(lines(
                format!("zone {name}, managed elsewhere"),
                vec![
                    ("fetched from", all(copy.from.iter().map(ToString::to_string).collect())),
                    ("hosts", all(copy.hosts.iter().map(host).collect())),
                    ("keys", all(copy.keys.iter().map(|key| key.name.clone()).collect())),
                ],
            ));
        }
        for one in cloud.dynamics.iter().filter(|one| one.name == name) {
            let since = one.changed_ms.map(|at| format!("{} UTC", moment(at)));
            let seen = one.seen_ms.map(|at| format!("{} UTC", moment(at)));
            found.push(lines(
                format!("device at {name}"),
                vec![
                    ("IPv4", or_dash(one.ipv4.map(|at| at.to_string()).unwrap_or_default())),
                    ("IPv6", or_dash(one.ipv6.map(|at| at.to_string()).unwrap_or_default())),
                    ("since", or_dash(since.unwrap_or_default())),
                    ("last report", or_dash(seen.unwrap_or_default())),
                    ("user", one.user.clone()),
                    ("problem", one.problem.clone().unwrap_or_default()),
                ],
            ));
        }
        for way in cloud.ways.iter().filter(|way| way.name == name) {
            found.push(lines(
                format!("web address {name}"),
                vec![
                    ("machine", self.vm_name(&way.vm)),
                    ("through", self.host(&way.host)),
                    ("DNS", leads(way.dns.state).into()),
                    ("certificate", certificate(way.certificate.as_ref())),
                    ("problem", way.problem.as_ref().map(|problem| problem.text.clone()).unwrap_or_default()),
                ],
            ));
        }
        for (one, web) in cloud.redirects.iter().flat_map(|one| one.web.iter().map(move |web| (one, web))) {
            if web.name != name {
                continue;
            }
            let (along, lasts) = (one.redirect.path, one.redirect.permanent);
            found.push(lines(
                format!("redirect {name}"),
                vec![
                    ("leads to", one.redirect.target.clone()),
                    ("path", if along { "goes along" } else { "is left out" }.into()),
                    ("lasts", if lasts { "permanent: browsers remember it" } else { "temporary" }.into()),
                    ("through", self.host(&web.host)),
                    ("DNS", leads(web.dns.state).into()),
                    ("certificate", certificate(web.certificate.as_ref())),
                    ("problem", web.problem.as_ref().map(|problem| problem.text.clone()).unwrap_or_default()),
                ],
            ));
        }
        found
    }

    /// Whether one reaches the other, in a sentence.
    fn reaches(&self, from: &str, to: &str, service: &str, said: &ReachView) -> String {
        let why = match &said.why {
            Why::Itself => "it is the same machine".to_owned(),
            Why::OpenNetwork { id } => format!("both are in {}, which is open", self.network(id)),
            Why::Rule { id } => {
                let rule = self.0.rules.iter().find(|rule| rule.id == *id);
                let rule =
                    rule.map_or(id.clone(), |rule| format!("{} → {}", self.side(&rule.from), self.side(&rule.to)));
                format!("the rule {rule} allows it")
            }
            Why::NoNetwork { vm } => format!("{} is in no network", self.vm_name(vm)),
            Why::NoRule => "no rule allows it".to_owned(),
            Why::Outside { id: Some(id) } => format!("{} lets it go outside", self.network(id)),
            Why::Outside { id: None } => "it is outside the cloud, and no network is asked".to_owned(),
            Why::NotOutside { id } => format!("{} does not let it go there", self.network(id)),
        };
        let yes = if said.allowed { "yes" } else { "no" };
        line(&format!("{yes}: {from} → {to}, {service} – {why}"))
    }
}

/// How the API writes something, such as `hypervisor`: where it is a word, the word.
fn word(value: &impl Serialize) -> String {
    match serde_json::to_value(value) {
        Ok(serde_json::Value::String(word)) => word,
        Ok(other) => other.to_string(),
        Err(_) => String::new(),
    }
}

pub async fn list(server: &str, kind: &str) -> Result<()> {
    let there = There::ask(&mut Client::new(server)?).await?;
    Ok(say(&there.list(kind))?)
}

pub async fn show(server: &str, name: &str) -> Result<()> {
    let found = There::ask(&mut Client::new(server)?).await?.show(name);
    if found.is_empty() {
        bail!("there is no machine, network, host or domain {} in the plan", line(name));
    }
    Ok(say(&found.join("\n\n"))?)
}

pub async fn power(server: &str, name: &str, on: bool) -> Result<()> {
    let mut client = Client::new(server)?;
    let there = There::ask(&mut client).await?;
    let vm = there.vm(name)?;
    let wish = serde_json::to_string(&NewPower { on })?;
    client.send(Method::PUT, &format!("vms/{}/power", vm.id), JSON, Some((JSON, wish)), None).await?;
    Ok(say(&format!("{name} is asked to {}.", if on { "run" } else { "stop" }))?)
}

pub async fn remove(server: &str, name: &str, sure: bool) -> Result<()> {
    let mut client = Client::new(server)?;
    let there = There::ask(&mut client).await?;
    let vm = there.vm(name)?;
    if !sure {
        if !std::io::stdin().is_terminal() {
            bail!("nobody can be asked here – if that is meant: --yes");
        }
        print!("{name} leaves the plan; its host stops it and keeps its disk. Type its name to remove it: ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if answer.trim() != name {
            bail!("that is not its name; nothing was changed");
        }
    }
    // Only as it was seen here: not if somebody has changed it meanwhile.
    let revision = there.0.revisions.get(&vm.id).map(String::as_str);
    client.send(Method::DELETE, &format!("vms/{}", vm.id), JSON, None, revision).await?;
    Ok(say(&format!("{name} is out of the plan."))?)
}

/// Returns whether it may.
pub async fn reach(server: &str, from: &str, to: &str, service: &str, json: bool) -> Result<bool> {
    let mut client = Client::new(server)?;
    let there = There::ask(&mut client).await?;
    let outside = to.parse::<std::net::Ipv4Addr>().is_ok();
    let target = if outside { to } else { &there.vm(to)?.id };
    let query = [("from", there.vm(from)?.id.as_str()), ("to", target), ("service", service)];
    let url = kernoid_http::Url::parse_with_params("http://x/", query)?;
    let said: ReachView = get(&mut client, &format!("reach?{}", url.query().unwrap_or_default())).await?;
    match json {
        true => say(&serde_json::to_string_pretty(&said)?)?,
        false => say(&there.reaches(from, to, service, &said))?,
    }
    Ok(said.allowed)
}

pub async fn since(server: &str) -> Result<()> {
    /// What of the answer is for reading.
    #[derive(Deserialize)]
    struct Since {
        time_ms: u64,
        changes: Vec<Difference>,
        reach: Vec<Reach>,
    }
    let Since { time_ms, changes, reach } = get(&mut Client::new(server)?, "description/since").await?;
    let when = format!("since a text was applied, {} UTC", moment(time_ms));
    if changes.is_empty() {
        return Ok(say(&format!("Nothing was changed {when}."))?);
    }
    say(&format!("Changed {when}:"))?;
    let preview = Preview { changes, reach, ..Preview::default() };
    Ok(say(&harmless(&preview.to_string()))?)
}

pub async fn history(server: &str, limit: u32) -> Result<()> {
    let changes: Vec<ChangeView> = get(&mut Client::new(server)?, &format!("history?limit={limit}")).await?;
    let rows = changes.iter().map(|one| {
        let who = one.by_name.as_ref().unwrap_or(&one.by).clone();
        vec![moment(one.time_ms), who, one.kind.replace('_', " "), one.what.clone()]
    });
    Ok(say(&table(&["When (UTC)", "Who", "What", "Of what"], &rows.collect::<Vec<_>>()))?)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_web_app_knows_the_commands() {
        let all = views();
        let names: Vec<&str> = all.iter().map(|command| command.name.as_str()).collect();
        let known =
            ["describe", "preview", "apply", "list", "show", "start", "stop", "remove", "reach", "since", "history"];
        assert_eq!(names, known);
        for command in &program::<Cli>("uflosc").subcommands {
            assert!(!command.help.is_empty(), "{}", command.name);
        }
        for command in &all {
            for arg in command.args.iter().chain(&command.options) {
                assert!(!arg.help.is_empty(), "{} {}", command.name, arg.name);
                // Whoever adds an argument says above what it is.
                let source = program::<Cli>("uflosc").subcommands;
                let source = source.iter().find(|one| one.name == command.name).unwrap();
                let id = |one: &&Arg| arg.name.trim_start_matches("--") == one.long.as_deref().unwrap_or(one.id);
                assert!(
                    source.args.iter().find(id).unwrap().switch || arg.kind.is_some(),
                    "{} {}",
                    command.name,
                    arg.name
                );
            }
        }
        assert!(!description().unwrap().contains("--server"));
        assert_eq!(all[3].args[0].values, Some(LISTS));
    }

    #[test]
    fn a_table_stays_one() {
        let rows = [vec!["a\nb\u{1b}[2J".to_owned(), "c".to_owned()], vec!["ä".to_owned(), String::new()]];
        assert_eq!(table(&["One", "Two"], &rows), "ONE     TWO\na b[2J  c\nä");
        assert_eq!(moment(1_798_848_000_000), "2027-01-02 00:00");
    }
}
