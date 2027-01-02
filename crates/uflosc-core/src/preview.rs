// SPDX-License-Identifier: AGPL-3.0-or-later
//! What would change if a cloud became another, and what follows from it, as people read it.

use std::{
    collections::{BTreeMap, BTreeSet},
    fmt,
};

use serde::{Deserialize, Serialize};

use crate::{
    Cloud, Driver, Network, Redirect, Rule, Service, Side, Vm,
    plan::{redirect_title, same_redirect},
};

/// What a [`Description`](crate::Description) would change. Nothing is changed by asking.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Preview {
    /// Stands for these changes of the cloud as it is now. With it they can be applied; once either is different, not.
    pub code: String,
    /// The changes; none: the cloud is planned like that already.
    pub changes: Vec<Difference>,
    /// Which machines reach others differently afterwards. Those that are new or gone are not in it.
    pub reach: Vec<Reach>,
    /// Where things are not as planned today. Nothing here is changed.
    pub apart: Vec<Apart>,
    /// What the hosts were told and have not done yet.
    pub pending: Vec<Apart>,
}

/// The cloud as it would be, to draw it: what would be there, what would go, and what happens to each.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Picture {
    /// The networks, with those that would go.
    pub networks: Vec<Network>,
    /// The machines, with those that would go.
    pub vms: Vec<Vm>,
    /// The rules, with those that would go.
    pub rules: Vec<Rule>,
    /// By id, what happens to a thing. What is not in it stays as it is. The ids of new things are for this picture only.
    pub happens: BTreeMap<String, Happens>,
}

/// What happens to a thing.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum Happens {
    /// It is not there yet.
    New,
    /// It is there, and another way.
    Changed,
    /// It is not in the text.
    Removed,
}

/// One network, machine, rule or redirect that would change.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Difference {
    /// What happens to it.
    pub happens: Happens,
    /// `network.<name>`, `vm.<name>`, `rule <from> → <to>` or `redirect <name>`, with the name it has afterwards.
    pub what: String,
    /// What is different in it.
    pub fields: Vec<Field>,
    /// What follows.
    pub notes: Vec<String>,
}

/// One value that is different, shortened for people. In a list, one entry.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Field {
    /// Its name in a description.
    pub name: String,
    /// What it is; none: nothing.
    pub before: Option<String>,
    /// What it would be; none: nothing.
    pub after: Option<String>,
}

/// What one machine may begin to say to another, before and after.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Reach {
    /// Who begins: `vm.<name>`.
    pub from: String,
    /// Who is reached: `vm.<name>`.
    pub to: String,
    /// What it reaches no longer, such as `tcp/5432`.
    pub lost: Vec<String>,
    /// What it reaches in addition.
    pub gained: Vec<String>,
}

/// Something that is not as it was planned.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Apart {
    /// `vm.<name>` or `host.<name>`.
    pub what: String,
    /// How it is.
    pub note: String,
}

/// The values of a thing, by the names of its fields.
type Values = Vec<(&'static str, Vec<String>)>;

fn network_values(cloud: &Cloud, network: &Network) -> Values {
    let text = cloud.describe_network(network);
    vec![
        ("cidr", vec![network.cidr.to_string()]),
        ("closed", vec![text.closed.to_string()]),
        ("outside", vec![format!("{:?}", text.outside).to_lowercase()]),
    ]
}

/// A key of SSH without its long middle: what kind it is, how it ends, and whose.
fn short_key(key: &str) -> String {
    let mut parts = key.splitn(3, ' ');
    let (kind, data) = (parts.next().unwrap_or_default(), parts.next().unwrap_or_default());
    let end = data.char_indices().rev().nth(7).map_or(data, |(at, _)| &data[at..]);
    [kind, &format!("…{end}"), parts.next().unwrap_or_default()].join(" ").trim_end().to_owned()
}

fn vm_values(cloud: &Cloud, vm: &Vm) -> Values {
    let text = cloud.describe_vm(vm);
    let word = |value: Result<toml::Value, _>| match value {
        Ok(toml::Value::String(word)) => vec![word],
        Ok(_) | Err::<_, toml::ser::Error>(_) => vec![],
    };
    let networks = text.networks.iter().map(|at| match at.ip {
        Some(ip) => format!("{} {ip}", at.name),
        None => at.name.clone(),
    });
    let address = |at: &crate::DescribedAddress| format!("{} → port {} through {}", at.name, at.port, at.through);
    let port = |at: &crate::DescribedPort| {
        let proxy = if at.proxy { ", with the PROXY protocol" } else { "" };
        format!("{} → port {} through {}{proxy}", at.outside, at.inside, at.through)
    };
    vec![
        ("system", word(toml::Value::try_from(text.system))),
        ("arch", word(toml::Value::try_from(text.arch))),
        ("cpus", vec![text.cpus.to_string()]),
        ("memory", vec![text.memory]),
        ("disk", vec![text.disk]),
        ("recipe", text.recipe.into_iter().collect()),
        ("host", text.host.into_iter().collect()),
        ("running", text.running.iter().map(ToString::to_string).collect()),
        ("networks", networks.collect()),
        ("ssh_keys", text.ssh_keys.iter().map(|key| short_key(key)).collect()),
        ("address", text.address.iter().map(address).collect()),
        ("port", text.port.iter().map(port).collect()),
        ("leaves_through", text.leaves_through.into_iter().collect()),
    ]
}

fn rule_values(rule: &Rule) -> Values {
    let allow = rule.services.iter().map(ToString::to_string).collect();
    vec![("allow", allow), ("note", Some(rule.note.clone()).filter(|note| !note.is_empty()).into_iter().collect())]
}

fn redirect_values(cloud: &Cloud, redirect: &Redirect) -> Values {
    let text = cloud.describe_redirect(redirect);
    vec![
        ("names", text.names),
        ("to", vec![text.to]),
        ("through", vec![text.through]),
        ("path", vec![text.path.to_string()]),
        ("permanent", vec![text.permanent.to_string()]),
    ]
}

/// What is different between the values of a thing.
fn fields(before: Values, after: Values) -> Vec<Field> {
    let names: Vec<_> = if after.is_empty() { &before } else { &after }.iter().map(|(name, _)| *name).collect();
    let of = |mut values: Values, name| values.iter().position(|(n, _)| *n == name).map(|at| values.remove(at).1);
    let mut fields = Vec::new();
    for name in names {
        let (before, after) =
            (of(before.clone(), name).unwrap_or_default(), of(after.clone(), name).unwrap_or_default());
        if before == after {
            continue;
        }
        let mut field = |before, after| fields.push(Field { name: name.to_owned(), before, after });
        let gone: Vec<_> = before.iter().filter(|value| !after.contains(value)).cloned().collect();
        let new: Vec<_> = after.iter().filter(|value| !before.contains(value)).cloned().collect();
        match (&gone[..], &new[..]) {
            // Only their order: it counts for networks.
            ([], []) => field(Some(before.join(", ")), Some(after.join(", "))),
            ([gone], [new]) => field(Some(gone.clone()), Some(new.clone())),
            _ => {
                gone.into_iter().for_each(|value| field(Some(value), None));
                new.into_iter().for_each(|value| field(None, Some(value)));
            }
        }
    }
    fields
}

/// What one machine may begin to say to another: ports from the first to the last, apart and in order.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
struct Allowed {
    tcp: Vec<(u16, u16)>,
    udp: Vec<(u16, u16)>,
    ping: bool,
}

fn joined(mut ports: Vec<(u16, u16)>) -> Vec<(u16, u16)> {
    ports.sort_unstable();
    let mut all: Vec<(u16, u16)> = Vec::new();
    for (first, last) in ports {
        match all.last_mut() {
            Some((_, end)) if u32::from(first) <= u32::from(*end) + 1 => *end = last.max(*end),
            _ => all.push((first, last)),
        }
    }
    all
}

fn without(ports: &[(u16, u16)], those: &[(u16, u16)]) -> Vec<(u16, u16)> {
    let mut left = Vec::new();
    for &(first, last) in ports {
        // One more than a port can be, to stand behind the last.
        let mut from = u32::from(first);
        for &(begin, end) in those.iter().filter(|(begin, end)| *end >= first && *begin <= last) {
            if u32::from(begin) > from {
                left.push((from as u16, begin - 1));
            }
            from = from.max(u32::from(end) + 1);
        }
        if from <= u32::from(last) {
            left.push((from as u16, last));
        }
    }
    left
}

impl Allowed {
    fn all() -> Self {
        Allowed { tcp: vec![(1, u16::MAX)], udp: vec![(1, u16::MAX)], ping: true }
    }

    fn without(&self, other: &Allowed) -> Allowed {
        let ping = self.ping && !other.ping;
        Allowed { tcp: without(&self.tcp, &other.tcp), udp: without(&self.udp, &other.udp), ping }
    }

    fn words(&self) -> Vec<String> {
        if *self == Allowed::all() {
            return vec![Service::All.to_string()];
        }
        let tcp = self.tcp.iter().map(|&(from, to)| Service::Tcp { from, to });
        let udp = self.udp.iter().map(|&(from, to)| Service::Udp { from, to });
        tcp.chain(udp).chain(self.ping.then_some(Service::Ping)).map(|service| service.to_string()).collect()
    }
}

impl Cloud {
    /// All that [`Cloud::may`] says yes to between two machines.
    fn allowed(&self, from: &Vm, to: &Vm) -> Allowed {
        let open = |id: &str| self.networks.get(id).is_some_and(|network| !network.closed);
        if crate::shared(from, to).into_iter().any(open) {
            return Allowed::all();
        }
        let mut allowed = Allowed::default();
        for service in self.rules_between(from, to).flat_map(|rule| &rule.services) {
            match *service {
                Service::All => return Allowed::all(),
                Service::Ping => allowed.ping = true,
                Service::Tcp { from, to } => allowed.tcp.push((from, to)),
                Service::Udp { from, to } => allowed.udp.push((from, to)),
            }
        }
        Allowed { tcp: joined(allowed.tcp), udp: joined(allowed.udp), ping: allowed.ping }
    }

    /// What would change if the plan were `after`, which [`Cloud::planned`] made of a text. `made` is what it was told.
    pub fn preview(&self, after: &Cloud, made: &BTreeSet<String>) -> Preview {
        // A new name of a network is a change of that network, not of all that is in it.
        let mut before = self.clone();
        for (id, network) in &mut before.networks {
            network.name = after.networks.get(id).unwrap_or(network).name.clone();
        }
        for (id, vm) in &mut before.vms {
            vm.name = after.vms.get(id).unwrap_or(vm).name.clone();
        }
        let mut changes = Vec::new();
        self.network_changes(&before, after, &mut changes);
        self.vm_changes(&before, after, made, &mut changes);
        rule_changes(&before, after, &mut changes);
        redirect_changes(&before, after, &mut changes);
        // Networks, machines, rules, redirects, and each by name: ids only say what was made first.
        let kind = |change: &Difference| {
            ["network.", "vm.", "rule "].iter().position(|kind| change.what.starts_with(kind)).unwrap_or(3)
        };
        // The ids of new things differ every time, so nothing may be left to them.
        changes.sort_by(|one, other| {
            let key = |change: &'_ Difference| -> (usize, String, Happens, Vec<Field>) {
                (kind(change), change.what.clone(), change.happens, change.fields.clone())
            };
            key(one).cmp(&key(other))
        });
        Preview { changes, reach: reach(&before, after), ..Preview::default() }
    }

    /// The picture that belongs to the [preview](Self::preview) of `after`.
    pub fn picture(&self, after: &Cloud) -> Picture {
        fn all<T: Clone + PartialEq>(
            before: &BTreeMap<String, T>,
            after: &BTreeMap<String, T>,
            happens: &mut BTreeMap<String, Happens>,
        ) -> Vec<T> {
            happens.extend(differences(before, after).into_iter().map(|(id, change)| (id.clone(), change)));
            let mut all = before.clone();
            all.extend(after.clone());
            all.into_values().collect()
        }
        let mut happens = BTreeMap::new();
        Picture {
            networks: all(&self.networks, &after.networks, &mut happens),
            vms: all(&self.vms, &after.vms, &mut happens),
            rules: all(&self.rules, &after.rules, &mut happens),
            happens,
        }
    }

    /// What was changed since the cloud was `then`, as a preview and its picture say it. Only what a text would say is in it:
    /// not that a machine was asked again for what it was asked for already, for one.
    pub fn since(&self, then: &Cloud) -> (Preview, Picture) {
        let mut then = then.clone();
        // Names of what is gone on either side.
        let mut all = then.clone();
        all.networks.extend(self.networks.clone());
        all.vms.extend(self.vms.clone());
        all.hosts.extend(self.hosts.clone());
        then.hosts.clone_from(&all.hosts);
        for (id, now) in &self.vms {
            if let Some(vm) = then.vms.get_mut(id)
                && vm.name == now.name
                && vm_values(&all, vm) == vm_values(&all, now)
            {
                vm.clone_from(now);
            }
        }
        let sorted = |rule: &Rule| rule.services.iter().map(ToString::to_string).collect::<BTreeSet<_>>();
        let way = |one: &Rule, other: &Rule| one.from == other.from && one.to == other.to;
        let same = |one: &Rule, other: &Rule| way(one, other) && one.note == other.note && sorted(one) == sorted(other);
        // As with a text: a rule is known by its way, whatever its id. One that leads elsewhere now is another.
        let mut left: Vec<Rule> = std::mem::take(&mut then.rules).into_values().collect();
        let mut open: Vec<&Rule> = self.rules.values().collect();
        for alike in [&same as &dyn Fn(&Rule, &Rule) -> bool, &way] {
            open.retain(|now| {
                let Some(at) = left.iter().position(|rule| alike(rule, now)) else { return true };
                let before = left.remove(at);
                let rule = if same(&before, now) { (*now).clone() } else { Rule { id: now.id.clone(), ..before } };
                then.rules.insert(now.id.clone(), rule);
                false
            });
        }
        for rule in left {
            let id = if self.rules.contains_key(&rule.id) { format!("{}-before", rule.id) } else { rule.id.clone() };
            then.rules.insert(id.clone(), Rule { id, ..rule });
        }
        // A redirect is known by its names.
        let mut left: Vec<Redirect> = std::mem::take(&mut then.redirects).into_values().collect();
        for now in self.redirects.values() {
            if let Some(before) = same_redirect(&mut left, now) {
                then.redirects.insert(now.id.clone(), Redirect { id: now.id.clone(), ..before });
            }
        }
        for one in left {
            let id = if self.redirects.contains_key(&one.id) { format!("{}-before", one.id) } else { one.id.clone() };
            then.redirects.insert(id.clone(), Redirect { id, ..one });
        }
        let mut preview = then.preview(self, &BTreeSet::new());
        // They say what is to come.
        preview.changes.iter_mut().for_each(|change| change.notes.clear());
        (preview, then.picture(self))
    }

    fn network_changes(&self, before: &Cloud, after: &Cloud, changes: &mut Vec<Difference>) {
        for (id, change) in differences(&self.networks, &after.networks) {
            let name = &after.networks.get(id).or_else(|| before.networks.get(id)).expect("one of them").name;
            let values = |cloud: &Cloud| cloud.networks.get(id).map(|of| network_values(cloud, of)).unwrap_or_default();
            let mut fields = fields(values(before), values(after));
            fields.splice(0..0, renamed(self.networks.get(id).map(|network| &network.name), name));
            changes.push(Difference { happens: change, what: format!("network.{name}"), fields, notes: vec![] });
        }
    }

    fn vm_changes(&self, before: &Cloud, after: &Cloud, made: &BTreeSet<String>, changes: &mut Vec<Difference>) {
        let gone: Vec<&Vm> = self.vms.values().filter(|vm| !after.vms.contains_key(&vm.id)).collect();
        for (id, happens) in differences(&self.vms, &after.vms) {
            let (old, new) = (self.vms.get(id), after.vms.get(id));
            let name = &new.or(old).expect("one of them").name;
            let values = |cloud: &Cloud| cloud.vms.get(id).map(|vm| vm_values(cloud, vm)).unwrap_or_default();
            let mut fields = fields(values(before), values(after));
            fields.splice(0..0, renamed(old.map(|vm| &vm.name), name));
            let changed = |names: &[&str]| fields.iter().any(|field| names.contains(&field.name.as_str()));
            let mut notes = Vec::new();
            let is_made = made.contains(id);
            let asked = new.and_then(|vm| vm.power).filter(|power| Some(*power) != old.and_then(|vm| vm.power));
            match asked.map(|power| power.on) {
                Some(true) if is_made => notes.push("it is started".to_owned()),
                Some(true) => notes.push("its host makes it, which can take long, and starts it".to_owned()),
                Some(false) => notes.push("it is stopped".to_owned()),
                None => {}
            }
            if let Some(new) = new.filter(|_| is_made) {
                let driver = new.host.as_ref().and_then(|host| self.hosts.get(host)).map(|host| host.driver);
                let hypervisor = driver == Some(Driver::Hypervisor);
                if changed(&["cpus", "memory", "disk"]) || hypervisor && changed(&["name", "networks"]) {
                    notes.push("what is new counts from its next start from uflosc".to_owned());
                }
                if driver == Some(Driver::Omaflake) && changed(&["name"]) {
                    notes.push("omaflake goes on calling it by its old name".to_owned());
                }
            }
            if happens == Happens::Removed && is_made {
                notes.push(
                    "its host stops it and keeps its data; a machine planned anew would be another, empty one".into(),
                );
            }
            if let Some(new) = new.filter(|_| happens == Happens::New)
                && let Some(like) = gone.iter().find(|old| old.recipe.is_some() && old.made_like(new))
            {
                notes.push(format!("a new, empty machine; if it is vm.{0} renamed, say was = \"{0}\"", like.name));
            }
            changes.push(Difference { happens, what: format!("vm.{name}"), fields, notes });
        }
    }
}

/// What is different between two maps by id, in the order of the ids: new, changed, removed.
fn differences<'a, T: PartialEq>(
    before: &'a BTreeMap<String, T>,
    after: &'a BTreeMap<String, T>,
) -> Vec<(&'a String, Happens)> {
    let there = after.iter().filter_map(|(id, new)| match before.get(id) {
        None => Some((id, Happens::New)),
        Some(old) if old != new => Some((id, Happens::Changed)),
        Some(_) => None,
    });
    there.chain(before.keys().filter(|id| !after.contains_key(*id)).map(|id| (id, Happens::Removed))).collect()
}

/// The field for a new name, if it has one.
fn renamed(before: Option<&String>, after: &str) -> Option<Field> {
    let before = before.filter(|before| *before != after)?.clone();
    Some(Field { name: "name".into(), before: Some(before), after: Some(after.to_owned()) })
}

fn rule_changes(before: &Cloud, after: &Cloud, changes: &mut Vec<Difference>) {
    for (id, happens) in differences(&before.rules, &after.rules) {
        let values = |cloud: &Cloud| cloud.rules.get(id).map(rule_values).unwrap_or_default();
        let cloud = if happens == Happens::Removed { before } else { after };
        let text = cloud.describe_rule(&cloud.rules[id]);
        let what = format!("rule {} → {}", text.from, text.to);
        changes.push(Difference { happens, what, fields: fields(values(before), values(after)), notes: vec![] });
    }
}

fn redirect_changes(before: &Cloud, after: &Cloud, changes: &mut Vec<Difference>) {
    for (id, happens) in differences(&before.redirects, &after.redirects) {
        let of = |cloud: &Cloud| cloud.redirects.get(id).map(|one| redirect_values(cloud, one)).unwrap_or_default();
        let there = after.redirects.get(id).or_else(|| before.redirects.get(id)).expect("one of them");
        let remembered = before.redirects.get(id).is_some_and(|one| one.permanent);
        let notes = match remembered {
            true => vec!["browsers that were led there before may remember it, as it was permanent".to_owned()],
            false => vec![],
        };
        changes.push(Difference {
            happens,
            what: redirect_title(&there.names),
            fields: fields(of(before), of(after)),
            notes,
        });
    }
}

/// Who reaches whom differently, of the machines there are before and after.
fn reach(before: &Cloud, after: &Cloud) -> Vec<Reach> {
    let mut networks: BTreeSet<&str> = BTreeSet::new();
    let mut touched: BTreeSet<&str> = BTreeSet::new();
    for (id, network) in &before.networks {
        if after.networks.get(id).is_some_and(|new| new.closed != network.closed) {
            networks.insert(id);
        }
    }
    for (id, _) in differences(&before.rules, &after.rules) {
        for side in [before, after].into_iter().filter_map(|c| c.rules.get(id)).flat_map(|rule| [&rule.from, &rule.to])
        {
            match side {
                Side::Network { id } => networks.insert(id),
                Side::Vm { id } => touched.insert(id),
                // Who reaches whom is said of machines.
                Side::Device { .. } => false,
            };
        }
    }
    let both: Vec<(&Vm, &Vm)> = before.vms.iter().filter_map(|(id, old)| Some((old, after.vms.get(id)?))).collect();
    let mut moved: BTreeSet<&str> = BTreeSet::new();
    for (old, new) in &both {
        let places = |vm: &'_ Vm| vm.interfaces.iter().map(|at| at.network.clone()).collect::<Vec<_>>();
        if places(old) != places(new) {
            moved.insert(&old.id);
        }
        if old.interfaces.iter().chain(&new.interfaces).any(|at| networks.contains(at.network.as_str())) {
            touched.insert(&old.id);
        }
    }
    let mut all = Vec::new();
    for (from, new_from) in &both {
        for (to, new_to) in both.iter().filter(|(to, _)| to.id != from.id) {
            let (one, other) = (from.id.as_str(), to.id.as_str());
            let may_differ =
                moved.contains(one) || moved.contains(other) || touched.contains(one) && touched.contains(other);
            if !may_differ {
                continue;
            }
            let (old, new) = (before.allowed(from, to), after.allowed(new_from, new_to));
            if old != new {
                all.push(Reach {
                    from: format!("vm.{}", new_from.name),
                    to: format!("vm.{}", new_to.name),
                    lost: old.without(&new).words(),
                    gained: new.without(&old).words(),
                });
            }
        }
    }
    all.sort_by(|one, other| (&one.from, &one.to).cmp(&(&other.from, &other.to)));
    all
}

/// The most pairs of machines the text for people lists.
const PAIRS_MAX: usize = 20;

/// For people at a terminal.
impl fmt::Display for Preview {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self.changes.len() {
            0 => writeln!(f, "Nothing would change.")?,
            1 => writeln!(f, "1 change")?,
            many => writeln!(f, "{many} changes")?,
        }
        for change in &self.changes {
            let sign = match change.happens {
                Happens::New => '+',
                Happens::Changed => '~',
                Happens::Removed => '-',
            };
            writeln!(f, "\n{sign} {}", change.what)?;
            for Field { name, before, after } in &change.fields {
                match (before, after, change.happens) {
                    (Some(before), Some(after), _) => writeln!(f, "    {name:<9} {before} → {after}")?,
                    (None, Some(after), Happens::New) => writeln!(f, "    {name:<9} {after}")?,
                    (Some(before), None, Happens::Removed) => writeln!(f, "    {name:<9} {before}")?,
                    (None, Some(after), _) => writeln!(f, "    {name:<9} + {after}")?,
                    (Some(before), None, _) => writeln!(f, "    {name:<9} - {before}")?,
                    (None, None, _) => {}
                }
            }
            for note in &change.notes {
                writeln!(f, "    ! {note}")?;
            }
        }
        for (title, services) in [
            ("No longer reached:", (|reach| &reach.lost) as fn(&Reach) -> &Vec<String>),
            ("Reached in addition:", |reach| &reach.gained),
        ] {
            let pairs: Vec<_> = self.reach.iter().filter(|reach| !services(reach).is_empty()).collect();
            if pairs.is_empty() {
                continue;
            }
            writeln!(f, "\n{title}")?;
            for reach in pairs.iter().take(PAIRS_MAX) {
                writeln!(f, "    {} → {}: {}", reach.from, reach.to, services(reach).join(", "))?;
            }
            if pairs.len() > PAIRS_MAX {
                writeln!(f, "    … and {} more, all of them in JSON", pairs.len() - PAIRS_MAX)?;
            }
        }
        for (title, those) in [
            ("Not as planned today, and left as it is:", &self.apart),
            ("Asked for before, and still on its way:", &self.pending),
        ] {
            if !those.is_empty() {
                writeln!(f, "\n{title}")?;
            }
            for Apart { what, note } in those {
                writeln!(f, "    {what}: {note}")?;
            }
        }
        if !self.changes.is_empty() && !self.code.is_empty() {
            writeln!(f, "\nPreview {}", self.code)?;
        }
        Ok(())
    }
}
