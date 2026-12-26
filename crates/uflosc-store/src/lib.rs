// SPDX-License-Identifier: AGPL-3.0-or-later
//! The journal of uflosc: every change of the cloud as an event of kernoid's log (`kernoid_base::log`), signed with the
//! cloud's hybrid key (`kernoid_crypt::signed`: Ed25519 and ML-DSA-65). The cloud is what its events make of it, so the
//! history is complete, and nobody can change it afterwards without the key.
//!
//! In its folder: `cloud.key` – the seed of the key – and `events.jsonl`, one signed event per line. Only
//! `uflosc-service` uses it. OPEN: a database for large clouds (kernoid-db, once it is released), and several journals
//! that meet.

use std::{
    fs::{File, OpenOptions},
    io::{Read, Seek, SeekFrom, Write},
    path::Path,
    time::{SystemTime, UNIX_EPOCH},
};

use kernoid_base::{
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
        let clock = Clock::new(device_of(keys.verifying()));
        Journal { keys, log: Log::new(), clock, file: None, applied: None }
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
        let clock = Clock::new(device_of(keys.verifying()));
        let mut journal = Journal { keys, log: Log::new(), clock, file: None, applied: None };
        let mut cloud = Cloud::default();
        // A line without its end was cut off while it was written: that change was never confirmed.
        let whole = content.iter().rposition(|&b| b == b'\n').map_or(0, |at| at + 1);
        let mut lines = 0;
        for line in content[..whole].split(|&b| b == b'\n').filter(|line| !line.is_empty()) {
            lines += 1;
            let (time_ms, change) = journal.read(line).map_err(|what| StoreError::Damaged { line: lines, what })?;
            let text = matches!(change, Change::Many { .. });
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

    /// The latest changes, newest first: when in milliseconds since 1970, and what.
    pub fn latest(&self, most: usize) -> Vec<(u64, Entry)> {
        let events = self.log.ordered().into_iter().rev().take(most);
        events.filter_map(|(_, event)| Some((event.time.wall_ms, event.payload().ok()?))).collect()
    }
}

#[cfg(test)]
mod tests;
