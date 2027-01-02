// SPDX-License-Identifier: AGPL-3.0-or-later
//! The agent of uflosc on a host: makes, starts and stops the virtual machines the cloud wants there – with omaflake, or
//! as the hypervisor itself. It asks, it never listens; it touches only machines it made; and it never deletes one. With
//! omaflake it runs as the user omaflake belongs to, on a hypervisor as a user of its own.

use std::{
    io::Read,
    os::unix::process::CommandExt,
    path::{Path, PathBuf},
    sync::Arc,
    time::Duration,
};

use kernoid_runtime::{
    bail, cli,
    error::{Context, Result},
};

use uflosc_agent::facts;
use uflosc_host::{
    Host, copies, designer, dns,
    driver::Driver,
    hypervisor::{self, Hypervisor},
    link::{Gateway, Link},
    network,
    omaflake::Omaflake,
    ports, resolver, serial,
    units::{self, Systemd},
    ways, whereabouts,
};

/// The licences of what others made and is in the program (`scripts/licenses.py`).
const LICENSES: &str = include_str!("../licenses.txt");

kernoid_runtime::commands! {
    /// Runs the virtual machines of a uflosc cloud on this computer.
    struct Cli {
        /// Where the agent keeps its key and its list of machines [default: ~/.local/state/uflosc-host].
        #[arg(long, global)]
        state: Option<PathBuf>,
        #[arg(command)]
        command: Command,
    }
}

kernoid_runtime::commands! {
    /// Where a hypervisor has its things. The NixOS module sets them.
    struct Places {
        /// The images machines are made from.
        #[arg(long, env = "UFLOSC_IMAGES", default = "/etc/uflosc/images")]
        images: PathBuf,
        /// The machines.
        #[arg(long, env = "UFLOSC_MACHINES", default = "/var/lib/uflosc-machines")]
        machines: PathBuf,
        /// The networks that run.
        #[arg(long, env = "UFLOSC_NETWORKS", default = "/var/lib/uflosc-networks")]
        networks: PathBuf,
        /// The keys of the link to other hosts.
        #[arg(long, env = "UFLOSC_LINK", default = "/var/lib/uflosc-link")]
        link: PathBuf,
        /// The secrets for the name server.
        #[arg(long, env = "UFLOSC_SECRETS", default = "/var/lib/uflosc-secrets")]
        secrets: PathBuf,
        /// QEMU's firmware.
        #[arg(long, env = "UFLOSC_FIRMWARE", default = "/usr/share/qemu")]
        firmware: PathBuf,
        /// Where the machines that run have their sockets.
        #[arg(long, env = "UFLOSC_SOCKETS", default = "/run/uflosc-vm")]
        sockets: PathBuf,
    }
}

impl Places {
    fn link(&self) -> Link {
        Link { orders: self.networks.clone(), keys: self.link.clone(), secrets: self.secrets.clone() }
    }

    fn gateway(&self) -> Gateway {
        Gateway { link: self.link(), units: Arc::new(Systemd) }
    }
}

impl From<Places> for Hypervisor {
    fn from(places: Places) -> Self {
        let link = places.link();
        let Places { images, machines, networks, firmware, sockets, .. } = places;
        let (units, starting) = (Arc::new(Systemd), Arc::default());
        Hypervisor { images, machines, networks, link, firmware, sockets, units, starting }
    }
}

kernoid_runtime::commands! {
    enum Command {
        /// Joins a cloud as a host; the invite is read from standard input.
        Join {
            /// Reads the invite from the file the management layer on this same computer leaves (`uflosc serve --home`).
            /// Does nothing if this host has joined already.
            #[arg(long)]
            here: Option<PathBuf>,
            #[arg(flatten)]
            places: Places,
        },
        /// Reports and runs machines until interrupted.
        Run {
            /// The socket of omaflake's service [default: omaflake says it, and starts the service if needed].
            #[arg(long, conflicts = "hypervisor")]
            omaflake: Option<PathBuf>,
            /// Runs the machines itself, with QEMU and KVM.
            #[arg(long, conflicts = "gateway")]
            hypervisor: bool,
            /// Runs no machines and only connects the other hosts.
            #[arg(long, conflicts = "omaflake")]
            gateway: bool,
            #[arg(flatten)]
            places: Places,
        },
        /// Says which cloud this host belongs to.
        Status,
        /// The licences of what others made and is in the program.
        Licenses,
        /// Shows the public key of this host's link to others, for the plan.
        Key {
            #[arg(flatten)]
            places: Places,
        },
        /// For the unit of the link, not for people: makes it as the orders say, as root.
        Link {
            #[arg(flatten)]
            places: Places,
        },
        /// For the unit that looks at the link, not for people: writes down from where other hosts talk to this one.
        Watch {
            #[arg(flatten)]
            places: Places,
        },
        /// For the unit of the web addresses, not for people: writes the configuration of Caddy. Exit status 1: there are none.
        Ways {
            /// The file to write.
            file: PathBuf,
            /// Who makes the certificates: the directory of a service with ACME, or `internal`.
            #[arg(long, env = "UFLOSC_AUTHORITY", default = ways::LETS_ENCRYPT)]
            authority: String,
            #[arg(flatten)]
            places: Places,
        },
        /// For the unit of the ports that lead to machines, not for people: listens there and passes on, until interrupted.
        Ports {
            /// The ports this host needs itself, with commas between them.
            #[arg(long, env = "UFLOSC_RESERVED", default = "22")]
            reserved: String,
            #[arg(flatten)]
            places: Places,
        },
        /// For the unit of the zones of DNS, not for people: writes what NSD needs. Exit status 1: there are none.
        Dns {
            /// The folder to write to.
            folder: PathBuf,
            /// The folder where the name server keeps the zones from elsewhere.
            store: PathBuf,
            #[arg(flatten)]
            places: Places,
        },
        /// For the unit of the names for devices, not for people: writes what Unbound needs. Exit status 1: there are none.
        Names {
            /// The folder to write to.
            folder: PathBuf,
            /// The file with the key of the root of DNS.
            anchor: PathBuf,
            #[arg(flatten)]
            places: Places,
        },
        /// For the unit of the designer's certificate, not for people: gets one, or a new one if it is time.
        Certificate {
            /// lego.
            lego: PathBuf,
            /// The program lego tells what to say in DNS: it runs `uflosc-host challenge` with the same arguments.
            hook: PathBuf,
            /// Who makes the certificates, as for the web addresses. With `internal` there is nothing to do here.
            #[arg(long, env = "UFLOSC_AUTHORITY", default = ways::LETS_ENCRYPT)]
            authority: String,
            #[arg(flatten)]
            places: Places,
        },
        /// For lego, not for people: has something said in DNS, or not any more.
        Challenge {
            /// `present` or `cleanup`.
            what: String,
            /// The name.
            at: String,
            /// The text.
            text: String,
            #[arg(flatten)]
            places: Places,
        },
        /// For the same unit, not for people: runs NSD, and writes down how the zones from elsewhere are.
        NameServer {
            /// NSD.
            program: PathBuf,
            /// The folder with its configuration.
            folder: PathBuf,
            /// The folder where it keeps the zones from elsewhere.
            store: PathBuf,
            #[arg(flatten)]
            places: Places,
        },
        /// For the units of a hypervisor's machines, not for people.
        Vm {
            #[arg(command)]
            what: VmCommand,
        },
        /// For the units of a hypervisor's networks, not for people.
        Net {
            #[arg(command)]
            what: NetCommand,
        },
    }
}

kernoid_runtime::commands! {
    enum NetCommand {
        /// Makes the bridge of a network, as root.
        Up {
            key: String,
            #[arg(flatten)]
            places: Places,
        },
        /// Becomes the dnsmasq of a network.
        Run {
            key: String,
            #[arg(flatten)]
            places: Places,
        },
        /// Removes the bridge of a network that was given up, as root.
        Down {
            key: String,
            #[arg(flatten)]
            places: Places,
        },
    }
}

fn net(command: NetCommand) -> Result<()> {
    match command {
        NetCommand::Up { key, places } => Hypervisor::from(places).bring_up(&key),
        NetCommand::Run { key, places } => {
            let arguments = Hypervisor::from(places).served(&key)?.arguments()?;
            // Returns only if it fails.
            Err(std::process::Command::new("dnsmasq").args(arguments).exec()).context("dnsmasq")
        }
        NetCommand::Down { key, places } => Hypervisor::from(places).take_down(&key),
    }
}

kernoid_runtime::commands! {
    enum VmCommand {
        /// Becomes the QEMU of a machine.
        Run {
            id: String,
            /// The folder for its socket.
            #[arg(long)]
            run: PathBuf,
            #[arg(flatten)]
            places: Places,
        },
        /// Carries its serial line between QEMU and its console, for `run`.
        Line {
            #[arg(long)]
            run: PathBuf,
        },
        /// Makes the machine's network cards for the QEMU of this user, as root.
        Plug {
            id: String,
            user: String,
            #[arg(flatten)]
            places: Places,
        },
        /// Removes them, as root.
        Unplug { id: String },
        /// Leaves for the agent why the machine did not start, as root.
        Reason { id: String },
        /// Waits until the machine runs.
        Wait {
            #[arg(long)]
            run: PathBuf,
        },
        /// Shuts the machine down and waits until it is off.
        Off {
            #[arg(long)]
            run: PathBuf,
        },
        /// Makes the firewall let the machines that run send with their own addresses only, as root.
        Guard {
            #[arg(flatten)]
            places: Places,
        },
        /// Starts every machine that should run, when the host starts.
        Resume {
            #[arg(flatten)]
            places: Places,
        },
    }
}

fn vm(command: VmCommand) -> Result<()> {
    match command {
        VmCommand::Run { id, run, places } => {
            let arguments = Hypervisor::from(places).arguments(&id, &run)?;
            let program = format!("qemu-system-{}", std::env::consts::ARCH);
            // What the machine writes on its serial line is kept apart from what QEMU says.
            serial::start(&run, units::console()?)?;
            // Returns only if it fails.
            Err(std::process::Command::new(&program).args(arguments).exec()).context(program)
        }
        VmCommand::Plug { id, user, places } => {
            units::forget_reason(&id)?;
            Hypervisor::from(places).plug(&id, &user)
        }
        VmCommand::Line { run } => serial::relay(&run, std::io::stdout()),
        VmCommand::Unplug { id } => network::unplug(&id),
        VmCommand::Reason { id } => units::keep_reason(&id),
        VmCommand::Wait { run } => {
            hypervisor::wait_until_running(&run, Duration::from_secs(15))?;
            units::started(&run)
        }
        VmCommand::Off { run } => hypervisor::power_off(&run),
        VmCommand::Guard { places } => Hypervisor::from(places).guard(),
        VmCommand::Resume { places } => Hypervisor::from(places).resume(),
    }
}

/// Ends the program as a condition of systemd: 1 skips the unit, 255 is a failure.
fn condition(found: Result<bool>) -> ! {
    std::process::exit(match found {
        Ok(true) => 0,
        Ok(false) => 1,
        Err(error) => {
            eprintln!("Error: {error:#}");
            255
        }
    })
}

#[tokio::main]
async fn main() -> Result<()> {
    let cli = cli::parse::<Cli>("uflosc-host", env!("CARGO_PKG_VERSION"));
    // These need no folder of the agent's.
    match cli.command {
        Command::Vm { what } => return vm(what),
        Command::Net { what } => return net(what),
        Command::Licenses => {
            cli::print_text(LICENSES);
            return Ok(());
        }
        Command::Key { places } => {
            println!("{}", places.link().public().context("this host has no link yet: its unit makes the key")?);
            return Ok(());
        }
        Command::Link { places } => return places.link().up(),
        Command::Watch { places } => return whereabouts::watch(&places.link(), Path::new(whereabouts::STATE)),
        Command::Ways { file, authority, places } => condition(places.link().orders().and_then(|orders| {
            let orders = orders.map(|orders| (orders.ways, orders.redirects, orders.updates, orders.designer));
            let (ways, redirects, updates, designer) = orders.unwrap_or_default();
            let mut told = ways::configuration(&ways, &redirects, updates.as_ref(), &authority);
            // Without the link there is no such address, and the web addresses are not to fail for that. Until it has a
            // certificate, nobody is let to it.
            let there = |one: &uflosc_protocol::Designer| std::net::TcpListener::bind((one.address, 0)).is_ok();
            let designer = designer.filter(there);
            let files = designer.as_ref().and_then(|one| designer::files(one, Path::new(designer::KEPT)));
            let (own, files) = (authority == "internal", files.filter(|_| authority != "internal"));
            let designer = designer.filter(|_| own || files.is_some());
            if let Some(designer) = &designer {
                ways::add_designer(&mut told, designer, files.as_ref());
            }
            std::fs::write(&file, told.to_string())?;
            Ok(!ways.is_empty() || !redirects.is_empty() || updates.is_some() || designer.is_some())
        })),
        Command::Names { folder, anchor, places } => condition(places.link().orders().and_then(|orders| {
            let devices = orders.and_then(|orders| orders.devices);
            devices.as_ref().map(|devices| resolver::write(&folder, &anchor, devices)).transpose()?;
            Ok(devices.is_some())
        })),
        Command::Certificate { lego, hook, authority, places } => {
            let Some(designer) = places.link().orders()?.and_then(|orders| orders.designer) else { return Ok(()) };
            if authority == "internal" {
                return Ok(());
            }
            let (kept, run) = (Path::new(designer::KEPT), Path::new(designer::RUN));
            return designer::certify(&designer, &authority, &lego, &hook, kept, run);
        }
        Command::Challenge { what, at, text, places } => {
            let designer = places.link().orders()?.and_then(|orders| orders.designer);
            let designer = designer.context("no designer is offered to devices here")?;
            return designer::say(&designer, &what, &at, &text, Path::new(designer::RUN));
        }
        Command::Ports { reserved, places } => {
            let ports = reserved.split(',').filter(|port| !port.is_empty()).map(|port| port.trim().parse());
            let reserved: Vec<u16> = ports.collect::<Result<_, _>>().context("the ports this host needs")?;
            return ports::run(&places.link(), &reserved).await;
        }
        Command::NameServer { program, folder, store, places } => {
            let copies = places.link().orders()?.map(|orders| orders.copies).unwrap_or_default();
            let ended = copies::run(&program, &folder, &store, copies).await?;
            std::process::exit(ended.code().unwrap_or(1));
        }
        Command::Dns { folder, store, places } => condition({
            let link = places.link();
            link.orders().and_then(|orders| {
                let (zones, copies) = orders.map(|orders| (orders.zones, orders.copies)).unwrap_or_default();
                copies::forget(&copies, &store)?;
                let any = !zones.is_empty() || !copies.is_empty();
                if any {
                    dns::write(&folder, &store, &link.secret_file(), &zones, &copies)?;
                }
                Ok(any)
            })
        }),
        _ => {}
    }
    let folder = cli.state.or_else(|| Some(facts::home()?.join(".local/state/uflosc-host")));
    let folder = folder.context("no home folder – say where with --state")?;
    match cli.command {
        Command::Join { here, places } => {
            let before = Host::load(&folder)?;
            let invite = match here {
                Some(_) if before.is_some() => {
                    println!("This host has joined already.");
                    return Ok(());
                }
                Some(file) => {
                    let invite =
                        std::fs::read_to_string(&file).with_context(|| format!("cannot read {}", file.display()))?;
                    if invite.trim().is_empty() {
                        // The cloud knows an agent here, and it is not this one.
                        bail!("another agent has joined as this host: put it out and restart uflosc");
                    }
                    invite
                }
                None => {
                    let mut invite = String::new();
                    std::io::stdin().take(64 * 1024).read_to_string(&mut invite).context("standard input")?;
                    invite
                }
            };
            let host = Host::join(before, &invite, &places.gateway()).await?;
            host.save(&folder)?;
            println!("This host has joined the cloud at {}. `uflosc-host run` runs its machines.", host.url);
        }
        Command::Run { omaflake, hypervisor, gateway, places } => {
            let driver: Driver = match (hypervisor, gateway) {
                (true, _) => Hypervisor::from(places).into(),
                (_, true) => places.gateway().into(),
                _ => Omaflake { socket: omaflake }.into(),
            };
            uflosc_host::run(&folder, driver).await?;
        }
        Command::Status => match Host::load(&folder)? {
            Some(host) => println!("host {} of the cloud at {}", host.host, host.url),
            None => println!("not in a cloud"),
        },
        Command::Vm { .. }
        | Command::Licenses
        | Command::Net { .. }
        | Command::Key { .. }
        | Command::Link { .. }
        | Command::Watch { .. }
        | Command::Ways { .. }
        | Command::Ports { .. }
        | Command::Dns { .. }
        | Command::Names { .. }
        | Command::Certificate { .. }
        | Command::Challenge { .. }
        | Command::NameServer { .. } => {
            unreachable!("done above")
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests;
