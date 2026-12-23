// SPDX-License-Identifier: AGPL-3.0-or-later
//! The agent of uflosc on a host: makes, starts and stops the virtual machines the cloud wants there – with omaflake, or
//! as the hypervisor itself. It asks, it never listens; it touches only machines it made; and it never deletes one. With
//! omaflake it runs as the user omaflake belongs to, on a hypervisor as a user of its own.

use std::{io::Read, os::unix::process::CommandExt, path::PathBuf, sync::Arc, time::Duration};

use anyhow::Context;
use clap::{Args, Parser, Subcommand};

use uflosc_agent::facts;
use uflosc_host::{
    Host,
    driver::Driver,
    here,
    hypervisor::{self, Hypervisor},
    network,
    omaflake::Omaflake,
    units::Systemd,
};

/// Runs the virtual machines of a uflosc cloud on this computer.
#[derive(Debug, Parser)]
#[command(name = "uflosc-host", version, arg_required_else_help = true)]
struct Cli {
    /// Where the agent keeps its key and its list of machines [default: ~/.local/state/uflosc-host].
    #[arg(long, value_name = "FOLDER", global = true)]
    state: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

/// Where a hypervisor has its things. The NixOS module sets them.
#[derive(Debug, Args)]
struct Places {
    /// The images machines are made from.
    #[arg(long, value_name = "FOLDER", env = "UFLOSC_IMAGES", default_value = "/etc/uflosc/images")]
    images: PathBuf,
    /// The machines.
    #[arg(long, value_name = "FOLDER", env = "UFLOSC_MACHINES", default_value = "/var/lib/uflosc-machines")]
    machines: PathBuf,
    /// The networks that run.
    #[arg(long, value_name = "FOLDER", env = "UFLOSC_NETWORKS", default_value = "/var/lib/uflosc-networks")]
    networks: PathBuf,
    /// QEMU's firmware.
    #[arg(long, value_name = "FOLDER", env = "UFLOSC_FIRMWARE", default_value = "/usr/share/qemu")]
    firmware: PathBuf,
}

impl From<Places> for Hypervisor {
    fn from(places: Places) -> Self {
        let Places { images, machines, networks, firmware } = places;
        Hypervisor { images, machines, networks, firmware, units: Arc::new(Systemd), starting: Arc::default() }
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Joins a cloud as a host; the invite is read from standard input.
    Join {
        /// Joins the cloud whose management layer runs on this same computer, without an invite, as its hypervisor.
        /// Does nothing if this host has joined already.
        #[arg(long, value_name = "URL", num_args = 0..=1, default_missing_value = "http://127.0.0.1:18110")]
        here: Option<String>,
    },
    /// Reports and runs machines until interrupted.
    Run {
        /// The socket of omaflake's service [default: omaflake says it, and starts the service if needed].
        #[arg(long, value_name = "SOCKET", conflicts_with = "hypervisor")]
        omaflake: Option<PathBuf>,
        /// Runs the machines itself, with QEMU and KVM.
        #[arg(long)]
        hypervisor: bool,
        #[command(flatten)]
        places: Places,
    },
    /// Says which cloud this host belongs to.
    Status,
    /// For the units of a hypervisor's machines, not for people.
    #[command(subcommand, hide = true)]
    Vm(VmCommand),
    /// For the units of a hypervisor's networks, not for people.
    #[command(subcommand, hide = true)]
    Net(NetCommand),
}

#[derive(Debug, Subcommand)]
enum NetCommand {
    /// Makes the bridge of a network, as root.
    Up {
        key: String,
        #[command(flatten)]
        places: Places,
    },
    /// Becomes the dnsmasq of a network.
    Run {
        key: String,
        #[command(flatten)]
        places: Places,
    },
    /// Removes the bridge of a network that was given up, as root.
    Down {
        key: String,
        #[command(flatten)]
        places: Places,
    },
}

fn net(command: NetCommand) -> anyhow::Result<()> {
    match command {
        NetCommand::Up { key, places } => network::up(&Hypervisor::from(places).served(&key)?.network),
        NetCommand::Run { key, places } => {
            let arguments = Hypervisor::from(places).served(&key)?.arguments()?;
            // Returns only if it fails.
            Err(std::process::Command::new("dnsmasq").args(arguments).exec()).context("dnsmasq")
        }
        NetCommand::Down { key, places } => Hypervisor::from(places).take_down(&key),
    }
}

#[derive(Debug, Subcommand)]
enum VmCommand {
    /// Becomes the QEMU of a machine.
    Run {
        id: String,
        /// The folder for its socket.
        #[arg(long)]
        run: PathBuf,
        #[command(flatten)]
        places: Places,
    },
    /// Makes the machine's network cards for the QEMU of this user, as root.
    Plug {
        id: String,
        user: String,
        #[command(flatten)]
        places: Places,
    },
    /// Removes them, as root.
    Unplug { id: String },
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
    /// Starts every machine that should run, when the host starts.
    Resume {
        #[command(flatten)]
        places: Places,
    },
}

fn vm(command: VmCommand) -> anyhow::Result<()> {
    match command {
        VmCommand::Run { id, run, places } => {
            let arguments = Hypervisor::from(places).arguments(&id, &run)?;
            let program = format!("qemu-system-{}", std::env::consts::ARCH);
            // Returns only if it fails.
            Err(std::process::Command::new(&program).args(arguments).exec()).context(program)
        }
        VmCommand::Plug { id, user, places } => {
            network::plug(&id, &Hypervisor::from(places).definition(&id)?.cards, &user)
        }
        VmCommand::Unplug { id } => network::unplug(&id),
        VmCommand::Wait { run } => hypervisor::wait_until_running(&run, Duration::from_secs(15)),
        VmCommand::Off { run } => hypervisor::power_off(&run),
        VmCommand::Resume { places } => Hypervisor::from(places).resume(),
    }
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    if let Command::Vm(command) = cli.command {
        return vm(command);
    }
    if let Command::Net(command) = cli.command {
        return net(command);
    }
    let folder = cli.state.or_else(|| Some(facts::home()?.join(".local/state/uflosc-host")));
    let folder = folder.context("no home folder – say where with --state")?;
    match cli.command {
        Command::Join { here } => {
            let before = Host::load(&folder)?;
            let invite = match here {
                Some(_) if before.is_some() => {
                    println!("This host has joined already.");
                    return Ok(());
                }
                Some(url) => here::invite(&url, &facts::hostname()).await?,
                None => {
                    let mut invite = String::new();
                    std::io::stdin().take(64 * 1024).read_to_string(&mut invite).context("standard input")?;
                    invite
                }
            };
            let host = Host::join(before, &invite).await?;
            host.save(&folder)?;
            println!("This host has joined the cloud at {}. `uflosc-host run` runs its machines.", host.url);
        }
        Command::Run { omaflake, hypervisor, places } => {
            let driver: Driver =
                if hypervisor { Hypervisor::from(places).into() } else { Omaflake { socket: omaflake }.into() };
            uflosc_host::run(&folder, driver).await?;
        }
        Command::Status => match Host::load(&folder)? {
            Some(host) => println!("host {} of the cloud at {}", host.host, host.url),
            None => println!("not in a cloud"),
        },
        Command::Vm(_) | Command::Net(_) => unreachable!("done above"),
    }
    Ok(())
}
