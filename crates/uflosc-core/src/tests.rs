// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

fn network(id: &str, name: &str, cidr: &str) -> Change {
    Change::NetworkSet {
        network: Network {
            id: id.into(),
            name: name.into(),
            cidr: cidr.parse().unwrap(),
            closed: false,
            outside: Outside::All,
        },
    }
}

fn vm(id: &str, name: &str) -> Vm {
    Vm {
        id: id.into(),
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
    }
}

fn set(cloud: &mut Cloud, change: Change) {
    cloud.check(&change).unwrap();
    cloud.apply(change);
}

#[test]
fn names_are_labels_of_dns() {
    for name in ["a", "web-1", &"x".repeat(63)] {
        check_name(name).unwrap();
    }
    for name in ["", "1a", "-a", "a-", "Web", "a.b", "a b", &"x".repeat(64)] {
        assert!(check_name(name).is_err(), "{name}");
    }
}

#[test]
fn networks_are_private_whole_and_apart() {
    for text in ["10.0.0.1/24", "8.8.8.0/24", "10.0.0.0/8", "10.0.0.0/30", "10.0.0.0", "172.32.0.0/16", "x/24"] {
        assert!(text.parse::<Cidr>().is_err(), "{text}");
    }
    let mut cloud = Cloud::default();
    set(&mut cloud, network("n1", "inside", "10.10.0.0/24"));
    assert_eq!(cloud.check(&network("n2", "other", "10.10.0.0/16")), Err(DomainError::Overlap("inside".into())));
    assert_eq!(cloud.check(&network("n2", "inside", "10.11.0.0/24")), Err(DomainError::NameTaken("inside".into())));
    assert_eq!(cloud.free_cidr().unwrap().to_string(), "10.10.1.0/24");
}

#[test]
fn addresses_are_given_once() {
    let mut cloud = Cloud::default();
    set(&mut cloud, network("n1", "small", "10.10.0.0/29"));
    for (at, last) in (2..=6).enumerate() {
        let id = format!("v{at}");
        let address = cloud.free_address("n1", &id).unwrap();
        assert_eq!(address.octets()[3], last);
        let mut machine = vm(&id, &format!("m{at}"));
        machine.interfaces.push(Interface { network: "n1".into(), address });
        set(&mut cloud, Change::VmSet { vm: machine });
    }
    assert_eq!(cloud.free_address("n1", "new"), Err(DomainError::Full("small".into())));
    let mut thief = vm("v9", "thief");
    thief.interfaces.push(Interface { network: "n1".into(), address: "10.10.0.2".parse().unwrap() });
    assert!(matches!(cloud.check(&Change::VmSet { vm: thief }), Err(DomainError::Address(..))));
    assert!(matches!(cloud.check(&Change::NetworkRemoved { id: "n1".into() }), Err(DomainError::InUse(..))));
}

#[test]
fn machines_go_where_they_can_run() {
    let mut cloud = Cloud::default();
    let host = |id: &str, name: &str, system, arch| Change::HostSet {
        host: Host {
            id: id.into(),
            name: name.into(),
            system,
            arch,
            driver: Driver::Omaflake,
            link: None,
            zones: vec![],
        },
    };
    set(&mut cloud, host("mac", "mac-mini", HostSystem::Macos, Arch::Aarch64));
    set(&mut cloud, host("pc", "mini-pc", HostSystem::Linux, Arch::X86_64));
    let mut mac = Vm { system: System::Macos, host: Some("mac".into()), ..vm("v1", "build") };
    set(&mut cloud, Change::VmSet { vm: mac.clone() });
    mac.host = Some("pc".into());
    assert_eq!(cloud.check(&Change::VmSet { vm: mac.clone() }), Err(DomainError::Host("mini-pc".into())));
    mac.arch = Arch::X86_64;
    assert_eq!(cloud.check(&Change::VmSet { vm: mac }), Err(DomainError::MacOs));
    assert!(matches!(cloud.check(&Change::HostRemoved { id: "mac".into() }), Err(DomainError::InUse(..))));
}

#[test]
fn ssh_keys_carry_no_options() {
    let key = format!("ssh-ed25519 {} me", "A".repeat(68));
    let with = |key: String| Change::VmSet { vm: Vm { ssh_keys: vec![key], ..vm("v", "v") } };
    let cloud = Cloud::default();
    cloud.check(&with(key.clone())).unwrap();
    for bad in [format!("command=\"rm\" {key}"), format!("{key}\nssh-rsa x"), "ssh-ed25519".into(), String::new()] {
        assert_eq!(cloud.check(&with(bad)), Err(DomainError::SshKey));
    }
}

#[test]
fn a_machine_has_one_guest_and_leaves_it_behind() {
    let mut cloud = Cloud::default();
    set(&mut cloud, Change::VmSet { vm: vm("v1", "web") });
    let guest = |id: &str| Change::GuestSet {
        guest: Guest { id: id.into(), name: id.into(), key: id.into(), vm: Some("v1".into()), link_key: None },
    };
    set(&mut cloud, guest("g1"));
    assert!(matches!(cloud.check(&guest("g2")), Err(DomainError::InUse(..))));
    set(&mut cloud, Change::VmRemoved { id: "v1".into() });
    assert_eq!(cloud.guests["g1"].vm, None);
}

#[test]
fn changes_are_read_as_they_were_written() {
    let change = network("n1", "inside", "10.10.0.0/24");
    let json = serde_json::to_string(&change).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"network_set","network":{"id":"n1","name":"inside","cidr":"10.10.0.0/24","closed":false,"outside":"all"}}"#
    );
    assert_eq!(serde_json::from_str::<Change>(&json).unwrap(), change);
    // Written before networks could be closed: open, as they were.
    assert_eq!(
        serde_json::from_str::<Change>(&json.replace(r#","closed":false,"outside":"all""#, "")).unwrap(),
        change
    );
    let rule = rule("r", in_network("n1"), one("v"), &[Service::Tcp { from: 80, to: 81 }, Service::Ping]);
    let json = serde_json::to_string(&Change::RuleSet { rule: rule.clone() }).unwrap();
    assert_eq!(
        json,
        r#"{"kind":"rule_set","rule":{"id":"r","from":{"kind":"network","id":"n1"},"to":{"kind":"vm","id":"v"},"services":[{"kind":"tcp","from":80,"to":81},{"kind":"ping"}],"note":""}}"#
    );
    assert_eq!(serde_json::from_str::<Change>(&json).unwrap(), Change::RuleSet { rule });
}

#[test]
fn a_network_touches_the_hosts_when_they_share_an_address() {
    let cidr: Cidr = "10.10.0.0/24".parse().unwrap();
    assert_eq!((cidr.base(), cidr.mask(), cidr.length()), ([10, 10, 0, 0].into(), [255, 255, 255, 0].into(), 24));
    for (address, length, touches) in
        [([10, 10, 0, 7], 32, true), ([10, 1, 2, 3], 8, true), ([1, 1, 1, 1], 0, true), ([10, 10, 1, 1], 24, false)]
    {
        assert_eq!(cidr.touches(address.into(), length), touches, "{address:?}/{length}");
    }
}

#[test]
fn keys_and_endpoints_are_checked() {
    let key = format!("{}=", "a".repeat(43));
    assert!(link_key(&key) && !link_key(&key[1..]) && !link_key(&format!("{}\n=", "a".repeat(42))));
    for good in ["203.0.113.7:51820", "gate.example.org:1", "[2001:db8::1]:51820"] {
        assert!(endpoint(good), "{good}");
    }
    for bad in ["", "gate", ":1", "gate:", "gate:0", "gate:70000", "a b:1", "2001:db8::1:51820", "a:1\nx:1", "-a:1"] {
        assert!(!endpoint(bad), "{bad}");
    }
    assert!(Cloud::default().check(&network("n", "n", "10.201.4.0/24")).is_err());
}

#[test]
fn ways_lead_from_an_open_host_to_a_machine_in_a_network() {
    let mut cloud = Cloud::default();
    set(&mut cloud, network("n", "inside", "10.10.0.0/24"));
    let gate = |endpoint: Option<&str>| {
        let link = Link { address: [10, 201, 0, 2].into(), key: None, endpoint: endpoint.map(str::to_owned) };
        let (system, arch) = (HostSystem::Linux, Arch::X86_64);
        let host = Host {
            id: "g".into(),
            name: "gate".into(),
            system,
            arch,
            driver: Driver::Gateway,
            link: Some(link),
            zones: vec![],
        };
        Change::HostSet { host }
    };
    let way = |name: &str| Way { name: name.into(), port: 80, host: "g".into() };
    let at = Interface { network: "n".into(), address: [10, 10, 0, 2].into() };
    let web = |ways: Vec<Way>| Vm { interfaces: vec![at.clone()], ways, ..vm("w", "web") };
    let one = Change::VmSet { vm: web(vec![way("www.example.org")]) };
    assert!(cloud.check(&one).is_err(), "no such host");
    set(&mut cloud, gate(None));
    assert!(cloud.check(&one).is_err(), "nobody reaches it");
    set(&mut cloud, gate(Some("203.0.113.7:51820")));
    set(&mut cloud, one);
    for bad in
        ["", "web", "a..org", "*.example.org", "A.example.org", "a.example.org.", "a b.org", "10.0.0.1", "a.org:1"]
    {
        assert!(cloud.check(&Change::VmSet { vm: web(vec![way(bad)]) }).is_err(), "{bad}");
    }
    let twice = web(vec![way("a.example.org"), way("a.example.org")]);
    let portless = web(vec![Way { port: 0, ..way("a.example.org") }]);
    let lonely = Vm { interfaces: vec![], ..web(vec![way("a.example.org")]) };
    let taken = Vm { ways: vec![way("www.example.org")], interfaces: vec![], ..vm("x", "other") };
    for vm in [twice, portless, lonely, taken] {
        assert!(cloud.check(&Change::VmSet { vm }).is_err());
    }
    assert!(cloud.check(&gate(None)).is_err() && cloud.check(&Change::HostRemoved { id: "g".into() }).is_err());
    set(&mut cloud, Change::VmRemoved { id: "w".into() });
    set(&mut cloud, Change::HostRemoved { id: "g".into() });
}

#[test]
fn a_host_with_an_address_answers_for_zones() {
    let mut cloud = Cloud::default();
    let host = |id: &str, last: u8, endpoint: &str, zones: &[&str]| {
        let link = Link { address: [10, 201, 0, last].into(), key: None, endpoint: Some(endpoint.into()) };
        let zones = zones.iter().map(|zone| zone.to_string()).collect();
        let (system, arch) = (HostSystem::Linux, Arch::X86_64);
        let host =
            Host { id: id.into(), name: id.into(), system, arch, driver: Driver::Gateway, link: Some(link), zones };
        Change::HostSet { host }
    };
    let there = "203.0.113.7:51820";
    set(&mut cloud, host("a", 2, there, &["cloud.example.org", "example.net"]));
    for bad in [&["org"][..], &["x.example.org", "x.example.org"], &["y.x.example.org", "x.example.org"], &["*.a.org"]]
    {
        assert!(cloud.check(&host("a", 2, there, bad)).is_err(), "{bad:?}");
    }
    assert!(cloud.check(&host("a", 2, "gate.example.org:51820", &["cloud.example.org"])).is_err(), "a name");
    assert!(cloud.check(&host("b", 3, "203.0.113.8:1", &["x.cloud.example.org"])).is_err(), "inside another's");
    assert!(cloud.check(&host("b", 3, "203.0.113.8:1", &["mycloud.example.org"])).is_ok());
    assert!(within("a.b.org", "b.org") && within("b.org", "b.org") && !within("ab.org", "b.org"));
}

fn one(id: &str) -> Side {
    Side::Vm { id: id.into() }
}

fn in_network(id: &str) -> Side {
    Side::Network { id: id.into() }
}

fn rule(id: &str, from: Side, to: Side, services: &[Service]) -> Rule {
    Rule { id: id.into(), from, to, services: services.to_vec(), note: String::new() }
}

const POSTGRES: Service = Service::Tcp { from: 5432, to: 5432 };

/// Networks `front` and `back`, both open; `web` in front, `db` in back, `both` in front and then back, `lonely` in none.
fn two_networks() -> Cloud {
    let mut cloud = Cloud::default();
    set(&mut cloud, network("front", "front", "10.10.0.0/24"));
    set(&mut cloud, network("back", "back", "10.10.1.0/24"));
    for (id, networks) in [
        ("web", &["front"][..]),
        ("db", &["back"]),
        ("store", &["back"]),
        ("both", &["front", "back"]),
        ("lonely", &[]),
    ] {
        let at = |network: &&str| Interface {
            network: network.to_string(),
            address: cloud.free_address(network, id).unwrap(),
        };
        let interfaces = networks.iter().map(at).collect();
        set(&mut cloud, Change::VmSet { vm: Vm { interfaces, ..vm(id, id) } });
    }
    cloud
}

fn close(cloud: &mut Cloud, id: &str, closed: bool) {
    let network = Network { closed, ..cloud.networks[id].clone() };
    set(cloud, Change::NetworkSet { network });
}

#[test]
fn an_open_network_lets_all_in_it_talk_and_nobody_else() {
    let mut cloud = two_networks();
    let may = |cloud: &Cloud, from: &str, to: &str| cloud.may(from, to, Probe::Tcp(5432)).unwrap();
    assert_eq!(may(&cloud, "db", "store"), Why::OpenNetwork { id: "back".into() });
    assert_eq!(may(&cloud, "both", "db"), Why::OpenNetwork { id: "back".into() });
    assert_eq!(may(&cloud, "web", "db"), Why::NoRule);
    assert_eq!(may(&cloud, "web", "web"), Why::Itself);
    assert_eq!(may(&cloud, "web", "lonely"), Why::NoNetwork { vm: "lonely".into() });
    assert_eq!(may(&cloud, "lonely", "web"), Why::NoNetwork { vm: "lonely".into() });
    assert!(cloud.may("web", "nobody", Probe::Ping).is_err());
    close(&mut cloud, "back", true);
    assert_eq!(may(&cloud, "db", "store"), Why::NoRule);
    assert!(may(&cloud, "web", "both").allowed(), "the other network is still open");
    close(&mut cloud, "back", false);
    assert!(may(&cloud, "db", "store").allowed());
}

#[test]
fn a_rule_allows_what_it_says_in_one_direction() {
    let mut cloud = two_networks();
    let services = [POSTGRES, Service::Udp { from: 100, to: 200 }];
    set(&mut cloud, Change::RuleSet { rule: rule("r", one("web"), one("db"), &services) });
    for (from, to, service, allowed) in [
        ("web", "db", "tcp/5432", true),
        ("web", "db", "udp/100", true),
        ("web", "db", "udp/200", true),
        ("web", "db", "udp/99", false),
        ("web", "db", "udp/201", false),
        ("web", "db", "udp/5432", false),
        ("web", "db", "tcp/150", false),
        ("web", "db", "ping", false),
        ("db", "web", "tcp/5432", false),
        ("web", "store", "tcp/5432", false),
    ] {
        let why = cloud.may(from, to, service.parse().unwrap()).unwrap();
        assert_eq!(why.allowed(), allowed, "{from} {to} {service}: {why:?}");
    }
    set(&mut cloud, Change::RuleSet { rule: rule("r", one("web"), one("db"), &[Service::All]) });
    assert_eq!(cloud.may("web", "db", Probe::Ping).unwrap(), Why::Rule { id: "r".into() });
    set(&mut cloud, Change::RuleRemoved { id: "r".into() });
    assert_eq!(cloud.may("web", "db", Probe::Ping).unwrap(), Why::NoRule);
    assert!(cloud.check(&Change::RuleRemoved { id: "r".into() }).is_err());
}

#[test]
fn a_rule_for_a_network_counts_for_its_machines() {
    let mut cloud = two_networks();
    let ping = |cloud: &Cloud, from: &str, to: &str| cloud.may(from, to, Probe::Ping).unwrap().allowed();
    set(&mut cloud, Change::RuleSet { rule: rule("r", in_network("front"), in_network("back"), &[Service::Ping]) });
    assert!(ping(&cloud, "web", "db") && ping(&cloud, "web", "store") && !ping(&cloud, "db", "web"));

    // Within one that is closed: a rule from and to itself opens it for this service only.
    close(&mut cloud, "back", true);
    assert!(!ping(&cloud, "both", "db"), "they meet in back, not on the way from front");
    set(&mut cloud, Change::RuleSet { rule: rule("s", in_network("back"), in_network("back"), &[Service::Ping]) });
    assert!(ping(&cloud, "db", "store") && ping(&cloud, "both", "db"));
    assert!(!cloud.may("db", "store", Probe::Tcp(22)).unwrap().allowed());

    // Between networks only the first of a machine counts.
    set(&mut cloud, network("third", "third", "10.10.2.0/24"));
    let at = Interface { network: "third".into(), address: [10, 10, 2, 2].into() };
    set(&mut cloud, Change::VmSet { vm: Vm { interfaces: vec![at], ..vm("far", "far") } });
    set(&mut cloud, Change::RuleSet { rule: rule("t", in_network("third"), in_network("back"), &[Service::Ping]) });
    assert!(ping(&cloud, "far", "db") && !ping(&cloud, "far", "both"));
}

#[test]
fn rules_are_checked() {
    let mut cloud = two_networks();
    let good = rule("r", one("web"), one("db"), &[POSTGRES]);
    let tcp = |from, to| Rule { services: vec![Service::Tcp { from, to }], ..good.clone() };
    for bad in [
        Rule { from: one("nobody"), ..good.clone() },
        Rule { to: in_network("nowhere"), ..good.clone() },
        Rule { to: one("lonely"), ..good.clone() },
        Rule { to: one("web"), ..good.clone() },
        Rule { services: vec![], ..good.clone() },
        Rule { services: vec![Service::Ping; SERVICES_MAX + 1], ..good.clone() },
        tcp(0, 80),
        tcp(81, 80),
        Rule { note: "a\nb".into(), ..good.clone() },
        Rule { note: "a".repeat(NOTE_MAX + 1), ..good.clone() },
    ] {
        assert!(cloud.check(&Change::RuleSet { rule: bad.clone() }).is_err(), "{bad:?}");
    }
    let widest = Rule { services: vec![Service::Udp { from: 1, to: 65535 }; SERVICES_MAX], ..good.clone() };
    cloud.check(&Change::RuleSet { rule: Rule { note: "ü".repeat(NOTE_MAX), ..widest } }).unwrap();
    // The same allowed twice is no mistake.
    for at in 0..RULES_MAX {
        set(&mut cloud, Change::RuleSet { rule: Rule { id: format!("r{at}"), ..good.clone() } });
    }
    assert!(cloud.check(&Change::RuleSet { rule: good.clone() }).is_err(), "too many");
    set(&mut cloud, Change::RuleSet { rule: Rule { id: "r0".into(), note: "changed".into(), ..good } });
}

#[test]
fn what_a_rule_names_stays() {
    let mut cloud = two_networks();
    set(&mut cloud, network("empty", "empty", "10.10.2.0/24"));
    set(&mut cloud, Change::RuleSet { rule: rule("r", one("web"), in_network("empty"), &[POSTGRES]) });
    let used = |name: &str| Err(DomainError::InUse(name.into(), "the rule \"web → empty\"".into()));
    assert_eq!(cloud.check(&Change::VmRemoved { id: "web".into() }), used("web"));
    assert_eq!(cloud.check(&Change::NetworkRemoved { id: "empty".into() }), used("empty"));
    let out = Vm { interfaces: vec![], ..cloud.vms["web"].clone() };
    assert_eq!(cloud.check(&Change::VmSet { vm: out }), used("web"));
    // Applying never fails; a rule does not outlive what it names.
    let mut other = cloud.clone();
    other.apply(Change::VmRemoved { id: "web".into() });
    cloud.apply(Change::NetworkRemoved { id: "empty".into() });
    assert!(other.rules.is_empty() && cloud.rules.is_empty());
}

#[test]
fn services_are_asked_for_one_at_a_time() {
    for good in ["tcp/1", "udp/65535", "ping"] {
        assert_eq!(good.parse::<Probe>().unwrap().to_string(), good);
    }
    for bad in ["", "tcp", "tcp/", "tcp/0", "tcp/+1", "tcp/65536", "tcp/1-2", "TCP/1", "ping/1", "all", "icmp"] {
        assert_eq!(bad.parse::<Probe>(), Err(DomainError::Service(bad.into())), "{bad}");
    }
}

#[test]
fn a_network_says_what_its_machines_reach_outside() {
    let mut cloud = two_networks();
    let leaves = |cloud: &Cloud, from: &str, to: [u8; 4]| cloud.leaves(from, to.into(), Probe::Ping).unwrap();
    let (home, internet) = ([192, 168, 1, 1], [9, 9, 9, 9]);
    let through = |id: &str| Why::Outside { id: Some(id.into()) };
    assert_eq!(leaves(&cloud, "web", home), through("front"));
    for (outside, at_home, beyond) in [(Outside::Internet, false, true), (Outside::Nothing, false, false)] {
        let network = Network { outside, ..cloud.networks["front"].clone() };
        set(&mut cloud, Change::NetworkSet { network });
        assert_eq!(
            (leaves(&cloud, "web", home).allowed(), leaves(&cloud, "web", internet).allowed()),
            (at_home, beyond)
        );
    }
    assert_eq!(leaves(&cloud, "web", home), Why::NotOutside { id: "front".into() });
    // The first network counts, and without one nobody asks.
    assert_eq!(leaves(&cloud, "db", home), through("back"));
    assert_eq!(leaves(&cloud, "lonely", home), Why::Outside { id: None });
    // What is in the cloud is not outside.
    let db = cloud.vms["db"].interfaces[0].address;
    assert_eq!(cloud.leaves("web", db, Probe::Ping).unwrap(), Why::NoRule);
    assert_eq!(leaves(&cloud, "web", [10, 201, 0, 1]), Why::NoRule);
}

#[test]
fn private_addresses_are_not_the_internet() {
    for inside in
        [[10, 0, 0, 1], [172, 31, 255, 255], [192, 168, 1, 1], [169, 254, 169, 254], [100, 127, 0, 1], [239, 1, 1, 1]]
    {
        assert!(!on_the_internet(inside.into()), "{inside:?}");
    }
    for outside in [[1, 1, 1, 1], [172, 32, 0, 1], [100, 128, 0, 1], [192, 167, 1, 1], [223, 255, 255, 254]] {
        assert!(on_the_internet(outside.into()), "{outside:?}");
    }
}
