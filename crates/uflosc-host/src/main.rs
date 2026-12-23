// SPDX-License-Identifier: AGPL-3.0-or-later
//! The agent of uflosc on a host: makes, starts and stops the virtual machines the cloud wants there, with omaflake. It
//! asks, it never listens; it touches only machines it made; and it never deletes one. It runs as the user omaflake
//! belongs to.

use std::{io::Read, path::PathBuf};

use anyhow::Context;
use clap::{Parser, Subcommand};

use uflosc_agent::facts;
use uflosc_host::{Host, omaflake::Omaflake};

/// Runs the virtual machines of a uflosc cloud on this computer, with omaflake.
#[derive(Debug, Parser)]
#[command(name = "uflosc-host", version, arg_required_else_help = true)]
struct Cli {
    /// Where the agent keeps its key and its list of machines [default: ~/.local/state/uflosc-host].
    #[arg(long, value_name = "FOLDER", global = true)]
    state: Option<PathBuf>,
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// Joins a cloud as a host; the invite is read from standard input.
    Join,
    /// Reports and runs machines until interrupted.
    Run {
        /// The socket of omaflake's service [default: omaflake says it, and starts the service if needed].
        #[arg(long, value_name = "SOCKET")]
        omaflake: Option<PathBuf>,
    },
    /// Says which cloud this host belongs to.
    Status,
}

#[tokio::main]
async fn main() -> anyhow::Result<()> {
    let cli = Cli::parse();
    let folder = cli.state.or_else(|| Some(facts::home()?.join(".local/state/uflosc-host")));
    let folder = folder.context("no home folder – say where with --state")?;
    match cli.command {
        Command::Join => {
            let mut invite = String::new();
            std::io::stdin().take(64 * 1024).read_to_string(&mut invite).context("standard input")?;
            let host = Host::join(Host::load(&folder)?, &invite).await?;
            host.save(&folder)?;
            println!("This host has joined the cloud at {}. `uflosc-host run` runs its machines.", host.url);
        }
        Command::Run { omaflake } => uflosc_host::run(&folder, Omaflake { socket: omaflake }).await?,
        Command::Status => match Host::load(&folder)? {
            Some(host) => println!("host {} of the cloud at {}", host.host, host.url),
            None => println!("not in a cloud"),
        },
    }
    Ok(())
}
