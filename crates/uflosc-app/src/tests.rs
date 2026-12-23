// SPDX-License-Identifier: AGPL-3.0-or-later
use uflosc_core::{Arch, Driver, Host, HostSystem, System};
use uflosc_protocol::CLOUD;

use super::*;

fn vm(name: &str) -> Vm {
    Vm {
        id: new_id(),
        name: name.into(),
        system: System::Nixos,
        arch: Arch::Aarch64,
        cpus: 2,
        memory_mib: 2048,
        disk_gib: 20,
        host: None,
        interfaces: vec![],
        ssh_keys: vec![],
        recipe: None,
        power: None,
    }
}

fn joins(invite: &Invite, keys: &HybridKeys, name: &str) -> Envelope {
    let facts = Facts { vm: Some(name.into()), ..Facts::default() };
    let join = Join { invite: invite.id.clone(), time_ms: now_ms(), facts };
    Envelope::seal(&join, keys).with_proof(&invite.secret)
}

fn reports(guest: &str, keys: &HybridKeys, time_ms: u64, applied: Option<kernoid_base::Sha256Hash>) -> Envelope {
    let report = Report { guest: guest.into(), time_ms, facts: Facts::default(), applied, problem: None };
    Envelope::seal(&report, keys)
}

#[test]
fn roles_say_who_changes_what() {
    let mut workspace = Workspace::new();
    let actor = |role| Actor { id: "ada".into(), name: None, role };
    assert!(matches!(workspace.add_network(&actor(Role::Viewer), "a", None), Err(AppError::Forbidden("operator"))));
    workspace.add_network(&actor(Role::Operator), "a", None).unwrap();
    assert!(matches!(workspace.invite(&actor(Role::Operator), "u", None, 1), Err(AppError::Forbidden("admin"))));
    assert_eq!(workspace.history(10)[0].1.by, "ada");
}

#[test]
fn a_machine_keeps_its_address_when_it_changes() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let a = workspace.add_network(&me, "a", None).unwrap();
    let b = workspace.add_network(&me, "b", None).unwrap();
    let web = workspace.set_vm(&me, vm("web"), std::slice::from_ref(&a.id)).unwrap();
    workspace.set_vm(&me, vm("db"), std::slice::from_ref(&a.id)).unwrap();
    let changed = workspace.set_vm(&me, Vm { cpus: 4, ..web.clone() }, &[b.id, a.id.clone(), a.id]).unwrap();
    assert_eq!(changed.interfaces.len(), 2);
    assert_eq!(changed.interfaces[1], web.interfaces[0]);
}

#[test]
fn a_host_learns_the_networks_of_its_machines() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let arch = Arch::Aarch64;
    let host = Host { id: "h".into(), name: "h".into(), system: HostSystem::Linux, arch, driver: Driver::Hypervisor };
    workspace.change(&me, Change::HostSet { host }).unwrap();
    let inside = workspace.add_network(&me, "inside", None).unwrap();
    let placed = Vm { host: Some("h".into()), recipe: Some("uflosc.nixos.minimal".into()), ..vm("web") };
    let web = workspace.set_vm(&me, placed, std::slice::from_ref(&inside.id)).unwrap();
    assert!(workspace.wanted("h").is_empty(), "it was never asked to run");
    let power = Some(Power { on: true, asked: 1 });
    workspace.change(&me, Change::VmSet { vm: Vm { power, ..web.clone() } }).unwrap();
    let address = web.interfaces[0].address;
    let there = Attached { id: inside.id, name: "inside".into(), cidr: "10.10.0.0/24".into(), address };
    assert_eq!(workspace.wanted("h")[0].networks, [there]);
}

#[test]
fn an_agent_joins_once_and_gets_its_settings() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let key = format!("ssh-ed25519 {}", "A".repeat(68));
    let web = workspace.set_vm(&me, Vm { ssh_keys: vec![key.clone()], ..vm("web") }, &[]).unwrap();
    let (invite, _) = workspace.invite(&me, "http://cloud", None, 1).unwrap();
    let keys = HybridKeys::generate(AGENT);

    let wrong = Invite { secret: "wrong".into(), ..invite.clone() };
    assert!(matches!(workspace.join(&joins(&wrong, &keys, "web")), Err(AppError::Refused(_))));
    let answer = workspace.join(&joins(&invite, &keys, "web")).unwrap();
    let (welcome, cloud) = answer.open::<Welcome>(CLOUD).unwrap();
    assert_eq!(cloud.id(), invite.cloud);
    // The machine of the same name is it, without anybody saying so.
    assert_eq!(workspace.cloud().guests[&welcome.guest].vm, Some(web.id.clone()));
    let again = HybridKeys::generate(AGENT);
    assert!(workspace.join(&joins(&invite, &again, "web")).is_err(), "an invite is used once");

    let now = now_ms();
    let answer = workspace.report(&reports(&welcome.guest, &keys, now, None)).unwrap();
    let settings = answer.open::<Orders>(CLOUD).unwrap().0.settings.unwrap();
    assert_eq!(settings.ssh_keys, [key]);
    assert!(!workspace.presence()[&welcome.guest].settled);
    workspace.report(&reports(&welcome.guest, &keys, now + 1, Some(settings.revision()))).unwrap();
    let presence = &workspace.presence()[&welcome.guest];
    assert!(presence.settled && presence.online(now) && !presence.online(now + 1_000_000));

    // Not again, not with a clock far off, not by somebody else, not after it was put out.
    assert!(workspace.report(&reports(&welcome.guest, &keys, now + 1, None)).is_err());
    assert!(workspace.report(&reports(&welcome.guest, &keys, now + 2 * CLOCK_SKEW_MS, None)).is_err());
    assert!(workspace.report(&reports(&welcome.guest, &again, now + 2, None)).is_err());
    workspace.change(&me, Change::GuestRemoved { id: welcome.guest.clone() }).unwrap();
    assert!(workspace.report(&reports(&welcome.guest, &keys, now + 3, None)).is_err());
}

#[test]
fn an_invited_machine_replaces_its_guest() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let web = workspace.set_vm(&me, vm("web"), &[]).unwrap();
    for name in ["first", "second"] {
        let (invite, _) = workspace.invite(&me, "u", Some(web.id.clone()), 1).unwrap();
        workspace.join(&joins(&invite, &HybridKeys::generate(AGENT), name)).unwrap();
    }
    let guests: Vec<_> = workspace.cloud().guests.values().collect();
    assert_eq!((guests.len(), guests[0].name.as_str()), (1, "second"));
    // Without an invite for it, a machine that has a guest stays its own.
    let (invite, _) = workspace.invite(&me, "u", None, 1).unwrap();
    workspace.join(&joins(&invite, &HybridKeys::generate(AGENT), "web")).unwrap();
    assert_eq!(workspace.cloud().guests.values().filter(|guest| guest.vm.is_none()).count(), 1);
}

#[test]
fn only_a_machine_a_host_can_make_is_started() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let host = |name: &str| uflosc_core::Host {
        id: name.into(),
        name: name.into(),
        system: uflosc_core::HostSystem::Macos,
        arch: Arch::Aarch64,
        driver: uflosc_core::Driver::Omaflake,
    };
    workspace.change(&me, Change::HostSet { host: host("mini") }).unwrap();
    workspace.change(&me, Change::HostSet { host: host("other") }).unwrap();
    let web = workspace.set_vm(&me, vm("web"), &[]).unwrap();
    assert!(workspace.power(&me, &web.id, true).is_err(), "no host");
    let web = Vm { host: Some("mini".into()), recipe: Some("omaflake.nixos.small".into()), ..web };
    let web = workspace.set_vm(&me, web, &[]).unwrap();
    assert!(workspace.power(&me, &web.id, true).is_err(), "no agent on the host");

    // The invite of a host is for a host, and one agent is one host.
    let keys = HybridKeys::generate(uflosc_protocol::HOST);
    let join = |workspace: &mut Workspace, host: &str| {
        let (invite, _) = workspace.invite_host(&Actor::local(), "u", host, 1).unwrap();
        let join = HostJoin { invite: invite.id, time_ms: now_ms() };
        workspace.join_host(&Envelope::seal(&join, &keys).with_proof(&invite.secret))
    };
    join(&mut workspace, "mini").unwrap();
    assert!(join(&mut workspace, "other").is_err());
    assert!(matches!(workspace.power(&me, &web.id, false), Err(AppError::Conflict(_))), "never started");
    let viewer = Actor { role: Role::Viewer, ..Actor::local() };
    assert!(matches!(workspace.power(&viewer, &web.id, true), Err(AppError::Forbidden(_))));
    let first = workspace.power(&me, &web.id, true).unwrap().power.unwrap();
    let second = workspace.power(&me, &web.id, true).unwrap().power.unwrap();
    assert!(second.asked > first.asked, "every wish is a new one");

    // A change keeps the wish; where it runs stays, until its host has said that it is not there.
    let bigger = workspace.set_vm(&me, Vm { cpus: 4, power: None, ..web.clone() }, &[]).unwrap();
    assert_eq!(bigger.power, Some(second));
    let moved = Vm { host: None, ..web.clone() };
    assert!(matches!(workspace.set_vm(&me, moved.clone(), &[]), Err(AppError::Conflict(_))));
    workspace.change(&me, Change::HostAgentRemoved { host: "mini".into() }).unwrap();
    assert_eq!(workspace.set_vm(&me, moved, &[]).unwrap().power, None);
}
