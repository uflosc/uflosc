// SPDX-License-Identifier: AGPL-3.0-or-later
//! The parts of the agent: its state, joining, and one round of reporting and applying. `main.rs` is the program.

use std::{io, path::PathBuf, time::Duration};

use kernoid_core::{Sha256Hash, base64url, from_base64url};
use kernoid_crypt::{Domain, pq::HybridKeys};
use kernoid_runtime::{
    bail,
    error::{Context, Result},
};
use serde::{Deserialize, Serialize};
use uflosc_protocol::{
    AGENT, CLOUD, Envelope, Invite, JOIN_PATH, Join, Message, Orders, ProtocolError, REPORT_EVERY_S, REPORT_PATH,
    Report, Welcome,
};

pub mod facts;
pub mod link;
pub mod settings;
pub mod wireguard;

use link::Desk;

/// The most an answer of the cloud may be.
const ANSWER_MAX: usize = 1024 * 1024;

/// Milliseconds since 1970.
pub fn now_ms() -> u64 {
    let since = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH);
    since.map_or(0, |since| u64::try_from(since.as_millis()).unwrap_or(u64::MAX))
}

/// An agent that has joined: which cloud, who it is there, and its key.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Agent {
    /// Where the cloud is.
    pub url: String,
    /// The identity of the cloud's key: nobody else is obeyed.
    pub cloud: Sha256Hash,
    /// The guest it is.
    pub guest: String,
    /// The seed of its key, base64url.
    seed: String,
    /// The name omaflake gave the machine.
    pub vm: Option<String>,
    /// The computer it runs on.
    pub host: Option<String>,
    /// Whether the cloud may change its settings.
    pub remote_settings: bool,
}

impl std::fmt::Debug for Agent {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Agent").field("url", &self.url).field("guest", &self.guest).finish_non_exhaustive()
    }
}

/// Where an agent keeps what it is.
#[derive(Debug, Clone)]
pub struct State(PathBuf);

impl State {
    /// The state in this folder.
    pub fn new(folder: PathBuf) -> Self {
        State(folder.join("agent.json"))
    }

    /// The agent, if it has joined.
    pub fn load(&self) -> Result<Option<Agent>> {
        match std::fs::read(&self.0) {
            Err(error) if error.kind() == io::ErrorKind::NotFound => Ok(None),
            read => Ok(Some(serde_json::from_slice(&read?).context("the agent's state cannot be read")?)),
        }
    }

    /// Keeps the agent, readable by its user only.
    pub fn save(&self, agent: &Agent) -> Result<()> {
        settings::write_private(&self.0, &serde_json::to_vec_pretty(agent)?).context("the agent's state")
    }
}

/// What an agent asks the cloud with.
pub fn client() -> Result<kernoid_http::Client> {
    // Follows no redirect.
    let client = kernoid_http::Client::builder().timeout(Duration::from_secs(20));
    Ok(client.user_agent(concat!("uflosc-agent/", env!("CARGO_PKG_VERSION"))).build()?)
}

/// Sends a message and reads the cloud's answer, which has to be signed with the key `cloud` names.
pub async fn ask<M: Message>(url: &str, path: &str, message: &Envelope, cloud: &Sha256Hash) -> Result<M> {
    ask_with(&client()?, url, path, message, cloud).await
}

/// The same with a client that is there already, whose connections are used again.
pub async fn ask_with<M: Message>(
    client: &kernoid_http::Client,
    url: &str,
    path: &str,
    message: &Envelope,
    cloud: &Sha256Hash,
) -> Result<M> {
    let request = client.post(format!("{url}{path}")).header("content-type", "application/json");
    let mut response =
        request.body(serde_json::to_vec(message)?).send().await.context("the cloud cannot be reached")?;
    let mut body = Vec::new();
    while let Some(chunk) = response.chunk().await? {
        if body.len() + chunk.len() > ANSWER_MAX {
            bail!("the answer is too long");
        }
        body.extend_from_slice(&chunk);
    }
    if !response.status().is_success() {
        #[derive(Deserialize)]
        struct Problem {
            error: String,
        }
        let problem = serde_json::from_slice::<Problem>(&body).map(|problem| problem.error).unwrap_or_default();
        // It is shown in a terminal and a log.
        let problem: String = problem.chars().filter(|c| !c.is_control()).take(300).collect();
        bail!("the cloud refused ({}): {problem}", response.status().as_u16());
    }
    let answer: Envelope = serde_json::from_slice(&body).context("not an answer of uflosc")?;
    let (answer, key) = answer.open::<M>(CLOUD)?;
    if key.id() != *cloud {
        return Err(ProtocolError::Cloud.into());
    }
    Ok(answer)
}

impl Agent {
    fn keys(&self) -> Result<HybridKeys> {
        let seed = from_base64url(&self.seed).and_then(|seed| seed.try_into().ok()).context("the agent's key")?;
        let domain: Domain = AGENT;
        Ok(HybridKeys::from_seed(domain, seed))
    }

    /// Joins the cloud of an invite. `before` is who the agent was: in the same cloud it keeps its key.
    pub async fn join(before: Option<Agent>, invite: &str, remote_settings: bool) -> Result<Agent> {
        let invite = Invite::decode(invite)?;
        let url = kernoid_http::Url::parse(&invite.url).context("the address in the invite")?;
        let before = before.filter(|before| before.cloud == invite.cloud);
        let keys = before.as_ref().map_or_else(|| Ok(HybridKeys::generate(AGENT)), Agent::keys)?;
        // omaflake says what it calls the machine and the computer; later calls by hand do not know it.
        let said = |name: &str| std::env::var(name).ok().filter(|value| !value.is_empty());
        let vm = said("OMAFLAKE_VM").or_else(|| before.as_ref()?.vm.clone());
        let host = said("OMAFLAKE_HOST").or_else(|| before.as_ref()?.host.clone());
        let facts = facts::gather(&url, vm.clone(), host.clone());
        let join = Join { invite: invite.id, time_ms: now_ms(), facts };
        let message = Envelope::seal(&join, &keys).with_proof(&invite.secret);
        let welcome: Welcome = ask(&invite.url, JOIN_PATH, &message, &invite.cloud).await?;
        if welcome.answers_ms != join.time_ms {
            bail!("the answer is to another question");
        }
        let seed = base64url(&keys.seed());
        Ok(Agent { url: invite.url, cloud: invite.cloud, guest: welcome.guest, seed, vm, host, remote_settings })
    }

    /// Reports once and returns what the cloud wants.
    pub async fn report(&self, last: &Outcome, link_key: Option<String>) -> Result<Orders> {
        let facts = facts::gather(&kernoid_http::Url::parse(&self.url)?, self.vm.clone(), self.host.clone());
        let Outcome { applied, problem } = last.clone();
        let report = Report { guest: self.guest.clone(), time_ms: now_ms(), facts, applied, problem, link_key };
        let orders: Orders = ask(&self.url, REPORT_PATH, &Envelope::seal(&report, &self.keys()?), &self.cloud).await?;
        if orders.guest != self.guest || orders.answers_ms != report.time_ms {
            bail!("the answer is to another question");
        }
        Ok(orders)
    }
}

/// What came of the last settings: which they were, or why not.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Outcome {
    /// The settings that are applied.
    pub applied: Option<Sha256Hash>,
    /// Why the settings could not be applied.
    pub problem: Option<String>,
}

/// Reports what came of the last settings, and applies the ones that come back.
pub async fn round(agent: &Agent, last: &Outcome, home: &std::path::Path, desk: &Desk) -> Result<Outcome> {
    // Whoever lets the cloud change nothing gets no link either, and keeps the one there is.
    let key = desk.key().filter(|_| agent.remote_settings);
    let orders = agent.report(last, key).await?;
    let Some(wanted) = orders.settings else { return Ok(Outcome::default()) };
    if !agent.remote_settings {
        return Ok(Outcome { applied: None, problem: Some("remote settings are switched off in this machine".into()) });
    }
    let done = match settings::apply(&wanted, home) {
        Ok(()) => desk.ask(wanted.link.as_ref()).await,
        Err(error) => Err(error.into()),
    };
    Ok(match done {
        Ok(()) => Outcome { applied: Some(wanted.revision()), problem: None },
        Err(error) => Outcome { applied: None, problem: Some(format!("{error:#}").chars().take(300).collect()) },
    })
}

/// How long to wait after so many failures in a row, in seconds: soon at first – at the start of a machine its network
/// is often a moment behind –, then no more often than usual.
pub fn retry_after(failures: u32, usual: u64) -> u64 {
    2u64.saturating_pow(failures.saturating_sub(1)).min(usual)
}

/// Reports and applies until interrupted.
pub async fn run(state: &State, desk: &Desk) -> Result<()> {
    let home = facts::home().context("no home folder")?;
    let mut last = Outcome::default();
    let mut failures = 0;
    let mut said = String::new();
    // Says something once, not at every round.
    let mut say = |text: String| {
        if text != said {
            eprintln!("{text}");
            said = text;
        }
    };
    loop {
        let mut wait = REPORT_EVERY_S;
        // Read again every time: an invite may have come, or the switch changed.
        match state.load() {
            Err(error) => say(format!("{error:#}")),
            Ok(None) => {
                say("waiting for an invite".into());
                wait = 5;
            }
            Ok(Some(agent)) => match round(&agent, &last, &home, desk).await {
                Ok(outcome) => {
                    failures = 0;
                    say(format!("guest {} of the cloud at {}", agent.guest, agent.url));
                    if outcome != last {
                        // The cloud hears at once what came of it.
                        (last, wait) = (outcome, 1);
                    }
                }
                Err(error) => {
                    say(format!("{error:#}"));
                    failures += 1;
                    wait = retry_after(failures, REPORT_EVERY_S);
                }
            },
        }
        tokio::select! {
            () = tokio::time::sleep(Duration::from_secs(wait)) => {}
            signal = tokio::signal::ctrl_c() => return Ok(signal?),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_failure_is_tried_again_soon_and_then_as_usual() {
        assert_eq!([1, 2, 3, 5, 6, 100].map(|failures| retry_after(failures, 30)), [1, 2, 4, 16, 30, 30]);
    }
}
