// SPDX-License-Identifier: AGPL-3.0-or-later
use uflosc_core::{Change, Network};

use super::*;

/// A folder of its own for a test, gone with it.
struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> Self {
        let name = format!("uflosc-store-{}", kernoid_core::uuid7(now_ms()));
        Folder(std::env::temp_dir().join(name))
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn entry(id: &str, cidr: &str) -> Entry {
    let network = Network {
        id: id.into(),
        name: id.into(),
        cidr: cidr.parse().unwrap(),
        closed: false,
        outside: uflosc_core::Outside::All,
    };
    Entry { change: Change::NetworkSet { network }, by: "local".into() }
}

#[test]
fn a_cloud_is_there_again_after_a_restart() {
    let folder = Folder::new();
    let (mut journal, cloud) = Journal::open(&folder.0).unwrap();
    assert_eq!(cloud, Cloud::default());
    journal.append(&entry("a", "10.10.0.0/24")).unwrap();
    journal.append(&entry("b", "10.10.1.0/24")).unwrap();
    assert!(matches!(Journal::open(&folder.0), Err(StoreError::Locked)));
    drop(journal);
    // The end of a line that was never finished is left out.
    let events = folder.0.join("events.jsonl");
    OpenOptions::new().append(true).open(&events).unwrap().write_all(b"{\"type\":\"sig").unwrap();
    let (mut journal, cloud) = Journal::open(&folder.0).unwrap();
    assert_eq!(cloud.networks.len(), 2);
    journal.append(&entry("c", "10.10.2.0/24")).unwrap();
    assert_eq!(journal.latest(1)[0].1, entry("c", "10.10.2.0/24"));
    drop(journal);
    assert_eq!(Journal::open(&folder.0).unwrap().1.networks.len(), 3);
}

#[test]
fn changes_made_together_are_there_together_or_not_at_all() {
    let folder = Folder::new();
    let (mut journal, _) = Journal::open(&folder.0).unwrap();
    // As many as a large cloud has: they are one line.
    let changes: Vec<_> = (0..=255).map(|n| entry(&format!("n{n}"), &format!("10.10.{n}.0/24")).change).collect();
    let together = Entry { change: Change::Many { changes }, by: "local".into() };
    journal.append(&together).unwrap();
    assert_eq!(journal.latest(5), [(journal.latest(1)[0].0, together)]);
    drop(journal);
    let (mut journal, cloud) = Journal::open(&folder.0).unwrap();
    // What came together was a text: it is known again after a restart, as the cloud was then.
    assert_eq!(journal.take_applied().map(|applied| applied.cloud), Some(cloud.clone()));
    assert_eq!(cloud.networks.len(), 256);
    drop(journal);
    let events = folder.0.join("events.jsonl");
    let whole = std::fs::read(&events).unwrap();
    std::fs::write(&events, &whole[..whole.len() - 100]).unwrap();
    assert_eq!(Journal::open(&folder.0).unwrap().1, Cloud::default());
}

#[test]
fn a_changed_or_missing_event_is_noticed() {
    let folder = Folder::new();
    let (mut journal, _) = Journal::open(&folder.0).unwrap();
    for (id, cidr) in [("a", "10.10.0.0/24"), ("b", "10.10.1.0/24"), ("c", "10.10.2.0/24")] {
        journal.append(&entry(id, cidr)).unwrap();
    }
    drop(journal);
    let events = folder.0.join("events.jsonl");
    let whole = std::fs::read_to_string(&events).unwrap();
    std::fs::write(&events, whole.replace("10.10.1.0", "10.10.9.0")).unwrap();
    assert!(matches!(Journal::open(&folder.0), Err(StoreError::Damaged { line: 2, .. })));
    let without: Vec<_> = whole.lines().enumerate().filter(|(at, _)| *at != 1).map(|(_, line)| line).collect();
    std::fs::write(&events, without.join("\n") + "\n").unwrap();
    assert!(matches!(Journal::open(&folder.0), Err(StoreError::Damaged { .. })));
    // A lost key is not replaced: its events could not be read any more.
    std::fs::write(&events, whole).unwrap();
    std::fs::write(folder.0.join("cloud.key"), "").unwrap();
    assert!(matches!(Journal::open(&folder.0), Err(StoreError::Key)));
}

#[cfg(unix)]
#[test]
fn only_the_owner_reads_the_key() {
    use std::os::unix::fs::PermissionsExt;
    let folder = Folder::new();
    drop(Journal::open(&folder.0).unwrap());
    let mode = std::fs::metadata(folder.0.join("cloud.key")).unwrap().permissions().mode();
    assert_eq!(mode & 0o777, 0o600);
}

#[test]
fn names_outlive_what_they_were_for() {
    let folder = Folder::new();
    let (mut journal, mut cloud) = Journal::open(&folder.0).unwrap();
    for change in [entry("a", "10.10.0.0/24").change, Change::NetworkRemoved { id: "a".into() }] {
        journal.append(&Entry { change: change.clone(), by: "ada".into() }).unwrap();
        journal.goes(&cloud, &change);
        cloud.apply(change);
    }
    journal.call("ada", "Ada").unwrap();
    for _ in 0..2 {
        assert_eq!((journal.gone("a"), journal.person("ada")), (Some(&"a".into()), Some(&"Ada".into())));
        let numbers = |before, most| journal.page(before, most).iter().map(|(number, ..)| *number).collect::<Vec<_>>();
        assert_eq!((numbers(None, 5), numbers(None, 1), numbers(Some(2), 5)), (vec![2, 1], vec![2], vec![1]));
        drop(journal);
        (journal, _) = Journal::open(&folder.0).unwrap();
    }
    // The journal goes without the names of people.
    drop(journal);
    std::fs::remove_file(folder.0.join("people.json")).unwrap();
    assert_eq!(Journal::open(&folder.0).unwrap().0.person("ada"), None);
}
