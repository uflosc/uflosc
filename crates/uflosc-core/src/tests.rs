// SPDX-License-Identifier: AGPL-3.0-or-later
use super::*;

fn network(id: &str, name: &str, cidr: &str) -> Change {
    Change::NetworkSet { network: Network { id: id.into(), name: name.into(), cidr: cidr.parse().unwrap() } }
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
    assert_eq!(json, r#"{"kind":"network_set","network":{"id":"n1","name":"inside","cidr":"10.10.0.0/24"}}"#);
    assert_eq!(serde_json::from_str::<Change>(&json).unwrap(), change);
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
    let overlap = Network { id: "n".into(), name: "n".into(), cidr: "10.201.4.0/24".parse().unwrap() };
    assert!(Cloud::default().check(&Change::NetworkSet { network: overlap }).is_err());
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
