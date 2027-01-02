// SPDX-License-Identifier: AGPL-3.0-or-later
//! The cloud as a text people read and keep in Git: networks, machines, rules and redirects, by name instead of id. Hosts are
//! only named, and neither agents and their keys nor places in the designer are in it.
//!
//! The same cloud always gives the same text, sorted by name, so that a difference is a change. What the cloud chose – an
//! address – is written out.

use std::{
    collections::BTreeMap,
    fmt::{self, Write},
    net::Ipv4Addr,
    str::FromStr,
};

use serde::{Deserialize, Deserializer, Serialize, de};

use crate::{Arch, Cidr, Cloud, Interface, Network, Outside, Port, Redirect, Rule, Side, System, Vm, Way};

/// The version of the format.
pub const FORMAT: u32 = 1;

/// The networks, machines, rules and redirects of a cloud.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct Description {
    /// The version of the format: [`FORMAT`].
    pub uflosc: u32,
    /// The networks by name.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub network: BTreeMap<String, DescribedNetwork>,
    /// The virtual machines by name.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub vm: BTreeMap<String, DescribedVm>,
    /// What is allowed; the order means nothing.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub rule: Vec<DescribedRule>,
    /// The names that lead to a web address elsewhere; the order means nothing.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub redirect: Vec<DescribedRedirect>,
}

/// A network in a [`Description`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribedNetwork {
    /// The name it had before; it stays the same one. Never written, only read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// Its addresses; without them it keeps those it has, or gets the next free ones.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schema(value_type = Option<String>, example = "10.10.0.0/24"))]
    pub cidr: Option<Cidr>,
    /// Whether its machines reach each other only where a rule allows it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub closed: bool,
    /// What its machines reach outside the cloud; if nothing is said, the internet.
    #[serde(default = "internet")]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub outside: Outside,
}

/// What a text means that does not say it. In the journal it means [`Outside::All`], from before one could choose.
fn internet() -> Outside {
    Outside::Internet
}

/// A virtual machine in a [`Description`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribedVm {
    /// The name it had before; it stays the same one. Never written, only read.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub was: Option<String>,
    /// What runs in it.
    pub system: System,
    /// The architecture it needs.
    pub arch: Arch,
    /// Processors.
    pub cpus: u32,
    /// Memory, such as `2 GiB` or `1536 MiB`.
    pub memory: String,
    /// Disk, such as `20 GiB`.
    pub disk: String,
    /// The recipe its host makes it from; none: uflosc does not make it.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub recipe: Option<String>,
    /// The name of the host it is meant for; none: not placed yet.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub host: Option<String>,
    /// What was asked for last; none: it was never asked to run. A text that does not say it leaves it as it is.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub running: Option<bool>,
    /// Its networks. The first one counts for web addresses, and for the ways into other networks and outside.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub networks: Vec<DescribedInterface>,
    /// SSH public keys its agent lets in.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub ssh_keys: Vec<String>,
    /// The web addresses it is reached at from outside.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub address: Vec<DescribedAddress>,
    /// The ports of hosts that lead to it from outside.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub port: Vec<DescribedPort>,
    /// The name of the host it leaves for the internet through, and whose address others see then; none: the host it is on.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub leaves_through: Option<String>,
}

/// A machine's place in a network, in a [`Description`]. A text may also say the name alone, without a table.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct DescribedInterface {
    /// The network's name.
    pub name: String,
    /// The machine's address there; without one it keeps the one it has, or gets the next free one.
    #[serde(skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schema(value_type = Option<String>, example = "10.10.0.2"))]
    pub ip: Option<Ipv4Addr>,
}

impl<'de> Deserialize<'de> for DescribedInterface {
    fn deserialize<D: Deserializer<'de>>(deserializer: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Table {
            name: String,
            ip: Option<Ipv4Addr>,
        }
        struct Either;
        impl<'de> de::Visitor<'de> for Either {
            type Value = DescribedInterface;

            fn expecting(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str("the name of a network, or { name = \"…\", ip = \"…\" }")
            }

            fn visit_str<E: de::Error>(self, name: &str) -> Result<Self::Value, E> {
                Ok(DescribedInterface { name: name.to_owned(), ip: None })
            }

            fn visit_map<A: de::MapAccess<'de>>(self, map: A) -> Result<Self::Value, A::Error> {
                let Table { name, ip } = Table::deserialize(de::value::MapAccessDeserializer::new(map))?;
                Ok(DescribedInterface { name, ip })
            }
        }
        deserializer.deserialize_any(Either)
    }
}

/// A web address in a [`Description`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribedAddress {
    /// The domain name.
    pub name: String,
    /// The port the machine listens at, for HTTP.
    pub port: u16,
    /// The name of the host that takes the requests.
    pub through: String,
}

/// A port of a host that leads to a machine, in a [`Description`].
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribedPort {
    /// The port of the host, for TCP.
    pub outside: u16,
    /// The port the machine listens at.
    pub inside: u16,
    /// The name of the host that takes the connections.
    pub through: String,
    /// Whether the host says first who connects, with the PROXY protocol.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub proxy: bool,
}

/// A rule in a [`Description`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribedRule {
    /// Who begins: `vm.<name>` or `network.<name>`.
    pub from: String,
    /// Who is reached, written the same way.
    pub to: String,
    /// With what: `tcp/5432`, `udp/6000-6010`, `ping` or `all`.
    pub allow: Vec<String>,
    /// What it is for.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub note: String,
}

/// Names that lead to a web address elsewhere, in a [`Description`].
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(deny_unknown_fields)]
pub struct DescribedRedirect {
    /// The domain names, the one it is called by first.
    pub names: Vec<String>,
    /// Where they lead: a web address with `https://` or `http://`.
    pub to: String,
    /// The name of the host that takes the requests.
    pub through: String,
    /// Whether the path and the query go along; if nothing is said, they do.
    #[serde(default = "crate::redirects::yes")]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub path: bool,
    /// Whether browsers may remember it.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub permanent: bool,
}

impl Cloud {
    /// The cloud as a text says it. What a name is missing for keeps its id.
    pub fn describe(&self) -> Description {
        let mut rule: Vec<_> = self.rules.values().map(|rule| self.describe_rule(rule)).collect();
        // Their ids say when they were made, which nobody sees in the text.
        rule.sort();
        let mut redirect: Vec<_> = self.redirects.values().map(|one| self.describe_redirect(one)).collect();
        redirect.sort();
        Description {
            uflosc: FORMAT,
            network: self.networks.values().map(|of| (of.name.clone(), self.describe_network(of))).collect(),
            vm: self.vms.values().map(|vm| (vm.name.clone(), self.describe_vm(vm))).collect(),
            rule,
            redirect,
        }
    }

    pub(crate) fn describe_network(&self, network: &Network) -> DescribedNetwork {
        let (closed, outside) = (network.closed, network.outside);
        DescribedNetwork { cidr: Some(network.cidr), closed, outside, was: None }
    }

    fn network_name(&self, id: &str) -> String {
        self.networks.get(id).map_or(id, |network| &network.name).to_owned()
    }

    pub(crate) fn describe_vm(&self, vm: &Vm) -> DescribedVm {
        let host = |id: &String| self.hosts.get(id).map_or(id, |host| &host.name).clone();
        let network =
            |at: &Interface| DescribedInterface { name: self.network_name(&at.network), ip: Some(at.address) };
        let way = |way: &Way| DescribedAddress { name: way.name.clone(), port: way.port, through: host(&way.host) };
        let port = |port: &Port| DescribedPort {
            outside: port.outside,
            inside: port.inside,
            through: host(&port.host),
            proxy: port.proxy,
        };
        DescribedVm {
            was: None,
            system: vm.system,
            arch: vm.arch,
            cpus: vm.cpus,
            memory: match vm.memory_mib {
                mib if mib.is_multiple_of(1024) => format!("{} GiB", mib / 1024),
                mib => format!("{mib} MiB"),
            },
            disk: format!("{} GiB", vm.disk_gib),
            recipe: vm.recipe.clone(),
            host: vm.host.as_ref().map(host),
            running: vm.power.map(|power| power.on),
            networks: vm.interfaces.iter().map(network).collect(),
            ssh_keys: vm.ssh_keys.clone(),
            address: vm.ways.iter().map(way).collect(),
            port: vm.ports.iter().map(port).collect(),
            leaves_through: vm.leaves_through.as_ref().map(host),
        }
    }

    pub(crate) fn describe_rule(&self, rule: &Rule) -> DescribedRule {
        let side = |side: &Side| match side {
            Side::Network { id } => format!("network.{}", self.network_name(id)),
            Side::Vm { id } => format!("vm.{}", self.vms.get(id).map_or(id, |vm| &vm.name)),
            Side::Device { id } => format!("device.{}", self.devices.get(id).map_or(id, |device| &device.name)),
        };
        DescribedRule {
            from: side(&rule.from),
            to: side(&rule.to),
            allow: rule.services.iter().map(ToString::to_string).collect(),
            note: rule.note.clone(),
        }
    }

    pub(crate) fn describe_redirect(&self, redirect: &Redirect) -> DescribedRedirect {
        DescribedRedirect {
            names: redirect.names.clone(),
            to: redirect.target.clone(),
            through: self.hosts.get(&redirect.host).map_or(&redirect.host, |host| &host.name).clone(),
            path: redirect.path,
            permanent: redirect.permanent,
        }
    }
}

/// A text in TOML, with its quotes.
fn quoted(text: &str) -> toml::Value {
    toml::Value::String(text.to_owned())
}

/// The word serde has for a value without content.
fn word(value: impl Serialize) -> Result<toml::Value, fmt::Error> {
    toml::Value::try_from(value).map_err(|_| fmt::Error)
}

/// The description in TOML. Written here and not by the crate, which would make a table of its own of every network a
/// machine is in.
impl fmt::Display for Description {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        writeln!(
            f,
            "# The cloud as it is planned, written by `uflosc describe`: networks, machines, rules, redirects."
        )?;
        writeln!(f, "# Hosts, their agents and the places in the designer are not in it.")?;
        writeln!(f, "uflosc = {}", self.uflosc)?;
        for (name, network) in &self.network {
            writeln!(f, "\n[network.{}]", key(name))?;
            if let Some(was) = &network.was {
                writeln!(f, "was = {}", quoted(was))?;
            }
            if let Some(cidr) = network.cidr {
                writeln!(f, "cidr = {}", quoted(&cidr.to_string()))?;
            }
            writeln!(f, "closed = {}", network.closed)?;
            writeln!(f, "outside = {}", word(network.outside)?)?;
        }
        for (name, vm) in &self.vm {
            let name = key(name);
            writeln!(f, "\n[vm.{name}]")?;
            if let Some(was) = &vm.was {
                writeln!(f, "was = {}", quoted(was))?;
            }
            writeln!(f, "system = {}", word(vm.system)?)?;
            writeln!(f, "arch = {}", word(vm.arch)?)?;
            writeln!(f, "cpus = {}", vm.cpus)?;
            writeln!(f, "memory = {}", quoted(&vm.memory))?;
            writeln!(f, "disk = {}", quoted(&vm.disk))?;
            if let Some(recipe) = &vm.recipe {
                writeln!(f, "recipe = {}", quoted(recipe))?;
            }
            if let Some(host) = &vm.host {
                writeln!(f, "host = {}", quoted(host))?;
            }
            if let Some(through) = &vm.leaves_through {
                writeln!(f, "leaves_through = {}", quoted(through))?;
            }
            if let Some(running) = vm.running {
                writeln!(f, "running = {running}")?;
            }
            let network = |at: &DescribedInterface| match at.ip {
                Some(ip) => format!("{{ name = {}, ip = {} }}", quoted(&at.name), quoted(&ip.to_string())),
                None => quoted(&at.name).to_string(),
            };
            list(f, "networks", vm.networks.iter().map(network))?;
            list(f, "ssh_keys", vm.ssh_keys.iter().map(|key| quoted(key).to_string()))?;
            for address in &vm.address {
                writeln!(f, "\n[[vm.{name}.address]]")?;
                writeln!(f, "name = {}", quoted(&address.name))?;
                writeln!(f, "port = {}", address.port)?;
                writeln!(f, "through = {}", quoted(&address.through))?;
            }
            for port in &vm.port {
                writeln!(f, "\n[[vm.{name}.port]]")?;
                writeln!(f, "outside = {}", port.outside)?;
                writeln!(f, "inside = {}", port.inside)?;
                writeln!(f, "through = {}", quoted(&port.through))?;
                if port.proxy {
                    writeln!(f, "proxy = true")?;
                }
            }
        }
        for rule in &self.rule {
            writeln!(f, "\n[[rule]]")?;
            writeln!(f, "from = {}", quoted(&rule.from))?;
            writeln!(f, "to = {}", quoted(&rule.to))?;
            let allow: Vec<_> = rule.allow.iter().map(|service| quoted(service).to_string()).collect();
            writeln!(f, "allow = [{}]", allow.join(", "))?;
            if !rule.note.is_empty() {
                writeln!(f, "note = {}", quoted(&rule.note))?;
            }
        }
        for redirect in &self.redirect {
            writeln!(f, "\n[[redirect]]")?;
            list(f, "names", redirect.names.iter().map(|name| quoted(name).to_string()))?;
            writeln!(f, "to = {}", quoted(&redirect.to))?;
            writeln!(f, "through = {}", quoted(&redirect.through))?;
            if !redirect.path {
                writeln!(f, "path = false")?;
            }
            if redirect.permanent {
                writeln!(f, "permanent = true")?;
            }
        }
        Ok(())
    }
}

/// A name as a key: every name of the cloud can stand there as it is, anything else gets quotes.
fn key(name: &str) -> String {
    let bare = !name.is_empty() && name.bytes().all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'));
    if bare { name.to_owned() } else { quoted(name).to_string() }
}

/// A list with one entry per line, so that a difference shows the entry; nothing for an empty one.
fn list(f: &mut impl Write, name: &str, entries: impl Iterator<Item = String>) -> fmt::Result {
    let entries: Vec<_> = entries.collect();
    match &entries[..] {
        [] => Ok(()),
        [one] => writeln!(f, "{name} = [{one}]"),
        many => writeln!(f, "{name} = [\n  {},\n]", many.join(",\n  ")),
    }
}

impl FromStr for Description {
    type Err = toml::de::Error;

    /// Reads the form of the text. Whether what it says fits together is for [`Cloud::planned`].
    fn from_str(text: &str) -> Result<Self, Self::Err> {
        // First, because another format may have fields this one does not know.
        let format = text.parse::<toml::Table>()?.get("uflosc").and_then(toml::Value::as_integer);
        if let Some(format) = format.filter(|format| *format != i64::from(FORMAT)) {
            return Err(de::Error::custom(format!("the format {format} is not known, only uflosc = {FORMAT}")));
        }
        toml::from_str(text)
    }
}
