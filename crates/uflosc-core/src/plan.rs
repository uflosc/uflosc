// SPDX-License-Identifier: AGPL-3.0-or-later
//! What a [`Description`] makes of a cloud. The text says all there is of networks, machines, rules and redirects: what is missing
//! in it is gone. Hosts, agents and places stay as they are.
//!
//! The end is checked, not the way there: two networks may trade their addresses.

use std::{
    collections::{BTreeMap, BTreeSet},
    net::Ipv4Addr,
};

use crate::{
    Change, Cloud, DescribedRedirect, DescribedRule, DescribedVm, Description, FORMAT, Interface, Network, Port, Power,
    REDIRECTS_MAX, RULES_MAX, Redirect, Rule, Service, Side, Vm, Way,
};

/// The networks of a machine by id, each with its address if that is known.
type Places = Vec<(String, Option<Ipv4Addr>)>;

/// What is not right in a description, all of it.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
#[error("{}", .0.join("\n"))]
pub struct Problems(pub Vec<String>);

/// The ids of what has these names in the text. `was` is the name before.
fn claim<'a>(
    kind: &str,
    text: &[(&'a str, Option<&'a str>)],
    known: &BTreeMap<&str, &str>,
    new_id: &mut impl FnMut() -> String,
    problems: &mut Vec<String>,
) -> BTreeMap<&'a str, String> {
    let mut taken = BTreeSet::new();
    let mut ids = BTreeMap::new();
    for (name, was) in text {
        let before = was.filter(|was| was != name).and_then(|was| Some((was, *known.get(was)?)));
        let stays = before.is_some_and(|(was, _)| text.iter().any(|(other, _)| *other == was));
        let id = match (known.get(name), before) {
            // Renamed already; the old name belongs to something new that is in the text as well.
            (Some(id), Some(_)) if stays => *id,
            (Some(_), Some((was, _))) => {
                problems.push(format!("{kind}.{name}: it was {was:?}, but the cloud has both: which one is it?"));
                continue;
            }
            (Some(id), None) => *id,
            (None, Some((was, _))) if stays || !taken.insert(was) => {
                problems.push(format!("{kind}.{name}: it was {was:?}, but the text has another one that is"));
                continue;
            }
            (None, Some((_, id))) => id,
            (None, None) => {
                ids.insert(*name, new_id());
                continue;
            }
        };
        ids.insert(*name, id.to_owned());
    }
    ids
}

/// A size as text says it, in units of the first.
fn size(text: &str, units: &[(&str, u64)]) -> Option<u64> {
    let (number, unit) = text.split_at(text.find(|c: char| !c.is_ascii_digit())?);
    let (_, factor) = units.iter().find(|(name, _)| *name == unit.trim_start())?;
    number.parse::<u64>().ok()?.checked_mul(*factor)
}

impl Cloud {
    /// The changes of networks, machines, rules and redirects that lead to another cloud, in an order they can be taken in.
    pub fn steps_to(&self, after: &Cloud) -> Vec<Change> {
        fn gone<T>(before: &BTreeMap<String, T>, after: &BTreeMap<String, T>) -> Vec<String> {
            before.keys().filter(|id| !after.contains_key(*id)).cloned().collect()
        }
        fn new<'a, T: PartialEq>(before: &BTreeMap<String, T>, after: &'a BTreeMap<String, T>) -> Vec<&'a T> {
            after.iter().filter(|(id, thing)| before.get(*id) != Some(*thing)).map(|(_, thing)| thing).collect()
        }
        let mut changes = Vec::new();
        changes.extend(gone(&self.rules, &after.rules).into_iter().map(|id| Change::RuleRemoved { id }));
        let redirects = gone(&self.redirects, &after.redirects).into_iter();
        changes.extend(redirects.map(|id| Change::RedirectRemoved { id }));
        changes.extend(gone(&self.vms, &after.vms).into_iter().map(|id| Change::VmRemoved { id }));
        changes.extend(gone(&self.networks, &after.networks).into_iter().map(|id| Change::NetworkRemoved { id }));
        let networks = new(&self.networks, &after.networks).into_iter().cloned();
        changes.extend(networks.map(|network| Change::NetworkSet { network }));
        changes.extend(new(&self.vms, &after.vms).into_iter().cloned().map(|vm| Change::VmSet { vm }));
        changes.extend(new(&self.rules, &after.rules).into_iter().cloned().map(|rule| Change::RuleSet { rule }));
        let redirects = new(&self.redirects, &after.redirects).into_iter().cloned();
        changes.extend(redirects.map(|redirect| Change::RedirectSet { redirect }));
        changes
    }

    /// The cloud as the text wants it. `made` are the machines that are on their hosts already, or may be: what they are made
    /// of has to stay. New things get their ids from `new_id`.
    pub fn planned(
        &self,
        text: &Description,
        made: &BTreeSet<String>,
        now_ms: u64,
        mut new_id: impl FnMut() -> String,
    ) -> Result<Cloud, Problems> {
        if text.uflosc != FORMAT {
            return Err(Problems(vec![format!("the format {} is not known, only uflosc = {FORMAT}", text.uflosc)]));
        }
        let mut problems = Vec::new();
        let mut cloud = Cloud {
            networks: BTreeMap::new(),
            vms: BTreeMap::new(),
            rules: BTreeMap::new(),
            redirects: BTreeMap::new(),
            ..self.clone()
        };

        let known = self.networks.values().map(|network| (network.name.as_str(), network.id.as_str())).collect();
        let names: Vec<_> = text.network.iter().map(|(name, of)| (name.as_str(), of.was.as_deref())).collect();
        let networks = claim("network", &names, &known, &mut new_id, &mut problems);
        let known = self.vms.values().map(|vm| (vm.name.as_str(), vm.id.as_str())).collect();
        let names: Vec<_> = text.vm.iter().map(|(name, of)| (name.as_str(), of.was.as_deref())).collect();
        let vms = claim("vm", &names, &known, &mut new_id, &mut problems);
        if !problems.is_empty() {
            return Err(Problems(problems));
        }

        // What says its addresses comes first, so that nobody is given them.
        let mut without = Vec::new();
        for (name, of) in &text.network {
            let id = &networks[name.as_str()];
            match of.cidr.or_else(|| Some(self.networks.get(id)?.cidr)) {
                Some(cidr) => {
                    let (closed, outside) = (of.closed, of.outside);
                    let network = Network { id: id.clone(), name: name.clone(), cidr, closed, outside };
                    cloud.networks.insert(id.clone(), network);
                }
                None => without.push((name, of)),
            }
        }
        for (name, of) in without {
            match cloud.free_cidr() {
                Ok(cidr) => {
                    let id = networks[name.as_str()].clone();
                    let network =
                        Network { id: id.clone(), name: name.clone(), cidr, closed: of.closed, outside: of.outside };
                    cloud.networks.insert(id, network);
                }
                Err(error) => problems.push(format!("network.{name}: {error}")),
            }
        }

        let mut open = Vec::new();
        for (name, of) in &text.vm {
            let id = &vms[name.as_str()];
            match self.planned_vm(id, name, of, &networks, &cloud, made.contains(id), now_ms) {
                Ok((mut vm, places)) => {
                    let set = |(network, address): &(String, Option<Ipv4Addr>)| {
                        Some(Interface { network: network.clone(), address: (*address)? })
                    };
                    vm.interfaces = places.iter().filter_map(set).collect();
                    cloud.vms.insert(id.clone(), vm);
                    open.push((name, id, places));
                }
                Err(those) => problems.extend(those.into_iter().map(|problem| format!("vm.{name}: {problem}"))),
            }
        }
        for (name, id, places) in open {
            let mut interfaces = Vec::new();
            for (network, address) in places {
                match address.map_or_else(|| cloud.free_address(&network, id), Ok) {
                    Ok(address) => interfaces.push(Interface { network, address }),
                    Err(error) => problems.push(format!("vm.{name}: {error}")),
                }
            }
            cloud.vms.get_mut(id).expect("just put there").interfaces = interfaces;
        }

        let mut left: Vec<&Rule> = self.rules.values().collect();
        // Devices are not in the text: who may link one is not for whoever writes that.
        let devices = self.devices.values().map(|device| (device.name.as_str(), &device.id)).collect();
        let mut wanted = Vec::new();
        for (at, of) in text.rule.iter().enumerate() {
            match planned_rule(of, &networks, &vms, &devices) {
                Ok(rule) => wanted.push((at, rule)),
                Err(problem) => problems.push(format!("rule {} ({} → {}): {problem}", at + 1, of.from, of.to)),
            }
        }
        // The same ones first, then whatever goes the same way: a rule has no name to know it by.
        let same = |one: &Rule, other: &Rule| {
            let words = |rule: &Rule| rule.services.iter().map(ToString::to_string).collect::<BTreeSet<_>>();
            one.from == other.from && one.to == other.to && one.note == other.note && words(one) == words(other)
        };
        let way = |one: &Rule, other: &Rule| one.from == other.from && one.to == other.to;
        let mut take = |found: &dyn Fn(&Rule) -> bool| Some(left.remove(left.iter().position(|rule| found(rule))?));
        wanted.retain(|(_, rule)| match take(&|other| same(rule, other)) {
            Some(before) => cloud.rules.insert(before.id.clone(), before.clone()).is_some(),
            None => true,
        });
        let mut rules = BTreeMap::new();
        for (at, rule) in wanted {
            let id = take(&|other| way(&rule, other)).map_or_else(&mut new_id, |before| before.id.clone());
            rules.insert(id.clone(), at);
            cloud.rules.insert(id.clone(), Rule { id, ..rule });
        }

        let mut left: Vec<&Redirect> = self.redirects.values().collect();
        for of in &text.redirect {
            match self.planned_redirect(of) {
                Ok(redirect) => {
                    let id = same_redirect(&mut left, &redirect).map_or_else(&mut new_id, |before| before.id.clone());
                    cloud.redirects.insert(id.clone(), Redirect { id, ..redirect });
                }
                Err(problem) => problems.push(format!("{}: {problem}", redirect_title(&of.names))),
            }
        }
        if !problems.is_empty() {
            return Err(Problems(problems));
        }

        let mut check = |what: String, change| {
            if let Err(error) = cloud.check(&change) {
                problems.push(format!("{what}: {error}"));
            }
        };
        for network in cloud.networks.values().filter(|network| self.networks.get(&network.id) != Some(network)) {
            check(format!("network.{}", network.name), Change::NetworkSet { network: network.clone() });
        }
        for vm in cloud.vms.values().filter(|vm| self.vms.get(&vm.id) != Some(vm)) {
            check(format!("vm.{}", vm.name), Change::VmSet { vm: vm.clone() });
        }
        for (id, at) in &rules {
            check(format!("rule {}", at + 1), Change::RuleSet { rule: cloud.rules[id].clone() });
        }
        for redirect in cloud.redirects.values().filter(|one| self.redirects.get(&one.id) != Some(one)) {
            check(redirect_title(&redirect.names), Change::RedirectSet { redirect: redirect.clone() });
        }
        if cloud.rules.len() > RULES_MAX {
            problems.push(format!("a cloud has at most {RULES_MAX} rules"));
        }
        if cloud.redirects.len() > REDIRECTS_MAX {
            problems.push(format!("a cloud has at most {REDIRECTS_MAX} redirects"));
        }
        if problems.is_empty() { Ok(cloud) } else { Err(Problems(problems)) }
    }

    /// A redirect of the text, without an id.
    fn planned_redirect(&self, text: &DescribedRedirect) -> Result<Redirect, String> {
        let host = self.hosts.values().find(|host| host.name == text.through);
        Ok(Redirect {
            id: String::new(),
            names: text.names.clone(),
            target: text.to.clone(),
            host: host.ok_or_else(|| format!("there is no host {:?}", text.through))?.id.clone(),
            path: text.path,
            permanent: text.permanent,
        })
    }

    /// A machine of the text, and its networks with the addresses it has or asks for. `cloud` has the networks already.
    #[allow(clippy::too_many_arguments, reason = "used once, to keep `planned` readable")]
    fn planned_vm(
        &self,
        id: &str,
        name: &str,
        text: &DescribedVm,
        networks: &BTreeMap<&str, String>,
        cloud: &Cloud,
        made: bool,
        now_ms: u64,
    ) -> Result<(Vm, Places), Vec<String>> {
        let mut problems = Vec::new();
        let mut host = |name: &String| {
            let found = self.hosts.values().find(|host| host.name == *name).map(|host| host.id.clone());
            if found.is_none() {
                problems.push(format!("there is no host {name:?}"));
            }
            found.unwrap_or_default()
        };
        let placed = text.host.as_ref().map(&mut host);
        let way =
            |way: &crate::DescribedAddress| Way { name: way.name.clone(), port: way.port, host: host(&way.through) };
        let ways = text.address.iter().map(way).collect();
        let port = |port: &crate::DescribedPort| Port {
            host: host(&port.through),
            outside: port.outside,
            inside: port.inside,
            proxy: port.proxy,
        };
        let ports = text.port.iter().map(port).collect();
        let leaves_through = text.leaves_through.as_ref().map(&mut host);
        let memory_mib = size(&text.memory, &[("MiB", 1), ("GiB", 1024), ("TiB", 1024 * 1024)]).unwrap_or_else(|| {
            problems.push(format!("{:?} is not an amount of memory, such as \"2 GiB\" or \"1536 MiB\"", text.memory));
            0
        });
        let disk_gib = size(&text.disk, &[("GiB", 1), ("TiB", 1024)]).unwrap_or_else(|| {
            problems.push(format!("{:?} is not the size of a disk, such as \"20 GiB\"", text.disk));
            0
        });
        let before = self.vms.get(id);
        let mut places = Vec::new();
        for at in &text.networks {
            let Some(network) = networks.get(at.name.as_str()) else {
                problems.push(format!("there is no network.{} in the text", at.name));
                continue;
            };
            let kept = || {
                let had = before?.interfaces.iter().find(|had| had.network == *network)?.address;
                cloud.networks.get(network)?.cidr.usable(had).then_some(had)
            };
            places.push((network.clone(), at.ip.or_else(kept)));
        }
        let mut vm = Vm {
            id: id.to_owned(),
            name: name.to_owned(),
            system: text.system,
            arch: text.arch,
            cpus: text.cpus,
            memory_mib,
            disk_gib,
            host: placed,
            interfaces: vec![],
            ssh_keys: text.ssh_keys.clone(),
            ways,
            ports,
            leaves_through,
            recipe: text.recipe.clone(),
            power: before.and_then(|vm| vm.power),
        };
        if let Some(before) = before
            && !before.made_like(&vm)
        {
            if made {
                problems
                    .push("it is on its host already: host, system, architecture and recipe stay as they are".into());
            }
            vm.power = None;
        }
        if made && before.is_some_and(|before| disk_gib < before.disk_gib) {
            problems.push("a disk only grows".into());
        }
        // Off is what a machine is that was never asked to run.
        if let Some(on) = text.running.filter(|on| *on != vm.power.is_some_and(|power| power.on)) {
            let asked = before.and_then(|vm| vm.power).map_or(0, |power| power.asked + 1).max(now_ms);
            vm.power = Some(Power { on, asked });
            if vm
                .host
                .as_ref()
                .is_some_and(|host| self.hosts.contains_key(host) && !self.host_agents.contains_key(host))
            {
                problems.push("it cannot be started or stopped: its host has no agent".into());
            }
        }
        if problems.is_empty() { Ok((vm, places)) } else { Err(problems) }
    }
}

/// What a redirect is called in a text and a preview.
pub(crate) fn redirect_title(names: &[String]) -> String {
    format!("redirect {}", names.first().map_or("without a name", String::as_str))
}

/// Takes out of `left` the redirect that is the same one: a name belongs to one of them only, so any they share says so.
pub(crate) fn same_redirect<T: std::borrow::Borrow<Redirect>>(left: &mut Vec<T>, redirect: &Redirect) -> Option<T> {
    let shared = |one: &T| one.borrow().names.iter().any(|name| redirect.names.contains(name));
    Some(left.remove(left.iter().position(shared)?))
}

/// A rule of the text, without an id.
fn planned_rule(
    text: &DescribedRule,
    networks: &BTreeMap<&str, String>,
    vms: &BTreeMap<&str, String>,
    devices: &BTreeMap<&str, &String>,
) -> Result<Rule, String> {
    let side = |side: &str| {
        let none = || format!("there is no {side} in the text");
        match side.split_once('.') {
            Some(("network", name)) => Ok(Side::Network { id: networks.get(name).ok_or_else(none)?.clone() }),
            Some(("vm", name)) => Ok(Side::Vm { id: vms.get(name).ok_or_else(none)?.clone() }),
            Some(("device", name)) => match devices.get(name) {
                Some(id) => Ok(Side::Device { id: (*id).clone() }),
                None => Err(format!("there is no {side} in the cloud")),
            },
            _ => Err(format!("{side:?} is not a side, such as vm.web or network.inside")),
        }
    };
    let services: Result<Vec<Service>, _> = text.allow.iter().map(|service| service.parse()).collect();
    Ok(Rule {
        id: String::new(),
        from: side(&text.from)?,
        to: side(&text.to)?,
        services: services.map_err(|error| error.to_string())?,
        note: text.note.trim().to_owned(),
    })
}
