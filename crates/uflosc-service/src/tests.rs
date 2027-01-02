// SPDX-License-Identifier: AGPL-3.0-or-later
use uflosc_core::{Arch, DescribedNetwork, DescribedVm, Driver, Host, HostSystem, Outside, System};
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
        ways: vec![],
        ports: vec![],
        leaves_through: None,
    }
}

fn joins(invite: &Invite, keys: &HybridKeys, name: &str) -> Envelope {
    let facts = Facts { vm: Some(name.into()), ..Facts::default() };
    let join = Join { invite: invite.id.clone(), time_ms: now_ms(), facts };
    Envelope::seal(&join, keys).with_proof(&invite.secret)
}

fn reports(guest: &str, keys: &HybridKeys, time_ms: u64, applied: Option<kernoid_core::Sha256Hash>) -> Envelope {
    let report =
        Report { guest: guest.into(), time_ms, facts: Facts::default(), applied, problem: None, link_key: None };
    Envelope::seal(&report, keys)
}

#[test]
fn roles_say_who_changes_what() {
    let mut workspace = Workspace::new();
    let actor = |role| Actor { id: "ada".into(), name: None, email: None, role };
    assert!(matches!(
        workspace.add_network(&actor(Role::Viewer), "a", None, false, None),
        Err(AppError::Forbidden("operator"))
    ));
    workspace.add_network(&actor(Role::Operator), "a", None, false, None).unwrap();
    assert!(matches!(workspace.invite(&actor(Role::Operator), "u", None, 1), Err(AppError::Forbidden("admin"))));
    assert_eq!(workspace.history(10)[0].1.by, "ada");
}

#[test]
fn a_machine_keeps_its_address_when_it_changes() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let a = workspace.add_network(&me, "a", None, false, None).unwrap();
    let b = workspace.add_network(&me, "b", None, false, None).unwrap();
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
    let host = Host {
        id: "h".into(),
        name: "h".into(),
        system: HostSystem::Linux,
        arch,
        driver: Driver::Hypervisor,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    workspace.change(&me, Change::HostSet { host }).unwrap();
    let inside = workspace.add_network(&me, "inside", None, false, None).unwrap();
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
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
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

#[test]
fn a_preview_knows_what_the_hosts_said() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let host = Host {
        id: "h".into(),
        name: "mini".into(),
        system: HostSystem::Macos,
        arch: Arch::Aarch64,
        driver: Driver::Omaflake,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    workspace.change(&me, Change::HostSet { host }).unwrap();
    let keys = HybridKeys::generate(uflosc_protocol::HOST);
    let (invite, _) = workspace.invite_host(&me, "u", "h", 1).unwrap();
    let join = HostJoin { invite: invite.id, time_ms: now_ms() };
    workspace.join_host(&Envelope::seal(&join, &keys).with_proof(&invite.secret)).unwrap();
    let web = Vm { host: Some("h".into()), recipe: Some("omaflake.nixos.small".into()), ..vm("web") };
    let web = workspace.set_vm(&me, web, &[]).unwrap();
    let asked = workspace.power(&me, &web.id, true).unwrap().power.unwrap().asked;
    let text = workspace.cloud().describe();
    let mut other = text.clone();
    other.vm.get_mut("web").unwrap().recipe = Some("omaflake.nixos.large".into());

    // Nobody knows yet whether it was made: it may have been.
    let preview = workspace.preview(&text).unwrap();
    assert_eq!((preview.changes.len(), preview.apart[0].what.as_str()), (0, "host.mini"));
    assert!(matches!(workspace.preview(&other), Err(AppError::Description(_))));

    let mut time_ms = now_ms();
    let mut says = |workspace: &mut Workspace, phase, answered| {
        let machine = Machine {
            id: web.id.clone(),
            name: "web".into(),
            phase,
            answered,
            doing: None,
            build: None,
            problem: None,
            console: false,
        };
        time_ms += 1;
        let report = HostReport {
            host: "h".into(),
            time_ms,
            facts: HostFacts::default(),
            machines: vec![machine],
            receiving: None,
            serials: BTreeMap::new(),
            copies: None,
            here: None,
            seen: vec![],
            tried: vec![],
            told: vec![],
            consoles: None,
            challenge: None,
        };
        workspace.report_host(&Envelope::seal(&report, &keys)).unwrap();
        workspace.preview(&text).unwrap().apart
    };
    assert_eq!(says(&mut workspace, Phase::Stopped, asked - 1), [], "on its way");
    assert_eq!(says(&mut workspace, Phase::Running, asked), []);
    let off = says(&mut workspace, Phase::Stopped, asked);
    assert_eq!((off.len(), off[0].what.as_str(), off[0].note.as_str()), (1, "vm.web", "should run, and is off"));
    // Said, not undone: the text asks for what was asked for already.
    let preview = workspace.preview(&text).unwrap();
    assert!(preview.changes.is_empty() && preview.pending.is_empty());
    // Unless somebody says so.
    workspace.apply(&me, &text, &preview.code, &[], &[]).unwrap();
    assert_eq!(workspace.cloud().vms[&web.id].power.unwrap().asked, asked);
    workspace.apply(&me, &text, &preview.code, &[], &["web".into()]).unwrap();
    assert!(workspace.cloud().vms[&web.id].power.unwrap().asked > asked);
    let preview = workspace.preview(&text).unwrap();
    assert_eq!((preview.apart.len(), preview.pending[0].note.as_str()), (0, "is to start"));
    let nobody = workspace.apply(&me, &text, &preview.code, &[], &["db".into()]);
    assert!(matches!(nobody, Err(AppError::Invalid(DomainError::Missing(..)))));
    let mut off = text.clone();
    off.vm.get_mut("web").unwrap().running = Some(false);
    let code = workspace.preview(&off).unwrap().code;
    assert!(workspace.apply(&me, &off, &code, &[], &["web".into()]).is_err(), "off and on at once");
}

#[test]
fn what_happens_by_itself_is_told_once() {
    let (mut workspace, me) = (Workspace::new(), Actor::local());
    let host = Host {
        id: "h".into(),
        name: "mini".into(),
        system: HostSystem::Linux,
        arch: Arch::X86_64,
        driver: Driver::Hypervisor,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    workspace.change(&me, Change::HostSet { host }).unwrap();
    let (invite, _) = workspace.invite_host(&me, "u", "h", 1).unwrap();
    let keys = HybridKeys::generate(uflosc_protocol::HOST);
    let join = HostJoin { invite: invite.id, time_ms: now_ms() };
    workspace.join_host(&Envelope::seal(&join, &keys).with_proof(&invite.secret)).unwrap();

    let (mut time_ms, mut seen) = (now_ms(), 0);
    let mut says = |workspace: &mut Workspace, machine: Option<(Phase, Option<&str>)>, port: Option<&str>| {
        time_ms += 1;
        let port = port.map(|problem| uflosc_protocol::PortProblem { port: 22, problem: problem.into() });
        let machine = machine.map(|(phase, problem)| Machine {
            id: "web".into(),
            name: "web".into(),
            phase,
            answered: 0,
            doing: (phase == Phase::Working).then(|| "starting".into()),
            build: None,
            problem: problem.map(Into::into),
            console: false,
        });
        let report = HostReport {
            host: "h".into(),
            time_ms,
            facts: HostFacts { ports: port.into_iter().collect(), ..HostFacts::default() },
            machines: machine.into_iter().collect(),
            receiving: None,
            serials: BTreeMap::new(),
            copies: None,
            here: None,
            seen: vec![],
            tried: vec![],
            told: vec![],
            consoles: None,
            challenge: None,
        };
        workspace.report_host(&Envelope::seal(&report, &keys)).unwrap();
        let new = workspace.events(seen, 100);
        seen = new.last().map_or(seen, |event| event.id);
        new.into_iter().map(|event| (event.about.0, event.about.1, event.state, event.text)).collect::<Vec<_>>()
    };
    let web = |state, text: Option<&str>| (EventAbout::Vm, "web".to_owned(), state, text.map(str::to_owned));
    let port = |state, text: Option<&str>| (EventAbout::Port, "22".to_owned(), state, text.map(str::to_owned));
    let itself = |state| (EventAbout::Host, "h".to_owned(), state, None);
    // What was there when the management layer started is nothing new, but what is wrong then is said.
    let first = says(&mut workspace, Some((Phase::Stopped, None)), Some("taken"));
    assert_eq!(first, [itself(EventState::Online), port(EventState::Problem, Some("taken"))]);
    assert_eq!(says(&mut workspace, Some((Phase::Stopped, None)), Some("taken")), []);
    let working = says(&mut workspace, Some((Phase::Working, None)), None);
    assert_eq!(working, [port(EventState::Solved, None), web(EventState::Working, Some("starting"))]);
    assert_eq!(says(&mut workspace, Some((Phase::Running, None)), None), [web(EventState::Running, None)]);
    let broken = says(&mut workspace, Some((Phase::Stopped, Some("no disk"))), None);
    assert_eq!(broken, [web(EventState::Problem, Some("no disk")), web(EventState::Stopped, None)]);
    assert_eq!(says(&mut workspace, None, None), [web(EventState::Solved, None), web(EventState::Gone, None)]);

    // Whoever is silent is told of once, with the time it should have said something, and when it is back.
    let last = workspace.events(0, 1)[0].id;
    let quiet_since = now_ms() - 60_000;
    workspace.hosts.get_mut("h").unwrap().seen_ms = quiet_since;
    let gone = workspace.events(last, 100);
    assert_eq!((gone.len(), gone[0].state, gone[0].time_ms), (1, EventState::Offline, quiet_since + 30_000));
    assert!(gone[0].id > last && workspace.events(gone[0].id, 100).is_empty());
    assert_eq!(says(&mut workspace, None, None), [itself(EventState::Offline), itself(EventState::Online)]);
    assert_eq!(workspace.events(0, 3).len(), 3);
    assert_eq!(workspace.events(0, 1)[0].state, EventState::Online, "the latest");
}

#[test]
fn a_text_is_applied_as_it_was_shown_and_at_once() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let inside = workspace.add_network(&me, "inside", None, false, None).unwrap();
    for name in ["web", "db"] {
        workspace.set_vm(&me, vm(name), std::slice::from_ref(&inside.id)).unwrap();
    }
    let mut text = workspace.cloud().describe();
    let back = DescribedNetwork { was: None, cidr: None, closed: false, outside: Outside::Nothing };
    text.network.insert("back".into(), back);
    text.network.get_mut("inside").unwrap().closed = true;
    let web = text.vm.remove("web").unwrap();
    text.vm.insert("www".into(), DescribedVm { was: Some("web".into()), ..web });
    text.vm.remove("db");

    let code = |workspace: &Workspace, text: &Description| workspace.preview(text).unwrap().code;
    let seen = code(&workspace, &text);
    assert_eq!((seen.len(), &seen), (CODE_LENGTH, &code(&workspace, &text)), "new ids make no other code");
    // The same end by another way is another preview: here the machine would be a new one.
    let mut other = text.clone();
    other.vm.get_mut("www").unwrap().was = None;
    assert_ne!(code(&workspace, &other), seen);

    let entries = workspace.history(100).len();
    let db = ["db".to_owned()];
    let viewer = Actor { role: Role::Viewer, ..me.clone() };
    assert!(matches!(workspace.apply(&viewer, &text, &seen, &db, &[]), Err(AppError::Forbidden("operator"))));
    assert!(matches!(workspace.apply(&me, &other, &seen, &db, &[]), Err(AppError::Changed)));
    let unnamed = workspace.apply(&me, &text, &seen, &["web".into()], &[]).unwrap_err();
    assert!(matches!(&unnamed, AppError::Unnamed(names) if names == "db"), "{unnamed}");
    // Somebody was in the designer meanwhile.
    let shop = workspace.add_network(&me, "shop", None, false, None).unwrap();
    assert!(matches!(workspace.apply(&me, &text, &seen, &db, &[]), Err(AppError::Changed)));
    workspace.change(&me, Change::NetworkRemoved { id: shop.id }).unwrap();
    assert_eq!(workspace.history(100).len(), entries + 2, "nothing of all that was written");

    let operator = Actor { id: "ada".into(), role: Role::Operator, ..me.clone() };
    workspace.apply(&operator, &text, &seen, &db, &[]).unwrap();
    let names: Vec<_> = workspace.cloud().vms.values().map(|vm| vm.name.as_str()).collect();
    assert_eq!((names, workspace.cloud().networks.len()), (vec!["www"], 2));
    let latest = &workspace.history(1)[0].1;
    assert!(matches!(&latest.change, Change::Many { changes } if changes.len() == 4) && latest.by == "ada");
    // Again: nothing to do, and nothing written.
    let again = workspace.preview(&text).unwrap();
    assert!(again.changes.is_empty());
    workspace.apply(&me, &text, &again.code, &[], &[]).unwrap();
    assert_eq!(workspace.history(100).len(), entries + 3);
}

#[test]
fn it_is_known_what_changed_since_a_text_was_applied() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    workspace.add_network(&me, "inside", None, false, None).unwrap();
    assert!(workspace.since_applied().is_none(), "never one");
    let apply = |workspace: &mut Workspace, text: &Description| {
        let code = workspace.preview(text).unwrap().code;
        workspace.apply(&me, text, &code, &[], &[]).unwrap();
    };
    let since = |workspace: &Workspace| workspace.since_applied().unwrap().1.changes.len();
    // The first text may be what `describe` printed. Then a single change, which counts like many.
    let mut text = workspace.cloud().describe();
    apply(&mut workspace, &text);
    assert_eq!(since(&workspace), 0);
    text.network.get_mut("inside").unwrap().closed = true;
    apply(&mut workspace, &text);
    assert_eq!(since(&workspace), 0);

    workspace.add_network(&me, "shop", None, false, None).unwrap();
    let host = Host {
        id: "h".into(),
        name: "h".into(),
        system: HostSystem::Linux,
        arch: Arch::Aarch64,
        driver: Driver::Hypervisor,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    workspace.set_host(&me, host, None, None).unwrap();
    assert_eq!(since(&workspace), 1, "a host is in no text");
    // Taken over into the text and applied: nothing changes, and it counts from here on – once.
    let text = workspace.cloud().describe();
    let entries = workspace.history(100).len();
    apply(&mut workspace, &text);
    apply(&mut workspace, &text);
    assert_eq!((since(&workspace), workspace.history(100).len()), (0, entries + 1));
}

#[test]
fn hosts_that_reach_nobody_are_linked_through_a_gateway() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let host = |id: &str, driver| Host {
        id: id.into(),
        name: id.into(),
        system: HostSystem::Linux,
        arch: Arch::Aarch64,
        driver,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    let key = |c: &str| Some(format!("{}=", c.repeat(43)));
    let home = workspace.set_host(&me, host("home", Driver::Hypervisor), None, None).unwrap();
    assert!(home.link.is_none() && workspace.link("home").is_none(), "its agent has not said the key yet");
    workspace.take_link_key("home", &key("h").unwrap()).unwrap();
    workspace.change(&me, Change::HomeSet { host: "home".into() }).unwrap();
    let away = workspace.set_host(&me, host("away", Driver::Hypervisor), None, key("a")).unwrap();
    assert!(workspace.link("home").unwrap().peers.is_empty(), "nobody lets the other in");
    let (plain, _) = workspace.invite_host(&me, "http://10.200.0.1:18111", "away", 1).unwrap();
    assert!(plain.link.is_none());

    let open = Some("203.0.113.7:51820".to_owned());
    workspace.set_host(&me, host("gate", Driver::Gateway), open.clone(), key("g")).unwrap();
    let inside = workspace.add_network(&me, "inside", None, false, None).unwrap();
    let mut on = |name: &str, host: &str, networks: &[String]| {
        workspace.set_vm(&me, Vm { host: Some(host.into()), ..vm(name) }, networks).unwrap()
    };
    let web = on("web", "home", std::slice::from_ref(&inside.id));
    let db = on("db", "away", std::slice::from_ref(&inside.id));
    let link = workspace.link("home").unwrap();
    assert_eq!(link.peers.len(), 1);
    assert_eq!((&link.peers[0].endpoint, link.peers[0].addresses.len()), (&open, 3), "gateway, host and machine");
    assert!(link.peers[0].addresses.contains(&db.interfaces[0].address));
    assert_eq!(link.elsewhere.iter().map(|vm| vm.name.as_str()).collect::<Vec<_>>(), ["db"]);
    let gate = workspace.link("gate").unwrap();
    assert!(gate.elsewhere.is_empty() && gate.peers.iter().all(|peer| peer.endpoint.is_none()));
    assert!(gate.peers.iter().any(|peer| peer.addresses.contains(&web.interfaces[0].address)));

    // A web address is told to the host that takes the requests, and to the one that has to let them in.
    let way = uflosc_core::Way { name: "www.example.org".into(), port: 80, host: "gate".into() };
    let web = workspace.set_vm(&me, Vm { ways: vec![way], ..web }, std::slice::from_ref(&inside.id)).unwrap();
    let (gate, home) = (workspace.link("gate").unwrap(), workspace.link("home").unwrap());
    assert_eq!((gate.ways[0].address, gate.doors.len(), home.ways.len()), (web.interfaces[0].address, 0, 0));
    assert_eq!((home.doors[0].from, home.doors[0].to, home.doors[0].port), (gate.address, gate.ways[0].address, 80));
    assert!(workspace.link("away").unwrap().doors.is_empty());
    // Where it leads for others is compared with that host.
    let leads = |workspace: &mut Workspace, found: Option<&[[u8; 4]]>| {
        let found = found.map(|found| found.iter().map(|at| (*at).into()).collect());
        workspace.way_looked("www.example.org", found, 5);
        workspace.way_leads("www.example.org").leads
    };
    assert_eq!((workspace.way_leads("www.example.org").leads, workspace.ways_due(5).len()), (Leads::Unknown, 1));
    assert_eq!(leads(&mut workspace, None), Leads::Unknown);
    assert_eq!(leads(&mut workspace, Some(&[])), Leads::Nowhere);
    assert_eq!(leads(&mut workspace, Some(&[[203, 0, 113, 7], [203, 0, 113, 8]])), Leads::Elsewhere);
    assert_eq!(leads(&mut workspace, Some(&[[203, 0, 113, 7]])), Leads::Here);
    assert!(workspace.ways_due(5).is_empty());
    workspace.way_looked("gone.example.org", None, 5);
    assert_eq!(workspace.way_leads("gone.example.org").checked_ms, None);
    // The gateway answers for the name in DNS, once it has the zone.
    assert!(gate.zones.is_empty());
    let zones = vec!["example.org".to_owned()];
    workspace.set_host(&me, Host { zones, ..host("gate", Driver::Gateway) }, open.clone(), None).unwrap();
    let zone = workspace.link("gate").unwrap().zones.remove(0);
    let record = Record { name: "www.example.org".into(), address: std::net::Ipv4Addr::new(203, 0, 113, 7).into() };
    assert_eq!((zone.name.as_str(), zone.records), ("example.org", vec![record]));
    // Names that are sent on are told to it too, and lead to it: also the zone itself. An operator may do that.
    let operator = Actor { role: Role::Operator, ..me.clone() };
    let redirect = uflosc_core::Redirect {
        id: "r".into(),
        names: vec!["example.org".into(), "old.example.org".into(), "example.net".into()],
        target: "https://falkoss.org".into(),
        host: "gate".into(),
        path: true,
        permanent: false,
    };
    let set = Change::RedirectSet { redirect: redirect.clone() };
    let viewer = Actor { role: Role::Viewer, ..me.clone() };
    assert!(workspace.change(&viewer, set.clone()).is_err());
    workspace.change(&operator, set).unwrap();
    let gate = workspace.link("gate").unwrap();
    assert_eq!((&gate.redirects[0].names, gate.redirects.len()), (&redirect.names, 1));
    assert!(workspace.link("home").unwrap().redirects.is_empty());
    let found: Vec<_> = gate.zones[0].records.iter().map(|record| record.name.as_str()).collect();
    assert_eq!(found, ["www.example.org", "example.org", "old.example.org"]);
    let addressed = |name: &str| gate.zones[0].signed.iter().any(|one| one.name == name && one.kind == 1);
    assert!(addressed("example.org") && addressed("old.example.org") && !addressed("example.net"));
    assert!(workspace.ways_due(5).contains(&"example.net".to_owned()));
    workspace.way_looked("example.net", Some(vec![[203, 0, 113, 7].into()]), 5);
    assert_eq!(workspace.way_leads("example.net").leads, Leads::Here);
    let revision = workspace.revision("r");
    assert!(revision.is_some());
    let other = uflosc_core::Redirect { permanent: true, ..redirect };
    workspace.change(&operator, Change::RedirectSet { redirect: other }).unwrap();
    assert_ne!(workspace.revision("r"), revision);
    workspace.change(&operator, Change::RedirectRemoved { id: "r".into() }).unwrap();
    assert_eq!(workspace.name_of("r"), "example.org");
    assert!(workspace.link("gate").unwrap().redirects.is_empty());
    // What an administrator writes into it goes along.
    let mail = uflosc_core::RecordData::Mx { preference: 10, server: "mail.example.net".into() };
    let record = uflosc_core::Record { id: "mx".into(), name: "example.org".into(), data: mail };
    assert!(workspace.change(&operator, Change::RecordSet { record: record.clone() }).is_err());
    workspace.change(&me, Change::RecordSet { record }).unwrap();
    let zone = workspace.link("gate").unwrap().zones.remove(0);
    let kinds = |zone: &Zone, name: &str| -> Vec<u16> {
        zone.signed.iter().filter(|record| record.name == name).map(|record| record.kind).collect()
    };
    // NS, SOA, MX, NSEC and DNSKEY, each with its signature; asked again, it is the same.
    assert_eq!(kinds(&zone, "example.org"), [2, 46, 6, 46, 15, 46, 47, 46, 48, 46]);
    assert_eq!(kinds(&zone, "www.example.org"), [1, 46, 47, 46]);
    assert_eq!(workspace.link("gate").unwrap().zones, [zone]);
    // A second host is named in the zone once its agent says that it signs, or if nothing is known of it.
    let mut second = host("second", Driver::Gateway);
    second.zones = vec!["example.org".to_owned()];
    workspace.set_host(&me, second, Some("203.0.113.8:51820".into()), key("s")).unwrap();
    let servers = |workspace: &Workspace| {
        let zone = workspace.link("gate").unwrap().zones.remove(0);
        zone.signed.iter().filter(|record| record.name == "example.org" && record.kind == 2).count()
    };
    assert_eq!(servers(&workspace), 2);
    let say = |workspace: &mut Workspace, zones: &[&str]| {
        let zones = zones.iter().map(|zone| zone.to_string()).collect();
        let facts = HostFacts { zones, driver: Some("a gateway".into()), ..HostFacts::default() };
        let (receiving, serials) = (None, BTreeMap::new());
        let presence = HostPresence {
            seen_ms: 0,
            facts,
            machines: vec![],
            receiving,
            serials,
            copies: None,
            here: None,
            seen: vec![],
            tried: vec![],
            told: vec![],
            consoles: None,
            challenge: None,
            reported_ms: 0,
        };
        workspace.hosts.insert("second".into(), presence);
    };
    say(&mut workspace, &[]);
    assert_eq!(servers(&workspace), 1);
    say(&mut workspace, &["example.org"]);
    assert_eq!(servers(&workspace), 2);
    assert_eq!(workspace.link("second").unwrap().zones[0].signed, workspace.link("gate").unwrap().zones[0].signed);
    // Two names for one host: the whole zone says them, the same at every host, and the key stays.
    let trust = workspace.trust("example.org");
    let names = [("example.org".to_owned(), vec!["ns1".to_owned(), "ns9".to_owned()])].into();
    let named = Host { name_servers: names, ..workspace.cloud().hosts["gate"].clone() };
    workspace.set_host(&me, named, open.clone(), None).unwrap();
    let zone = workspace.link("gate").unwrap().zones.remove(0);
    assert_eq!(kinds(&zone, "example.org")[..4], [2, 2, 2, 46]);
    assert_eq!(
        (kinds(&zone, "ns1.example.org"), kinds(&zone, "ns9.example.org")),
        (vec![1, 46, 47, 46], vec![1, 46, 47, 46])
    );
    assert!(kinds(&zone, "ns.example.org").is_empty());
    assert_eq!(
        (&workspace.link("second").unwrap().zones[0].signed, workspace.trust("example.org")),
        (&zone.signed, trust)
    );
    // Agents from before the signatures go by these.
    let found: Vec<_> = zone.records.iter().map(|record| record.name.as_str()).collect();
    assert_eq!(found, ["www.example.org", "ns1.example.org", "ns9.example.org", "ns2.example.org"]);
    // Somebody elsewhere may fetch it, with a key only the hosts that can take it get.
    let registrar = || uflosc_core::Transfer {
        id: "registrar".into(),
        zone: "example.org".into(),
        name: "Registrar".into(),
        addresses: vec![[198, 51, 100, 1].into()],
        notify: vec![[198, 51, 100, 1].into()],
        keys: vec![],
    };
    assert!(workspace.set_transfer(&operator, registrar(), vec![NewKey::default()]).is_err());
    let (kept, made) = workspace.set_transfer(&me, registrar(), vec![NewKey::default()]).unwrap();
    assert_eq!((kept.keys.len(), made.len(), &kept.keys[0].name), (1, 1, &made[0].0));
    assert!(made[0].0.ends_with(".example.org") && !format!("{:?}", workspace.cloud()).contains(&made[0].1.reveal()));
    let fetched = |workspace: &Workspace, host: &str| workspace.link(host).unwrap().zones.remove(0).transfers;
    assert!(fetched(&workspace, "gate").is_empty(), "it has no place for a key: then nobody, not everybody there");
    let gate = HybridKeys::generate(HOST);
    let receiving = Some(kernoid_core::base64url(&gate.receiving().0));
    let (facts, serials) = (HostFacts::default(), BTreeMap::new());
    let presence = HostPresence {
        seen_ms: 0,
        facts,
        machines: vec![],
        receiving,
        serials,
        copies: None,
        here: None,
        seen: vec![],
        tried: vec![],
        told: vec![],
        consoles: None,
        challenge: None,
        reported_ms: 0,
    };
    workspace.hosts.insert("gate".into(), presence.clone());
    let sent = fetched(&workspace, "gate").remove(0);
    assert_eq!((&sent.addresses, sent.keys.len()), (&registrar().addresses, 1));
    assert_eq!(fetched(&workspace, "gate").remove(0), sent, "the same when asked again");
    let context = uflosc_protocol::key_context(&sent.keys[0].name, "hmac-sha256");
    let secret = gate.open(&context, &kernoid_core::from_base64url(&sent.keys[0].sealed).unwrap()).unwrap();
    let text = kernoid_codec::base64::STANDARD.encode(&secret);
    assert_eq!(text, made[0].1.reveal());
    // A second one while it changes; the first one is kept by its name, and then goes.
    let old = NewKey { name: Some(made[0].0.clone()), ..NewKey::default() };
    let theirs = NewKey {
        name: Some("theirs".into()),
        algorithm: Some(TsigAlgorithm::Sha512),
        secret: Some(Secret::read(&text).unwrap()),
    };
    let (both, none) = workspace.set_transfer(&me, registrar(), vec![old, theirs]).unwrap();
    assert_eq!((&both.keys[0], both.keys.len(), none.len()), (&kept.keys[0], 2, 0));
    let theirs = NewKey { name: Some("theirs".into()), ..NewKey::default() };
    let (one, _) = workspace.set_transfer(&me, registrar(), vec![theirs]).unwrap();
    assert_eq!(one.keys, both.keys[1..]);
    // A zone from elsewhere goes to its hosts, with a key only those that can take it get.
    let copied = Copied {
        id: "copied".into(),
        zone: "example.net".into(),
        hosts: vec!["gate".into(), "second".into()],
        from: vec![[198, 51, 100, 1].into()],
        keys: vec![],
    };
    assert!(workspace.set_copy(&operator, copied.clone(), vec![]).is_err());
    let (kept, made) = workspace.set_copy(&me, copied.clone(), vec![NewKey::default()]).unwrap();
    assert!(made.len() == 1 && made[0].0.ends_with(".example.net") && kept.keys[0].name == made[0].0);
    let copies = |workspace: &Workspace, host: &str| workspace.link(host).unwrap().copies;
    assert!(copies(&workspace, "second").is_empty() && copies(&workspace, "home").is_empty());
    assert!(copies(&workspace, "gate").is_empty(), "it did not say anything yet");
    workspace.hosts.insert("gate".into(), presence.clone());
    let sent = copies(&workspace, "gate").remove(0);
    assert_eq!((&*sent.zone, &sent.from, sent.keys.len()), ("example.net", &copied.from, 1));
    let context = uflosc_protocol::key_context(&sent.keys[0].name, "hmac-sha256");
    let opened = gate.open(&context, &kernoid_core::from_base64url(&sent.keys[0].sealed).unwrap()).unwrap();
    assert_eq!(kernoid_codec::base64::STANDARD.encode(&opened), made[0].1.reveal());
    workspace.set_copy(&me, copied, vec![]).unwrap();
    assert_eq!(copies(&workspace, "second").len(), 1);
    workspace.change(&me, Change::CopyRemoved { id: "copied".into() }).unwrap();
    // By the address alone, every host can.
    workspace.set_transfer(&me, registrar(), vec![]).unwrap();
    assert!(fetched(&workspace, "second")[0].keys.is_empty());
    let gone = Host { zones: vec![], name_servers: Default::default(), ..workspace.cloud().hosts["gate"].clone() };
    workspace.set_host(&me, gone, open.clone(), None).unwrap();
    let last = Host { zones: vec![], ..workspace.cloud().hosts["second"].clone() };
    assert!(workspace.set_host(&me, last, Some("203.0.113.8:51820".into()), None).is_err());
    workspace.change(&me, Change::TransferRemoved { id: "registrar".into() }).unwrap();
    assert_eq!(workspace.name_of("registrar"), "example.org → Registrar");
    let zones = vec!["example.org".to_owned()];
    let names = [("example.org".to_owned(), vec!["ns1".to_owned(), "ns9".to_owned()])].into();
    let back = Host { zones, name_servers: names, ..workspace.cloud().hosts["gate"].clone() };
    workspace.set_host(&me, back, open.clone(), None).unwrap();
    // A name server elsewhere is named and signed as well, and asked; what it said goes with it.
    let elsewhere = uflosc_core::RecordData::Ns { server: "ns.example.net".into() };
    let other = uflosc_core::Record { id: "other".into(), name: "example.org".into(), data: elsewhere };
    workspace.change(&me, Change::RecordSet { record: other }).unwrap();
    let zone = workspace.link("gate").unwrap().zones.remove(0);
    assert_eq!(kinds(&zone, "example.org")[..5], [2, 2, 2, 2, 46]);
    let asked = workspace.foreign_due().remove(0);
    assert_eq!((&*asked.zone, &*asked.server), ("example.org", "ns.example.net"));
    workspace.foreign_said(&asked, None);
    assert!(workspace.foreign_due().is_empty());
    assert!(workspace.foreign_servers("example.org").all(|(_, known)| known.unwrap().problem.is_none()));
    workspace.change(&me, Change::RecordRemoved { id: "other".into() }).unwrap();
    workspace.foreign_said(&asked, None);
    assert!(workspace.foreign.is_empty() && workspace.foreign_servers("example.org").next().is_none());
    let usual = Host { name_servers: Default::default(), ..workspace.cloud().hosts["gate"].clone() };
    workspace.set_host(&me, usual, open.clone(), None).unwrap();
    workspace.hosts.clear();
    workspace.change(&me, Change::HostRemoved { id: "second".into() }).unwrap();
    workspace.change(&me, Change::RecordRemoved { id: "mx".into() }).unwrap();
    let web = workspace.set_vm(&me, Vm { ways: vec![], ..web }, std::slice::from_ref(&inside.id)).unwrap();
    // A port of the gateway: it is told where that leads, and the machine's host lets it in there, once for both ports.
    let port = |outside| uflosc_core::Port { host: "gate".into(), outside, inside: 22, proxy: true };
    let web = Vm { ports: vec![port(2222), port(2223)], ..web };
    let web = workspace.set_vm(&me, web, std::slice::from_ref(&inside.id)).unwrap();
    let (gate, home) = (workspace.link("gate").unwrap(), workspace.link("home").unwrap());
    let told = uflosc_protocol::Port { outside: 2222, address: web.interfaces[0].address, inside: 22, proxy: true };
    assert_eq!((&gate.ports[0], gate.ports.len(), gate.doors.len(), home.ports.len()), (&told, 2, 0, 0));
    assert_eq!(home.doors, [Door { from: gate.address, to: told.address, port: 22 }]);
    let web = workspace.set_vm(&me, Vm { ports: vec![], ..web }, std::slice::from_ref(&inside.id)).unwrap();

    // A machine no hypervisor has links itself to the gateway, which knows its networks; the others go through there.
    workspace.set_host(&me, host("mac", Driver::Omaflake), None, None).unwrap();
    let back = workspace.add_network(&me, "back", None, false, None).unwrap();
    let way = uflosc_core::Way { name: "mac.example.org".into(), port: 80, host: "gate".into() };
    let roams = Vm { host: Some("mac".into()), ways: vec![way], ..vm("roams") };
    let roams = workspace.set_vm(&me, roams, &[inside.id.clone(), back.id]).unwrap();
    let guest = |id: &str, vm: &Vm, c: &str| Guest {
        id: id.into(),
        name: id.into(),
        key: id.into(),
        vm: Some(vm.id.clone()),
        link_key: key(c),
    };
    assert!(workspace.machine_link(&roams).is_none(), "its key is not known yet");
    workspace.change(&me, Change::GuestSet { guest: guest("one", &roams, "r") }).unwrap();
    for taken in ["r", "g"] {
        assert!(workspace.change(&me, Change::GuestSet { guest: guest("two", &web, taken) }).is_err(), "{taken}");
    }
    workspace.change(&me, Change::GuestSet { guest: guest("two", &web, "w") }).unwrap();
    assert!(workspace.machine_link(&web).is_none(), "its hypervisor has it in its networks");
    let mine: Vec<_> = roams.interfaces.iter().map(|at| at.address).collect();
    let gate = workspace.link("gate").unwrap();
    let peer = gate.peers.iter().find(|peer| Some(&peer.key) == key("r").as_ref()).unwrap();
    assert_eq!((&peer.addresses, &gate.roaming, gate.networks.len()), (&mine, &mine, 2));
    assert_eq!((gate.ways[0].address, gate.doors.len()), (mine[0], 0));
    let home = workspace.link("home").unwrap();
    assert!(mine.iter().all(|address| home.peers[0].addresses.contains(address)) && home.roaming.is_empty());
    assert!(home.elsewhere.iter().any(|vm| vm.name == "roams" && vm.address == mine[0]));
    assert!(home.elsewhere.iter().all(|vm| vm.address != mine[1]), "nobody there is in that network");
    let link = workspace.machine_link(&roams).unwrap();
    assert_eq!((Some(&link.key), Some(&link.endpoint)), (key("g").as_ref(), open.as_ref()));
    assert_eq!(link.networks[0].others.iter().map(|vm| vm.name.as_str()).collect::<Vec<_>>(), ["web", "db"]);
    assert!(link.networks[1].others.is_empty() && link.gateways == [gate.address]);

    // With a rule it finds machines of another network too, and each host hears of those it does not run.
    let front = workspace.add_network(&me, "front", None, true, None).unwrap();
    let there = Vm { host: Some("away".into()), ..vm("cache") };
    let cache = workspace.set_vm(&me, there, std::slice::from_ref(&front.id)).unwrap();
    assert!(workspace.rules_for("home").unwrap().elsewhere.is_empty(), "no rule means anybody");
    for back in [false, true] {
        let mut sides =
            [uflosc_core::Side::Vm { id: roams.id.clone() }, uflosc_core::Side::Network { id: front.id.clone() }];
        if back {
            sides.reverse();
        }
        let [from, to] = sides;
        let (id, services) = ("r".to_owned(), vec![uflosc_core::Service::Ping]);
        let rule = uflosc_core::Rule { id, from, to, services, note: String::new() };
        workspace.change(&me, Change::RuleSet { rule }).unwrap();
        let link = workspace.machine_link(&roams).unwrap();
        assert_eq!((link.networks.len(), link.networks[2].name.as_str()), (3, "front"));
        assert_eq!(
            (link.networks[2].address, link.networks[2].others[0].address),
            (mine[0], cache.interfaces[0].address)
        );
        let hears = |host: &str| {
            let elsewhere = workspace.rules_for(host).unwrap().elsewhere;
            let mut all: Vec<_> = elsewhere.into_iter().map(|placed| (placed.name, placed.linked_here)).collect();
            all.sort();
            all
        };
        let (cache, roams) = (("cache".to_owned(), false), |here| ("roams".to_owned(), here));
        assert_eq!(hears("gate"), [cache.clone(), roams(true)]);
        assert_eq!(hears("home"), [cache, roams(false)]);
        assert_eq!(hears("away"), [roams(false)]);
        assert!(workspace.rules_for("mac").is_none());
    }
    workspace.change(&me, Change::RuleRemoved { id: "r".into() }).unwrap();
    assert_eq!(workspace.machine_link(&roams).unwrap().networks.len(), 2);
    workspace.change(&me, Change::VmRemoved { id: roams.id }).unwrap();
    assert!(workspace.link("gate").unwrap().roaming.is_empty());

    // Whoever is invited comes home through the gateway, and learns nothing else.
    let (invite, _) = workspace.invite_host(&me, "http://10.200.0.1:18111", "away", 1).unwrap();
    let address = workspace.cloud().hosts["home"].link.as_ref().unwrap().address;
    assert_eq!(invite.url, format!("http://{address}:18111"));
    let way = invite.link.unwrap();
    assert_eq!((way.address, &way.peers[0].addresses), (away.link.unwrap().address, &vec![address]));
    assert!(workspace.invite_host(&me, "http://a:1", "home", 1).unwrap().0.link.is_none());
    // A key belongs to one host, and a changed host keeps it.
    assert!(workspace.take_link_key("away", &key("h").unwrap()).is_err());
    let gate = workspace.set_host(&me, host("gate", Driver::Gateway), None, None).unwrap();
    assert_eq!(gate.link.unwrap().key, key("g"));
}

#[test]
fn the_computer_of_the_management_layer_is_let_in_once() {
    let mut workspace = Workspace::new();
    let invite = workspace.invite_home("http://10.200.0.1:18111", "cloud").unwrap().expect("nobody has joined");
    let home = workspace.cloud().home.clone().expect("a home");
    let host = &workspace.cloud().hosts[&home];
    assert_eq!((host.name.as_str(), host.driver), ("cloud", Driver::Hypervisor));

    let keys = HybridKeys::generate(uflosc_protocol::HOST);
    let join = HostJoin { invite: invite.id, time_ms: now_ms() };
    workspace.join_host(&Envelope::seal(&join, &keys).with_proof(&invite.secret)).unwrap();
    // Not again, whatever the computer or the host in the plan is called by now.
    assert!(workspace.invite_home("u", "renamed").unwrap().is_none());
    assert_eq!(workspace.cloud().hosts.len(), 1);

    // Put out, it may join again, as the same host.
    workspace.change(&Actor::local(), Change::HostAgentRemoved { host: home.clone() }).unwrap();
    assert!(workspace.invite_home("u", "renamed").unwrap().is_some());
    assert_eq!(workspace.cloud().home, Some(home));
}

#[test]
fn a_hypervisor_is_told_the_rules_and_says_which_it_enforces() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let host = |name: &str, driver| Host {
        id: name.into(),
        name: name.into(),
        system: HostSystem::Linux,
        arch: Arch::X86_64,
        driver,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    for host in [host("h", Driver::Hypervisor), host("mac", Driver::Omaflake)] {
        workspace.change(&me, Change::HostSet { host }).unwrap();
    }
    let inside = workspace.add_network(&me, "inside", None, false, None).unwrap();
    let back = workspace.add_network(&me, "back", None, false, None).unwrap();
    let web = workspace.set_vm(&me, vm("web"), std::slice::from_ref(&inside.id)).unwrap();
    let (invite, _) = workspace.invite_host(&me, "u", "h", 1).unwrap();
    let keys = HybridKeys::generate(uflosc_protocol::HOST);
    let join = HostJoin { invite: invite.id, time_ms: now_ms() };
    workspace.join_host(&Envelope::seal(&join, &keys).with_proof(&invite.secret)).unwrap();

    let mut time_ms = now_ms();
    let mut report = |workspace: &mut Workspace, rules: Option<String>| {
        time_ms += 1;
        let facts = HostFacts { rules, ..HostFacts::default() };
        let report = HostReport {
            host: "h".into(),
            time_ms,
            facts,
            machines: vec![],
            receiving: None,
            serials: BTreeMap::new(),
            copies: None,
            here: None,
            seen: vec![],
            tried: vec![],
            told: vec![],
            consoles: None,
            challenge: None,
        };
        workspace.report_host(&Envelope::seal(&report, &keys)).unwrap().open::<HostOrders>(CLOUD).unwrap().0.rules
    };
    // An agent from before says nothing: then it is not known to enforce them, not even none.
    let open = vec![inside.id.clone(), back.id.clone()];
    // New networks lead to the internet only.
    let outside = |all: &[String], internet: &[String]| {
        Some(uflosc_protocol::Outside { all: all.to_vec(), internet: internet.to_vec() })
    };
    assert_eq!(
        report(&mut workspace, None),
        Some(Rules { open: open.clone(), outside: outside(&[], &open), ..Rules::default() })
    );
    assert_eq!((workspace.ruled("h"), workspace.ruled("mac")), (Some(false), None));
    let rule = uflosc_core::Rule {
        id: "r".into(),
        from: uflosc_core::Side::Vm { id: web.id.clone() },
        to: uflosc_core::Side::Network { id: back.id.clone() },
        services: vec![uflosc_core::Service::Tcp { from: 5432, to: 5432 }],
        note: String::new(),
    };
    workspace.change(&me, Change::RuleSet { rule }).unwrap();
    let rules = report(&mut workspace, None).unwrap();
    let services = vec![Service::Tcp { from: 5432, to: 5432 }];
    assert_eq!(
        rules.allowed,
        [Allowed { from: Side::Machine { id: web.id }, to: Side::Network { id: back.id.clone() }, services }]
    );
    report(&mut workspace, Some(rules.revision()));
    assert_eq!(workspace.ruled("h"), Some(true));
    workspace.change(&me, Change::RuleRemoved { id: "r".into() }).unwrap();
    assert_eq!(workspace.ruled("h"), Some(false), "the host has not heard of it yet");
    // A closed network is one it does not find among the open ones.
    let rules = report(&mut workspace, None).unwrap();
    report(&mut workspace, Some(rules.revision()));
    workspace.change(&me, Change::NetworkSet { network: Network { closed: true, ..back.clone() } }).unwrap();
    assert_eq!(workspace.ruled("h"), Some(false));
    assert_eq!(report(&mut workspace, None).unwrap().open, std::slice::from_ref(&inside.id));
    // One that lets nothing out is not among those that do.
    let nothing = Network { outside: uflosc_core::Outside::Nothing, ..workspace.cloud().networks[&back.id].clone() };
    workspace.change(&me, Change::NetworkSet { network: nothing }).unwrap();
    let all = Network { outside: uflosc_core::Outside::All, ..inside.clone() };
    workspace.change(&me, Change::NetworkSet { network: all }).unwrap();
    assert_eq!(workspace.ruled("h"), Some(false));
    assert_eq!(report(&mut workspace, None).unwrap().outside, outside(&[inside.id], &[]));
}

#[test]
fn a_machine_leaves_through_another_host_and_both_know() {
    let mut workspace = Workspace::new();
    let me = Actor::local();
    let host = |id: &str, driver| Host {
        id: id.into(),
        name: id.into(),
        system: HostSystem::Linux,
        arch: Arch::Aarch64,
        driver,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    let key = |letter: &str| Some(format!("{}=", letter.repeat(43)));
    workspace.set_host(&me, host("metal", Driver::Hypervisor), None, key("A")).unwrap();
    workspace.set_host(&me, host("gate", Driver::Gateway), Some("9.9.9.1:51820".into()), key("B")).unwrap();
    let inside = workspace.add_network(&me, "inside", None, false, None).unwrap();
    let mail = Vm { host: Some("metal".into()), leaves_through: Some("gate".into()), ..vm("mail") };
    let mail = workspace.set_vm(&me, mail, std::slice::from_ref(&inside.id)).unwrap();
    let web = Vm { host: Some("metal".into()), ..vm("web") };
    workspace.set_vm(&me, web, std::slice::from_ref(&inside.id)).unwrap();

    let at = vec![mail.interfaces[0].address];
    let (metal, gate) = (workspace.link("metal").unwrap(), workspace.link("gate").unwrap());
    assert_eq!(metal.leaving, Some(uflosc_protocol::Leaving { through: key("B"), machines: at.clone() }));
    assert!(metal.let_out.is_empty() && gate.leaving.is_none());
    assert_eq!(gate.let_out, at);
    assert!(metal.peers.iter().any(|peer| Some(&peer.key) == key("B").as_ref() && peer.endpoint.is_some()));

    // Taken back, neither has anything of it.
    workspace.set_vm(&me, Vm { leaves_through: None, ..mail }, &[inside.id]).unwrap();
    let (metal, gate) = (workspace.link("metal").unwrap(), workspace.link("gate").unwrap());
    assert!(metal.leaving.is_none() && gate.let_out.is_empty());
}

#[test]
fn what_a_device_reports_is_in_its_zone_and_not_in_the_journal() {
    let folder = std::env::temp_dir().join(format!("uflosc-devices-{}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    let me = Actor::local();
    let mut workspace = Workspace::open(&folder).unwrap();
    let gate = Host {
        id: "gate".into(),
        name: "gate".into(),
        system: HostSystem::Linux,
        arch: Arch::X86_64,
        driver: Driver::Gateway,
        link: None,
        ipv6: None,
        zones: vec!["example.org".into()],
        name_servers: Default::default(),
        changing: None,
    };
    let gate = Host { id: new_id(), ..gate };
    let home = Host { id: new_id(), name: "home".into(), driver: Driver::Hypervisor, zones: vec![], ..gate.clone() };
    let key = |byte: u8| Some(kernoid_codec::base64::STANDARD.encode([byte; 32]));
    workspace.set_host(&me, home.clone(), None, key(1)).unwrap();
    workspace.change(&me, Change::HomeSet { host: home.id.clone() }).unwrap();
    workspace.set_host(&me, gate.clone(), Some("9.9.9.1:51820".into()), key(2)).unwrap();
    let operator = Actor { role: Role::Operator, ..me.clone() };
    assert!(workspace.add_dynamic(&operator, "home.example.org".into()).is_err());
    let (device, password) = workspace.add_dynamic(&me, "home.example.org".into()).unwrap();
    let updates = uflosc_core::Updates { name: "dyn.example.org".into(), host: gate.id.clone() };
    assert!(workspace.set_updates(&operator, Some(updates.clone())).is_err());
    workspace.set_updates(&me, Some(updates)).unwrap();

    // The one host passes it on, to the management layer at its place in the link.
    let orders = workspace.link(&gate.id).unwrap();
    let passed = orders.updates.unwrap();
    let at = workspace.cloud().hosts[&home.id].link.as_ref().unwrap().address;
    assert_eq!((&*passed.name, passed.address, passed.port), ("dyn.example.org", at, UPDATES_PORT));
    assert!(workspace.link(&home.id).unwrap().updates.is_none());
    let records = |workspace: &Workspace| {
        let zone = workspace.link(&gate.id).unwrap().zones.remove(0);
        let signed = zone.signed.iter().filter(|one| one.name == "home.example.org" && one.kind == 1);
        let signed = signed.map(|one| (one.ttl, one.data.clone())).collect::<Vec<_>>();
        let serial = workspace.zones.serial("example.org");
        let plain: Vec<_> = zone.records.into_iter().map(|one| (one.name, one.address.to_string())).collect();
        (signed, plain, serial)
    };
    let (signed, plain, first) = records(&workspace);
    assert!(signed.is_empty() && plain.contains(&("dyn.example.org".into(), "9.9.9.1".into())), "{plain:?}");

    let from = "9.9.9.9".parse().unwrap();
    let asked = |address: &str| Reported {
        names: vec!["HOME.example.org.".into()],
        addresses: Some(vec![address.into()]),
        all: false,
    };
    let lines = || std::fs::read_to_string(folder.join("events.jsonl")).unwrap().lines().count();
    let before = lines();
    let mut now = now_ms();
    for last in 1..=100 {
        now += 11_000;
        let said = workspace.report_address((&device.user, &password), from, &asked(&format!("9.9.8.{last}")), now);
        assert!(matches!(&said.unwrap()[..], [Outcome::Good(_)]), "{last}");
    }
    assert_eq!(lines(), before, "a hundred addresses, and nothing in the journal");
    let (signed, plain, second) = records(&workspace);
    assert_eq!(signed, [(60, kernoid_core::base64url(&[9, 9, 8, 100]))]);
    assert!(plain.contains(&("home.example.org".into(), "9.9.8.100".into())) && second > first);
    assert_eq!(records(&workspace).2, second, "the same as long as nothing changes");

    // Not too often, but one that is there already is always good.
    let mut often = Vec::new();
    for last in 1..=7 {
        let said = workspace.report_address((&device.user, &password), from, &asked(&format!("9.9.7.{last}")), now);
        often.extend(said.unwrap());
    }
    assert!(often[..4].iter().all(|said| matches!(said, Outcome::Good(_))), "{often:?}");
    assert_eq!(often.last(), Some(&Outcome::TooOften));
    assert!(workspace.said(&device.id).unwrap().problem.as_ref().unwrap().contains("too often"));
    let kept = *workspace.reported(&device.id).unwrap();
    let same = kept.ipv4.unwrap().to_string();
    let said = workspace.report_address((&device.user, &password), from, &asked(&same), now).unwrap();
    assert_eq!(said, [Outcome::Unchanged(vec![same.parse().unwrap()])]);

    // Wrong ones are told to stop at some time; the right password always counts.
    let wrong = |workspace: &mut Workspace, user: &str, from: &str| {
        workspace.report_address((user, "guessed"), from.parse().unwrap(), &asked(&same), now).unwrap_err()
    };
    let tries: Vec<_> = (0..12).map(|last| wrong(&mut workspace, &device.user, &format!("2620:fe::{last}"))).collect();
    assert_eq!((tries[0], tries[11]), (Stranger::Wrong, Stranger::TooOften));
    assert_eq!(wrong(&mut workspace, "nobody", "9.9.9.10"), Stranger::Wrong);
    let from: std::net::IpAddr = "2620:fe::1".parse().unwrap();
    assert!(workspace.report_address((&device.user, &password), from, &asked(&same), now).is_ok());

    // It is there after a restart, and gone with the device.
    drop(workspace);
    let mut workspace = Workspace::open(&folder).unwrap();
    assert_eq!(workspace.reported(&device.id), Some(&kept));
    let file = || std::fs::read_to_string(folder.join("addresses.json")).unwrap();
    assert!(file().contains(&same) && !file().contains(&password));
    assert!(!std::fs::read_to_string(folder.join("events.jsonl")).unwrap().contains(&password));
    workspace.change(&me, Change::DynamicRemoved { id: device.id.clone() }).unwrap();
    assert!(workspace.reported(&device.id).is_none() && !file().contains(&same));
    assert!(records(&workspace).0.is_empty());
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn a_host_gets_the_password_for_a_provider_and_nobody_else_does() {
    use uflosc_protocol::Announced;

    let mut workspace = Workspace::new();
    let me = Actor::local();
    let host = Host {
        id: "home".into(),
        name: "home".into(),
        system: HostSystem::Linux,
        arch: Arch::X86_64,
        driver: Driver::Gateway,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: Some(uflosc_core::Changing::default()),
    };
    let link_key = format!("{}=", "A".repeat(43));
    workspace.set_host(&me, host, Some("9.9.9.9:51820".into()), Some(link_key)).unwrap();
    let (invite, _) = workspace.invite_host(&me, "u", "home", 1).unwrap();
    let own = HybridKeys::generate(uflosc_protocol::HOST);
    let join = HostJoin { invite: invite.id, time_ms: now_ms() };
    workspace.join_host(&Envelope::seal(&join, &own).with_proof(&invite.secret)).unwrap();
    let (start, mut count) = (now_ms(), 0);
    let mut say = |workspace: &mut Workspace, takes: bool| {
        count += 1;
        let here = uflosc_protocol::Here { card: vec!["9.9.9.20".parse().unwrap()], ..Default::default() };
        let report = HostReport {
            host: "home".into(),
            time_ms: start + count,
            facts: HostFacts::default(),
            machines: vec![],
            receiving: takes.then(|| kernoid_core::base64url(&own.receiving().0)),
            serials: BTreeMap::new(),
            copies: None,
            here: Some(here),
            seen: vec![],
            tried: vec![],
            told: vec![],
            consoles: None,
            challenge: None,
        };
        let answer = workspace.report_host(&Envelope::seal(&report, &own)).unwrap();
        answer.open::<HostOrders>(CLOUD).unwrap().0.link.unwrap().announcements
    };

    let web = |url: &str, password: Option<&str>| {
        let password = password.map(|password| Password(password.into()));
        NewProvider::Web { url: url.into(), user: "me".into(), password }
    };
    let (url, which) =
        ("https://dyn.example.net/nic/update", || ("a".into(), "home".into(), "home.example.net".into()));
    assert!(workspace.set_announcement(&me, which(), web(url, None)).is_err(), "a password is needed");
    let (_, made) = workspace.set_announcement(&me, which(), web(url, Some("geheim"))).unwrap();
    assert!(made.is_empty());
    assert!(say(&mut workspace, false).is_empty(), "an agent that cannot take it");
    let orders = say(&mut workspace, true);
    let Announced::Web { password, .. } = &orders[0].to else { panic!() };
    let sealed = kernoid_core::from_base64url(&password.sealed).unwrap();
    let context = uflosc_protocol::key_context(&password.name, &password.algorithm);
    assert_eq!(own.open(&context, &sealed).unwrap(), b"geheim");
    assert_eq!(orders[0].addresses, ["9.9.9.20".parse::<std::net::IpAddr>().unwrap()]);
    assert_eq!(say(&mut workspace, true), orders, "the same as long as nothing changes");
    assert!(!serde_json::to_string(&(&orders, &workspace.cloud().announcements)).unwrap().contains("geheim"));

    // Without saying it again it stays, but is not sent anywhere else.
    let (again, _) = workspace.set_announcement(&me, which(), web(url, None)).unwrap();
    assert_eq!(Some(&again), workspace.cloud().announcements.get("a"));
    assert!(workspace.set_announcement(&me, which(), web("https://else.example.net/", None)).is_err());

    let key = NewKey { name: Some("k".into()), ..NewKey::default() };
    let dns = NewProvider::Dns { server: "9.9.9.1".into(), zone: "example.net".into(), key };
    let (_, made) = workspace.set_announcement(&me, which(), dns).unwrap();
    let changed = say(&mut workspace, true);
    let Announced::Dns { key, .. } = &changed[0].to else { panic!() };
    assert_eq!((made[0].0.as_str(), key.name.as_str()), ("k", "k"));
    assert_ne!(orders[0].revision, changed[0].revision);
    workspace.change(&me, Change::AnnouncementRemoved { id: "a".into() }).unwrap();
    assert!(say(&mut workspace, true).is_empty());
}

#[test]
fn what_leads_to_a_host_follows_it_when_its_address_changes() {
    use uflosc_protocol::{Here, LinkOrders, Seen, Tried};

    let folder = std::env::temp_dir().join(format!("uflosc-changing-{}", now_ms()));
    let mut workspace = Workspace::open(&folder).unwrap();
    let me = Actor::local();
    let link_key = |letter: char| format!("{}=", letter.to_string().repeat(43));
    let mut keys = BTreeMap::new();
    let host = |id: &str, zones: &[&str], changing: bool| Host {
        id: id.into(),
        name: id.into(),
        system: HostSystem::Linux,
        arch: Arch::X86_64,
        driver: Driver::Gateway,
        link: None,
        ipv6: None,
        zones: zones.iter().map(ToString::to_string).collect(),
        name_servers: Default::default(),
        changing: changing.then(uflosc_core::Changing::default),
    };
    let set = |workspace: &mut Workspace, id: &str, at: &str, zones: &[&str], changing: bool, letter: char| {
        let at = (!at.is_empty()).then(|| format!("{at}:51820"));
        workspace.set_host(&me, host(id, zones, changing), at, Some(link_key(letter))).unwrap()
    };
    // An address is needed to begin with.
    assert!(workspace.set_host(&me, host("home", &[], true), None, Some(link_key('A'))).is_err());
    set(&mut workspace, "home", "9.9.9.9", &["example.org"], true, 'A');
    set(&mut workspace, "gate", "9.9.9.1", &[], false, 'B');
    set(&mut workspace, "far", "", &[], false, 'C');
    for id in ["home", "gate", "far"] {
        let (invite, _) = workspace.invite_host(&me, "u", id, 1).unwrap();
        let own = HybridKeys::generate(uflosc_protocol::HOST);
        let join = HostJoin { invite: invite.id, time_ms: now_ms() };
        workspace.join_host(&Envelope::seal(&join, &own).with_proof(&invite.secret)).unwrap();
        keys.insert(id, own);
    }
    let changes = workspace.cloud().hosts.len();
    let start = now_ms();
    let mut count = 0;
    let mut say =
        |workspace: &mut Workspace, id: &str, here: Option<&[&str]>, seen: &[(&str, i64, i64)], tried: Vec<Tried>| {
            count += 1;
            let time_ms = start + count;
            let here =
                here.map(|card| Here { card: card.iter().map(|at| at.parse().unwrap()).collect(), ..Here::default() });
            // In seconds from the start.
            let at = |seconds: i64| start.saturating_add_signed(seconds * 1000);
            let seen = seen.iter().map(|(address, since, heard)| Seen {
                key: link_key('A'),
                address: address.parse().unwrap(),
                since_ms: at(*since),
                heard_ms: at(*heard),
            });
            let report = HostReport {
                host: id.into(),
                time_ms,
                facts: HostFacts::default(),
                machines: vec![],
                receiving: None,
                serials: BTreeMap::new(),
                copies: None,
                here,
                seen: seen.collect(),
                tried,
                told: vec![],
                consoles: None,
                challenge: None,
            };
            let answer = workspace.report_host(&Envelope::seal(&report, &keys[id])).unwrap();
            answer.open::<HostOrders>(CLOUD).unwrap().0.link.unwrap()
        };
    let to_home = |orders: &LinkOrders| {
        orders.peers.iter().find(|peer| peer.key == link_key('A')).and_then(|peer| peer.endpoint.clone()).unwrap()
    };
    let zone = |orders: &LinkOrders| orders.zones[0].address.to_string();
    let found = |workspace: &Workspace| workspace.found(&workspace.cloud().hosts["home"]);

    // Who is to look for what.
    let orders = say(&mut workspace, "gate", None, &[], vec![]);
    assert_eq!((orders.watched.clone(), orders.changing.is_none()), (vec![link_key('A')], true));
    assert_eq!((to_home(&orders), orders.tries.len()), ("9.9.9.9:51820".into(), 0));
    // On its own card: everybody hears of it, and the plan stays as it was.
    let orders = say(&mut workspace, "home", Some(&["9.9.9.20"]), &[], vec![]);
    assert_eq!((zone(&orders), orders.changing.is_some()), ("9.9.9.20".into(), true));
    assert_eq!(to_home(&say(&mut workspace, "far", None, &[], vec![])), "9.9.9.20:51820");
    assert_eq!(workspace.cloud().hosts["home"].public(), Some([9, 9, 9, 9].into()));
    // Another address on its card, and then a router before it: what another heard before that does not lead back there.
    say(&mut workspace, "far", None, &[("9.9.9.20", -9, -2)], vec![]);
    say(&mut workspace, "home", Some(&["9.9.9.21"]), &[], vec![]);
    let orders = say(&mut workspace, "home", Some(&["192.168.1.2"]), &[], vec![]);
    assert_eq!((zone(&orders), found(&workspace).by), ("9.9.9.21".into(), None));
    let orders = say(&mut workspace, "far", None, &[("9.9.9.20", -9, -2)], vec![]);
    assert_eq!(to_home(&orders), "9.9.9.21:51820");
    say(&mut workspace, "far", None, &[("9.9.9.21", 3, -2)], vec![]);
    let here = found(&workspace);
    assert_eq!((here.ipv4, here.by, here.problem), (Some([9, 9, 9, 21].into()), Some(crate::FoundBy::Host), None));
    // It did go back there: that is heard from it after the change, even if the other one never saw it elsewhere.
    let orders = say(&mut workspace, "far", None, &[("9.9.9.20", -9, 4)], vec![]);
    assert_eq!(to_home(&orders), "9.9.9.20:51820");
    say(&mut workspace, "home", Some(&["9.9.9.20"]), &[], vec![]);
    // Behind a router the others say it. The newest word counts, and what is not on the internet does not.
    say(&mut workspace, "far", None, &[("9.9.9.20", 5, 5)], vec![]);
    let orders = say(&mut workspace, "gate", None, &[("9.9.9.30", 9, 9)], vec![]);
    assert_eq!(to_home(&orders), "9.9.9.20:51820", "its own card counts more");
    let orders = say(&mut workspace, "home", Some(&["192.168.1.2"]), &[], vec![]);
    assert_eq!((zone(&orders), found(&workspace).by), ("9.9.9.30".into(), Some(crate::FoundBy::Host)));
    say(&mut workspace, "far", None, &[("192.168.1.2", 20, 20)], vec![]);
    let orders = say(&mut workspace, "gate", None, &[("9.9.9.31", 21, 21)], vec![]);
    assert_eq!(to_home(&orders), "9.9.9.31:51820");
    // Whoever hears it from outside tries whether others get in.
    let door = "9.9.9.31:53".parse().unwrap();
    let orders = say(&mut workspace, "gate", None, &[("9.9.9.31", 21, 21)], vec![]);
    assert_eq!(orders.tries, [door]);
    say(&mut workspace, "gate", None, &[("9.9.9.31", 21, 21)], vec![Tried { at: door, open: false }]);
    assert!(found(&workspace).problem.unwrap().contains("nobody gets in from outside at 9.9.9.31:53"));
    say(&mut workspace, "gate", None, &[("9.9.9.31", 21, 21)], vec![Tried { at: door, open: true }]);
    assert_eq!(found(&workspace).problem, None);
    // An address of a provider for many is known at once, and nothing leads there.
    let orders = say(&mut workspace, "home", Some(&["100.64.3.4"]), &[], vec![]);
    assert_eq!(zone(&orders), "9.9.9.31");
    assert!(found(&workspace).problem.unwrap().contains("shares the address 100.64.3.4"));
    // Nobody can say: it stays where it was.
    say(&mut workspace, "gate", None, &[], vec![]);
    let orders = say(&mut workspace, "home", Some(&["192.168.1.2"]), &[], vec![]);
    assert_eq!(zone(&orders), "9.9.9.31");
    assert!(found(&workspace).problem.unwrap().contains("nobody can say where it is"));
    // After a restart too, before anybody reported.
    drop(workspace);
    let mut workspace = Workspace::open(&folder).unwrap();
    let home = &workspace.cloud().hosts["home"];
    assert_eq!(workspace.located(home).ipv4, Some([9, 9, 9, 31].into()));
    assert_eq!(workspace.endpoint(home).as_deref(), Some("9.9.9.31:51820"));
    // None of this is in the plan. Once it does not change any more, the plan counts again.
    assert_eq!(
        (workspace.cloud().hosts.len(), workspace.moved_ms(&workspace.cloud().hosts["home"]).is_some()),
        (changes, true)
    );
    set(&mut workspace, "home", "9.9.9.9", &["example.org"], false, 'A');
    assert_eq!(zone(&say(&mut workspace, "home", None, &[], vec![])), "9.9.9.9");
    assert_eq!(workspace.reported("home"), None, "and nothing is left of it");
    std::fs::remove_dir_all(&folder).unwrap();
}

#[test]
fn devices_get_to_the_designer_and_where_a_rule_says() {
    use uflosc_core::{Rule, Side, VPN_DESIGNER, Vpn};
    use uflosc_protocol::LinkOrders;

    let mut workspace = Workspace::new();
    let (me, link_key) = (Actor::local(), |letter: char| format!("{}=", letter.to_string().repeat(43)));
    let host = |id: &str, driver, zones: &[&str]| Host {
        id: id.into(),
        name: id.into(),
        system: HostSystem::Linux,
        arch: Arch::Aarch64,
        driver,
        link: None,
        ipv6: None,
        zones: zones.iter().map(ToString::to_string).collect(),
        name_servers: Default::default(),
        changing: None,
    };
    let gate = host("gate", Driver::Gateway, &["example.org"]);
    workspace.set_host(&me, gate, Some("9.9.9.1:51820".into()), Some(link_key('A'))).unwrap();
    workspace.set_host(&me, host("home", Driver::Hypervisor, &[]), None, Some(link_key('B'))).unwrap();
    workspace.change(&me, Change::HomeSet { host: "home".into() }).unwrap();
    for id in ["n1", "n2"] {
        workspace.add_network(&me, id, None, false, Default::default()).unwrap();
    }
    let network = |workspace: &Workspace, name: &str| {
        workspace.cloud().networks.values().find(|network| network.name == name).unwrap().id.clone()
    };
    let n1 = network(&workspace, "n1");
    let db = workspace.set_vm(&me, Vm { host: Some("home".into()), ..vm("db") }, std::slice::from_ref(&n1)).unwrap();

    let vpn = || Change::VpnSet { vpn: Some(Vpn { name: "cloud.example.org".into(), host: "gate".into() }) };
    // Without a login every device could change everything.
    assert!(matches!(workspace.change(&me, vpn()), Err(AppError::Conflict(_))));
    workspace.offer(Some(([127, 0, 0, 1], 18110).into()));
    let operator = Actor { role: Role::Operator, ..Actor::local() };
    assert!(matches!(workspace.change(&operator, vpn()), Err(AppError::Forbidden(_))));
    workspace.change(&me, vpn()).unwrap();
    assert!(workspace.set_device(&operator, "a", "MacBook", Some(&link_key('C'))).is_err());
    let device = workspace.set_device(&me, "a", " MacBook ", Some(&link_key('C'))).unwrap();
    assert_eq!(device.name, "MacBook");
    assert!(workspace.set_device(&me, "a", "MacBook", Some(&link_key('D'))).is_err(), "another key is another device");

    let keys = ["gate", "home"].map(|id| {
        let (invite, _) = workspace.invite_host(&me, "u", id, 1).unwrap();
        let own = HybridKeys::generate(uflosc_protocol::HOST);
        let join = HostJoin { invite: invite.id, time_ms: now_ms() };
        workspace.join_host(&Envelope::seal(&join, &own).with_proof(&invite.secret)).unwrap();
        (id, own)
    });
    let (start, mut count) = (now_ms(), 0);
    let mut say = |workspace: &mut Workspace, at: usize, takes_devices: bool, challenge: Option<&str>| -> LinkOrders {
        count += 1;
        let (host, own) = &keys[at];
        let report = HostReport {
            host: (*host).into(),
            time_ms: start + count,
            facts: HostFacts { takes_devices, ..HostFacts::default() },
            machines: vec![],
            receiving: None,
            serials: BTreeMap::new(),
            copies: None,
            here: None,
            seen: vec![],
            tried: vec![],
            told: vec![],
            consoles: None,
            challenge: challenge.map(Into::into),
        };
        let answer = workspace.report_host(&Envelope::seal(&report, own)).unwrap();
        answer.open::<HostOrders>(CLOUD).unwrap().0.link.unwrap()
    };
    let (gate, home) = (0, 1);
    let has = |orders: &LinkOrders, letter| orders.peers.iter().any(|peer| peer.key == link_key(letter));

    // An agent from before would trust a device like a host: it is not told of any.
    let old = say(&mut workspace, gate, false, None);
    assert!(!has(&old, 'C') && old.devices.is_none());
    assert_eq!(workspace.entry_lacks(workspace.cloud().vpn.as_ref().unwrap()), Some(Lacks::Agent));
    let orders = say(&mut workspace, gate, true, None);
    assert!(has(&orders, 'C') && orders.designer.is_none());
    assert_eq!(workspace.entry_lacks(workspace.cloud().vpn.as_ref().unwrap()), None);
    let to_home = orders.peers.iter().find(|peer| peer.key == link_key('B')).unwrap();
    assert!(to_home.addresses.contains(&VPN_DESIGNER) && to_home.addresses[0] != VPN_DESIGNER);
    // Only devices learn where the name leads.
    let names = |zone: &[Signed]| zone.iter().filter(|one| one.name == "cloud.example.org" && one.kind == 1).count();
    assert_eq!((names(&orders.devices.as_ref().unwrap().zone.signed), names(&orders.zones[0].signed)), (1, 0));
    let at_home = say(&mut workspace, home, true, None);
    assert_eq!(at_home.designer.as_ref().unwrap().to, ([127, 0, 0, 1], 18110).into());
    assert!(at_home.devices.is_none() && !has(&at_home, 'C'));
    assert!(at_home.peers[0].addresses.contains(&device.address));

    // What its certificate needs is said in DNS, for everybody, if the host of the designer says so and it is nothing else.
    let text = "MsijOYZxqyjGnFGwhjrhfg-Xgbl5r68WPda0J9EgqqI";
    let asked = |orders: &LinkOrders| {
        let at = |one: &&Signed| one.name == "_acme-challenge.cloud.example.org" && one.kind == 16;
        orders.zones[0].signed.iter().filter(at).count()
    };
    say(&mut workspace, home, true, Some("v=spf1 -all"));
    assert_eq!(asked(&say(&mut workspace, gate, true, Some(text))), 0);
    say(&mut workspace, home, true, Some(text));
    assert_eq!(asked(&say(&mut workspace, gate, true, None)), 1);
    say(&mut workspace, home, true, None);
    assert_eq!(asked(&say(&mut workspace, gate, true, None)), 0);

    // By itself it reaches no machine. A rule lets it, and only an admin writes one.
    let placed = |workspace: &Workspace, host| workspace.rules_for(host).unwrap().elsewhere;
    assert!(placed(&workspace, "gate").iter().all(|one| one.id != "a"));
    let rule = Rule {
        id: "r".into(),
        from: Side::Device { id: "a".into() },
        to: Side::Vm { id: db.id.clone() },
        services: vec!["tcp/5432".parse().unwrap()],
        note: String::new(),
    };
    let set = Change::RuleSet { rule: rule.clone() };
    assert!(workspace.change(&operator, set.clone()).is_err());
    assert!(workspace.change(&operator, Change::Many { changes: vec![set.clone()] }).is_err());
    workspace.change(&me, set).unwrap();
    let other = Rule { from: Side::Network { id: network(&workspace, "n2") }, ..rule };
    assert!(workspace.change(&operator, Change::RuleSet { rule: other }).is_err());
    assert!(workspace.change(&operator, Change::RuleRemoved { id: "r".into() }).is_err());
    let here = |host| placed(&workspace, host).into_iter().find(|one| one.id == "a").map(|one| one.linked_here);
    assert_eq!((here("gate"), here("home")), (Some(true), Some(false)));
    let way = workspace.device_entry(&device).unwrap();
    assert_eq!((way.key, way.endpoint.as_str()), (link_key('A'), "9.9.9.1:51820"));
    assert_eq!(way.routes, ["10.202.0.1/32", "10.202.0.2/32", &format!("{}/32", db.interfaces[0].address)]);

    // Put out, it is gone with the next report, and its rule with it.
    workspace.change(&me, Change::DeviceRemoved { id: "a".into() }).unwrap();
    assert_eq!(workspace.still_in().collect::<Vec<_>>(), ["MacBook"]);
    assert!(!has(&say(&mut workspace, gate, true, None), 'C') && workspace.cloud().rules.is_empty());
    // It has the orders; that it has followed them it says with the next report.
    say(&mut workspace, home, true, None);
    assert_eq!(workspace.still_in().count(), 1);
    say(&mut workspace, gate, true, None);
    assert_eq!(workspace.still_in().count(), 0);
    // Without a login there is no designer any more, whatever the plan says.
    workspace.offer(None);
    assert!(say(&mut workspace, home, true, None).designer.is_none());
}
