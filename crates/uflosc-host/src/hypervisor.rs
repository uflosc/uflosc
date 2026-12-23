// SPDX-License-Identifier: AGPL-3.0-or-later
//! uflosc as the hypervisor: machines with QEMU and KVM, without omaflake. Every machine is a folder with its disk, its
//! firmware's settings and `machine.json`, and runs as a process of its own ([`crate::units`]), so it goes on when the
//! agent is replaced. A machine is made as a whole copy of an image: it does not need the image afterwards.

use std::{
    ffi::OsString,
    fs,
    io::{BufRead, BufReader, ErrorKind, Write},
    os::unix::{fs::PermissionsExt, net::UnixStream},
    path::{Path, PathBuf},
    process::Command,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::{Context, bail};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use uflosc_protocol::{HOST_LIST_MAX, Recipe, Wanted};

use crate::{
    book::{Doing, shorten},
    driver::{Machines, Vm},
    units::Units,
};

/// Where things are on a host that is a hypervisor.
#[derive(Debug, Clone)]
pub struct Hypervisor {
    /// The images machines are made from, a folder each: `image.json` and `disk.qcow2`.
    pub images: PathBuf,
    /// The machines, a folder each.
    pub machines: PathBuf,
    /// QEMU's firmware for UEFI, as QEMU itself brings it: `share/qemu`.
    pub firmware: PathBuf,
    /// What runs them.
    pub units: Arc<dyn Units>,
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
    /// The address of its network card.
    pub mac: String,
    /// The SSH public keys it is given at its first start.
    pub ssh_keys: Vec<String>,
}

const DEFINITION: &str = "machine.json";
const DISK: &str = "disk.qcow2";
const VARIABLES: &str = "firmware.fd";
/// There while uflosc wants the machine to run: after a restart of the host it is started again.
const ON: &str = "on";

/// QEMU's names for the firmware of this architecture: the code, and the empty variables.
const FIRMWARE: (&str, &str) = if cfg!(target_arch = "aarch64") {
    ("edk2-aarch64-code.fd", "edk2-arm-vars.fd")
} else {
    ("edk2-x86_64-code.fd", "edk2-i386-vars.fd")
};

fn read<T: serde::de::DeserializeOwned>(path: &Path) -> anyhow::Result<T> {
    let text = fs::read(path).with_context(|| format!("cannot read {}", path.display()))?;
    serde_json::from_slice(&text).with_context(|| format!("{} cannot be understood", path.display()))
}

/// Writes a file as a whole or not at all.
fn write(path: &Path, value: &impl Serialize) -> anyhow::Result<()> {
    let new = path.with_extension("new");
    let written = fs::write(&new, serde_json::to_vec_pretty(value)?).and_then(|()| fs::rename(&new, path));
    written.with_context(|| format!("cannot write {}", path.display()))
}

fn qemu_img(arguments: &[&std::ffi::OsStr]) -> anyhow::Result<String> {
    let output = Command::new("qemu-img").args(arguments).output().context("qemu-img is not installed")?;
    if !output.status.success() {
        bail!("qemu-img: {}", String::from_utf8_lossy(&output.stderr).trim());
    }
    Ok(String::from_utf8_lossy(&output.stdout).into_owned())
}

/// The size a machine sees its disk with, in bytes.
fn disk_size(disk: &Path) -> anyhow::Result<u64> {
    let info = qemu_img(&["info".as_ref(), "--output=json".as_ref(), disk.as_ref()])?;
    let info: Value = serde_json::from_str(&info).context("the answer of qemu-img")?;
    info["virtual-size"].as_u64().context("qemu-img does not say the size of the disk")
}

/// Makes a disk as large as it should be. Never smaller: that would cut off data.
fn grow(disk: &Path, gib: u64) -> anyhow::Result<()> {
    let (is, wanted) = (disk_size(disk)?, gib.checked_mul(1 << 30).context("the disk is too large")?);
    if wanted < is {
        bail!("a disk only grows: it has {} GiB already", is.div_ceil(1 << 30));
    }
    if wanted > is {
        qemu_img(&["resize".as_ref(), "-f".as_ref(), "qcow2".as_ref(), disk.as_ref(), wanted.to_string().as_ref()])?;
    }
    Ok(())
}

/// A name goes to QEMU, where a comma begins another option: only what a label of DNS may have.
fn label(name: &str) -> anyhow::Result<&str> {
    let fits = !name.is_empty() && name.len() <= 63 && name.chars().all(|c| c.is_ascii_alphanumeric() || c == '-');
    if fits { Ok(name) } else { bail!("{name:?} is not a name for a machine") }
}

/// Lines for the machine's own systemd, which takes them from the firmware (systemd.system-credentials(7)). In base64, so
/// that nothing in them is an option for QEMU.
fn credential(name: &str, lines: &[String]) -> String {
    let text = lines.iter().map(|line| format!("{line}\n")).collect::<String>();
    let mut code = kernoid_base::base64url(text.as_bytes()).replace('-', "+").replace('_', "/");
    code.push_str(&"=".repeat((4 - code.len() % 4) % 4));
    format!("io.systemd.credential.binary:{name}={code}")
}

/// The card of the machine on the host's network. The unit makes it; fifteen characters are the most a name may have.
pub fn tap(id: &str) -> String {
    format!("vm-{}", id.get(..12).unwrap_or(id))
}

impl Hypervisor {
    /// Looks whether machines can run here.
    pub fn connect(&self) -> anyhow::Result<Session> {
        if !Path::new("/dev/kvm").exists() {
            bail!("this computer has no KVM: turn on virtualization in its firmware");
        }
        self.session()
    }

    /// The same without KVM: machines can be made, not started.
    pub fn session(&self) -> anyhow::Result<Session> {
        let version = qemu_img(&["--version".as_ref()])?;
        let version = version.split_whitespace().nth(2).unwrap_or("?").to_owned();
        Ok(Session { hypervisor: self.clone(), version })
    }

    fn folder(&self, id: &str) -> anyhow::Result<PathBuf> {
        // An id is made here and never comes from the cloud; it still becomes a path.
        if id.is_empty() || !id.bytes().all(|byte| byte.is_ascii_hexdigit()) {
            bail!("{id:?} is not the id of a machine");
        }
        Ok(self.machines.join(id))
    }

    /// The ids of the machines that are here.
    fn ids(&self) -> anyhow::Result<Vec<String>> {
        let entries = fs::read_dir(&self.machines).with_context(|| format!("no {}", self.machines.display()))?;
        let names = entries.map(|entry| Ok(entry?.file_name().to_string_lossy().into_owned()));
        let names = names.collect::<std::io::Result<Vec<_>>>()?;
        Ok(names.into_iter().filter(|id| self.folder(id).is_ok_and(|it| it.join(DEFINITION).exists())).collect())
    }

    /// Starts every machine that should run: for the start of the host. One that fails does not keep the others.
    pub fn resume(&self) -> anyhow::Result<()> {
        for id in self.ids()? {
            if self.machines.join(&id).join(ON).exists()
                && let Err(error) = self.units.start_soon(&id)
            {
                eprintln!("{id}: {error:#}");
            }
        }
        Ok(())
    }

    /// What QEMU is started with for a machine. `run` is the folder for its socket.
    pub fn arguments(&self, id: &str, run: &Path) -> anyhow::Result<Vec<OsString>> {
        let folder = self.folder(id)?;
        let machine: Definition = read(&folder.join(DEFINITION))?;
        let path = |before: &str, path: &Path, after: &str| -> anyhow::Result<OsString> {
            let path = path.to_str().filter(|path| !path.contains(',')).context("a path QEMU cannot take")?;
            Ok(format!("{before}{path}{after}").into())
        };
        let board = if cfg!(target_arch = "aarch64") { "virt,gic-version=host" } else { "q35" };
        let mut all: Vec<OsString> = Vec::new();
        let mut add = |option: &str, value: OsString| all.extend([option.into(), value]);
        add("-name", label(&machine.name)?.into());
        add("-machine", format!("{board},accel=kvm").into());
        add("-cpu", "host".into());
        add("-smp", machine.cpus.to_string().into());
        add("-m", format!("{}M", machine.memory_mib).into());
        add("-display", "none".into());
        // The console goes to the journal of the host, where the machine's unit writes.
        add("-serial", "stdio".into());
        let code = self.firmware.join(FIRMWARE.0);
        add("-drive", path("if=pflash,unit=0,format=raw,readonly=on,file=", &code, "")?);
        add("-drive", path("if=pflash,unit=1,format=raw,file=", &folder.join(VARIABLES), "")?);
        add("-drive", path("if=none,id=disk,format=qcow2,discard=unmap,file=", &folder.join(DISK), "")?);
        add("-device", "virtio-blk-pci,drive=disk,bootindex=0".into());
        add("-netdev", format!("tap,id=net,ifname={},script=no,downscript=no", tap(id)).into());
        add("-device", format!("virtio-net-pci,netdev=net,mac={}", machine.mac).into());
        add("-device", "virtio-rng-pci".into());
        if !machine.ssh_keys.is_empty() {
            add(
                "-smbios",
                format!("type=11,value={}", credential("ssh.authorized_keys.root", &machine.ssh_keys)).into(),
            );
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
    fn images(&self) -> anyhow::Result<Vec<(String, Image)>> {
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

    fn make(&self, folder: &Path, wanted: &Wanted, source: &Path) -> anyhow::Result<()> {
        fs::create_dir(folder).context("cannot make the machine's folder")?;
        let disk = folder.join(DISK);
        qemu_img(&["convert".as_ref(), "-O".as_ref(), "qcow2".as_ref(), source.as_ref(), disk.as_ref()])?;
        grow(&disk, wanted.disk_gib)?;
        let variables = folder.join(VARIABLES);
        fs::copy(self.hypervisor.firmware.join(FIRMWARE.1), &variables).context("the firmware's variables")?;
        // QEMU runs as another user of the same group, and neither qemu-img nor a copy lets the group write.
        for file in [&disk, &variables] {
            fs::set_permissions(file, fs::Permissions::from_mode(0o660))?;
        }
        // Locally administered, and random like the id.
        let random = kernoid_base::random::<5>().map(|byte| format!("{byte:02x}"));
        let machine = Definition {
            name: label(&wanted.name)?.to_owned(),
            image: wanted.recipe.clone(),
            cpus: wanted.cpus,
            memory_mib: wanted.memory_mib,
            mac: format!("02:{}", random.join(":")),
            ssh_keys: wanted.ssh_keys.clone(),
        };
        write(&folder.join(DEFINITION), &machine)
    }
}

impl Machines for Session {
    fn describe(&self) -> String {
        format!("hypervisor (QEMU {})", self.version)
    }

    fn vms(&self) -> anyhow::Result<Vec<Vm>> {
        let running = self.hypervisor.units.running()?;
        let vm = |id: String| {
            let machine: Definition = read(&self.hypervisor.folder(&id)?.join(DEFINITION))?;
            Ok(Vm { name: machine.name, running: running.contains(&id), identity: id })
        };
        self.hypervisor.ids()?.into_iter().map(vm).collect()
    }

    fn recipes(&self) -> anyhow::Result<Vec<Recipe>> {
        let images = self.images()?.into_iter().take(HOST_LIST_MAX);
        Ok(images.map(|(id, image)| Recipe { id, system: image.system, built: true }).collect())
    }

    fn create(&self, wanted: &Wanted, say: &dyn Fn(Doing)) -> anyhow::Result<Vm> {
        // Looked up, never joined to a path: the name comes from the cloud.
        let found = self.images()?.into_iter().find(|(id, _)| *id == wanted.recipe);
        let (name, image) = found.with_context(|| format!("there is no image {} on this host", wanted.recipe))?;
        if image.system != wanted.system {
            bail!("the image {name} makes another system than {}", wanted.system);
        }
        say("copying the image".into());
        let id: String = kernoid_base::random::<16>().iter().map(|byte| format!("{byte:02x}")).collect();
        let folder = self.hypervisor.folder(&id)?;
        // Under a name that is no id, until it is whole.
        let new = self.hypervisor.machines.join(format!("{id}.new"));
        let source = self.hypervisor.images.join(&name).join(DISK);
        let made = self.make(&new, wanted, &source).and_then(|()| Ok(fs::rename(&new, &folder)?));
        if let Err(error) = made {
            let _ = fs::remove_dir_all(&new);
            return Err(error);
        }
        Ok(Vm { name: wanted.name.clone(), identity: id, running: false })
    }

    fn resize(&self, vm: &Vm, wanted: &Wanted) -> anyhow::Result<()> {
        let folder = self.hypervisor.folder(&vm.identity)?;
        let before: Definition = read(&folder.join(DEFINITION))?;
        let after = Definition {
            name: label(&wanted.name)?.to_owned(),
            cpus: wanted.cpus,
            memory_mib: wanted.memory_mib,
            ssh_keys: wanted.ssh_keys.clone(),
            ..before.clone()
        };
        grow(&folder.join(DISK), wanted.disk_gib)?;
        if after == before { Ok(()) } else { write(&folder.join(DEFINITION), &after) }
    }

    fn start(&self, vm: &Vm) -> anyhow::Result<()> {
        let folder = self.hypervisor.folder(&vm.identity)?;
        self.hypervisor.units.start(&vm.identity)?;
        // Only now: what does not start once is not tried again at every start of the host.
        fs::write(folder.join(ON), "").context("the machine runs, but would not after a restart of its host")
    }

    fn stop(&self, vm: &Vm) -> anyhow::Result<()> {
        let on = self.hypervisor.folder(&vm.identity)?.join(ON);
        if on.exists() {
            fs::remove_file(on)?;
        }
        self.hypervisor.units.stop(&vm.identity)
    }
}

/// A conversation with a running QEMU over its socket (QMP).
#[derive(Debug)]
struct Qmp(BufReader<UnixStream>);

impl Qmp {
    fn open(run: &Path) -> anyhow::Result<Self> {
        let stream = UnixStream::connect(run.join("qmp.sock"))?;
        stream.set_read_timeout(Some(Duration::from_secs(5)))?;
        let mut qmp = Qmp(BufReader::new(stream));
        qmp.0.read_line(&mut String::new())?;
        qmp.ask("qmp_capabilities")?;
        Ok(qmp)
    }

    fn ask(&mut self, command: &str) -> anyhow::Result<Value> {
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
pub fn wait_until_running(run: &Path, within: Duration) -> anyhow::Result<()> {
    let began = Instant::now();
    loop {
        let status = Qmp::open(run).and_then(|mut qmp| qmp.ask("query-status"));
        match status {
            Ok(status) if status["running"] == true => return Ok(()),
            _ if began.elapsed() < within => std::thread::sleep(Duration::from_millis(100)),
            Ok(status) => bail!("the machine does not run: {}", status["status"]),
            Err(error) => return Err(error.context("the machine does not answer")),
        }
    }
}

/// Presses the power button of a machine until it is off. How long that may take, its unit says.
pub fn power_off(run: &Path) -> anyhow::Result<()> {
    press_until_off(run, Duration::from_secs(5))
}

/// A machine that is still starting does not hear the button, so it is pressed again and again. One that shuts down
/// already does not mind.
fn press_until_off(run: &Path, every: Duration) -> anyhow::Result<()> {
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
mod tests {
    use std::{collections::BTreeSet, sync::Mutex};

    use super::*;

    /// Units that only remember.
    #[derive(Debug, Default)]
    struct Remembered(Mutex<BTreeSet<String>>);

    impl Units for Remembered {
        fn start(&self, id: &str) -> anyhow::Result<()> {
            self.0.lock().unwrap().insert(id.into());
            Ok(())
        }
        fn start_soon(&self, id: &str) -> anyhow::Result<()> {
            self.start(id)
        }
        fn stop(&self, id: &str) -> anyhow::Result<()> {
            self.0.lock().unwrap().remove(id);
            Ok(())
        }
        fn running(&self) -> anyhow::Result<BTreeSet<String>> {
            Ok(self.0.lock().unwrap().clone())
        }
    }

    fn stage() -> (PathBuf, Hypervisor) {
        let id: String = kernoid_base::random::<8>().iter().map(|byte| format!("{byte:02x}")).collect();
        let folder = std::env::temp_dir().join(format!("uflosc-hv-{id}"));
        let (images, machines, firmware) = (folder.join("images"), folder.join("machines"), folder.join("firmware"));
        for folder in [&images.join("test.nixos.small"), &machines, &firmware] {
            fs::create_dir_all(folder).unwrap();
        }
        fs::write(firmware.join(FIRMWARE.1), "vars").unwrap();
        let image = Image { system: "nixos".into(), arch: std::env::consts::ARCH.into() };
        write(&images.join("test.nixos.small/image.json"), &image).unwrap();
        let hypervisor = Hypervisor { images, machines, firmware, units: Arc::new(Remembered::default()) };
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
            on: true,
            asked: 1,
        }
    }

    #[test]
    fn a_name_cannot_carry_options() {
        assert_eq!(label("web-1").unwrap(), "web-1");
        for bad in ["", "web,readonly=on", "a b", "../x", &"a".repeat(64)] {
            assert!(label(bad).is_err(), "{bad}");
        }
        // printf 'a,b?>~\\n' | base64
        assert_eq!(credential("x", &["a,b?>~".into()]), "io.systemd.credential.binary:x=YSxiPz5+Cg==");
        assert_eq!(tap("0123456789abcdef0123").len(), 15);
    }

    #[test]
    fn only_ids_become_paths() {
        let (folder, hypervisor) = stage();
        for bad in ["", "..", "a/b", "0a.new"] {
            assert!(hypervisor.folder(bad).is_err(), "{bad}");
        }
        fs::remove_dir_all(folder).unwrap();
    }

    /// Needs qemu-img; where it is missing, the test in NixOS (`nix/test.nix`) covers it.
    #[test]
    fn a_machine_is_made_started_and_resumed() {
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

        // On, it comes back with the host; off, it does not.
        session.start(&vm).unwrap();
        assert!(session.vms().unwrap()[0].running);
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
        let folder = Path::new("/tmp").join(format!("uf-{}", kernoid_base::base64url(&kernoid_base::random::<9>())));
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
