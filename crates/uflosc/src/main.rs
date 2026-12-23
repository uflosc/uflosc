// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line of uflosc: the management layer – the API with the web app, the terminal interface – and the API's
//! description. The agent that runs in the machines is a program of its own, `uflosc-agent`.

use std::{
    net::{Ipv4Addr, SocketAddr},
    path::PathBuf,
    sync::Arc,
};

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use serde::Deserialize;

use uflosc_api::{Access, Listen, Login, LoginSettings, MemorySessions, RelyingParty, Server};
use uflosc_app::Workspace;

/// One cloud on any hardware, from a single machine to a provider.
#[derive(Debug, Parser)]
#[command(name = "uflosc", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Args)]
struct Data {
    /// The folder of the cloud: its key and its journal [default: ~/.local/share/uflosc].
    #[arg(long, value_name = "FOLDER")]
    data: Option<PathBuf>,
}

impl Data {
    fn open(self) -> anyhow::Result<Workspace> {
        let home = || {
            let data = std::env::var_os("XDG_DATA_HOME").filter(|path| !path.is_empty()).map(PathBuf::from);
            data.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))
        };
        let folder = self.data.or_else(|| Some(home()?.join("uflosc")));
        let folder = folder.context("no home folder – say where with --data")?;
        Workspace::open(&folder).with_context(|| format!("cannot open the cloud in {}", folder.display()))
    }
}

#[derive(Debug, Subcommand)]
enum Command {
    /// The terminal interface.
    Tui(Data),
    /// The management layer: the API and the web app.
    Serve {
        #[command(flatten)]
        data: Data,
        /// The port on 127.0.0.1, without a configuration.
        #[arg(long, default_value_t = 18110)]
        port: u16,
        /// Where agents reach it, such as 192.168.1.10:18111. Only agents are served there.
        #[arg(long, value_name = "ADDRESS")]
        agents: Option<SocketAddr>,
        /// A configuration in TOML: `listen`, `agents`, `agents_url` and the login with kernoid.
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
    },
    /// Prints the API's description in OpenAPI – what api/openapi.json holds.
    Openapi,
}

/// The configuration of `serve`.
#[derive(Debug, Default, Deserialize)]
#[serde(deny_unknown_fields)]
struct Config {
    /// Where people reach it; anything but this computer needs a login.
    listen: Option<SocketAddr>,
    /// An address for agents alone.
    agents: Option<SocketAddr>,
    /// The URL agents use, when it is not the address – behind a proxy with TLS.
    agents_url: Option<String>,
    /// The login: `issuer`, `client_id`, `client_secret`, `redirect_uri` … as kernoid-auth names them.
    login: Option<LoginSettings>,
}

fn serve(data: Data, port: u16, agents: Option<SocketAddr>, config: Option<PathBuf>) -> anyhow::Result<()> {
    let config: Config = match config {
        None => Config::default(),
        Some(path) => {
            let text = std::fs::read_to_string(&path).with_context(|| format!("cannot read {}", path.display()))?;
            toml::from_str(&text).with_context(|| format!("{} is not a configuration", path.display()))?
        }
    };
    let people = config.listen.unwrap_or_else(|| (Ipv4Addr::LOCALHOST, port).into());
    let agents = agents.or(config.agents);
    if agents.is_some_and(|address| address.ip().is_unspecified()) && config.agents_url.is_none() {
        anyhow::bail!("agents need an address they can reach, not {} – or set agents_url", agents.unwrap());
    }
    let agents_url = config.agents_url.or_else(|| agents.map(|address| format!("http://{address}")));
    let access = match config.login {
        None => Access::Local,
        Some(mut settings) => {
            // The roles in the project are what uflosc goes by.
            for scope in ["profile", "urn:kernoid:project:roles"] {
                if !settings.scopes.iter().any(|known| known == scope) {
                    settings.scopes.push(scope.into());
                }
            }
            Access::Login(Login::new(RelyingParty::new(settings)?, Arc::new(MemorySessions::new())))
        }
    };
    let server = Server::new(data.open()?, access, agents_url);
    let ready = |listen: Listen| {
        println!("uflosc at http://{} – Ctrl-C ends", listen.people);
        if let Some(agents) = listen.agents {
            println!("agents at http://{agents}");
        }
    };
    tokio::runtime::Runtime::new()?.block_on(uflosc_api::serve(server, Listen { people, agents }, ready))?;
    Ok(())
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Tui(data) => uflosc_tui::run(&mut data.open()?)?,
        Command::Serve { data, port, agents, config } => serve(data, port, agents, config)?,
        Command::Openapi => println!("{}", uflosc_api::openapi()),
    }
    Ok(())
}
