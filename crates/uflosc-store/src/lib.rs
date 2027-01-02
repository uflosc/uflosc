// SPDX-License-Identifier: AGPL-3.0-or-later
//! The journal of uflosc: every change of the cloud as an event of kernoid's log (`kernoid_core::log`), signed with the
//! cloud's hybrid key (`kernoid_crypt::signed`: Ed25519 and ML-DSA-65). The cloud is what its events make of it, so the
//! history is complete, and nobody can change it afterwards without the key.
//!
//! In its folder: `cloud.key` – the seed of the key –, `events.jsonl`, one signed event per line, and `people.json`, what
//! to call those who made them: a name can be changed and deleted, the journal cannot. In `addresses.json`, where the names
//! lead whose address changes: that is measured and not planned. Only `uflosc-service` uses it. OPEN: a database for large clouds (kernoid-db, once it is released), and several journals
//! that meet.

use std::{
    collections::BTreeMap,
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    net::{IpAddr, Ipv4Addr, Ipv6Addr},
    path::{Path, PathBuf},
    time::{SystemTime, UNIX_EPOCH},
};

use kernoid_core::{
    base64url, from_base64url,
    log::{Clock, Event, Log},
};
use kernoid_crypt::{
    pq::HybridKeys,
    signed::{Signed, device_of},
};
use serde::{Deserialize, Serialize};
use uflosc_core::{Change, Cloud};
use uflosc_protocol::CLOUD;

/// Why the journal cannot be opened or written.
#[derive(Debug, thiserror::Error)]
pub enum StoreError {
    /// A file.
    #[error("the journal: {0}")]
    Io(#[from] std::io::Error),
    /// Another program has the journal open.
    #[error("another uflosc has this cloud open")]
    Locked,
    /// The key's file does not hold one.
    #[error("cloud.key does not hold a key")]
    Key,
    /// An event that is not one of this cloud, was changed, or is missing.
    #[error("the journal is damaged at line {line}: {what}")]
    Damaged {
        /// The line in `events.jsonl`.
        line: usize,
        /// What is wrong.
        what: String,
    },
}

/// What an event holds: the change, and who made it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Entry {
    /// The change.
    #[serde(flatten)]
    pub change: Change,
    /// Who made it: the subject of a login, a guest, or `local`.
    pub by: String,
}

/// The last text that was made the plan.
#[derive(Debug, Clone)]
pub struct Applied {
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
    /// The cloud right after it.
    pub cloud: Cloud,
}

/// Milliseconds since 1970.
pub fn now_ms() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
}

/// The journal of one cloud. Without a folder it lives in memory, for tests and to look around.
#[derive(Debug)]
pub struct Journal {
    keys: HybridKeys,
    log: Log,
    clock: Clock,
    file: Option<File>,
    applied: Option<Applied>,
    /// What things were called that are gone, by id.
    gone: BTreeMap<String, String>,
    /// What to call people, by the subject of their login, and the file they are kept in.
    people: BTreeMap<String, String>,
    people_file: Option<PathBuf>,
    /// The addresses that were reported, by the id of what they belong to, and the file they are kept in.
    addresses: BTreeMap<String, Addresses>,
    addresses_file: Option<PathBuf>,
}

/// Where something is reached that was not planned but reported.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Addresses {
    /// Its address of IPv4.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv4: Option<Ipv4Addr>,
    /// Its address of IPv6.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub ipv6: Option<Ipv6Addr>,
    /// Since when, in milliseconds since 1970.
    pub changed_ms: u64,
}

impl Addresses {
    /// All of them.
    pub fn all(&self) -> impl Iterator<Item = IpAddr> + use<> {
        let v4 = self.ipv4.map(IpAddr::from);
        v4.into_iter().chain(self.ipv6.map(IpAddr::from))
    }
}

/// Writes a file only its owner may read, beside it first, so that it is never half there.
fn replace(path: &Path, content: &impl Serialize) -> std::io::Result<()> {
    let new = path.with_extension("new");
    let mut file = private(&new)?;
    file.set_len(0)?;
    file.write_all(&serde_json::to_vec_pretty(content)?)?;
    std::fs::rename(new, path)
}

/// Opens a file only its owner may read.
fn private(path: &Path) -> std::io::Result<File> {
    let mut options = OpenOptions::new();
    options.read(true).write(true).create(true).truncate(false);
    #[cfg(unix)]
    std::os::unix::fs::OpenOptionsExt::mode(&mut options, 0o600);
    options.open(path)
}

impl Journal {
    /// An empty journal in memory.
    pub fn memory() -> Self {
        let keys = HybridKeys::generate(CLOUD);
        Self::empty(keys)
    }

    fn empty(keys: HybridKeys) -> Self {
        let clock = Clock::new(device_of(keys.verifying()));
        let (gone, people, addresses) = (BTreeMap::new(), BTreeMap::new(), BTreeMap::new());
        Journal {
            keys,
            log: Log::new(),
            clock,
            file: None,
            applied: None,
            gone,
            people,
            people_file: None,
            addresses,
            addresses_file: None,
        }
    }

    /// Opens the journal in `folder` – made if it is not there – and returns the cloud its events make.
    pub fn open(folder: &Path) -> Result<(Self, Cloud), StoreError> {
        std::fs::create_dir_all(folder)?;
        let mut file = private(&folder.join("events.jsonl"))?;
        file.try_lock().map_err(|error| match error {
            std::fs::TryLockError::WouldBlock => StoreError::Locked,
            std::fs::TryLockError::Error(error) => error.into(),
        })?;
        let mut content = Vec::new();
        file.read_to_end(&mut content)?;
        let keys = Self::keys(folder, content.is_empty())?;
        let mut journal = Self::empty(keys);
        let mut cloud = Cloud::default();
        // A line without its end was cut off while it was written: that change was never confirmed.
        let whole = content.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
        let mut lines = 0;
        for line in content[..whole].split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
            lines += 1;
            let (time_ms, change) = journal.read(line).map_err(|what| StoreError::Damaged { line: lines, what })?;
            let text = matches!(change, Change::Many { .. });
            journal.goes(&cloud, &change);
            cloud.apply(change);
            if text {
                journal.applied = Some(Applied { time_ms, cloud: cloud.clone() });
            }
        }
        if let Some(problem) = journal.log.verify().first() {
            return Err(StoreError::Damaged { line: lines, what: problem.to_string() });
        }
        if whole < content.len() {
            file.set_len(whole as u64)?;
        }
        file.seek(SeekFrom::End(0))?;
        if let Some(latest) = journal.log.latest().cloned() {
            journal.clock.observe(&latest, now_ms());
        }
        journal.file = Some(file);
        // Without it, or if it cannot be read, people are called by their subjects.
        let people = folder.join("people.json");
        let known = std::fs::read(&people).ok().and_then(|text| serde_json::from_slice(&text).ok());
        (journal.people, journal.people_file) = (known.unwrap_or_default(), Some(people));
        // Without this one a name leads nowhere until it is reported again.
        let addresses = folder.join("addresses.json");
        let known = std::fs::read(&addresses).ok().and_then(|text| serde_json::from_slice(&text).ok());
        (journal.addresses, journal.addresses_file) = (known.unwrap_or_default(), Some(addresses));
        let moves = |id: &String| cloud.hosts.get(id).is_some_and(|host| host.changing.is_some());
        journal.keep_addresses(|id| cloud.dynamics.contains_key(id) || moves(id))?;
        Ok((journal, cloud))
    }

    /// The key of the cloud in `folder`; a new one only for a journal without events.
    fn keys(folder: &Path, new: bool) -> Result<HybridKeys, StoreError> {
        let mut file = private(&folder.join("cloud.key"))?;
        let mut text = String::new();
        file.read_to_string(&mut text)?;
        if text.is_empty() && new {
            let keys = HybridKeys::generate(CLOUD);
            writeln!(file, "{}", base64url(&keys.seed()))?;
            file.sync_all()?;
            return Ok(keys);
        }
        let seed = from_base64url(text.trim()).and_then(|seed| seed.try_into().ok()).ok_or(StoreError::Key)?;
        Ok(HybridKeys::from_seed(CLOUD, seed))
    }

    fn read(&mut self, line: &[u8]) -> Result<(u64, Change), String> {
        let signed = Signed::read(line).map_err(|e| e.to_string())?;
        signed.verify(CLOUD, self.keys.verifying()).map_err(|e| e.to_string())?;
        let entry: Entry = signed.event().payload().map_err(|e| e.to_string())?;
        let (_, new) = self.log.receive(signed.event_canonical()).map_err(|e| e.to_string())?;
        if new { Ok((signed.event().time.wall_ms, entry.change)) } else { Err("the same event twice".into()) }
    }

    /// Writes a change: signed, and on the disk when this returns.
    pub fn append(&mut self, entry: &Entry) -> Result<(), StoreError> {
        let damaged = |what: String| StoreError::Damaged { line: 0, what };
        let (seq, prev) = self.log.chain_head(self.clock.device());
        let event = Event::new(self.clock.now(now_ms()), seq, prev, entry).map_err(|e| damaged(e.to_string()))?;
        let signed = Signed::sign(event.clone(), &self.keys).map_err(|e| damaged(e.to_string()))?;
        if let Some(file) = &mut self.file {
            let end = file.stream_position()?;
            let mut line = signed.to_canonical();
            line.push(b'\n');
            if let Err(error) = file.write_all(&line).and_then(|()| file.sync_data()) {
                // Nothing of a change that did not get through stays behind.
                let _ = file.set_len(end).and_then(|()| file.seek(SeekFrom::Start(end)));
                return Err(error.into());
            }
        }
        self.log.insert(event).map_err(|e| damaged(e.to_string()))?;
        Ok(())
    }

    /// The last text that was made the plan before the journal was opened. Asked once: it is not kept here.
    pub fn take_applied(&mut self) -> Option<Applied> {
        self.applied.take()
    }

    /// The keys of the cloud.
    pub fn cloud_keys(&self) -> &HybridKeys {
        &self.keys
    }

    /// Remembers what those things are called that this change takes out of the cloud. Before it is applied.
    pub fn goes(&mut self, cloud: &Cloud, change: &Change) {
        match change {
            Change::NetworkRemoved { id }
            | Change::VmRemoved { id }
            | Change::RuleRemoved { id }
            | Change::RecordRemoved { id }
            | Change::TransferRemoved { id }
            | Change::CopyRemoved { id }
            | Change::DynamicRemoved { id }
            | Change::AnnouncementRemoved { id }
            | Change::RedirectRemoved { id }
            | Change::DeviceRemoved { id }
            | Change::HostRemoved { id }
            | Change::GuestRemoved { id } => self.gone.extend(cloud.name_of(id).map(|name| (id.clone(), name))),
            Change::Many { changes } => changes.iter().for_each(|change| self.goes(cloud, change)),
            _ => {}
        }
    }

    /// What something was called that is gone.
    pub fn gone(&self, id: &str) -> Option<&String> {
        self.gone.get(id)
    }

    /// What to call somebody, by the subject of their login.
    pub fn person(&self, subject: &str) -> Option<&String> {
        self.people.get(subject)
    }

    /// Remembers what to call somebody.
    pub fn call(&mut self, subject: &str, name: &str) -> Result<(), StoreError> {
        if self.person(subject).is_some_and(|known| known == name) {
            return Ok(());
        }
        self.people.insert(subject.to_owned(), name.to_owned());
        let Some(path) = &self.people_file else { return Ok(()) };
        Ok(replace(path, &self.people)?)
    }

    /// The addresses that were reported for something.
    pub fn addresses(&self, id: &str) -> Option<&Addresses> {
        self.addresses.get(id)
    }

    /// Remembers the addresses that were reported for something. If that cannot be written, they are not taken.
    pub fn set_addresses(&mut self, id: &str, addresses: Addresses) -> Result<(), StoreError> {
        let mut all = self.addresses.clone();
        all.insert(id.to_owned(), addresses);
        if let Some(path) = &self.addresses_file {
            replace(path, &all)?;
        }
        self.addresses = all;
        Ok(())
    }

    /// Forgets the addresses of everything else than this.
    pub fn keep_addresses(&mut self, there: impl Fn(&String) -> bool) -> Result<(), StoreError> {
        let before = self.addresses.len();
        self.addresses.retain(|id, _| there(id));
        match &self.addresses_file {
            Some(path) if self.addresses.len() < before => Ok(replace(path, &self.addresses)?),
            _ => Ok(()),
        }
    }

    /// The latest changes before the one with this number, newest first: the number, from 1 on, when in milliseconds since
    /// 1970, and what.
    pub fn page(&self, before: Option<u64>, most: usize) -> Vec<(u64, u64, Entry)> {
        let events = (1..).zip(self.log.ordered()).filter(|(number, _)| before.is_none_or(|before| *number < before));
        let events: Vec<_> = events.collect();
        let latest = events.into_iter().rev().take(most);
        latest.filter_map(|(number, (_, event))| Some((number, event.time.wall_ms, event.payload().ok()?))).collect()
    }

    /// The latest changes, newest first: when in milliseconds since 1970, and what.
    pub fn latest(&self, most: usize) -> Vec<(u64, Entry)> {
        self.page(None, most).into_iter().map(|(_, time_ms, entry)| (time_ms, entry)).collect()
    }
}

#[cfg(test)]
mod tests;
