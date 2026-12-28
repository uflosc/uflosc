// SPDX-License-Identifier: AGPL-3.0-or-later
//! The agent of uflosc: runs in a virtual machine, makes it known to its cloud and applies the settings the cloud has
//! for it. It asks, it never listens; it does only what [`settings`] can do, never commands it is sent; and it needs
//! no more rights than the user it runs as. Only `uflosc-agent link` is root: it links the machine to its networks.
//!
//! omaflake calls it with `--omaflake-setup` and the values of the module's fields (docs/agent.md).

use std::{ffi::OsString, io::Read, path::PathBuf};

use kernoid_runtime::{
    bail,
    cli::{self, Stop},
    error::{Context, Result},
};
use serde::Deserialize;

use uflosc_agent::{Agent, State, facts, link};

/// The licences of what others made and is in the program (`scripts/licenses.py`).
const LICENSES: &str = include_str!("../licenses.txt");

kernoid_runtime::commands! {
    /// Makes this machine known to a uflosc cloud and applies its settings.
    struct Cli {
        /// Where the agent keeps its key [default: ~/.local/state/uflosc-agent].
        #[arg(long, global)]
        state: Option<PathBuf>,
        #[arg(command)]
        command: Command,
    }
}

kernoid_runtime::commands! {
    enum Command {
        /// Joins a cloud; the invite is read from standard input.
        Join {
            /// Only makes the machine known; the cloud cannot change its settings.
            #[arg(long)]
            only_report: bool,
        },
        /// Reports and applies settings until interrupted. Waits for an invite if there was none yet.
        Run,
        /// Keeps the link of this machine into its networks. For a service that is root, with the --state of the agent.
        Link,
        /// Says which cloud this machine belongs to.
        Status,
        /// The licences of what others made and is in the program.
        Licenses,
    }
}

kernoid_runtime::commands! {
    /// How omaflake calls this program: without a command, with the fields of its module as JSON on standard input.
    struct Setup {
        /// Joins with these fields.
        #[arg(long)]
        omaflake_setup: bool,
        /// Where the agent keeps its key [default: ~/.local/state/uflosc-agent].
        #[arg(long)]
        state: Option<PathBuf>,
    }
}

/// The fields of the omaflake module.
#[derive(Debug, Deserialize)]
struct Fields {
    #[serde(default)]
    invite: Option<String>,
    #[serde(default = "yes")]
    remote_settings: bool,
}

fn yes() -> bool {
    true
}

fn input() -> Result<String> {
    let mut text = String::new();
    std::io::stdin().take(64 * 1024).read_to_string(&mut text).context("standard input")?;
    Ok(text)
}

/// What this program was called with. Without a command it is omaflake's call, `--omaflake-setup`.
#[derive(Debug)]
struct Arguments {
    state: Option<PathBuf>,
    command: Option<Command>,
}

fn arguments(given: Vec<OsString>, environment: impl Fn(&str) -> Option<OsString>) -> Result<Arguments, Stop> {
    const VERSION: &str = env!("CARGO_PKG_VERSION");
    if given.iter().any(|argument| argument == "--omaflake-setup") {
        let Setup { state, .. } = cli::read("uflosc-agent", VERSION, given, environment)?;
        return Ok(Arguments { state, command: None });
    }
    let Cli { state, command } = cli::read("uflosc-agent", VERSION, given, environment)?;
    Ok(Arguments { state, command: Some(command) })
}

#[tokio::main(flavor = "current_thread")]
async fn main() -> Result<()> {
    let given = std::env::args_os().skip(1).collect();
    let Arguments { state, command } = arguments(given, |name| std::env::var_os(name)).unwrap_or_else(|stop| {
        stop.print();
        std::process::exit(stop.code.into())
    });
    // Needs no folder.
    if matches!(command, Some(Command::Licenses)) {
        cli::print_text(LICENSES);
        return Ok(());
    }
    let folder = state.or_else(|| Some(facts::home()?.join(".local/state/uflosc-agent")));
    let folder = folder.context("no home folder – say where with --state")?;
    let desk = link::Desk::new(&folder, None);
    let state = State::new(folder);
    let Some(command) = command else {
        let fields: Fields = serde_json::from_str(&input()?).context("the fields of the module")?;
        return match fields.invite.filter(|invite| !invite.trim().is_empty()) {
            Some(invite) => join(&state, &invite, fields.remote_settings).await,
            // The invite is used once and not kept: without one there is only the switch to take over.
            None => match state.load()? {
                Some(mut agent) => {
                    agent.remote_settings = fields.remote_settings;
                    state.save(&agent)?;
                    println!("This machine belongs to the cloud at {} already.", agent.url);
                    Ok(())
                }
                None => bail!("an invite is needed – make one in uflosc and paste it into the VM's settings"),
            },
        };
    };
    match command {
        Command::Join { only_report } => join(&state, &input()?, !only_report).await,
        Command::Run => uflosc_agent::run(&state, &desk).await,
        Command::Link => link::serve(&desk, std::path::Path::new("/etc/hosts")),
        Command::Status => {
            match state.load()? {
                Some(agent) => println!("guest {} of the cloud at {}", agent.guest, agent.url),
                None => println!("not in a cloud"),
            }
            Ok(())
        }
        Command::Licenses => unreachable!("answered above"),
    }
}

async fn join(state: &State, invite: &str, remote_settings: bool) -> Result<()> {
    let agent = Agent::join(state.load()?, invite, remote_settings).await?;
    state.save(&agent)?;
    println!("This machine has joined the cloud at {}.", agent.url);
    Ok(())
}

#[cfg(test)]
mod tests;
