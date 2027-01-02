// SPDX-License-Identifier: AGPL-3.0-or-later
//! uflosc as the hypervisor: machines with QEMU and KVM, without omaflake. Every machine is a folder with its disk, its
//! firmware's settings and `machine.json`, and runs as a process of its own ([`crate::units`]), so it goes on when the
//! agent is replaced. A machine is made as a whole copy of an image: it does not need the image afterwards.

use std::{
    collections::{BTreeMap, BTreeSet},
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, ErrorKind, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::Command,
    sync::{Arc, Mutex, MutexGuard},
    time::{Duration, Instant},
};

use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uflosc_protocol::{Elsewhere, HOST_LIST_MAX, LinkOrders, Recipe, Rules, Wanted};

use crate::{
    book::{Doing, shorten},
    dns::Secret,
    driver::{Machines, Vm},
    link::Link,
    network::{self, Card, Far, Member, Network, Served, label},
    rules::{self, Across, Known, Place, Written},
    units::Units,
};

/// Where things are on a host that is a hypervisor.
#[derive(Debug, Clone)]
pub struct Hypervisor {
    /// The images machines are made from, a folder each: `image.json` and `disk.qcow2`.
    pub images: PathBuf,
    /// The machines, a folder each.
    pub machines: PathBuf,
    /// The networks that run, a file each.
    pub networks: PathBuf,
    /// The link to other hosts.
    pub link: Link,
    /// QEMU's firmware for UEFI, as QEMU itself brings it: `share/qemu`.
    pub firmware: PathBuf,
    /// Where the machines that run have their sockets, a folder each.
    pub sockets: PathBuf,
    /// What runs them.
    pub units: Arc<dyn Units>,
    /// The machines that are being started: their networks are in use already.
    pub starting: Arc<Mutex<BTreeSet<String>>>,
}

/// `image.json`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Image {
    /// `nixos`.
    pub system: String,
    /// The architecture, as Rust names it.
    pub arch: String,
}

/// `machine.json`: what a machine is started with.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Definition {
    /// Its name; the folder is called by its id.
    pub name: String,
    /// The image it was made from.
    pub image: String,
    /// Processors.
    pub cpus: u32,
    /// Memory in MiB.
    pub memory_mib: u64,
    /// The address of its card while it is in no network.
    pub mac: String,
    /// Its cards, one for every network.
    #[serde(default)]
    pub cards: Vec<Card>,
    /// The SSH public keys it is given at its first start.
    pub ssh_keys: Vec<String>,
}

const DEFINITION: &str = "machine.json";
const DISK: &str = "disk.qcow2";
const VARIABLES: &str = "firmware.fd";
/// The socket of a machine's console, for the agent.
pub(crate) const CONSOLE: &str = "console.sock";
/// There while uflosc wants the machine to run: after a restart of the host it is started again.
const ON: &str = "on";

/// What QEMU is told differently for each architecture.
struct Platform {
    /// Its names for the firmware: the code, and the empty variables.
    firmware: (&'static str, &'static str),
    /// The board, with KVM.
    machine: &'static str,
}

/// KVM runs machines of the architecture of the host only, so this is about both.
fn platform(arch: &str) -> Result<Platform> {
    let (firmware, machine) = match arch {
        "x86_64" => (("edk2-x86_64-code.fd", "edk2-i386-vars.fd"), "q35,accel=kvm"),
        "aarch64" => (("edk2-aarch64-code.fd", "edk2-arm-vars.fd"), "virt,gic-version=host,accel=kvm"),
        // Interrupts by wire (APLIC), handled by QEMU: the KVM of a kernel may lack those by message (IMSIC).
        "riscv64" => (("edk2-riscv-code.fd", "edk2-riscv-vars.fd"), "virt,aia=aplic,accel=kvm,kernel-irqchip=split"),
        _ => bail!("uflosc does not know how to run machines on {arch}"),
    };
    Ok(Platform { firmware, machine })
}

pub(crate) fn read<T: serde::de::DeserializeOwned>(path: &Path) -> Result<T> {
    let text = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_slice(&text).with_context(|| format!("{} cannot be understood", path.display()))
}

/// Writes a file as a whole or not at all. Others may read it at most: what runs a machine must not change what it is
/// started with.
pub(crate) fn write(path: &Path, value: &impl Serialize) -> Result<()> {
    let new = path.with_extension("new");
    let written = fs::write(&new, serde_json::to_vec_pretty(value)?)
        .and_then(|()| fs::set_permissions(&new, fs::Permissions::from_mode(0o640)))
        .and_then(|()| fs::rename(&new, path));
    written.with_context(|| format!("cannot write {}", path.display()))
}

fn qemu_img(arguments: &[&std::ffi::OsStr]) -> Result<String> {
    let output = Command::new("qemu-img").args(arguments).output().context("qemu-img is not installed")?;
    if !output.status.success() {
        bail!("qemu-img: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The size a machine sees its disk with, in bytes.
fn disk_size(disk: &Path) -> Result<u64> {
    let info = qemu_img(&["info".as_ref(), "--output=json".as_ref(), disk.as_ref()])?;
    let info: Value = serde_json::from_str(&info).context("the answer of qemu-img")?;
    info["virtual-size"].as_u64().context("qemu-img does not say the size of the disk")
}

/// Makes a disk as large as it should be. Never smaller: that would cut off data.
fn grow(disk: &Path, gib: u64) -> Result<()> {
    let (is, wanted) = (disk_size(disk)?, gib.checked_mul(1 << 30).context("the disk is too large")?);
    if wanted < is {
        bail!("a disk only grows: it has {} GiB already", is.div_ceil(1 << 30));
    }
    if wanted > is {
        qemu_img(&["resize".as_ref(), "-f".as_ref(), "qcow2".as_ref(), disk.as_ref(), wanted.to_string().as_ref()])?;
    }
    Ok(())
}

/// Something for the machine's own systemd, which takes it from the firmware (systemd.system-credentials(7)). In base64,
/// so that nothing in it is an option for QEMU.
fn credential(name: &str, text: &str) -> String {
    format!("io.systemd.credential.binary:{name}={}", kernoid_codec::base64::STANDARD.encode(text))
}

impl Hypervisor {
    /// Looks whether machines can run here.
    pub fn connect(&self) -> Result<Session> {
        if !Path::new("/dev/kvm").exists() {
            bail!("this computer has no KVM: turn on virtualization in its firmware");
        }
        self.session()
    }

    /// The same without KVM: machines can be made, not started.
    pub fn session(&self) -> Result<Session> {
        let version = qemu_img(&["--version".as_ref()])?;
        let version = version.split_whitespace().nth(2).unwrap_or("?").to_owned();
        Ok(Session { hypervisor: self.clone(), version })
    }

    fn folder(&self, id: &str) -> Result<PathBuf> {
        // An id is made here and never comes from the cloud; it still becomes a path.
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            bail!("{id:?} is not the id of a machine");
        }
        Ok(self.machines.join(id))
    }

    /// The console of a machine, if it has one now. One that runs since before there were any gets it with its next start.
    pub fn console(&self, id: &str) -> Option<PathBuf> {
        self.folder(id).ok()?;
        Some(self.sockets.join(id).join(CONSOLE)).filter(|socket| socket.exists())
    }

    /// The ids of the machines that are here.
    fn ids(&self) -> Result<Vec<String>> {
        let entries = fs::read_dir(&self.machines).with_context(|| format!("no {}", self.machines.display()))?;
        let names = entries.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
        let names = names.collect::<std::io::Result<Vec<_>>>()?;
        Ok(names.into_iter().filter(|id| self.folder(id).is_ok_and(|it| it.join(DEFINITION).exists())).collect())
    }

    /// What a machine is started with.
    pub fn definition(&self, id: &str) -> Result<Definition> {
        read(&self.folder(id)?.join(DEFINITION))
    }

    /// Starts every machine that should run, and before them their networks: for the start of the host. One that fails
    /// does not keep the others.
    pub fn resume(&self) -> Result<()> {
        let ids: Vec<String> = self.ids()?.into_iter().filter(|id| self.machines.join(id).join(ON).exists()).collect();
        let cards = ids.iter().filter_map(|id| self.definition(id).ok()).flat_map(|machine| machine.cards);
        let keys: BTreeSet<String> = cards.map(|card| card.network.key).collect();
        for key in keys {
            if let Err(error) = self.units.serve(&key) {
                eprintln!("the network {key}: {error:#}");
            }
        }
        for id in ids {
            if let Err(error) = self.units.start_soon(&id) {
                eprintln!("{id}: {error:#}");
            }
        }
        Ok(())
    }

    /// Makes the firewall let every machine that runs send with its own addresses only, and from one network into another
    /// what the rules allow. As root.
    pub fn guard(&self) -> Result<()> {
        let mut machines = Vec::new();
        for id in self.ids()? {
            match self.definition(&id) {
                Ok(machine) => machines.push((id, machine.cards, machine.mac)),
                Err(error) => eprintln!("{id}: {error:#}"),
            }
        }
        let rules = self.rules()?;
        let closed = self.closed(rules.as_ref())?;
        network::guard(&machines, &self.networks()?, &closed)?;
        match rules {
            Some(rules) => network::nft(&rules.firewall.text()?),
            None => Ok(()),
        }
    }

    /// The networks that run here and whose machines need rules to reach each other. Before the cloud ever said any
    /// rules, all are open; from then on, only those it says.
    fn closed(&self, rules: Option<&Written>) -> Result<BTreeSet<String>> {
        let Some(rules) = rules else { return Ok(BTreeSet::new()) };
        let keys = self.networks()?.into_iter().map(|network| network.key);
        Ok(keys.filter(|key| !rules.firewall.open.contains(key)).collect())
    }

    /// Makes the bridge of a network. As root. Without the rules it does not run: its machines would get out.
    pub fn bring_up(&self, key: &str) -> Result<()> {
        let rules = self.rules()?;
        if let Some(rules) = &rules {
            network::nft(&rules.firewall.text()?)?;
        }
        network::up(&self.served(key)?, &self.networks()?, &self.closed(rules.as_ref())?)
    }

    /// Makes the cards of a machine, for QEMU as `user`. As root.
    pub fn plug(&self, id: &str, user: &str) -> Result<()> {
        let machine = self.definition(id)?;
        network::plug(id, &machine.cards, &machine.mac, user, &self.closed(self.rules()?.as_ref())?)
    }

    fn network_file(&self, key: &str) -> Result<PathBuf> {
        Ok(self.networks.join(format!("{}.json", network::hex(key)?)))
    }

    /// What a network is run with.
    pub fn served(&self, key: &str) -> Result<Served> {
        let served: Served = read(&self.network_file(key)?)?;
        if served.network.key == key { Ok(served) } else { bail!("{key} is another network") }
    }

    /// Removes the bridge of a network that was given up. One that is only started anew keeps it: a machine may be about
    /// to be put on it. As root.
    pub fn take_down(&self, key: &str) -> Result<()> {
        if self.network_file(key)?.exists() { Ok(()) } else { network::down(key) }
    }

    /// A network with its machines on this host, as the machine `id` that is about to start knows it.
    fn members(&self, network: &Network, id: &str, running: &BTreeSet<String>) -> Result<Served> {
        let mut machines = Vec::new();
        for other in self.ids()? {
            machines.push((other == id, running.contains(&other), self.definition(&other)?));
        }
        // An address the plan gave to somebody else is the newest one's; the others' plans are older.
        machines.sort_by_key(|(this, runs, _)| (!this, !runs));
        let mut members: Vec<Member> = Vec::new();
        for (_, runs, machine) in &machines {
            let Some(at) = machine.cards.iter().position(|card| card.network.key == network.key) else { continue };
            let card = &machine.cards[at];
            if members.iter().any(|member| member.address == card.address || member.name == machine.name) {
                if *runs && members[0].address == card.address {
                    bail!("{} still has the address {}: stop it first", machine.name, card.address);
                }
                continue;
            }
            members.push(Member {
                name: machine.name.clone(),
                address: card.address,
                mac: card.mac.clone(),
                way_out: at == 0,
            });
        }
        Ok(Served {
            network: network.clone(),
            members,
            far: self.far(&network.key)?,
            across: self.across(&network.key)?,
            shut: self.shut(&network.key)?,
        })
    }

    /// The machines of other networks that some in this one may reach.
    fn across(&self, key: &str) -> Result<Vec<Across>> {
        let names = self.rules()?.map(|rules| rules.names).unwrap_or_default();
        Ok(names.into_iter().filter(|across| across.asks == key).collect())
    }

    /// Whether a network lets nothing out of the cloud.
    fn shut(&self, key: &str) -> Result<bool> {
        Ok(self.rules()?.is_some_and(|rules| !rules.firewall.lets_out(key)))
    }

    /// The rules as they are written down; none: the cloud never said any.
    fn rules(&self) -> Result<Option<Written>> {
        Written::read(&self.networks)
    }

    /// Brings the rules to the machines that run now, and to `new` ones: what the cloud said, and which of its machines
    /// are here. If the firewall does not take them, what was in force stays, and it is tried again.
    fn settle(&self, running: &BTreeSet<String>, new: Option<(&Rules, BTreeMap<String, String>)>) -> Result<()> {
        let before = match self.rules() {
            // What cannot be read is replaced.
            Err(_) if new.is_some() => None,
            before => before?,
        };
        let known = before.clone().unwrap_or_default();
        let (orders, machines) = match new {
            Some((orders, machines)) => (orders.clone(), machines),
            None if before.is_none() => return Ok(()),
            None => (known.orders, known.machines),
        };
        let mut here = Vec::new();
        for (id, identity) in &machines {
            // One that is gone, or cannot be read, gets nothing.
            let Ok(Definition { name, cards, .. }) = self.definition(identity) else { continue };
            let runs = running.contains(identity);
            here.push(Known { place: Place::Here, id: id.clone(), name, cards, runs });
        }
        let (firewall, names) = rules::resolve(&orders, &here)?;
        let now = Written { orders, machines, firewall, names };
        now.put(&self.networks, before.as_ref(), || self.units.rules())
    }

    /// The machines in a network that are on other hosts.
    fn far(&self, key: &str) -> Result<Vec<Far>> {
        let mut all = Vec::new();
        for Elsewhere { network, name, address } in
            self.link.orders()?.map(|orders| orders.elsewhere).unwrap_or_default()
        {
            if network::key_of(&network)? == key {
                all.push(Far { name, address });
            }
        }
        Ok(all)
    }

    /// All networks that run here, for the firewall. One that cannot be read is left out: it stays closed.
    pub fn networks(&self) -> Result<Vec<Network>> {
        let mut all = Vec::new();
        for entry in fs::read_dir(&self.networks)? {
            let name = entry?.file_name();
            let key = name.to_str().and_then(|name| name.strip_suffix(".json"));
            all.extend(key.and_then(|key| self.served(key).ok()).map(|served| served.network));
        }
        Ok(all)
    }

    /// Tells the networks that run which of their machines are on other hosts now, whom of other networks they may
    /// reach, and whether they lead outside.
    fn tell_networks(&self) -> Result<()> {
        let _starting = self.starting();
        for key in self.units.served()? {
            let is = self.served(&key)?;
            let (far, across, shut) = (self.far(&key)?, self.across(&key)?, self.shut(&key)?);
            let wanted = Served { far, across, shut, ..is.clone() };
            if is != wanted {
                write(&self.network_file(&key)?, &wanted)?;
                self.units.serve(&key)?;
            }
        }
        Ok(())
    }

    fn starting(&self) -> MutexGuard<'_, BTreeSet<String>> {
        self.starting.lock().expect("the machines that start")
    }

    /// Makes sure the networks of a machine run and know it.
    fn connect_networks(&self, id: &str) -> Result<()> {
        let mut starting = self.starting();
        starting.insert(id.to_owned());
        let running = &self.units.running()? | &*starting;
        // First: its address may have been that of another machine, with rules of its own.
        self.settle(&running, None)?;
        let served = self.units.served()?;
        for card in self.definition(id)?.cards {
            let key = &card.network.key;
            let wanted = self.members(&card.network, id, &running)?;
            if served.contains(key) && self.served(key).is_ok_and(|is| is == wanted) {
                continue;
            }
            network::check_free(&card.network)?;
            write(&self.network_file(key)?, &wanted)?;
            self.units.serve(key).with_context(|| format!("the network {}", card.network.name))?;
        }
        Ok(())
    }

    /// Stops the networks no machine uses any more.
    fn release_networks(&self) -> Result<()> {
        let starting = self.starting();
        let mut unused = self.units.served()?;
        for id in &self.units.running()? | &*starting {
            // One that cannot be read may use any of them.
            for card in self.definition(&id)?.cards {
                unused.remove(&card.network.key);
            }
        }
        for key in unused {
            // Without its file the network is given up, not only started anew: its bridge goes too.
            match fs::remove_file(self.network_file(&key)?) {
                Err(error) if error.kind() != ErrorKind::NotFound => return Err(error.into()),
                _ => self.units.unserve(&key)?,
            }
        }
        Ok(())
    }

    /// What QEMU is started with for a machine. `run` is the folder for its socket.
    pub fn arguments(&self, id: &str, run: &Path) -> Result<Vec<OsString>> {
        let folder = self.folder(id)?;
        let machine = self.definition(id)?;
        let path = |before: &str, path: &Path, after: &str| -> Result<OsString> {
            let path = path.to_str().filter(|path| !path.contains(',')).context("a path QEMU cannot take")?;
            Ok(format!("{before}{path}{after}").into())
        };
        let platform = platform(std::env::consts::ARCH)?;
        let mut all: Vec<OsString> = Vec::new();
        let mut add = |option: &str, value: OsString| all.extend([option.into(), value]);
        // Without `guest=` a name such as `id` is an option.
        add("-name", format!("guest={}", label(&machine.name)?).into());
        add("-machine", platform.machine.into());
        add("-cpu", "host".into());
        add("-smp", machine.cpus.to_string().into());
        add("-m", format!("{}M", machine.memory_mib).into());
        add("-display", "none".into());
        add("-chardev", path("socket,id=console,path=", &run.join(crate::serial::SERIAL), "")?);
        add("-serial", "chardev:console".into());
        let code = self.firmware.join(platform.firmware.0);
        add("-drive", path("if=pflash,unit=0,format=raw,readonly=on,file=", &code, "")?);
        add("-drive", path("if=pflash,unit=1,format=raw,file=", &folder.join(VARIABLES), "")?);
        add("-drive", path("if=none,id=disk,format=qcow2,discard=unmap,file=", &folder.join(DISK), "")?);
        add("-device", "virtio-blk-pci,drive=disk,bootindex=0".into());
        let mut macs: Vec<&str> = machine.cards.iter().map(|card| card.mac.as_str()).collect();
        if macs.is_empty() {
            macs.push(&machine.mac);
        }
        for (at, mac) in macs.into_iter().enumerate() {
            let tap = network::tap(id, at)?;
            add("-netdev", format!("tap,id=net{at},ifname={tap},script=no,downscript=no").into());
            add("-device", format!("virtio-net-pci,netdev=net{at},mac={mac}").into());
        }
        add("-device", "virtio-rng-pci".into());
        add("-smbios", format!("type=11,value={}", credential("system.hostname", label(&machine.name)?)).into());
        if !machine.ssh_keys.is_empty() {
            let keys = machine.ssh_keys.iter().map(|key| format!("{key}\n")).collect::<String>();
            add("-smbios", format!("type=11,value={}", credential("ssh.authorized_keys.root", &keys)).into());
        }
        add("-qmp", path("unix:", &run.join("qmp.sock"), ",server=on,wait=off")?);
        add("-sandbox", "on,obsolete=deny,elevateprivileges=deny,spawn=deny,resourcecontrol=deny".into());
        all.extend(["-nodefaults".into(), "-no-user-config".into()]);
        Ok(all)
    }
}

/// The hypervisor, looked at and ready.
#[derive(Debug)]
pub struct Session {
    hypervisor: Hypervisor,
    version: String,
}

impl Session {
    /// The images for this architecture, by name.
    fn images(&self) -> Result<Vec<(String, Image)>> {
        let folder = &self.hypervisor.images;
        let entries = fs::read_dir(folder).with_context(|| format!("no {}", folder.display()))?;
        let mut images = Vec::new();
        for entry in entries {
            let entry = entry?;
            let image: Image = read(&entry.path().join("image.json"))?;
            if image.arch == std::env::consts::ARCH {
                images.push((entry.file_name().to_string_lossy().into_owned(), image));
            }
        }
        images.sort_by(|a, b| a.0.cmp(&b.0));
        Ok(images)
    }

    fn make(&self, folder: &Path, wanted: &Wanted, source: &Path) -> Result<()> {
        fs::create_dir(folder).context("cannot make the machine's folder")?;
        let disk = folder.join(DISK);
        qemu_img(&["convert".as_ref(), "-O".as_ref(), "qcow2".as_ref(), source.as_ref(), disk.as_ref()])?;
        grow(&disk, wanted.disk_gib)?;
        let variables = folder.join(VARIABLES);
        fs::copy(self.hypervisor.firmware.join(platform(std::env::consts::ARCH)?.firmware.1), &variables)
            .context("the firmware's variables")?;
        // QEMU runs as another user of the same group, and neither qemu-img nor a copy lets the group write.
        for file in [&disk, &variables] {
            fs::set_permissions(file, fs::Permissions::from_mode(0o660))?;
        }
        let machine = Definition {
            name: label(&wanted.name)?.to_owned(),
            image: wanted.recipe.clone(),
            cpus: wanted.cpus,
            memory_mib: wanted.memory_mib,
            mac: network::new_mac(),
            cards: network::cards(&wanted.networks, &[])?,
            ssh_keys: wanted.ssh_keys.clone(),
        };
        write(&folder.join(DEFINITION), &machine)
    }
}

impl Machines for Session {
    fn describe(&self) -> String {
        format!("hypervisor (QEMU {})", self.version)
    }

    fn vms(&self) -> Result<Vec<Vm>> {
        let running = self.hypervisor.units.running()?;
        let vm = |id: String| {
            let machine = self.hypervisor.definition(&id)?;
            let (running, console) = (running.contains(&id), self.hypervisor.console(&id).is_some());
            Ok(Vm { name: machine.name, running, console, identity: id })
        };
        self.hypervisor.ids()?.into_iter().map(vm).collect()
    }

    fn recipes(&self) -> Result<Vec<Recipe>> {
        let images = self.images()?.into_iter().take(HOST_LIST_MAX);
        Ok(images.map(|(id, image)| Recipe { id, system: image.system, built: true }).collect())
    }

    fn create(&self, wanted: &Wanted, say: &dyn Fn(Doing)) -> Result<Vm> {
        // Looked up, never joined to a path: the name comes from the cloud.
        let found = self.images()?.into_iter().find(|(id, _)| *id == wanted.recipe);
        let (name, image) = found.with_context(|| format!("there is no image {} on this host", wanted.recipe))?;
        if image.system != wanted.system {
            bail!("the image {name} makes another system than {}", wanted.system);
        }
        say("copying the image".into());
        let id: String = kernoid_core::random::<16>().iter().map(|byte| format!("{byte:02x}")).collect();
        let folder = self.hypervisor.folder(&id)?;
        // Under a name that is no id, until it is whole.
        let new = self.hypervisor.machines.join(format!("{id}.new"));
        let source = self.hypervisor.images.join(&name).join(DISK);
        let made = self.make(&new, wanted, &source).and_then(|()| Ok(fs::rename(&new, &folder)?));
        if let Err(error) = made {
            let _ = fs::remove_dir_all(&new);
            return Err(error);
        }
        Ok(Vm { name: wanted.name.clone(), identity: id, running: false, console: false })
    }

    fn resize(&self, vm: &Vm, wanted: &Wanted) -> Result<()> {
        let folder = self.hypervisor.folder(&vm.identity)?;
        let before: Definition = read(&folder.join(DEFINITION))?;
        let after = Definition {
            name: label(&wanted.name)?.to_owned(),
            cpus: wanted.cpus,
            memory_mib: wanted.memory_mib,
            ssh_keys: wanted.ssh_keys.clone(),
            cards: network::cards(&wanted.networks, &before.cards)?,
            ..before.clone()
        };
        grow(&folder.join(DISK), wanted.disk_gib)?;
        if after == before { Ok(()) } else { write(&folder.join(DEFINITION), &after) }
    }

    fn start(&self, vm: &Vm) -> Result<()> {
        let folder = self.hypervisor.folder(&vm.identity)?;
        // QEMU, which runs as another user, may write the disk and the firmware's variables, and nothing else.
        fs::set_permissions(&folder, fs::Permissions::from_mode(0o750))?;
        fs::set_permissions(folder.join(DEFINITION), fs::Permissions::from_mode(0o640))?;
        let started =
            self.hypervisor.connect_networks(&vm.identity).and_then(|()| self.hypervisor.units.start(&vm.identity));
        self.hypervisor.starting().remove(&vm.identity);
        if let Err(error) = started {
            let _ = self.hypervisor.release_networks();
            return Err(error);
        }
        // Only now: what does not start once is not tried again at every start of the host.
        fs::write(folder.join(ON), "").context("the machine runs, but would not after a restart of its host")
    }

    fn stop(&self, vm: &Vm) -> Result<()> {
        let on = self.hypervisor.folder(&vm.identity)?.join(ON);
        if on.exists() {
            fs::remove_file(on)?;
        }
        self.hypervisor.units.stop(&vm.identity)?;
        self.hypervisor.release_networks().context("the machine is off, but its network is not")?;
        let starting = self.hypervisor.starting();
        let running = &self.hypervisor.units.running()? | &*starting;
        self.hypervisor.settle(&running, None).context("the machine is off, but not yet out of the rules")
    }

    fn link_key(&self) -> Option<String> {
        self.hypervisor.link.public()
    }

    fn ways(&self) -> Vec<uflosc_protocol::WayProblem> {
        self.hypervisor.link.way_problems()
    }

    fn certificates(&self) -> Vec<uflosc_protocol::Certificate> {
        self.hypervisor.link.certificates()
    }

    fn ports(&self) -> Vec<uflosc_protocol::PortProblem> {
        self.hypervisor.link.port_problems()
    }

    fn zones(&self) -> Vec<String> {
        self.hypervisor.link.zones()
    }

    fn disks(&self) -> Option<PathBuf> {
        Some(self.hypervisor.machines.clone())
    }

    fn takes_secrets(&self) -> bool {
        self.hypervisor.link.takes_secrets()
    }

    fn secrets(&self, keys: &[Secret]) -> Result<()> {
        self.hypervisor.link.keep_secrets(keys)
    }

    fn serials(&self) -> BTreeMap<String, u32> {
        self.hypervisor.link.serials()
    }

    fn copies(&self) -> Option<Vec<uflosc_protocol::CopyState>> {
        Some(self.hypervisor.link.copies())
    }

    fn link(&self, orders: &LinkOrders) -> Result<()> {
        self.hypervisor.link.take_up(orders, &*self.hypervisor.units)?;
        self.hypervisor.tell_networks()
    }

    fn rules(&self, orders: &Rules, machines: BTreeMap<String, String>) -> Result<()> {
        {
            let starting = self.hypervisor.starting();
            let running = &self.hypervisor.units.running()? | &*starting;
            self.hypervisor.settle(&running, Some((orders, machines)))?;
        }
        self.hypervisor.tell_networks()
    }

    fn ruled(&self) -> Option<Rules> {
        self.hypervisor.rules().ok()?.map(|rules| rules.orders)
    }
}

/// A conversation with a running QEMU over its socket (QMP).
#[derive(Debug)]
struct Qmp(BufReader<UnixStream>);

impl Qmp {
    fn open(run: &Path) -> Result<Self> {
        let stream = UnixStream::connect(run.join("qmp.sock"))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut qmp = Qmp(BufReader::new(stream));
        qmp.0.read_line(&mut String::new())?;
        qmp.ask("qmp_capabilities")?;
        Ok(qmp)
    }

    fn ask(&mut self, command: &str) -> Result<Value> {
        self.0.get_mut().write_all(format!("{}\n", json!({ "execute": command })).as_bytes())?;
        loop {
            let mut line = String::new();
            if self.0.read_line(&mut line)? == 0 {
                bail!("QEMU is gone");
            }
            let mut answer: Value = serde_json::from_str(&line)?;
            if let Some(error) = answer.get("error") {
                bail!("QEMU: {}", shorten(&error["desc"].to_string()));
            }
            // What has neither is an event.
            if answer.get("return").is_some() {
                return Ok(answer["return"].take());
            }
        }
    }
}

/// Waits until a machine that was just started runs.
pub fn wait_until_running(run: &Path, within: Duration) -> Result<()> {
    let began = Instant::now();
    loop {
        let status = Qmp::open(run).and_then(|mut qmp| qmp.ask("query-status"));
        match status {
            Ok(status) if status["running"] == true => return share_console(run),
            _ if began.elapsed() < within => std::thread::sleep(Duration::from_millis(100)),
            Ok(status) => bail!("the machine does not run: {}", status["status"]),
            Err(error) => return Err(error.context("the machine does not answer")),
        }
    }
}

/// Lets the group – the agent – open the console. The other socket stays closed: it can do anything with the machine.
fn share_console(run: &Path) -> Result<()> {
    match fs::set_permissions(run.join(CONSOLE), fs::Permissions::from_mode(0o660)) {
        Err(error) if error.kind() != ErrorKind::NotFound => Err(error).context("the console of the machine"),
        _ => Ok(()),
    }
}

/// Presses the power button of a machine until it is off. How long that may take, its unit says.
pub fn power_off(run: &Path) -> Result<()> {
    press_until_off(run, Duration::from_secs(5))
}

/// A machine that is still starting does not hear the button, so it is pressed again and again. One that shuts down
/// already does not mind.
fn press_until_off(run: &Path, every: Duration) -> Result<()> {
    // Nobody there: it is off already.
    let Ok(mut qmp) = Qmp::open(run) else { return Ok(()) };
    qmp.0.get_ref().set_read_timeout(Some(every))?;
    qmp.ask("system_powerdown")?;
    let mut pressed = Instant::now();
    // Answers and events come until QEMU ends.
    let mut line = String::new();
    loop {
        match qmp.0.read_line(&mut line) {
            Ok(0) => break,
            Err(error) if !matches!(error.kind(), ErrorKind::WouldBlock | ErrorKind::TimedOut) => break,
            _ => line.clear(),
        }
        if pressed.elapsed() >= every {
            // Gone in this moment: the next read says so.
            let _ = qmp.0.get_mut().write_all(b"{\"execute\":\"system_powerdown\"}\n");
            pressed = Instant::now();
        }
    }
    Ok(())
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;

    /// Units that only remember.
    #[derive(Debug, Default)]
    pub(crate) struct Remembered(
        Mutex<BTreeSet<String>>,
        Mutex<BTreeSet<String>>,
        Mutex<Vec<bool>>,
        Mutex<Vec<bool>>,
        Mutex<u32>,
        Mutex<Vec<bool>>,
        Mutex<Vec<bool>>,
        Mutex<u32>,
    );

    impl Units for Remembered {
        fn start(&self, id: &str) -> Result<()> {
            self.0.lock().unwrap().insert(id.into());
            Ok(())
        }
        fn start_soon(&self, id: &str) -> Result<()> {
            self.start(id)
        }
        fn stop(&self, id: &str) -> Result<()> {
            self.0.lock().unwrap().remove(id);
            Ok(())
        }
        fn running(&self) -> Result<BTreeSet<String>> {
            Ok(self.0.lock().unwrap().clone())
        }
        fn serve(&self, key: &str) -> Result<()> {
            self.1.lock().unwrap().insert(key.into());
            Ok(())
        }
        fn unserve(&self, key: &str) -> Result<()> {
            self.1.lock().unwrap().remove(key);
            Ok(())
        }
        fn link(&self) -> Result<()> {
            Ok(())
        }
        fn ways(&self, any: bool) -> Result<()> {
            self.2.lock().unwrap().push(any);
            Ok(())
        }
        fn ports(&self, any: bool) -> Result<()> {
            self.5.lock().unwrap().push(any);
            Ok(())
        }
        fn dns(&self, any: bool) -> Result<()> {
            self.3.lock().unwrap().push(any);
            Ok(())
        }
        fn names(&self, any: bool) -> Result<()> {
            self.6.lock().unwrap().push(any);
            Ok(())
        }
        fn certificate(&self) -> Result<()> {
            *self.7.lock().unwrap() += 1;
            Ok(())
        }
        fn rules(&self) -> Result<()> {
            let mut told = self.4.lock().unwrap();
            *told += 1;
            if *told == 2 { bail!("the second time it fails") } else { Ok(()) }
        }
        fn served(&self) -> Result<BTreeSet<String>> {
            Ok(self.1.lock().unwrap().clone())
        }
    }

    fn stage() -> (PathBuf, Hypervisor) {
        let id: String = kernoid_core::random::<8>().iter().map(|byte| format!("{byte:02x}")).collect();
        let folder = std::env::temp_dir().join(format!("uflosc-hv-{id}"));
        let [images, machines, networks, firmware, sockets] =
            ["images", "machines", "networks", "firmware", "sockets"].map(|name| folder.join(name));
        for folder in [&images.join("test.nixos.small"), &machines, &networks, &firmware] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(firmware.join(platform(std::env::consts::ARCH).unwrap().firmware.1), "vars").unwrap();
        let image = Image { system: "nixos".into(), arch: std::env::consts::ARCH.into() };
        write(&images.join("test.nixos.small/image.json"), &image).unwrap();
        let units = Arc::new(Remembered::default());
        let link = Link { orders: networks.clone(), keys: folder.join("keys"), secrets: folder.join("secrets") };
        let starting = Arc::default();
        let hypervisor = Hypervisor { images, machines, networks, link, firmware, sockets, units, starting };
        (folder, hypervisor)
    }

    fn wanted() -> Wanted {
        Wanted {
            id: "1".into(),
            name: "web".into(),
            recipe: "test.nixos.small".into(),
            system: "nixos".into(),
            cpus: 2,
            memory_mib: 1536,
            disk_gib: 2,
            ssh_keys: vec!["ssh-ed25519 AAAA ada,x=y".into()],
            networks: vec![],
            on: true,
            asked: 1,
        }
    }

    #[test]
    fn a_network_knows_its_machines() {
        let (folder, hypervisor) = stage();
        let machine = |id: &str, name: &str, last: u8| {
            let at = uflosc_protocol::Attached {
                id: "n".into(),
                name: "inside".into(),
                cidr: "10.10.0.0/24".into(),
                address: [10, 10, 0, last].into(),
            };
            let machine = Definition {
                name: name.into(),
                image: "x".into(),
                cpus: 1,
                memory_mib: 512,
                mac: network::new_mac(),
                cards: network::cards(&[at], &[]).unwrap(),
                ssh_keys: vec![],
            };
            fs::create_dir_all(hypervisor.machines.join(id)).unwrap();
            write(&hypervisor.machines.join(id).join(DEFINITION), &machine).unwrap();
            machine.cards[0].network.clone()
        };
        let [web, db, old] = ["0123456789ab01", "0123456789ab02", "0123456789ab03"];
        let inside = machine(web, "web", 2);
        machine(db, "db", 3);
        // Stopped, with an address the plan gave to `web` since.
        machine(old, "old", 2);
        let names = |running: &[&str]| {
            let running = running.iter().map(|id| (*id).to_owned()).collect();
            let served = hypervisor.members(&inside, web, &running)?;
            Ok::<_, kernoid_runtime::error::Error>(
                served.members.into_iter().map(|member| member.name).collect::<Vec<_>>(),
            )
        };
        assert_eq!(names(&[db]).unwrap(), ["web", "db"]);
        assert!(names(&[db, old]).unwrap_err().to_string().contains("old still has the address 10.10.0.2"));
        // Machines on other hosts are told to the networks that run, once.
        let elsewhere = |id: &str| Elsewhere { network: id.into(), name: "far".into(), address: [10, 10, 0, 9].into() };
        let orders = LinkOrders {
            address: [10, 201, 0, 2].into(),
            peers: vec![],
            elsewhere: vec![elsewhere("n"), elsewhere("other")],
            ways: vec![],
            redirects: vec![],
            doors: vec![],
            ports: vec![],
            zones: vec![],
            copies: vec![],
            updates: None,
            changing: None,
            watched: vec![],
            tries: vec![],
            announcements: vec![],
            roaming: vec![],
            networks: vec![],
            leaving: None,
            let_out: vec![],
            devices: None,
            designer: None,
        };
        let session = Session { hypervisor: hypervisor.clone(), version: String::new() };
        write(
            &hypervisor.network_file(&inside.key).unwrap(),
            &Served { network: inside.clone(), members: vec![], far: vec![], across: vec![], shut: false },
        )
        .unwrap();
        hypervisor.units.serve(&inside.key).unwrap();
        session.link(&orders).unwrap();
        assert_eq!(hypervisor.served(&inside.key).unwrap().far.len(), 1);
        assert_eq!(hypervisor.networks().unwrap(), std::slice::from_ref(&inside));
        assert!(!hypervisor.link.take_up(&orders, &*hypervisor.units).unwrap(), "nothing new");
        // Web addresses are taken up when they change, and only then.
        let way = uflosc_protocol::Way { name: "a.example.org".into(), address: [10, 10, 0, 2].into(), port: 80 };
        let door = uflosc_protocol::Door { from: orders.address, to: way.address, port: 80 };
        let told = Arc::new(Remembered::default());
        let with = LinkOrders { ways: vec![way], ..orders.clone() };
        let zone = uflosc_protocol::Zone {
            name: "example.org".into(),
            address: orders.address,
            ipv6: None,
            records: vec![],
            signed: vec![],
            transfers: vec![],
        };
        let zoned = LinkOrders { doors: vec![door], zones: vec![zone], ..with.clone() };
        for orders in [&with, &zoned, &orders] {
            assert!(hypervisor.link.take_up(orders, &*told).unwrap());
        }
        assert_eq!(*told.2.lock().unwrap(), [true, false]);
        assert_eq!(*told.3.lock().unwrap(), [true, false]);
        // The ports as well.
        let port =
            |outside| uflosc_protocol::Port { outside, address: [10, 10, 0, 2].into(), inside: 22, proxy: false };
        let [one, both] = [vec![port(2222)], vec![port(2222), port(2223)]];
        for ports in [one, both, vec![]] {
            assert!(hypervisor.link.take_up(&LinkOrders { ports, ..orders.clone() }, &*told).unwrap());
        }
        assert_eq!(*told.5.lock().unwrap(), [true, true, false]);
        assert_eq!(told.2.lock().unwrap().len(), 2);
        // So are the names for devices, and the designer with its certificate.
        let zone = |serial: &str| uflosc_protocol::Zone {
            name: "example.org".into(),
            address: orders.address,
            ipv6: None,
            records: vec![uflosc_protocol::Record { name: serial.into(), address: [10, 10, 0, 2].into() }],
            signed: vec![],
            transfers: vec![],
        };
        let devices =
            |serial: &str| Some(uflosc_protocol::Devices { names: uflosc_core::VPN_NAMES, zone: zone(serial) });
        for devices in [devices("a.example.org"), devices("b.example.org"), None] {
            assert!(hypervisor.link.take_up(&LinkOrders { devices, ..orders.clone() }, &*told).unwrap());
        }
        assert_eq!(*told.6.lock().unwrap(), [true, true, false]);
        let designer = uflosc_protocol::Designer {
            name: "cloud.example.org".into(),
            address: uflosc_core::VPN_DESIGNER,
            to: ([127, 0, 0, 1], 18110).into(),
        };
        for designer in [Some(designer), None] {
            assert!(hypervisor.link.take_up(&LinkOrders { designer, ..orders.clone() }, &*told).unwrap());
        }
        assert_eq!((&told.2.lock().unwrap()[2..], *told.7.lock().unwrap()), (&[true, false][..], 1));
        // A network runs as long as a machine in it.
        hypervisor.units.serve(&inside.key).unwrap();
        let file = hypervisor.network_file(&inside.key).unwrap();
        fs::write(&file, "{}").unwrap();
        hypervisor.units.start(db).unwrap();
        hypervisor.release_networks().unwrap();
        assert!(hypervisor.units.served().unwrap().len() == 1 && file.exists());
        hypervisor.units.stop(db).unwrap();
        hypervisor.release_networks().unwrap();
        assert!(hypervisor.units.served().unwrap().is_empty() && !file.exists());
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn rules_follow_the_machines_that_run() {
        let (folder, hypervisor) = stage();
        let [web, db] = ["0123456789ab01", "0123456789ab02"];
        let machine = |id: &str, name: &str, network: &str, third: u8, last: u8| {
            let at = uflosc_protocol::Attached {
                id: network.into(),
                name: network.into(),
                cidr: format!("10.10.{third}.0/24"),
                address: [10, 10, third, last].into(),
            };
            let machine = Definition {
                name: name.into(),
                image: "x".into(),
                cpus: 1,
                memory_mib: 512,
                mac: network::new_mac(),
                cards: network::cards(&[at], &[]).unwrap(),
                ssh_keys: vec![],
            };
            fs::create_dir_all(hypervisor.machines.join(id)).unwrap();
            write(&hypervisor.machines.join(id).join(DEFINITION), &machine).unwrap();
            machine.cards[0].network.clone()
        };
        let front = machine(web, "web", "front", 0, 2);
        machine(db, "db", "back", 1, 3);
        let session = Session { hypervisor: hypervisor.clone(), version: String::new() };
        assert!(session.ruled().is_none(), "the cloud said nothing yet");
        let side = |id: &str| uflosc_protocol::Side::Machine { id: id.into() };
        let services = vec![uflosc_protocol::Service::Ping];
        let allowed = uflosc_protocol::Allowed { from: side("w"), to: side("d"), services };
        let open = vec!["front".to_owned(), "back".to_owned()];
        let orders = Rules { open: open.clone(), allowed: vec![allowed], ..Rules::default() };
        let here = || BTreeMap::from([("w".to_owned(), web.to_owned()), ("d".to_owned(), db.to_owned())]);
        let allowed = || hypervisor.rules().unwrap().unwrap().firewall.allowed;

        // The network of `web` runs, and hears the name of the other even while that is off.
        let served = Served { network: front.clone(), members: vec![], far: vec![], across: vec![], shut: false };
        write(&hypervisor.network_file(&front.key).unwrap(), &served).unwrap();
        hypervisor.units.serve(&front.key).unwrap();
        hypervisor.units.start(web).unwrap();
        session.rules(&orders, here()).unwrap();
        assert_eq!(session.ruled().unwrap(), orders);
        assert!(allowed().is_empty());
        assert_eq!(hypervisor.served(&front.key).unwrap().across[0].name, "db");

        // The firewall does not take it (the second time): what was in force stays, and it is tried again.
        hypervisor.units.start(db).unwrap();
        assert!(session.rules(&orders, here()).is_err() && allowed().is_empty());
        session.rules(&orders, here()).unwrap();
        assert_eq!(allowed().len(), 1);
        // Off, its address is nobody's.
        session.stop(&Vm { name: "db".into(), identity: db.into(), running: true, console: false }).unwrap();
        assert!(allowed().is_empty());
        // Taken back, the name goes too.
        session.rules(&Rules { open, ..Rules::default() }, here()).unwrap();
        assert!(session.ruled().unwrap().allowed.is_empty());
        assert!(hypervisor.served(&front.key).unwrap().across.is_empty());
        // What the cloud does not call open is closed.
        let closed = || hypervisor.closed(hypervisor.rules().unwrap().as_ref()).unwrap();
        assert!(closed().is_empty() && hypervisor.closed(None).unwrap().is_empty());
        // One the cloud does not let out asks nobody outside for names.
        let nothing = Rules { outside: Some(uflosc_protocol::Outside::default()), ..Rules::default() };
        session.rules(&nothing, here()).unwrap();
        assert!(hypervisor.served(&front.key).unwrap().shut);
        assert_eq!(closed(), BTreeSet::from([front.key]));
        let blind = Hypervisor { networks: folder.join("nowhere"), ..hypervisor.clone() };
        assert!(blind.rules().is_err(), "not seeing the rules is not the same as having none");
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn every_architecture_has_its_board() {
        for (arch, board) in [("x86_64", "q35,"), ("aarch64", "virt,"), ("riscv64", "virt,")] {
            let platform = platform(arch).unwrap();
            assert!(platform.machine.starts_with(board) && platform.machine.contains("accel=kvm"), "{arch}");
            assert!(platform.firmware.0.ends_with("-code.fd") && platform.firmware.1.ends_with("-vars.fd"), "{arch}");
        }
        assert!(platform("s390x").is_err());
    }

    #[test]
    fn a_credential_is_base64() {
        // printf 'a,b?>~\\n' | base64
        assert_eq!(credential("x", "a,b?>~\n"), "io.systemd.credential.binary:x=YSxiPz5+Cg==");
    }

    #[test]
    fn only_ids_become_paths() {
        let (folder, hypervisor) = stage();
        for bad in ["", "..", "a/b", "0a.new"] {
            assert!(hypervisor.folder(bad).is_err(), "{bad}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn no_name_of_a_machine_is_an_option_of_qemu() {
        let (folder, hypervisor) = stage();
        let id = "0123456789abcdef";
        fs::create_dir(hypervisor.machines.join(id)).unwrap();
        for name in ["id", "guest", "process", "debug-threads", "web"] {
            let definition = Definition {
                name: name.into(),
                image: "test.nixos.small".into(),
                cpus: 1,
                memory_mib: 512,
                mac: "02:00:00:00:00:01".into(),
                cards: vec![],
                ssh_keys: vec![],
            };
            write(&hypervisor.machines.join(id).join(DEFINITION), &definition).unwrap();
            let arguments = hypervisor.arguments(id, Path::new("/run/x")).unwrap();
            let named = arguments.iter().position(|argument| argument == "-name").unwrap();
            assert_eq!(arguments[named + 1], format!("guest={name}").as_str());
        }
        fs::remove_dir_all(folder).unwrap();
    }

    /// Needs qemu-img; where it is missing, the test in NixOS (`nix/test.nix`) covers it.
    #[test]
    fn a_machine_is_made_started_and_resumed() {
        let _alone = crate::PROGRAMS.write().unwrap_or_else(std::sync::PoisonError::into_inner);
        if Command::new("qemu-img").arg("--version").output().is_err() {
            eprintln!("skipped: no qemu-img");
            return;
        }
        let (folder, hypervisor) = stage();
        let source = hypervisor.images.join("test.nixos.small").join(DISK);
        let create = ["create", "-q", "-f", "qcow2"].map(std::ffi::OsStr::new);
        qemu_img(&[&create[..], &[source.as_ref(), "1G".as_ref()]].concat()).unwrap();
        let session = hypervisor.session().unwrap();
        assert_eq!(session.recipes().unwrap()[0].id, "test.nixos.small");

        let error = session.create(&Wanted { recipe: "../machines".into(), ..wanted() }, &|_| ()).unwrap_err();
        assert!(error.to_string().contains("no image"), "{error}");
        assert!(session.create(&Wanted { name: "a,b".into(), ..wanted() }, &|_| ()).is_err());
        assert_eq!(fs::read_dir(&hypervisor.machines).unwrap().count(), 0, "nothing half made stays");

        let vm = session.create(&wanted(), &|_| ()).unwrap();
        assert_eq!(session.vms().unwrap(), std::slice::from_ref(&vm));
        let disk = hypervisor.machines.join(&vm.identity).join(DISK);
        assert_eq!(disk_size(&disk).unwrap(), 2 << 30);
        assert!(session.resize(&vm, &Wanted { disk_gib: 1, ..wanted() }).unwrap_err().to_string().contains("grows"));
        session.resize(&vm, &Wanted { disk_gib: 3, cpus: 4, ..wanted() }).unwrap();
        assert_eq!(disk_size(&disk).unwrap(), 3 << 30);
        let arguments = hypervisor.arguments(&vm.identity, Path::new("/run/x")).unwrap();
        let line = arguments.join(" ".as_ref()).into_string().unwrap();
        assert!(line.contains("-smp 4 -m 1536M") && line.contains("accel=kvm"), "{line}");
        // What is between decides what is written down, and QEMU writes nothing down itself.
        assert!(
            line.contains("path=/run/x/serial.sock -serial chardev:console") && !line.contains("logfile"),
            "{line}"
        );

        // On, it comes back with the host; off, it does not.
        session.start(&vm).unwrap();
        assert!(session.vms().unwrap()[0].running);
        // One that was started before there were consoles has none.
        assert!(!session.vms().unwrap()[0].console);
        let socket = hypervisor.sockets.join(&vm.identity).join(CONSOLE);
        fs::create_dir_all(socket.parent().unwrap()).unwrap();
        fs::write(&socket, "").unwrap();
        assert!(session.vms().unwrap()[0].console);
        assert_eq!(hypervisor.console(&vm.identity), Some(socket));
        assert_eq!(hypervisor.console(&format!("../sockets/{}", vm.identity)), None);
        hypervisor.units.stop(&vm.identity).unwrap();
        hypervisor.resume().unwrap();
        assert!(session.vms().unwrap()[0].running);
        session.stop(&vm).unwrap();
        hypervisor.resume().unwrap();
        assert!(!session.vms().unwrap()[0].running);
        fs::remove_dir_all(folder).unwrap();
    }

    #[test]
    fn a_machine_is_asked_to_shut_down() {
        let folder = Path::new("/tmp").join(format!("uf-{}", kernoid_core::base64url(&kernoid_core::random::<9>())));
        fs::create_dir_all(&folder).unwrap();
        assert!(power_off(&folder).is_ok(), "nobody there: it is off");
        assert!(wait_until_running(&folder, Duration::ZERO).is_err());
        let listener = std::os::unix::net::UnixListener::bind(folder.join("qmp.sock")).unwrap();
        let qemu = std::thread::spawn(move || {
            let mut heard = Vec::new();
            // The second time the button is heard at the second press only.
            for (asked, stream) in [2, 3].into_iter().zip(listener.incoming()) {
                let mut stream = stream.unwrap();
                stream.write_all(b"{\"QMP\":{}}\n").unwrap();
                for line in BufReader::new(stream.try_clone().unwrap()).lines().take(asked) {
                    heard.push(serde_json::from_str::<Value>(&line.unwrap()).unwrap()["execute"].clone());
                    stream.write_all(b"{\"event\":\"X\"}\n{\"return\":{\"running\":true}}\n").unwrap();
                }
            }
            heard
        });
        wait_until_running(&folder, Duration::from_secs(5)).unwrap();
        press_until_off(&folder, Duration::from_millis(50)).unwrap();
        assert_eq!(
            qemu.join().unwrap(),
            ["qmp_capabilities", "query-status", "qmp_capabilities", "system_powerdown", "system_powerdown"]
        );
        fs::remove_dir_all(folder).unwrap();
    }
}
