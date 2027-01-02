// SPDX-License-Identifier: AGPL-3.0-or-later
//! The agent against a real server of the management layer: joining, being recognised, settings on their way in.

use uflosc_agent::link::Desk;
use uflosc_agent::{Agent, Outcome, State, round};
use uflosc_api::{Access, Server, agents};
use uflosc_core::{Arch, System, Vm};
use uflosc_protocol::{Invite, ProtocolError};
use uflosc_service::{Actor, Workspace, new_id};

struct Folder(std::path::PathBuf);

impl Folder {
    fn new() -> Self {
        let folder = std::env::temp_dir().join(format!("uflosc-agent-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// A cloud with the machine `web`, serving agents; returns two invites for it and its key for SSH.
async fn cloud() -> (Invite, Invite, String) {
    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let mut workspace = Workspace::new();
    let key = format!("ssh-ed25519 {}", "A".repeat(68));
    let vm = Vm {
        id: new_id(),
        name: "web".into(),
        system: System::Nixos,
        arch: Arch::Aarch64,
        cpus: 1,
        memory_mib: 1024,
        disk_gib: 10,
        host: None,
        interfaces: vec![],
        ssh_keys: vec![key.clone()],
        recipe: None,
        power: None,
        ways: vec![],
        ports: vec![],
        leaves_through: None,
    };
    let vm = workspace.set_vm(&Actor::local(), vm, &[]).unwrap();
    let mut invite = || workspace.invite(&Actor::local(), &url, Some(vm.id.clone()), 1).unwrap().0;
    let (first, second) = (invite(), invite());
    let app = agents(Server::new(workspace, Access::Local, None));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
    (first, second, key)
}

#[tokio::test]
async fn a_machine_joins_and_takes_its_settings() {
    let (invite, again, key) = cloud().await;
    let home = Folder::new();
    let state = State::new(home.0.join("state"));
    assert!(state.load().unwrap().is_none());
    let agent = Agent::join(None, &invite.encode(), true).await.unwrap();
    state.save(&agent).unwrap();
    assert_eq!(state.load().unwrap().unwrap(), agent);

    std::fs::create_dir_all(home.0.join(".ssh")).unwrap();
    let keys = home.0.join(".ssh/authorized_keys");
    std::fs::write(&keys, "ssh-ed25519 mine\n").unwrap();
    let outcome =
        round(&agent, &Outcome::default(), &home.0, &Desk::new(&home.0, Some(home.0.join("none")))).await.unwrap();
    assert!(outcome.applied.is_some());
    let text = std::fs::read_to_string(&keys).unwrap();
    assert!(text.starts_with("ssh-ed25519 mine\n") && text.contains(&key));

    // Another invite of the same cloud: the same guest. Then with the switch off: nothing is changed.
    let agent = Agent::join(Some(agent.clone()), &again.encode(), false).await.unwrap();
    assert_eq!(agent.guest, state.load().unwrap().unwrap().guest);
    std::fs::write(&keys, "").unwrap();
    tokio::time::sleep(std::time::Duration::from_millis(5)).await;
    let outcome = round(&agent, &outcome, &home.0, &Desk::new(&home.0, Some(home.0.join("none")))).await.unwrap();
    assert!(outcome.applied.is_none() && outcome.problem.is_some());
    assert_eq!(std::fs::read_to_string(&keys).unwrap(), "");
    assert!(Agent::join(None, &again.encode(), true).await.is_err(), "an invite is used once");
}

#[tokio::test]
async fn only_the_cloud_of_the_invite_is_believed() {
    let (invite, _, _) = cloud().await;
    let (other, _, _) = cloud().await;
    let wrong = Invite { cloud: other.cloud, ..invite };
    let error = Agent::join(None, &wrong.encode(), true).await.unwrap_err();
    assert_eq!(error.chain().find_map(|cause| cause.downcast_ref::<ProtocolError>()), Some(&ProtocolError::Cloud));
}
