// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line of uflosc: the terminal interface, the API with the web app, and the API's description.

use clap::{Parser, Subcommand};

use uflosc_app::Workspace;

/// One cloud on any hardware, from a single machine to a provider.
#[derive(Debug, Parser)]
#[command(name = "uflosc", version)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Debug, Subcommand)]
enum Command {
    /// The terminal interface.
    Tui,
    /// The API and the web app on this device.
    Serve {
        /// The port on 127.0.0.1.
        #[arg(long, default_value_t = 18110)]
        port: u16,
    },
    /// Prints the API's description in OpenAPI – what api/openapi.json holds.
    Openapi,
}

fn main() -> anyhow::Result<()> {
    match Cli::parse().command {
        Command::Tui => uflosc_tui::run(&mut Workspace::new())?,
        Command::Serve { port } => {
            let ready = |address: std::net::SocketAddr| println!("uflosc at http://{address} – Ctrl-C ends");
            tokio::runtime::Runtime::new()?.block_on(uflosc_api::serve(Workspace::new(), port, ready))?;
        }
        Command::Openapi => println!("{}", uflosc_api::openapi()),
    }
    Ok(())
}
