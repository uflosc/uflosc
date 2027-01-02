// SPDX-License-Identifier: AGPL-3.0-or-later
//! What happened in the cloud by itself: a machine that runs, a host that says nothing any more, a certificate that does
//! not come. The reports of the agents say how things are; here is what is different from the report before. Only the
//! latest are kept, in memory: after a restart of the management layer it starts anew, and the journal knows nothing of it.

use std::collections::{BTreeMap, BTreeSet, VecDeque};

use serde::{Deserialize, Serialize};
use uflosc_protocol::{HostFacts, Machine, Phase};

/// How many are kept.
const KEPT: usize = 2000;

/// What an event is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum EventAbout {
    /// A host, by its id.
    Host,
    /// A machine, by its id.
    Vm,
    /// A system that joined, by its id.
    Guest,
    /// A web address, by its name.
    Way,
    /// A port of the host.
    Port,
    /// A zone of DNS the host fetches from elsewhere, by its name.
    Zone,
    /// A name at a provider elsewhere that the host tells its address for.
    Announcement,
}

/// How it is since.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
#[serde(rename_all = "lowercase")]
pub enum EventState {
    /// Its agent reports.
    Online,
    /// Its agent does not report any more.
    Offline,
    /// The agent is making, starting or stopping it.
    Working,
    /// It runs.
    Running,
    /// It is off.
    Stopped,
    /// It is not on the host any more.
    Gone,
    /// Something is wrong; the text says what.
    Problem,
    /// What was wrong is not wrong any more.
    Solved,
}

/// Something that happened.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Event {
    /// Grows from one to the next, also over a restart.
    pub id: u64,
    /// When, in milliseconds since 1970, by the cloud's clock.
    pub time_ms: u64,
    /// The host that said it, or that it is about; none: a guest did.
    pub host: Option<String>,
    /// About what.
    pub about: (EventAbout, String),
    /// How it is since.
    pub state: EventState,
    /// What is wrong, or what is being done, in the words of the agent.
    pub text: Option<String>,
}

/// What is wrong, by what it is about.
type Problems = BTreeMap<(EventAbout, String), String>;

/// The latest events, and what is needed to see the next.
#[derive(Debug, Default)]
pub(crate) struct Events {
    latest: VecDeque<Event>,
    last: u64,
    /// Who did not report in time, as it was said here.
    silent: BTreeSet<(EventAbout, String)>,
}

/// What an agent on a host complains about.
pub(crate) fn problems(
    host: &str,
    facts: &HostFacts,
    machines: &[Machine],
    more: impl Iterator<Item = ((EventAbout, String), String)>,
) -> Problems {
    let own = facts.problem.iter().map(|problem| ((EventAbout::Host, host.to_owned()), problem.clone()));
    let ways = facts.ways.iter().map(|way| ((EventAbout::Way, way.name.clone()), way.problem.clone()));
    let ports = facts.ports.iter().map(|port| ((EventAbout::Port, port.port.to_string()), port.problem.clone()));
    let machines =
        machines.iter().filter_map(|one| Some(((EventAbout::Vm, one.id.clone()), one.problem.as_ref()?.clone())));
    own.chain(ways).chain(ports).chain(more).chain(machines).collect()
}

impl Events {
    /// Those after the one with this number, oldest first; if there are more than `most`, the latest of them.
    pub fn after(&self, after: u64, most: usize) -> Vec<Event> {
        let from = self.latest.partition_point(|event| event.id <= after);
        let from = from.max(self.latest.len().saturating_sub(most));
        self.latest.range(from..).cloned().collect()
    }

    fn add(
        &mut self,
        time_ms: u64,
        host: Option<&str>,
        about: (EventAbout, String),
        state: EventState,
        text: Option<String>,
    ) {
        // The time as a number goes on growing when the management layer starts anew.
        self.last = time_ms.max(self.last + 1);
        let (id, host) = (self.last, host.map(str::to_owned));
        self.latest.push_back(Event { id, time_ms, host, about, state, text });
        if self.latest.len() > KEPT {
            self.latest.pop_front();
        }
    }

    /// Somebody reported: `new` if nobody heard of them since the start.
    pub fn heard(&mut self, now_ms: u64, host: Option<&str>, about: (EventAbout, String), new: bool) {
        if self.silent.remove(&about) || new {
            self.add(now_ms, host, about, EventState::Online, None);
        }
    }

    /// Somebody should have reported by then and did not.
    pub fn missed(&mut self, due_ms: u64, host: Option<&str>, about: (EventAbout, String)) {
        if self.silent.insert(about.clone()) {
            self.add(due_ms, host, about, EventState::Offline, None);
        }
    }

    /// Nobody waits for others any more.
    pub fn wait_for(&mut self, known: impl Fn(&EventAbout, &str) -> bool) {
        self.silent.retain(|(about, id)| known(about, id));
    }

    /// What is wrong now and was not, or differently, and what is not wrong any more.
    pub fn compare(&mut self, now_ms: u64, host: Option<&str>, before: &Problems, now: &Problems) {
        for (about, text) in now.iter().filter(|(about, text)| before.get(*about) != Some(*text)) {
            self.add(now_ms, host, about.clone(), EventState::Problem, Some(text.clone()));
        }
        for about in before.keys().filter(|about| !now.contains_key(*about)) {
            self.add(now_ms, host, about.clone(), EventState::Solved, None);
        }
    }

    /// How the machines of a host are now and were not.
    pub fn machines(&mut self, now_ms: u64, host: &str, before: &[Machine], now: &[Machine]) {
        let phase = |list: &[Machine], id: &str| list.iter().find(|one| one.id == id).map(|one| one.phase);
        for one in now {
            let was = phase(before, &one.id).unwrap_or(Phase::Missing);
            if was == one.phase {
                continue;
            }
            let state = match one.phase {
                Phase::Working => EventState::Working,
                Phase::Running => EventState::Running,
                Phase::Stopped => EventState::Stopped,
                Phase::Missing => EventState::Gone,
            };
            self.add(now_ms, Some(host), (EventAbout::Vm, one.id.clone()), state, one.doing.clone());
        }
        for one in before {
            if one.phase != Phase::Missing && phase(now, &one.id).is_none() {
                self.add(now_ms, Some(host), (EventAbout::Vm, one.id.clone()), EventState::Gone, None);
            }
        }
    }
}
