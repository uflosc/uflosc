// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line of uflosc: the management layer – the API with the web app, the terminal interface – and the API's
//! description. The agent that runs in the machines is a program of its own, `uflosc-agent`.

use std::{
    io::{IsTerminal, Write},
    net::{Ipv4Addr, SocketAddr},
    path::{Path, PathBuf},
    process::ExitCode,
    sync::Arc,
    time::{Duration, Instant},
};

use anyhow::Context;
use clap::{Args, Parser, Subcommand};
use serde::Deserialize;

use uflosc_api::{Access, Listen, Login, LoginSettings, MemorySessions, RelyingParty, Server};
use uflosc_app::{Invite, Workspace};
use uflosc_core::{Apart, Happens, Preview};

/// One way to run every machine and every cloud.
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
        /// This computer is a hypervisor of the cloud, under this name.
        #[arg(long, value_name = "NAME", requires = "invite")]
        home: Option<String>,
        /// Where to leave the invite for the agent of that hypervisor; empty once it has joined.
        #[arg(long, value_name = "FILE", requires = "home")]
        invite: Option<PathBuf>,
        /// A configuration in TOML: `listen`, `agents`, `agents_url` and the login with kernoid.
        #[arg(long, value_name = "FILE")]
        config: Option<PathBuf>,
    },
    /// Prints the cloud as it is planned, as a text to keep: networks, machines and rules in TOML. Asks a running
    /// management layer; one with a login cannot be asked yet.
    Describe {
        /// Where the management layer is.
        #[arg(long, value_name = "URL", default_value = "http://127.0.0.1:18110")]
        server: String,
        /// In JSON instead of TOML.
        #[arg(long)]
        json: bool,
    },
    /// Shows what would change if a description were the plan, and what follows. Changes nothing. Ends with 0 if nothing
    /// would change, 2 if something would, and 1 if something is wrong.
    Preview {
        /// The description in TOML, as `describe` writes it; `-` for the standard input.
        #[arg(value_name = "FILE")]
        file: PathBuf,
        /// Where the management layer is.
        #[arg(long, value_name = "URL", default_value = "http://127.0.0.1:18110")]
        server: String,
        /// In JSON, for programs.
        #[arg(long)]
        json: bool,
    },
    /// Makes a description the plan: shows what it would change, asks, and applies all of it at once. Ends with 0 if it
    /// is the plan now, else with 1.
    Apply(Apply),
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
    /// A file with the login's `client_secret`, to keep it out of the configuration.
    client_secret_file: Option<PathBuf>,
}

impl Config {
    fn read(path: &Path) -> anyhow::Result<Self> {
        let read =
            |path: &Path| std::fs::read_to_string(path).with_context(|| format!("cannot read {}", path.display()));
        let mut config: Config =
            toml::from_str(&read(path)?).with_context(|| format!("{} is not a configuration", path.display()))?;
        if let Some(file) = &config.client_secret_file {
            let login = config.login.as_mut().context("client_secret_file is there, but no [login]")?;
            let secret = read(file)?.trim().to_owned();
            if secret.is_empty() || login.client_secret.is_some() {
                anyhow::bail!("the login needs one client secret: {} is empty, or there is another", file.display());
            }
            login.client_secret = Some(secret);
        }
        Ok(config)
    }
}

/// Leaves the invite for the agent on this computer where only this user – and root – can read it.
fn leave(invite: Option<Invite>, file: &Path) -> anyhow::Result<()> {
    let text = invite.map(|invite| invite.encode()).unwrap_or_default();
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

fn serve(
    data: Data,
    port: u16,
    agents: Option<SocketAddr>,
    home: Option<(String, PathBuf)>,
    config: Option<PathBuf>,
) -> anyhow::Result<()> {
    // Why a login failed is for whoever runs the server, not for the browser: kernoid-auth says it here.
    tracing_subscriber::fmt().with_writer(std::io::stderr).without_time().with_ansi(false).init();
    let config = config.map_or_else(|| Ok(Config::default()), |path| Config::read(&path))?;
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
    let mut workspace = data.open()?;
    if let Some((name, file)) = home {
        let url = agents_url.as_deref().context("--home needs an address for agents")?;
        leave(workspace.invite_home(url, &name)?, &file)?;
    }
    let server = Server::new(workspace, access, agents_url);
    let ready = |listen: Listen| {
        println!("uflosc at http://{} – Ctrl-C ends", listen.people);
        if let Some(agents) = listen.agents {
            println!("agents at http://{agents}");
        }
    };
    tokio::runtime::Runtime::new()?.block_on(uflosc_api::serve(server, Listen { people, agents }, ready))?;
    Ok(())
}

/// Asks a management layer and gives back its answer, which has to be of the type `accept`.
async fn ask(server: &str, path: &str, accept: &str, toml: Option<&str>) -> anyhow::Result<String> {
    let client = reqwest::Client::builder()
        .timeout(Duration::from_secs(20))
        .redirect(reqwest::redirect::Policy::none())
        .user_agent(concat!("uflosc/", env!("CARGO_PKG_VERSION")))
        .build()?;
    let url = format!("{}/api/v1/{path}", server.trim_end_matches('/'));
    let request = match toml {
        None => client.get(url),
        Some(text) => client
            .post(url)
            .header("content-type", uflosc_api::TOML)
            .header(uflosc_api::CSRF_HEADER, "1")
            .body(text.to_owned()),
    };
    let response = request.header("accept", accept).send().await;
    let response = response.with_context(|| format!("no answer from {server} – does `uflosc serve` run there?"))?;
    let status = response.status();
    let kind = response.headers().get("content-type").and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    // Something else may answer with a page.
    let ours = kind.starts_with(accept);
    let text = response.text().await?;
    match status.as_u16() {
        200 if ours => Ok(text),
        204 => Ok(String::new()),
        401 => anyhow::bail!("{server} needs a login, which this command cannot do yet"),
        404 => anyhow::bail!("{server} does not know this: it is not uflosc, or an older one"),
        code => {
            #[derive(Deserialize)]
            struct Problem {
                error: String,
            }
            let said = serde_json::from_str::<Problem>(&text).map_or(text, |problem| problem.error);
            let said: String = said.chars().take(10_000).collect();
            match code {
                422 => anyhow::bail!("{}", harmless(&said)),
                _ => anyhow::bail!("{server} refused ({code}): {}", harmless(&said)),
            }
        }
    }
}

/// A text of somebody else for a terminal: without what would steer it.
fn harmless(text: &str) -> String {
    text.chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

/// Says a text on the standard output. Not with `print!`: a pipe that closes early is no reason to panic.
fn say(text: &str) -> std::io::Result<()> {
    writeln!(std::io::stdout(), "{}", text.trim_end())
}

fn read(file: &Path) -> anyhow::Result<String> {
    match file == Path::new("-") {
        true => std::io::read_to_string(std::io::stdin()).context("cannot read the standard input"),
        false => std::fs::read_to_string(file).with_context(|| format!("cannot read {}", file.display())),
    }
}

/// Asks what a text would change.
async fn look(server: &str, text: &str) -> anyhow::Result<Preview> {
    let answer = ask(server, "description/preview", "application/json", Some(text)).await?;
    serde_json::from_str(&answer).context("not a preview of uflosc")
}

/// How to apply a description.
#[derive(Debug, Args)]
struct Apply {
    /// The description in TOML, as `describe` writes it; `-` for the standard input, with --preview.
    #[arg(value_name = "FILE")]
    file: PathBuf,
    /// Where the management layer is.
    #[arg(long, value_name = "URL", default_value = "http://127.0.0.1:18110")]
    server: String,
    /// The code of a preview somebody has looked at: applies that and nothing else, without asking.
    #[arg(long, value_name = "CODE")]
    preview: Option<String>,
    /// Machines that may be removed, with commas between them. Without their names nothing is applied.
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    remove: Vec<String>,
    /// Machines to ask again to run, with commas between them: for those that were switched off by hand.
    #[arg(long, value_name = "NAMES", value_delimiter = ',')]
    start: Vec<String>,
    /// Waits until the hosts have done it, at most this many seconds [without a number: 600]. An image can take longer.
    #[arg(long, value_name = "SECONDS", num_args = 0..=1, default_missing_value = "600")]
    wait: Option<u64>,
}

/// Applies a description: shows what it would change, asks, and makes it the plan.
async fn apply(asked: Apply) -> anyhow::Result<ExitCode> {
    let Apply { file, server, preview: seen, remove, start, wait } = asked;
    let text = read(&file)?;
    let preview = look(&server, &text).await?;
    say(&harmless(&preview.to_string()))?;
    for name in &start {
        say(&harmless(&format!("vm.{name} is asked again to run.")))?;
    }
    if preview.changes.is_empty() && start.is_empty() {
        // Applying the same again is no mistake, whatever it was called before.
        return settle(&server, &text, wait, &preview, &start).await;
    }
    if let Some(seen) = seen.as_ref().filter(|seen| **seen != preview.code) {
        anyhow::bail!("this is not what the preview {seen} showed: the cloud or the text has changed since");
    }
    let gone = preview.changes.iter().filter(|change| change.happens == Happens::Removed);
    let gone = gone.filter_map(|change| change.what.strip_prefix("vm."));
    let unnamed: Vec<&str> = gone.filter(|name| !remove.iter().any(|named| named == name)).collect();
    if !unnamed.is_empty() {
        let names = unnamed.join(",");
        anyhow::bail!("machines would be removed – if that is meant, name them: --remove {}", harmless(&names));
    }
    if seen.is_none() {
        if !std::io::stdin().is_terminal() {
            anyhow::bail!("nobody can be asked here – say what was looked at: --preview {}", harmless(&preview.code));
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
    let url = reqwest::Url::parse_with_params("http://x/", query)?;
    let path = format!("description/apply?{}", url.query().unwrap_or_default());
    ask(&server, &path, "application/json", Some(&text)).await?;
    say("\nApplied.")?;
    settle(&server, &text, wait, &preview, &start).await
}

/// Waits until no host has anything left to do, and says what did not become as planned since `before`.
async fn settle(
    server: &str,
    text: &str,
    wait: Option<u64>,
    before: &Preview,
    start: &[String],
) -> anyhow::Result<ExitCode> {
    let Some(seconds) = wait else { return Ok(ExitCode::SUCCESS) };
    let until = Instant::now() + Duration::from_secs(seconds);
    let mut said = Vec::new();
    let now = loop {
        let now = look(server, text).await?;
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
        anyhow::bail!("not done after {seconds} seconds; it goes on without this command");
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
        anyhow::bail!("this did not become as planned");
    }
    say("Every host has done its part.")?;
    Ok(ExitCode::SUCCESS)
}

fn preview(file: &Path, server: &str, json: bool) -> anyhow::Result<ExitCode> {
    let text = read(file)?;
    let preview = tokio::runtime::Runtime::new()?.block_on(look(server, &text))?;
    match json {
        true => say(&serde_json::to_string_pretty(&preview)?)?,
        false => say(&harmless(&preview.to_string()))?,
    }
    Ok(if preview.changes.is_empty() { ExitCode::SUCCESS } else { ExitCode::from(2) })
}

fn main() -> anyhow::Result<ExitCode> {
    let cli = match Cli::try_parse() {
        Ok(cli) => cli,
        // 2, which clap ends with, says here that there are changes.
        Err(error) => {
            error.print()?;
            return Ok(if error.use_stderr() { ExitCode::FAILURE } else { ExitCode::SUCCESS });
        }
    };
    match cli.command {
        Command::Tui(data) => uflosc_tui::run(&mut data.open()?)?,
        Command::Serve { data, port, agents, home, invite, config } => {
            serve(data, port, agents, home.zip(invite), config)?
        }
        Command::Describe { server, json } => {
            let accept = if json { "application/json" } else { uflosc_api::TOML };
            say(&tokio::runtime::Runtime::new()?.block_on(ask(&server, "description", accept, None))?)?;
        }
        Command::Preview { file, server, json } => return preview(&file, &server, json),
        Command::Apply(asked) => return tokio::runtime::Runtime::new()?.block_on(apply(asked)),
        Command::Openapi => println!("{}", uflosc_api::openapi()),
    }
    Ok(ExitCode::SUCCESS)
}
