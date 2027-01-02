// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line of uflosc: the management layer – the API with the web app, the terminal interface – and the API's
//! description. The agent that runs in the machines is a program of its own, `uflosc-agent`.

use std::{
    ffi::OsString,
    io::{IsTerminal, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

mod client;
mod commands;
mod vpn;

use kernoid_runtime::{
    bail,
    cli::{self, Stop},
    error::{Context, Result},
    logging::{Filter, LogFormat, Logger},
};
use serde::Deserialize;

use client::{Client, harmless};
use uflosc_api::{Access, Listen, Login, LoginSettings, MemorySessions, RelyingParty, Server};
use uflosc_core::{Apart, Happens, Preview};
use uflosc_service::Workspace;

/// The licences of what others made and is in the program (`scripts/licenses.py`); the web app brings its own.
const LICENSES: &str = include_str!("../licenses.txt");

/// The licences of the program and of the web app in it.
fn licenses() -> String {
    // Without a build of web/ there is nothing of it in the program either.
    let web = uflosc_api::WEB_APP.get("licenses.txt").and_then(|file| std::str::from_utf8(file.data()).ok());
    web.map_or(LICENSES.to_owned(), |web| format!("{LICENSES}{}\n{web}", "-".repeat(80)))
}

kernoid_runtime::commands! {
    /// One way to run every machine and every cloud.
    struct Cli {
        #[arg(command)]
        command: Command,
    }
}

kernoid_runtime::commands! {
    struct Data {
        /// The folder of the cloud: its key and its journal [default: ~/.local/share/uflosc].
        #[arg(long)]
        data: Option<PathBuf>,
    }
}

impl Data {
    fn open(self) -> Result<Workspace> {
        let home = || {
            let data = std::env::var_os("XDG_DATA_HOME").filter(|path| !path.is_empty()).map(PathBuf::from);
            data.or_else(|| Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/share")))
        };
        let folder = self.data.or_else(|| Some(home()?.join("uflosc")));
        let folder = folder.context("no home folder – say where with --data")?;
        Workspace::open(&folder).with_context(|| format!("cannot open the cloud in {}", folder.display()))
    }
}

kernoid_runtime::commands! {
    enum Command {
        /// The terminal interface.
        Tui {
            #[arg(flatten)]
            data: Data,
        },
        /// The management layer: the API and the web app.
        Serve {
            #[arg(flatten)]
            data: Data,
            /// The port on 127.0.0.1, without a configuration.
            #[arg(long, default = "18110")]
            port: u16,
            /// Where agents reach it, such as 192.168.1.10:18111. Only agents are served there.
            #[arg(long)]
            agents: Option<SocketAddr>,
            /// Where the hosts pass on what devices elsewhere report about their address, such as 10.10.0.1:18112. Only that is
            /// served there.
            #[arg(long)]
            updates: Option<SocketAddr>,
            /// This computer is a hypervisor of the cloud, under this name.
            #[arg(long, requires = "invite")]
            home: Option<String>,
            /// Where to leave the invite for the agent of that hypervisor; empty once it has joined.
            #[arg(long, requires = "home")]
            invite: Option<PathBuf>,
            /// A configuration in TOML: `listen`, `agents`, `agents_url`, `updates` and the login with kernoid.
            #[arg(long)]
            config: Option<PathBuf>,
        },
        /// Prints the cloud as it is planned, as a text to keep: networks, machines, rules and redirects in TOML. Asks a running
        /// management layer.
        Describe {
            #[arg(flatten)]
            at: At,
            /// In JSON instead of TOML.
            #[arg(long)]
            json: bool,
        },
        /// Shows what would change if a description were the plan, and what follows. Changes nothing. Ends with 0 if nothing
        /// would change, 2 if something would, and 1 if something is wrong.
        Preview {
            /// The description in TOML, as `describe` writes it; `-` for the standard input.
                file: PathBuf,
            #[arg(flatten)]
            at: At,
            /// In JSON, for programs.
            #[arg(long)]
            json: bool,
        },
        /// Makes a description the plan: shows what it would change, asks, and applies all of it at once. Ends with 0 if it
        /// is the plan now, else with 1.
        Apply {
            #[arg(flatten)]
            asked: Apply,
        },
        /// Lists the machines, networks, rules, hosts or domains.
        List {
            /// What to list: `machines`, `networks`, `rules`, `hosts` or `domains`.
            #[arg(values = commands::LISTS)]
            kind: String,
            #[arg(flatten)]
            at: At,
        },
        /// Shows one machine, network, host or domain, and how it is.
        Show {
            /// Its name.
            name: String,
            #[arg(flatten)]
            at: At,
        },
        /// Asks a machine to run.
        Start {
            /// The machine.
            vm: String,
            #[arg(flatten)]
            at: At,
        },
        /// Shuts a machine down.
        Stop {
            /// The machine.
            vm: String,
            #[arg(flatten)]
            at: At,
        },
        /// Takes a machine out of the plan; asks for its name first. Its host stops it and keeps its disk.
        Remove {
            /// The machine.
            vm: String,
            #[arg(flatten)]
            at: At,
            /// Does not ask.
            #[arg(long)]
            yes: bool,
        },
        /// Says whether the plan lets one machine reach another, and why. Ends with 0 if it may, 2 if not, and 1 if something
        /// is wrong.
        Reach {
            /// Who begins: a machine.
            from: String,
            /// Who is reached: a machine, or an address of IPv4 outside the cloud.
            to: String,
            /// With what: `tcp/5432`, `udp/53` or `ping`.
            service: String,
            #[arg(flatten)]
            at: At,
            /// In JSON, for programs.
            #[arg(long)]
            json: bool,
        },
        /// Shows what was changed since a text was applied.
        Since {
            #[arg(flatten)]
            at: At,
        },
        /// The latest changes, who made them and when.
        History {
            #[arg(flatten)]
            at: At,
            /// How many.
            #[arg(long, default = "20", range = 1..=500)]
            limit: u32,
        },
        /// Lets devices of people in, such as a laptop: they link themselves to a gateway with WireGuard and find the designer
        /// there. Says how that is without a name, and which devices there are.
        Vpn {
            /// What the designer is called for them: a name in a zone of the cloud, such as cloud.example.org.
            #[arg(requires = "host")]
            name: Option<String>,
            /// The host they link themselves to, by name.
            #[arg(long, requires = "name")]
            host: Option<String>,
            /// Ends it. Its devices have to be put out first.
            #[arg(long, conflicts = "name")]
            off: bool,
            #[arg(flatten)]
            at: At,
        },
        /// Lets a device in and says how it is set up. Makes its key here; the management layer gets the public half only.
        Enroll {
            /// What to call it, such as MacBook.
            name: String,
            /// What it runs on: `phone`, `mac`, `linux` or `windows`. For a phone it shows a code to scan.
            #[arg(long, values = vpn::SYSTEMS)]
            system: String,
            /// Writes the configuration into this new file, which only you can read, instead of showing it.
            #[arg(long)]
            file: Option<PathBuf>,
            /// The public key, where the device has made one itself.
            #[arg(long)]
            key: Option<String>,
            #[arg(flatten)]
            at: At,
        },
        /// Puts a device out, with the rules about it: for one that was lost.
        Revoke {
            /// The device.
            device: String,
            #[arg(flatten)]
            at: At,
        },
        /// Signs you in at a management layer with a login: shows a code to enter in a browser, on any device. All commands
        /// that ask one then use it.
        Login {
            #[arg(flatten)]
            at: At,
        },
        /// Ends that login and forgets it here.
        Logout {
            #[arg(flatten)]
            at: At,
        },
        /// Prints the API's description in OpenAPI – what api/openapi.json holds.
        Openapi,
        /// Prints the description of the commands the web app has too, in JSON – what api/commands.json holds.
        Commands,
        /// The licences of what others made and is in the program and its web app.
        Licenses,
    }
}

kernoid_runtime::commands! {
    /// Which management layer to ask.
    struct At {
        /// Where the management layer is.
        #[arg(long, env = "UFLOSC_SERVER", default = "http://127.0.0.1:18110")]
        server: String,
    }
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
    /// An address for what devices elsewhere report.
    updates: Option<SocketAddr>,
    /// The login: `issuer`, `client_id`, `client_secret`, `redirect_uri` … as kernoid-auth names them.
    login: Option<LoginSettings>,
    /// A file with the login's `client_secret`, to keep it out of the configuration.
    client_secret_file: Option<PathBuf>,
    /// The provider's public application for `uflosc login`; without it nobody signs in at a command line.
    cli_client_id: Option<String>,
    /// Where the provider sends people once they have logged out there too. It has to know this address.
    after_logout: Option<String>,
}

impl Config {
    fn read(path: &Path) -> Result<Self> {
        let read =
            |path: &Path| std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()));
        let mut config: Config =
            toml::from_str(&read(path)?).with_context(|| format!("{} is not a configuration", path.display()))?;
        if let Some(file) = &config.client_secret_file {
            let login = config.login.as_mut().context("client_secret_file is there, but no [login]")?;
            let secret = read(file)?.trim().to_owned();
            if secret.is_empty() || login.client_secret.is_some() {
                bail!("the login needs one client secret: {} is empty, or there is another", file.display());
            }
            login.client_secret = Some(secret);
        }
        Ok(config)
    }
}

/// Writes a file only this user – and root – can read, at once or not at all.
fn write_private(file: &Path, text: &str) -> Result<()> {
    let new = file.with_extension("new");
    let write = || {
        let _ = std::fs::remove_file(&new);
        let mut options = std::fs::OpenOptions::new();
        options.write(true).create_new(true);
        #[cfg(unix)]
        std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
        options.open(&new)?.write_all(text.as_bytes())?;
        std::fs::rename(&new, file)
    };
    write().with_context(|| format!("cannot write {}", file.display()))
}

/// The same login for an address of this computer, if the one in the configuration is for a name: the way in over SSH, when
/// devices do not get to that name. The provider has to know this address as well.
fn at_this_computer(settings: &LoginSettings, port: u16) -> Option<LoginSettings> {
    let named = kernoid_http::Url::parse(&settings.redirect_uri).ok()?;
    let here = ["localhost", "127.0.0.1", "[::1]"].contains(&named.host_str()?);
    let redirect_uri = format!("http://127.0.0.1:{port}{}", named.path());
    (!here).then(|| LoginSettings { redirect_uri, allow_private: true, ..settings.clone() })
}

fn serve(
    data: Data,
    port: u16,
    agents: Option<SocketAddr>,
    updates: Option<SocketAddr>,
    home: Option<(String, PathBuf)>,
    config: Option<PathBuf>,
) -> Result<()> {
    // Why a login failed is for whoever runs the server, not for the browser: kernoid-auth says it here.
    // On the standard error: the standard output is for whoever starts it.
    Logger::new(Filter::from_setting_or_env(None)?, LogFormat::Text, std::io::stderr()).install()?;
    let config = config.map_or_else(|| Ok(Config::default()), |path| Config::read(&path))?;
    let people = config.listen.unwrap_or_else(|| (Ipv4Addr::LOCALHOST, port).into());
    let agents = agents.or(config.agents);
    if agents.is_some_and(|address| address.ip().is_unspecified()) && config.agents_url.is_none() {
        bail!("agents need an address they can reach, not {} – or set agents_url", agents.unwrap());
    }
    let updates = updates.or(config.updates);
    let agents_url = config.agents_url.or_else(|| agents.map(|address| format!("http://{address}")));
    let (access, here) = match config.login {
        None if config.cli_client_id.is_some() => bail!("cli_client_id is there, but no [login]"),
        None if config.after_logout.is_some() => bail!("after_logout is there, but no [login]"),
        None => (Access::Local, None),
        Some(mut settings) => {
            // The roles in the project are what uflosc goes by.
            for scope in ["profile", "urn:kernoid:project:roles"] {
                if !settings.scopes.iter().any(|known| known == scope) {
                    settings.scopes.push(scope.into());
                }
            }
            let here = at_this_computer(&settings, people.port());
            // The command line's application is a public one: it has no secret, and tokens of its own.
            let cli = config.cli_client_id.map(|client_id| {
                RelyingParty::new(LoginSettings { client_id, client_secret: None, ..settings.clone() })
            });
            let sessions = Arc::new(MemorySessions::new());
            let login = |settings| -> Result<Login> {
                let login = Login::new(RelyingParty::new(settings)?, sessions.clone());
                Ok(config.after_logout.iter().fold(login, |login, url| login.with_after_logout(url)))
            };
            let here = here.map(login).transpose()?;
            (Access::Login(login(settings)?, cli.transpose()?), here)
        }
    };
    let mut workspace = data.open()?;
    if matches!(access, Access::Login(..)) {
        // The web server beside it passes devices on to here.
        let ip = if people.ip().is_unspecified() { Ipv4Addr::LOCALHOST.into() } else { people.ip() };
        workspace.offer(Some((ip, people.port()).into()));
    }
    if let Some((name, file)) = home {
        let url = agents_url.as_deref().context("--home needs an address for agents")?;
        // Empty once it has joined.
        let invite = workspace.invite_home(url, &name)?.map(|invite| invite.encode());
        write_private(&file, &invite.unwrap_or_default())?;
    }
    let server = Server::new(workspace, access, agents_url);
    let server = here.into_iter().fold(server, Server::with_here);
    let ready = |listen: Listen| {
        println!("uflosc at http://{} – Ctrl-C ends", listen.people);
        if let Some(agents) = listen.agents {
            println!("agents at http://{agents}");
        }
        if let Some(updates) = listen.updates {
            println!("devices at http://{updates}");
        }
    };
    runtime()?.block_on(uflosc_api::serve(server, Listen { people, agents, updates }, ready))?;
    Ok(())
}

/// Says a text on the standard output. Not with `print!`: a pipe that closes early is no reason to panic.
fn say(text: &str) -> std::io::Result<()> {
    writeln!(std::io::stdout(), "{}", text.trim_end())
}

fn read(file: &Path) -> Result<String> {
    match file == Path::new("-") {
        true => std::io::read_to_string(std::io::stdin()).context("cannot read the standard input"),
        false => std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display())),
    }
}

/// Asks what a text would change.
async fn look(client: &mut Client, text: &str) -> Result<Preview> {
    let answer = client.ask("description/preview", "application/json", Some(text)).await?;
    serde_json::from_str(&answer).context("not a preview of uflosc")
}

kernoid_runtime::commands! {
    /// How to apply a description.
    struct Apply {
        /// The description in TOML, as `describe` writes it; `-` for the standard input, with --preview.
        file: PathBuf,
        #[arg(flatten)]
        at: At,
        /// The code of a preview somebody has looked at: applies that and nothing else, without asking.
        #[arg(long)]
        preview: Option<String>,
        /// Machines that may be removed, with commas between them. Without their names nothing is applied.
        #[arg(long, delimiter = ',')]
        remove: Vec<String>,
        /// Machines to ask again to run, with commas between them: for those that were switched off by hand.
        #[arg(long, delimiter = ',')]
        start: Vec<String>,
        /// Waits until the hosts have done it, at most this many seconds [without a number: 600]. An image can take longer.
        #[arg(long)]
        wait: Option<u64>,
    }
}

/// Applies a description: shows what it would change, asks, and makes it the plan.
async fn apply(asked: Apply) -> Result<ExitCode> {
    let Apply { file, at, preview: seen, remove, start, wait } = asked;
    let text = read(&file)?;
    let mut client = Client::new(&at.server)?;
    let preview = look(&mut client, &text).await?;
    say(&harmless(&preview.to_string()))?;
    for name in &start {
        say(&harmless(&format!("vm.{name} is asked again to run.")))?;
    }
    if preview.changes.is_empty() && start.is_empty() {
        // Applying the same again is no mistake, whatever it was called before. The server is told all the same: from here on
        // it counts what is changed in another way.
        client.ask(&format!("description/apply?preview={}", preview.code), "application/json", Some(&text)).await?;
        return settle(&mut client, &text, wait, &preview, &start).await;
    }
    if let Some(seen) = seen.as_ref().filter(|seen| **seen != preview.code) {
        bail!("this is not what the preview {seen} showed: the cloud or the text has changed since");
    }
    let gone = preview.changes.iter().filter(|change| change.happens == Happens::Removed);
    let gone = gone.filter_map(|change| change.what.strip_prefix("vm."));
    let unnamed: Vec<&str> = gone.filter(|name| !remove.iter().any(|named| named == name)).collect();
    if !unnamed.is_empty() {
        let names = unnamed.join(",");
        bail!("machines would be removed – if that is meant, name them: --remove {}", harmless(&names));
    }
    if seen.is_none() {
        if !std::io::stdin().is_terminal() {
            bail!("nobody can be asked here – say what was looked at: --preview {}", harmless(&preview.code));
        }
        print!("\nApply this? Only \"yes\" does: ");
        std::io::stdout().flush()?;
        let mut answer = String::new();
        std::io::stdin().read_line(&mut answer)?;
        if answer.trim() != "yes" {
            say("Nothing was changed.")?;
            return Ok(ExitCode::FAILURE);
        }
    }
    let query = [("preview", &preview.code), ("remove", &remove.join(",")), ("start", &start.join(","))];
    let url = kernoid_http::Url::parse_with_params("http://x/", query)?;
    let path = format!("description/apply?{}", url.query().unwrap_or_default());
    client.ask(&path, "application/json", Some(&text)).await?;
    say("\nApplied.")?;
    settle(&mut client, &text, wait, &preview, &start).await
}

/// Waits until no host has anything left to do, and says what did not become as planned since `before`.
async fn settle(
    client: &mut Client,
    text: &str,
    wait: Option<u64>,
    before: &Preview,
    start: &[String],
) -> Result<ExitCode> {
    let Some(seconds) = wait else { return Ok(ExitCode::SUCCESS) };
    let until = Instant::now() + Duration::from_secs(seconds);
    let mut said = Vec::new();
    let now = loop {
        let now = look(client, text).await?;
        if now.pending != said {
            for Apart { what, note } in &now.pending {
                say(&harmless(&format!("  {what}: {note}")))?;
            }
            said.clone_from(&now.pending);
        }
        if now.pending.is_empty() || Instant::now() >= until {
            break now;
        }
        tokio::time::sleep(Duration::from_secs(2)).await;
    };
    if !now.pending.is_empty() {
        bail!("not done after {seconds} seconds; it goes on without this command");
    }
    // A machine somebody switched by hand before is not this command's failure; a host nobody hears from is.
    let touched = |what: &str| {
        let started = what.strip_prefix("vm.").is_some_and(|name| start.iter().any(|started| started == name));
        started || before.changes.iter().any(|change| change.what == what)
    };
    let failed =
        |apart: &&Apart| apart.what.starts_with("host.") || touched(&apart.what) || !before.apart.contains(apart);
    let failed: Vec<_> = now.apart.iter().filter(failed).collect();
    for Apart { what, note } in &failed {
        say(&harmless(&format!("  {what}: {note}")))?;
    }
    if !failed.is_empty() {
        bail!("this did not become as planned");
    }
    say("Every host has done its part.")?;
    Ok(ExitCode::SUCCESS)
}

async fn preview(file: &Path, at: &At, json: bool) -> Result<ExitCode> {
    let text = read(file)?;
    let preview = look(&mut Client::new(&at.server)?, &text).await?;
    match json {
        true => say(&serde_json::to_string_pretty(&preview)?)?,
        false => say(&harmless(&preview.to_string()))?,
    }
    Ok(if preview.changes.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(2) })
}

fn runtime() -> std::io::Result<tokio::runtime::Runtime> {
    tokio::runtime::Runtime::new()
}

/// `--wait` may stand without a number, which kernoid's `cli` has no way to say: it gets one here.
fn with_seconds(mut arguments: Vec<OsString>) -> Vec<OsString> {
    let options = arguments.iter().position(|argument| argument == "--").unwrap_or(arguments.len());
    for at in 0..options {
        let bare = |next: &OsString| next.as_encoded_bytes().starts_with(b"-");
        if arguments[at] == "--wait" && arguments.get(at + 1).is_none_or(bare) {
            arguments[at] = "--wait=600".into();
        }
    }
    arguments
}

fn arguments(given: Vec<OsString>, environment: impl Fn(&str) -> Option<OsString>) -> Result<Cli, Stop> {
    cli::read("uflosc", env!("CARGO_PKG_VERSION"), with_seconds(given), environment)
}

fn main() -> Result<ExitCode> {
    let cli = match arguments(std::env::args_os().skip(1).collect(), |name| std::env::var_os(name)) {
        Ok(cli) => cli,
        // Its code for a command line that cannot be read is 2, which says here that there are changes.
        Err(stop) => {
            stop.print();
            return Ok(if stop.code == 0 { ExitCode::SUCCESS } else { ExitCode::FAILURE });
        }
    };
    match cli.command {
        Command::Tui { data } => uflosc_tui::run(&mut data.open()?)?,
        Command::Serve { data, port, agents, updates, home, invite, config } => {
            serve(data, port, agents, updates, home.zip(invite), config)?
        }
        Command::Describe { at, json } => {
            let accept = if json { "application/json" } else { uflosc_api::TOML };
            let mut client = Client::new(&at.server)?;
            say(&runtime()?.block_on(client.ask("description", accept, None))?)?;
        }
        Command::Preview { file, at, json } => return runtime()?.block_on(preview(&file, &at, json)),
        Command::Apply { asked } => return runtime()?.block_on(apply(asked)),
        Command::List { kind, at } => runtime()?.block_on(commands::list(&at.server, &kind))?,
        Command::Show { name, at } => runtime()?.block_on(commands::show(&at.server, &name))?,
        Command::Start { vm, at } => runtime()?.block_on(commands::power(&at.server, &vm, true))?,
        Command::Stop { vm, at } => runtime()?.block_on(commands::power(&at.server, &vm, false))?,
        Command::Remove { vm, at, yes } => runtime()?.block_on(commands::remove(&at.server, &vm, yes))?,
        Command::Reach { from, to, service, at, json } => {
            let may = runtime()?.block_on(commands::reach(&at.server, &from, &to, &service, json))?;
            return Ok(if may { ExitCode::SUCCESS } else { ExitCode::from(2) });
        }
        Command::Since { at } => runtime()?.block_on(commands::since(&at.server))?,
        Command::History { at, limit } => runtime()?.block_on(commands::history(&at.server, limit))?,
        Command::Vpn { name, host, off, at } => runtime()?.block_on(vpn::vpn(&at.server, name.zip(host), off))?,
        Command::Enroll { name, system, file, key, at } => {
            runtime()?.block_on(vpn::enroll(&at.server, &name, &system, file.as_deref(), key.as_deref()))?
        }
        Command::Revoke { device, at } => runtime()?.block_on(vpn::revoke(&at.server, &device))?,
        Command::Login { at } => runtime()?.block_on(client::login(&at.server))?,
        Command::Logout { at } => runtime()?.block_on(client::logout(&at.server))?,
        Command::Openapi => println!("{}", uflosc_api::openapi()),
        Command::Commands => println!("{}", commands::description()?),
        Command::Licenses => cli::print_text(&licenses()),
    }
    Ok(ExitCode::SUCCESS)
}

#[cfg(test)]
mod tests;
