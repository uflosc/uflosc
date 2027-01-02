// SPDX-License-Identifier: AGPL-3.0-or-later
//! The consoles of machines: who may open one, where that goes at all, and what is written down about it – who, which
//! machine, from when until when and why it ended. Never what was typed or shown. The images of uflosc log in by themselves
//! there: a console is root in the machine, so it is for admins.

use kernoid_core::{base64url, from_base64url};
use kernoid_crypt::{
    pq::{self, HybridReceivingKey},
    seal::Key,
};
use uflosc_core::{Change, ConsoleEnd, DomainError, Driver};
use uflosc_protocol::{
    CLOCK_SKEW_MS, ConsoleAnswer, ConsoleAsk, ConsoleOpen, Envelope, HOST, Phase, ProtocolError, console_context,
};

use crate::{Actor, AppError, Result, Workspace, new_id, now_ms};

/// Whoever closes the consoles nobody closed.
const RESTART: &str = "uflosc";

/// A session with the console of a machine, as it was opened.
#[derive(Debug)]
pub struct Console {
    /// The host that carries it.
    pub host: String,
    /// What its agent is told.
    pub open: ConsoleOpen,
    /// The key of the session.
    pub key: Key,
}

impl Workspace {
    /// Why the console of a machine cannot be opened now, by whomever; none: it can.
    pub fn console_problem(&self, vm: &str) -> Option<&'static str> {
        self.console_at(vm).err()
    }

    /// Where the console of a machine is: the host, and what a key for it is sealed to.
    fn console_at(&self, vm: &str) -> std::result::Result<(&str, &str), &'static str> {
        if self.cloud.consoles_off {
            return Err("the consoles of this cloud are switched off");
        }
        let vm = self.cloud.vms.get(vm).ok_or("there is no such machine")?;
        if self.cloud.no_console.contains(&vm.id) {
            return Err("the console of this machine is switched off");
        }
        let host = vm.host.as_ref().and_then(|host| self.cloud.hosts.get(host)).ok_or("the machine has no host")?;
        if host.driver == Driver::Omaflake {
            return Err("its host runs it with omaflake, whose consoles uflosc cannot open");
        }
        let presence = self.hosts.get(&host.id).filter(|presence| presence.online(now_ms()));
        let presence = presence.ok_or("the agent of its host is silent")?;
        let machine = presence.machines.iter().find(|machine| machine.id == vm.id);
        let machine = machine.ok_or("uflosc has not made the machine, so it cannot open its console")?;
        let to = presence.consoles.as_ref().ok_or("the agent of its host is from before there were consoles")?;
        if machine.phase != Phase::Running {
            return Err("the machine is off");
        }
        match machine.console {
            true => Ok((&host.id, to)),
            false => Err("the machine runs since before there were consoles: it gets one with its next start"),
        }
    }

    /// Whether somebody may open the console of a machine now.
    pub fn may_open_console(&self, actor: &Actor, vm: &str) -> Result<()> {
        if !actor.opens_consoles() {
            return Err(AppError::Forbidden("admin"));
        }
        self.cloud.vms.get(vm).ok_or_else(|| DomainError::Missing("machine", vm.to_owned()))?;
        self.console_at(vm).map(drop).map_err(AppError::Conflict)
    }

    /// Opens the console of a machine for somebody, and writes that down.
    pub fn open_console(&mut self, actor: &Actor, vm: &str) -> Result<Console> {
        self.may_open_console(actor, vm)?;
        let (host, to) = self.console_at(vm).map_err(AppError::Conflict)?;
        let (session, vm) = (new_id(), vm.to_owned());
        let key = Key::random().map_err(|_| ProtocolError::Random)?;
        let to = HybridReceivingKey(from_base64url(to).ok_or(ProtocolError::Format)?);
        let sealed = pq::seal(HOST, &to, &console_context(&session, &vm), key.as_bytes());
        let sealed = base64url(&sealed.map_err(|_| ProtocolError::Format)?);
        let host = host.to_owned();
        self.change(actor, Change::ConsoleOpened { session: session.clone(), vm: vm.clone() })?;
        Ok(Console { host, open: ConsoleOpen { session, vm, key: sealed }, key })
    }

    /// Writes down that a console is closed again.
    pub fn close_console(&mut self, by: &str, session: &str, why: ConsoleEnd) -> Result<()> {
        let vm = self.cloud.consoles.get(session).cloned();
        let vm = vm.ok_or_else(|| DomainError::Missing("console", session.to_owned()))?;
        self.write(by, Change::ConsoleClosed { session: session.to_owned(), vm, why })
    }

    /// After a start no console is open any more, whatever the journal says.
    pub(crate) fn close_all_consoles(&mut self) -> Result<()> {
        for session in self.cloud.consoles.keys().cloned().collect::<Vec<_>>() {
            self.close_console(RESTART, &session, ConsoleEnd::Restart)?;
        }
        Ok(())
    }

    /// What the agent of a host asks about consoles.
    pub fn hear_console(&self, envelope: &Envelope) -> Result<ConsoleAsk> {
        let asked: ConsoleAsk = envelope.peek()?;
        if self.cloud.host_agents.get(&asked.host) != Some(&envelope.key) {
            return Err(AppError::Refused("not the agent of a host of this cloud (any more) – join again"));
        }
        let (ask, _) = envelope.open::<ConsoleAsk>(HOST)?;
        if !ask.is_short() {
            return Err(ProtocolError::Format.into());
        }
        if ask.time_ms.abs_diff(now_ms()) > CLOCK_SKEW_MS {
            return Err(AppError::Refused("the host's clock is more than five minutes off"));
        }
        Ok(ask)
    }

    /// The answer, signed.
    pub fn answer_console(&self, answer: &ConsoleAnswer) -> Envelope {
        Envelope::seal(answer, self.keys())
    }
}
