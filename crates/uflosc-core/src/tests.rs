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

pub(crate) fn vm(id: &str, name: &str) -> Vm {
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
        ports: vec![],
        leaves_through: None,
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
            ipv6: None,
            zones: vec![],
            name_servers: Default::default(),
            changing: None,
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
fn a_machine_leaves_through_a_host_everybody_reaches() {
    let mut cloud = Cloud::default();
    let host = |id: &str, driver, endpoint: Option<&str>| {
        let key = Some(format!("{}=", id[..1].to_uppercase().repeat(43)));
        let address = [10, 201, 0, id.as_bytes()[0]].into();
        Host {
            id: id.into(),
            name: id.into(),
            system: HostSystem::Linux,
            arch: Arch::X86_64,
            driver,
            link: (driver != Driver::Omaflake).then(|| Link { address, key, endpoint: endpoint.map(Into::into) }),
            ipv6: None,
            zones: vec![],
            name_servers: Default::default(),
            changing: None,
        }
    };
    let gate = host("gate", Driver::Gateway, Some("9.9.9.1:51820"));
    for host in [
        gate.clone(),
        host("other", Driver::Gateway, Some("9.9.9.2:51820")),
        host("metal", Driver::Hypervisor, None),
        host("laptop", Driver::Omaflake, None),
    ] {
        set(&mut cloud, Change::HostSet { host });
    }
    set(&mut cloud, network("n1", "inside", "10.10.0.0/24"));
    let machine = |id: &str, last: u8, on: &str, through: &str| Vm {
        arch: Arch::X86_64,
        host: Some(on.into()),
        leaves_through: Some(through.into()),
        interfaces: vec![Interface { network: "n1".into(), address: [10, 10, 0, last].into() }],
        ..vm(id, id)
    };
    let says = |cloud: &Cloud, vm: Vm| cloud.check(&Change::VmSet { vm }).map_err(|error| error.to_string());
    for (vm, why) in [
        (machine("a", 2, "metal", "metal"), "reached from everywhere"),
        (machine("a", 2, "metal", "nobody"), "there is no host"),
        (machine("a", 2, "laptop", "gate"), "on a hypervisor"),
        (Vm { interfaces: vec![], ..machine("a", 2, "metal", "gate") }, "in a network"),
    ] {
        let said = says(&cloud, vm).unwrap_err();
        assert!(said.contains(why), "{said}");
    }
    set(&mut cloud, Change::VmSet { vm: machine("a", 2, "metal", "gate") });
    says(&cloud, machine("b", 3, "metal", "gate")).unwrap();
    says(&cloud, Vm { leaves_through: None, ..machine("b", 3, "metal", "gate") }).unwrap();
    assert!(says(&cloud, machine("b", 3, "metal", "other")).unwrap_err().contains("the same one"));

    // The host is needed for that, and the text says it.
    assert!(cloud.check(&Change::HostRemoved { id: "gate".into() }).is_err());
    let closed = Host { link: gate.link.clone().map(|link| Link { endpoint: None, ..link }), ..gate };
    assert!(cloud.check(&Change::HostSet { host: closed }).is_err());
    let text = cloud.describe().to_string();
    assert!(text.contains("\nleaves_through = \"gate\"\n"), "{text}");
    assert_eq!(text.parse::<Description>().unwrap(), cloud.describe());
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
    // Written by 0.1.0, before ports from outside, addresses of IPv6 and name servers with numbers.
    let mut cloud = Cloud::default();
    for json in [
        r#"{"kind":"host_set","host":{"id":"h","name":"gate","system":"linux","arch":"x86_64","driver":"gateway","link":{"address":"10.201.0.2","key":null,"endpoint":"203.0.113.7:51820"},"zones":["example.org"]}}"#,
        r#"{"kind":"network_set","network":{"id":"n1","name":"inside","cidr":"10.10.0.0/24","closed":false,"outside":"internet"}}"#,
        r#"{"kind":"vm_set","vm":{"id":"v","name":"web","system":"nixos","arch":"x86_64","cpus":1,"memory_mib":512,"disk_gib":4,"host":null,"interfaces":[{"network":"n1","address":"10.10.0.2"}],"ssh_keys":[],"ways":[{"name":"www.example.org","port":80,"host":"h"}],"recipe":null,"power":null}}"#,
    ] {
        set(&mut cloud, serde_json::from_str(json).unwrap());
    }
    assert_eq!((&cloud.vms["v"].ports, cloud.hosts["h"].ipv6), (&vec![], None));
    let servers: Vec<_> = cloud.servers_of("example.org").map(|(name, host)| (name, host.id.as_str())).collect();
    assert_eq!(servers, [("ns.example.org".to_owned(), "h")]);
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
            ipv6: None,
            zones: vec![],
            name_servers: Default::default(),
            changing: None,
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
    // A port of the host, for one machine only, and none the host needs itself.
    let port = |outside, inside| Port { host: "g".into(), outside, inside, proxy: false };
    let git = |ports: Vec<Port>| Vm { ports, ..web(vec![]) };
    for bad in [port(0, 22), port(2222, 0), port(443, 22), port(18111, 22), Port { host: "x".into(), ..port(2222, 22) }]
    {
        assert!(cloud.check(&Change::VmSet { vm: git(vec![bad.clone()]) }).is_err(), "{bad:?}");
    }
    assert!(cloud.check(&Change::VmSet { vm: git(vec![port(2222, 22), port(2222, 23)]) }).is_err());
    assert!(cloud.check(&Change::VmSet { vm: Vm { interfaces: vec![], ..git(vec![port(2222, 22)]) } }).is_err());
    set(&mut cloud, Change::VmSet { vm: git(vec![port(2222, 22), port(2223, 22)]) });
    let at = Interface { network: "n".into(), address: [10, 10, 0, 3].into() };
    let other = |outside| Vm { interfaces: vec![at.clone()], ports: vec![port(outside, 22)], ..vm("x", "other") };
    let taken = cloud.check(&Change::VmSet { vm: other(2222) }).unwrap_err().to_string();
    assert!(taken.contains("port 2222 of gate") && taken.contains("web"), "{taken}");
    cloud.check(&Change::VmSet { vm: other(2224) }).unwrap();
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
        let host = Host {
            id: id.into(),
            name: id.into(),
            system,
            arch,
            driver: Driver::Gateway,
            link: Some(link),
            ipv6: None,
            zones,
            name_servers: Default::default(),
            changing: None,
        };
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
    // IPv6 comes on top: one the internet reaches, of one host only, and only with an endpoint.
    let six = |id: &str, address: &str, open: bool| {
        let Change::HostSet { mut host } = host(id, id.as_bytes()[0] - 95, "203.0.113.8:1", &[]) else {
            unreachable!()
        };
        host.ipv6 = Some(address.parse().unwrap());
        host.link = host.link.filter(|_| open);
        Change::HostSet { host }
    };
    for bad in ["fe80::1", "fd00::1", "::1", "ff02::1", "::ffff:203.0.113.8"] {
        assert!(cloud.check(&six("b", bad, true)).is_err(), "{bad}");
    }
    assert!(cloud.check(&six("b", "2001:db8::8", false)).is_err(), "not reached from everywhere");
    let mut both = cloud.clone();
    set(&mut both, six("b", "2001:db8::8", true));
    let at: Vec<String> = both.hosts["b"].addresses().map(|at| at.to_string()).collect();
    assert_eq!(at, ["203.0.113.8", "2001:db8::8"]);
    assert!(both.check(&six("c", "2001:db8::8", true)).is_err(), "taken");
    // Several may answer for the same one, each at an address of its own.
    assert!(cloud.check(&host("b", 3, "203.0.113.7:1", &["example.net"])).is_err(), "the same address");
    let servers = |cloud: &Cloud, zone: &str| -> Vec<String> {
        cloud.servers_of(zone).map(|(name, host)| format!("{name} {}", host.id)).collect()
    };
    set(&mut cloud, host("b", 3, "203.0.113.8:1", &["example.net"]));
    assert_eq!(servers(&cloud, "example.net"), ["ns.example.net a", "ns2.example.net b"]);
    assert!(cloud.check(&host("b", 3, "203.0.113.7:1", &["example.net"])).is_err(), "moved to the same address");
    // A zone moves with what is in it, and the new host keeps its name.
    let text = RecordData::Txt { text: "x".into() };
    set(&mut cloud, Change::RecordSet { record: Record { id: "t".into(), name: "example.net".into(), data: text } });
    set(&mut cloud, host("a", 2, there, &["cloud.example.org"]));
    assert_eq!(servers(&cloud, "example.net"), ["ns2.example.net b"]);
    assert!(cloud.check(&host("b", 3, "203.0.113.8:1", &[])).is_err(), "the last one");
    set(&mut cloud, host("c", 4, "203.0.113.9:1", &["example.net"]));
    assert_eq!(servers(&cloud, "example.net"), ["ns.example.net c", "ns2.example.net b"]);
    set(&mut cloud, Change::HostRemoved { id: "b".into() });
    assert_eq!(servers(&cloud, "example.net"), ["ns.example.net c"]);
    assert!(cloud.check(&Change::HostRemoved { id: "c".into() }).is_err());
    for (id, last) in [("d", 5), ("e", 6), ("f", 7)] {
        set(&mut cloud, host(id, last, &format!("203.0.113.{}:1", last + 10), &["example.net"]));
    }
    assert!(cloud.check(&host("g", 8, "203.0.113.30:1", &["example.net"])).is_err(), "a fifth");
    assert!(within("a.b.org", "b.org") && within("b.org", "b.org") && !within("ab.org", "b.org"));
}

#[test]
fn the_name_servers_of_a_zone_can_be_named() {
    let mut cloud = Cloud::default();
    let host = |id: &str, last: u8, names: &[&str]| {
        let link =
            Link { address: [10, 201, 0, last].into(), key: None, endpoint: Some(format!("203.0.113.{last}:1")) };
        let (system, arch, driver) = (HostSystem::Linux, Arch::X86_64, Driver::Gateway);
        let names: Vec<String> = names.iter().map(|name| name.to_string()).collect();
        let name_servers = names.is_empty().then(Default::default);
        let name_servers = name_servers.unwrap_or_else(|| [("example.org".to_owned(), names)].into());
        let zones = vec!["example.org".to_owned()];
        let (id, name) = (id.to_owned(), id.to_owned());
        Change::HostSet {
            host: Host {
                id,
                name,
                system,
                arch,
                driver,
                link: Some(link),
                ipv6: None,
                zones,
                name_servers,
                changing: None,
            },
        }
    };
    let servers = |cloud: &Cloud| -> Vec<String> {
        cloud
            .servers_of("example.org")
            .map(|(name, host)| format!("{} {}", name.replace(".example.org", ""), host.id))
            .collect()
    };
    // Without any, the journal says nothing of them: it stays what it was.
    assert!(!serde_json::to_string(&host("a", 2, &[])).unwrap().contains("name_servers"));
    let many = ["a", "b", "c", "d", "e"];
    for bad in [&["ns1", "ns1"][..], &["Ns1"], &["a.b"], &["*"], &["_a"], &["1"], &[""], &many] {
        assert!(cloud.check(&host("a", 2, bad)).is_err(), "{bad:?}");
    }
    let Change::HostSet { host: mut elsewhere } = host("a", 2, &["ns1"]) else { unreachable!() };
    elsewhere.zones = vec!["example.net".into()];
    assert!(cloud.check(&Change::HostSet { host: elsewhere }).is_err(), "a zone it does not answer for");

    // Two for one host, in the order they were written.
    set(&mut cloud, host("a", 2, &[]));
    assert_eq!(servers(&cloud), ["ns a"]);
    set(&mut cloud, host("a", 2, &["ns1", "ns2"]));
    assert_eq!(servers(&cloud), ["ns1 a", "ns2 a"]);
    // The next host gets the first name nobody has; that of the first host waits for it.
    set(&mut cloud, host("b", 3, &[]));
    assert_eq!(servers(&cloud), ["ns1 a", "ns2 a", "ns3 b"]);
    assert!(cloud.check(&host("b", 3, &["ns2"])).is_err(), "taken");
    assert!(cloud.check(&host("a", 2, &["ns1", "ns3"])).is_err(), "the usual one of another");
    let mut named = cloud.clone();
    set(&mut named, host("b", 3, &["ns"]));
    assert!(named.check(&host("a", 2, &[])).is_err(), "its usual one was chosen for another");
    set(&mut cloud, host("a", 2, &[]));
    assert_eq!(servers(&cloud), ["ns a", "ns3 b"]);

    // What the zone uses is kept for it, and so are the usual ones; anything else is free.
    let record = |label: &str| {
        let data = RecordData::A { address: [203, 0, 113, 9].into() };
        Change::RecordSet { record: Record { id: label.into(), name: format!("{label}.example.org"), data } }
    };
    set(&mut cloud, record("dns"));
    assert!(cloud.check(&host("a", 2, &["dns"])).is_err(), "a record is there");
    set(&mut cloud, Change::RecordRemoved { id: "dns".into() });
    set(&mut cloud, host("a", 2, &["dns", "ns1"]));
    for taken in ["dns", "ns1", "ns", "ns2", "ns3", "ns4"] {
        assert!(cloud.check(&record(taken)).is_err(), "{taken}");
    }
    cloud.check(&record("ns5")).unwrap();
    let way = |label: &str| {
        let way = Way { name: format!("{label}.example.org"), port: 80, host: "a".into() };
        let interface = Interface { network: "n1".into(), address: "10.10.0.2".parse().unwrap() };
        Change::VmSet { vm: Vm { ways: vec![way], interfaces: vec![interface], ..vm("w", "w") } }
    };
    set(&mut cloud, network("n1", "inside", "10.10.0.0/24"));
    set(&mut cloud, way("www"));
    assert!(cloud.check(&way("dns")).is_err() && cloud.check(&way("ns4")).is_err());
    assert!(cloud.check(&host("a", 2, &["dns", "www"])).is_err(), "a web address is there");
    // Without the zone the names are gone too.
    set(&mut cloud, host("a", 2, &[]));
    set(&mut cloud, record("dns"));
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

/// Two networks, two machines and two rules; the ids are in another order than the names.
fn shop() -> Cloud {
    let mut cloud = Cloud::default();
    let link = Link { address: "10.201.0.2".parse().unwrap(), key: None, endpoint: Some("203.0.113.7:51820".into()) };
    let host = Host {
        id: "h".into(),
        name: "metal".into(),
        system: HostSystem::Linux,
        arch: Arch::Aarch64,
        driver: Driver::Hypervisor,
        link: Some(link),
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    set(&mut cloud, Change::HostSet { host });
    set(&mut cloud, network("n1", "inside", "10.10.0.0/24"));
    set(&mut cloud, network("n2", "back", "10.10.1.0/24"));
    let at = |network: &str, address: &str| Interface { network: network.into(), address: address.parse().unwrap() };
    let web = Vm {
        host: Some("h".into()),
        interfaces: vec![at("n1", "10.10.0.2"), at("n2", "10.10.1.3")],
        ssh_keys: vec![format!("ssh-ed25519 {} \"a\\b\" ü", "A".repeat(43)), format!("ssh-rsa {}", "B".repeat(43))],
        ways: vec![Way { name: "www.example.org".into(), port: 8080, host: "h".into() }],
        ports: vec![
            Port { host: "h".into(), outside: 2222, inside: 22, proxy: false },
            Port { host: "h".into(), outside: 25, inside: 25, proxy: true },
        ],
        recipe: Some("omaflake.nixos.small".into()),
        power: Some(Power { on: true, asked: 7 }),
        memory_mib: 1536,
        ..vm("v1", "web")
    };
    set(&mut cloud, Change::VmSet { vm: web });
    let db = Vm { interfaces: vec![at("n2", "10.10.1.2")], ..vm("v2", "db") };
    set(&mut cloud, Change::VmSet { vm: db });
    let services = vec![Service::Tcp { from: 5432, to: 5432 }, Service::Udp { from: 6000, to: 6010 }, Service::Ping];
    let (web, back) = (Side::Vm { id: "v1".into() }, Side::Network { id: "n2".into() });
    let note = "the \"shop\" \\ ü".to_owned();
    let rule = Rule { id: "r1".into(), from: web.clone(), to: back.clone(), services, note };
    set(&mut cloud, Change::RuleSet { rule });
    let rule = Rule { id: "r2".into(), from: back, to: web, services: vec![Service::All], note: String::new() };
    set(&mut cloud, Change::RuleSet { rule });
    cloud
}

#[test]
fn a_cloud_is_described_by_names() {
    let text = shop().describe().to_string();
    let expected = r#"uflosc = 1

[network.back]
cidr = "10.10.1.0/24"
closed = false
outside = "all"

[network.inside]
cidr = "10.10.0.0/24"
closed = false
outside = "all"

[vm.db]
system = "nixos"
arch = "aarch64"
cpus = 2
memory = "2 GiB"
disk = "20 GiB"
networks = [{ name = "back", ip = "10.10.1.2" }]

[vm.web]
system = "nixos"
arch = "aarch64"
cpus = 2
memory = "1536 MiB"
disk = "20 GiB"
recipe = "omaflake.nixos.small"
host = "metal"
running = true
networks = [
  { name = "inside", ip = "10.10.0.2" },
  { name = "back", ip = "10.10.1.3" },
]
"#;
    let (comments, rest) = text.split_once("uflosc = ").unwrap();
    assert!(comments.lines().all(|line| line.starts_with('#')));
    assert!(format!("uflosc = {rest}").starts_with(expected), "{text}");
    assert!(text.contains("\n[[vm.web.address]]\nname = \"www.example.org\"\nport = 8080\nthrough = \"metal\"\n"));
    assert!(text.contains("\n[[vm.web.port]]\noutside = 2222\ninside = 22\nthrough = \"metal\"\n\n"));
    assert!(text.contains("\n[[vm.web.port]]\noutside = 25\ninside = 25\nthrough = \"metal\"\nproxy = true\n"));
    assert!(text.contains("allow = [\"tcp/5432\", \"udp/6000-6010\", \"ping\"]\n"));
    assert!(text.find("from = \"network.back\"").unwrap() < text.find("from = \"vm.web\"").unwrap());
}

#[test]
fn a_description_is_read_as_it_was_written() {
    for cloud in [Cloud::default(), shop()] {
        let description = cloud.describe();
        assert_eq!(description.to_string().parse::<Description>().unwrap(), description);
        let json = serde_json::to_string(&description).unwrap();
        assert_eq!(serde_json::from_str::<Description>(&json).unwrap(), description);
    }
    let text = shop().describe().to_string();
    assert!(text.replace("cpus", "cpu").parse::<Description>().is_err(), "a slip is not passed over");
}

#[test]
fn a_description_does_not_change_with_what_is_not_in_it() {
    let mut cloud = shop();
    let before = cloud.describe().to_string();
    set(&mut cloud, Change::Moved { id: "v1".into(), place: Place { x: 1, y: 2 } });
    set(&mut cloud, Change::HostAgentSet { host: "h".into(), key: "secret-to-nobody".into() });
    // The same rule made anew has another id, later than the others.
    let rule = Rule { id: "r9".into(), ..cloud.rules["r1"].clone() };
    set(&mut cloud, Change::RuleRemoved { id: "r1".into() });
    set(&mut cloud, Change::RuleSet { rule });
    assert_eq!(cloud.describe().to_string(), before);
}

/// Looks at a text, with new ids that say in which order they were given.
fn look(cloud: &Cloud, text: &str, made: &[&str]) -> std::result::Result<(Cloud, Preview), Vec<String>> {
    let made = made.iter().map(|id| (*id).to_owned()).collect();
    let ids = || {
        let mut last = 0;
        move || {
            last += 1;
            format!("new{last}")
        }
    };
    let text: Description = text.parse().unwrap();
    let after = cloud.planned(&text, &made, 100, ids()).map_err(|problems| problems.0)?;
    // Whatever a text asks for, there is a way there.
    let (mut there, changes) = (cloud.clone(), cloud.steps_to(&after));
    set(&mut there, Change::Many { changes });
    let plan = |cloud: &Cloud| (cloud.networks.clone(), cloud.vms.clone(), cloud.rules.clone());
    assert_eq!(plan(&there), plan(&after));
    let preview = cloud.preview(&after, &made);
    Ok((after, preview))
}

/// What is wrong with a text.
fn wrong(cloud: &Cloud, text: &str, made: &[&str]) -> String {
    look(cloud, text, made).unwrap_err().join("\n")
}

const SMALL: &str = "system = \"nixos\"\narch = \"aarch64\"\ncpus = 2\nmemory = \"2 GiB\"\ndisk = \"20 GiB\"\n";

/// The shop with an agent on its host.
fn open_shop() -> Cloud {
    let mut cloud = shop();
    set(&mut cloud, Change::HostAgentSet { host: "h".into(), key: "k".into() });
    cloud
}

#[test]
fn a_cloud_that_is_as_described_does_not_change() {
    let cloud = open_shop();
    let text = cloud.describe().to_string();
    let (after, preview) = look(&cloud, &text, &["v1"]).unwrap();
    assert_eq!((after, preview.clone()), (cloud.clone(), Preview::default()));
    assert_eq!(preview.to_string(), "Nothing would change.\n");
    // The same said another way: sizes, the order of services, addresses left to the cloud.
    let text = text.replace("20 GiB", "20GiB").replace("memory = \"2 GiB\"", "memory = \"2048 MiB\"");
    let text = text.replace("\"tcp/5432\", \"udp/6000-6010\", \"ping\"", "\"ping\", \"tcp/5432\", \"udp/6000-6010\"");
    let text =
        text.replace("{ name = \"back\", ip = \"10.10.1.2\" }", "\"back\"").replace("cidr = \"10.10.1.0/24\"\n", "");
    let text = text.replace("running = true\n", "");
    assert_eq!(look(&cloud, &text, &["v1"]).unwrap().1, Preview::default());
    // What is not in the text is gone.
    let (after, preview) = look(&cloud, "uflosc = 1", &["v1"]).unwrap();
    assert!(after.networks.is_empty() && after.vms.is_empty() && after.rules.is_empty() && !after.hosts.is_empty());
    assert!(preview.changes.iter().all(|change| change.happens == Happens::Removed));
    assert_eq!(preview.changes.len(), 6);
    let names: Vec<_> = preview.changes.iter().map(|change| change.what.as_str()).collect();
    assert_eq!(names[..4], ["network.back", "network.inside", "vm.db", "vm.web"]);
    assert!(preview.changes[3].notes[0].contains("keeps its data"));
}

#[test]
fn what_a_text_leaves_open_the_cloud_chooses() {
    let text = format!(
        "uflosc = 1\n[network.a]\n[network.b]\ncidr = \"10.10.0.0/24\"\n[vm.a]\n{SMALL}networks = [\"b\"]\n\
         [vm.b]\n{SMALL}networks = [{{ name = \"b\", ip = \"10.10.0.2\" }}]\n"
    );
    let (after, preview) = look(&Cloud::default(), &text, &[]).unwrap();
    let network = |name: &str| after.networks.values().find(|network| network.name == name).unwrap();
    assert_eq!(
        (network("b").cidr.to_string(), network("a").cidr.to_string()),
        ("10.10.0.0/24".into(), "10.10.1.0/24".into())
    );
    assert_eq!((network("a").closed, network("a").outside), (false, Outside::Internet));
    let address = |name: &str| after.vms.values().find(|vm| vm.name == name).unwrap().interfaces[0].address.to_string();
    assert_eq!((address("a"), address("b")), ("10.10.0.3".into(), "10.10.0.2".into()));
    assert!(after.vms.values().all(|vm| vm.power.is_none()));
    assert!(preview.changes.iter().all(|change| change.happens == Happens::New) && preview.reach.is_empty());
}

#[test]
fn a_new_name_is_the_same_thing() {
    let cloud = open_shop();
    let text = cloud.describe().to_string();
    let renamed = text.replace("[vm.web]", "[vm.www]\nwas = \"web\"").replace("vm.web", "vm.www");
    let (after, preview) = look(&cloud, &renamed, &["v1"]).unwrap();
    assert_eq!((after.vms["v1"].name.as_str(), &after.vms["v1"].interfaces), ("www", &cloud.vms["v1"].interfaces));
    // One change: its rules are the same ones.
    let [change] = &preview.changes[..] else { panic!("{preview}") };
    assert_eq!((change.what.as_str(), change.fields.len(), change.notes.len()), ("vm.www", 1, 1));
    // Once it has the name, the line means nothing.
    assert_eq!(look(&after, &renamed, &["v1"]).unwrap().1, Preview::default());
    // A network, too, and that is no change of its machines.
    let lan =
        text.replace("[network.inside]", "[network.lan]\nwas = \"inside\"").replace("\"inside\", ip", "\"lan\", ip");
    let (_, preview) = look(&cloud, &lan, &["v1"]).unwrap();
    assert_eq!(preview.changes.iter().map(|change| change.what.as_str()).collect::<Vec<_>>(), ["network.lan"]);

    // Without the line it is another machine, and the preview asks.
    let (after, preview) = look(&cloud, &renamed.replace("was = \"web\"\n", ""), &["v1"]).unwrap();
    assert!(!after.vms.contains_key("v1"));
    let new = preview.changes.iter().find(|change| change.what == "vm.www").unwrap();
    assert!(new.notes.iter().any(|note| note.contains("was = \"web\"")), "{preview}");

    let one = |name: &str, was: &str| format!("[vm.{name}]\nwas = \"{was}\"\n{SMALL}");
    let two = format!("uflosc = 1\n{}{}", one("a", "web"), one("b", "web"));
    assert!(wrong(&cloud, &two, &[]).contains("another one"));
    let both = format!("uflosc = 1\n{}[vm.web]\n{SMALL}", one("a", "web"));
    assert!(wrong(&cloud, &both, &[]).contains("another one"));
    // Both are there and the text has one of them: it does not guess that the other may go.
    assert!(wrong(&cloud, &format!("uflosc = 1\n{}", one("db", "web")), &[]).contains("both"));
}

#[test]
fn names_may_be_traded() {
    let mut cloud = Cloud::default();
    set(&mut cloud, network("n1", "a", "10.10.0.0/24"));
    set(&mut cloud, network("n2", "b", "10.10.1.0/24"));
    // By their addresses, as nobody could do one after the other.
    let text = "uflosc = 1\n[network.a]\ncidr = \"10.10.1.0/24\"\n[network.b]\ncidr = \"10.10.0.0/24\"";
    let (after, preview) = look(&cloud, text, &[]).unwrap();
    assert_eq!((after.networks["n1"].cidr.to_string(), preview.changes.len()), ("10.10.1.0/24".into(), 2));
}

#[test]
fn what_cannot_be_is_said_all_at_once() {
    let cloud = open_shop();
    let text = cloud.describe().to_string();
    let bad =
        text.replace("host = \"metal\"", "host = \"wood\"").replace("1536 MiB", "much").replace("tcp/5432", "tcp/x");
    let said = wrong(&cloud, &bad, &[]);
    assert_eq!(said.lines().count(), 3, "{said}");
    for part in ["vm.web: there is no host \"wood\"", "vm.web: \"much\"", "\"tcp/x\" is not a service"] {
        assert!(said.contains(part), "{said}");
    }
    // What is on its host stays there, and its disk only grows. Before, it may still change.
    let smaller = text.replace("disk = \"20 GiB\"", "disk = \"10 GiB\"");
    assert_eq!(wrong(&cloud, &smaller, &["v1"]), "vm.web: a disk only grows");
    look(&cloud, &smaller, &[]).unwrap();
    let other = text.replace("nixos.small", "nixos.large");
    assert!(wrong(&cloud, &other, &["v1"]).contains("already"));
    // It was asked to run as what it is now: as something else it is asked anew.
    let (after, _) = look(&cloud, &other, &[]).unwrap();
    assert_eq!(after.vms["v1"].power, Some(Power { on: true, asked: 100 }));
    assert_eq!(look(&cloud, &other.replace("running = true\n", ""), &[]).unwrap().0.vms["v1"].power, None);

    // The end is checked with the rules every change is checked with.
    assert!(wrong(&cloud, &text.replace("10.10.1.0/24", "10.10.0.0/16"), &[]).contains("overlap"));
    assert!(wrong(&cloud, &text.replace("10.10.1.2", "10.10.1.3"), &[]).contains("10.10.1.3 cannot be used"));
    assert!(wrong(&cloud, &text.replace("6000-6010", "6010-6000"), &[]).starts_with("rule 2: "));
    assert!(wrong(&shop(), &text.replace("running = true", "running = false"), &[]).contains("no agent"));
    assert!("uflosc = 2\nnew = 1".parse::<Description>().unwrap_err().to_string().contains("format 2"));
    let json = Description { uflosc: 2, ..cloud.describe() };
    assert!(cloud.planned(&json, &Default::default(), 0, String::new).is_err());
}

#[test]
fn a_picture_shows_what_the_preview_says() {
    let cloud = open_shop();
    let text = cloud.describe().to_string().replacen("closed = false", "closed = true", 1);
    let kept = text.split("[vm.web]").next().unwrap().to_owned();
    let (after, preview) = look(&cloud, &(kept + "[vm.new]\n" + SMALL), &["v1"]).unwrap();
    let picture = cloud.picture(&after);
    // As many as the preview lists, and what goes is still there to be drawn.
    assert_eq!(picture.happens.len(), preview.changes.len());
    let names: Vec<_> = picture.vms.iter().map(|vm| (vm.name.as_str(), picture.happens.get(&vm.id).copied())).collect();
    for expected in [("db", None), ("web", Some(Happens::Removed)), ("new", Some(Happens::New))] {
        assert!(names.contains(&expected), "{names:?}");
    }
    let back = picture.networks.iter().find(|network| network.name == "back").unwrap();
    assert_eq!((back.closed, picture.happens[&back.id]), (true, Happens::Changed));
    let gone = |rule: &Rule| picture.happens.get(&rule.id) == Some(&Happens::Removed);
    assert!(picture.rules.len() == cloud.rules.len() && picture.rules.iter().all(gone));
}

#[test]
fn what_changed_since_is_what_a_text_would_say() {
    let then = open_shop();
    assert_eq!(then.since(&then).0, Preview::default());
    // Asked again, services in another order, a rule made anew: a text says the same.
    let mut now = then.clone();
    let power = now.vms["v1"].power.unwrap();
    now.vms.get_mut("v1").unwrap().power = Some(Power { asked: power.asked + 1, ..power });
    let mut rule = now.rules.remove("r1").unwrap();
    rule.services.reverse();
    now.rules.insert("r9".into(), Rule { id: "r9".into(), ..rule.clone() });
    let (preview, picture) = now.since(&then);
    assert_eq!((preview, picture.happens.len()), (Preview::default(), 0));

    // Another name, off, a rule that leads the other way, a network that is new.
    let web = now.vms.get_mut("v1").unwrap();
    (web.name, web.power) = ("www".into(), Some(Power { on: false, ..power }));
    let turned = Rule { from: rule.to.clone(), to: rule.from.clone(), ..now.rules["r9"].clone() };
    now.rules.insert("r9".into(), turned);
    set(&mut now, network("n3", "lab", "10.10.9.0/24"));
    let (preview, picture) = now.since(&then);
    let said: Vec<_> = preview.changes.iter().map(|change| (change.happens, change.what.as_str())).collect();
    let expected = [
        (Happens::New, "network.lab"),
        (Happens::Changed, "vm.www"),
        (Happens::New, "rule network.back → vm.www"),
        (Happens::Removed, "rule vm.www → network.back"),
    ];
    assert_eq!(said, expected);
    let fields: Vec<_> = preview.changes[1].fields.iter().map(|field| field.name.as_str()).collect();
    assert_eq!(fields, ["name", "running"]);
    assert!(preview.changes.iter().all(|change| change.notes.is_empty()));
    assert_eq!((picture.happens.len(), picture.rules.len()), (4, then.rules.len() + 1));

    // What is gone is still named, also where the machine that was in it stays.
    let mut now = then.clone();
    set(&mut now, Change::VmRemoved { id: "v2".into() });
    now.vms.get_mut("v1").unwrap().interfaces.clear();
    let (preview, _) = now.since(&then);
    assert!(preview.changes.iter().any(|c| c.happens == Happens::Removed && c.what == "vm.db"));
    let web = preview.changes.iter().find(|change| change.what == "vm.web").unwrap();
    assert!(web.fields.iter().any(|f| f.name == "networks" && f.before.as_deref().unwrap().starts_with("inside ")));
}

#[test]
fn a_preview_says_what_follows() {
    let cloud = open_shop();
    let text = cloud.describe().to_string();
    // The network behind closes; its machine still answers the web's, but on fewer ports.
    let text = text.replacen("closed = false", "closed = true", 1).replace("6000-6010", "6005-6007");
    let text = text
        .replace("cpus = 2\nmemory = \"1536 MiB\"", "cpus = 4\nmemory = \"2 GiB\"")
        .replace("running = true", "running = false");
    let text = text + "\n[vm.new]\nhost = \"metal\"\nrecipe = \"omaflake.nixos.small\"\nrunning = true\n" + SMALL;
    let (_, preview) = look(&cloud, &text, &["v1"]).unwrap();
    let expected = "\
4 changes

~ network.back
    closed    false → true

+ vm.new
    system    nixos
    arch      aarch64
    cpus      2
    memory    2 GiB
    disk      20 GiB
    recipe    omaflake.nixos.small
    host      metal
    running   true
    ! its host makes it, which can take long, and starts it

~ vm.web
    cpus      2 → 4
    memory    1536 MiB → 2 GiB
    running   true → false
    ! it is stopped
    ! what is new counts from its next start from uflosc

~ rule vm.web → network.back
    allow     udp/6000-6010 → udp/6005-6007

No longer reached:
    vm.web → vm.db: tcp/1-5431, tcp/5433-65535, udp/1-6004, udp/6008-65535
";
    assert_eq!(preview.to_string(), expected);
    let read: Preview = serde_json::from_str(&serde_json::to_string(&preview).unwrap()).unwrap();
    assert_eq!(read, preview);
}

#[test]
fn who_reaches_whom_is_what_may_says() {
    let (before, mut after) = (open_shop(), open_shop());
    for id in ["n1", "n2"] {
        close(&mut after, id, true);
    }
    set(&mut after, Change::RuleRemoved { id: "r2".into() });
    let lines = |text: &Preview| text.reach.clone();
    let (_, preview) = look(&before, &after.describe().to_string(), &[]).unwrap();
    let (_, back) = look(&after, &before.describe().to_string(), &[]).unwrap();
    for (one, other) in lines(&preview).iter().zip(lines(&back)) {
        assert_eq!((&one.lost, &one.gained), (&other.gained, &other.lost), "the way back gives back");
    }
    let covers = |words: &[String], probe| words.iter().any(|word| word.parse::<Service>().unwrap().covers(probe));
    let edges = [1, 5431, 5432, 5433, 5999, 6000, 6005, 6010, 6011, 65535];
    let probes = edges.into_iter().flat_map(|port| [Probe::Tcp(port), Probe::Udp(port)]).chain([Probe::Ping]);
    for probe in probes {
        for (from, to) in [("v1", "v2"), ("v2", "v1")] {
            let may = |cloud: &Cloud| cloud.may(from, to, probe).unwrap().allowed();
            let from = format!("vm.{}", before.vms[from].name);
            let said = preview.reach.iter().find(|reach| reach.from == from);
            assert_eq!(
                said.is_some_and(|reach| covers(&reach.lost, probe)),
                may(&before) && !may(&after),
                "{from} {probe}"
            );
            assert_eq!(
                said.is_some_and(|reach| covers(&reach.gained, probe)),
                !may(&before) && may(&after),
                "{from} {probe}"
            );
        }
    }
}

#[test]
fn services_are_read_as_they_are_written() {
    for text in ["tcp/22", "udp/6000-6010", "tcp/1-65535", "ping", "all"] {
        assert_eq!(text.parse::<Service>().unwrap().to_string(), text);
    }
    for text in
        ["", "tcp", "tcp/", "tcp/0", "tcp/1-", "tcp/-1", "tcp/1-70000", "icmp", "ping-ping", "tcp/1-2-3", "ping/1-2"]
    {
        assert!(text.parse::<Service>().is_err(), "{text}");
    }
}

#[test]
fn changes_together_are_checked_by_what_they_lead_to() {
    let cloud = shop();
    let many = |changes: &[Change]| Change::Many { changes: changes.to_vec() };
    let (inside, back) = (network("n1", "back", "10.10.0.0/24"), network("n2", "inside", "10.10.1.0/24"));
    assert!(cloud.check(&inside).is_err(), "one after the other, the name is taken");
    let trade = many(&[inside, back]);
    let mut after = cloud.clone();
    set(&mut after, trade.clone());
    assert_eq!((after.networks["n1"].name.as_str(), after.networks["n2"].name.as_str()), ("back", "inside"));
    let json = serde_json::to_string(&trade).unwrap();
    assert!(json.starts_with(r#"{"kind":"many","changes":[{"kind":"network_set","#));
    assert_eq!(serde_json::from_str::<Change>(&json).unwrap(), trade);

    let removed = |id: &str| Change::RuleRemoved { id: id.into() };
    let machine = |id: &str| Change::VmRemoved { id: id.into() };
    let all = [removed("r1"), removed("r2"), machine("v1"), machine("v2"), Change::NetworkRemoved { id: "n2".into() }];
    cloud.check(&many(&all)).unwrap();
    assert!(matches!(cloud.check(&many(&all[1..])), Err(DomainError::InUse(..))), "a rule goes only by its name");
    let used = [removed("r1"), removed("r2"), Change::NetworkRemoved { id: "n2".into() }];
    assert!(matches!(cloud.check(&many(&used)), Err(DomainError::InUse(..))), "machines are still in it");
    assert!(cloud.check(&many(&[machine("x")])).is_err());
    assert!(cloud.check(&many(&[network("n3", "new", "10.10.1.0/24")])).is_err());
    // Nothing that needs another role hides among them.
    for other in [Change::HomeSet { host: "h".into() }, Change::HostRemoved { id: "h".into() }, many(&[])] {
        assert!(cloud.check(&many(&[other])).is_err());
    }
}

#[test]
fn records_are_written_into_the_zones_of_hosts() {
    let host = |zones: &[&str]| {
        let link = Link { address: [10, 201, 0, 2].into(), key: None, endpoint: Some("203.0.113.7:51820".into()) };
        let zones = zones.iter().map(|zone| zone.to_string()).collect();
        let (system, arch, driver) = (HostSystem::Linux, Arch::X86_64, Driver::Gateway);
        Change::HostSet {
            host: Host {
                id: "g".into(),
                name: "g".into(),
                system,
                arch,
                driver,
                link: Some(link),
                ipv6: None,
                zones,
                name_servers: Default::default(),
                changing: None,
            },
        }
    };
    let record = |id: &str, name: &str, data: RecordData| Change::RecordSet {
        record: Record { id: id.into(), name: name.into(), data },
    };
    let a = || RecordData::A { address: [203, 0, 113, 9].into() };
    let txt = |text: &str| RecordData::Txt { text: text.into() };
    let cname = |target: &str| RecordData::Cname { target: target.into() };
    let mx = |server: &str| RecordData::Mx { preference: 10, server: server.into() };
    let ns = |server: &str| RecordData::Ns { server: server.into() };
    let tlsa = |usage, selector, matching, digits: usize| RecordData::Tlsa {
        usage,
        selector,
        matching,
        digest: "0a".repeat(digits / 2),
    };
    let mut cloud = Cloud::default();
    assert!(cloud.check(&record("1", "example.org", txt("x"))).is_err(), "nobody answers for it");
    set(&mut cloud, host(&["example.org"]));

    // What mail needs.
    set(&mut cloud, record("mx", "example.org", mx("mail.example.org")));
    set(&mut cloud, record("mail", "mail.example.org", a()));
    set(&mut cloud, record("spf", "example.org", txt("v=spf1 mx -all")));
    set(&mut cloud, record("proof", "example.org", txt("another text")));
    set(&mut cloud, record("dkim", "s1._domainkey.example.org", txt(&"k".repeat(700))));
    set(&mut cloud, record("dane", "_25._tcp.mail.example.org", tlsa(3, 1, 1, 64)));
    set(&mut cloud, record("next", "_25._tcp.mail.example.org", tlsa(2, 0, 2, 128)));
    set(&mut cloud, record("web", "*._tcp.www2.example.org", tlsa(1, 1, 1, 64)));
    set(&mut cloud, record("any", "*.example.org", a()));
    set(&mut cloud, record("alias", "www.example.org", cname("example.net")));
    set(&mut cloud, record("mx", "example.org", mx("mail.example.org")));

    let bad = [
        ("a name in capitals", record("x", "A.example.org", a())),
        ("a star inside", record("x", "a.*.example.org", a())),
        ("elsewhere", record("x", "example.net", a())),
        ("the name server's own", record("x", "ns.example.org", a())),
        ("twice", record("x", "example.org", txt("v=spf1 mx -all"))),
        ("two lines", record("x", "example.org", txt("a\nb"))),
        ("nothing", record("x", "example.org", txt(""))),
        ("a zone that is an alias", record("x", "example.org", cname("example.net"))),
        ("a name server elsewhere that is not", record("x", "example.org", ns("other.example.org"))),
        ("beside an alias", record("x", "www.example.org", txt("x"))),
        ("an alias beside others", record("x", "mail.example.org", cname("example.net"))),
        ("a server that is an alias", record("x", "a.example.org", mx("www.example.org"))),
        ("a server without a name", record("x", "a.example.org", mx("mail server"))),
        ("a server without its port", record("x", "mail.example.org", tlsa(3, 1, 1, 64))),
        ("no port", record("x", "_0._tcp.mail.example.org", tlsa(3, 1, 1, 64))),
        ("too high a port", record("x", "_65536._tcp.mail.example.org", tlsa(3, 1, 1, 64))),
        ("no such protocol", record("x", "_25._smtp.mail.example.org", tlsa(3, 1, 1, 64))),
        ("what mail servers leave out", record("x", "_25._tcp.mail.example.org", tlsa(1, 1, 1, 64))),
        ("no such usage", record("x", "_443._tcp.mail.example.org", tlsa(4, 1, 1, 64))),
        ("no such selector", record("x", "_443._tcp.mail.example.org", tlsa(3, 2, 1, 64))),
        ("a whole certificate", record("x", "_443._tcp.mail.example.org", tlsa(3, 1, 0, 64))),
        ("the length of another digest", record("x", "_443._tcp.mail.example.org", tlsa(3, 1, 2, 64))),
        ("handed on with things in it", record("x", "_domainkey.example.org", ns("ns.example.net"))),
    ];
    for (why, change) in bad {
        assert!(cloud.check(&change).is_err(), "{why}");
    }
    set(&mut cloud, Change::RecordRemoved { id: "mail".into() });
    assert!(cloud.check(&record("x", "mail.example.org", cname("example.net"))).is_err(), "mail goes there");
    assert!(cloud.check(&Change::RecordRemoved { id: "mail".into() }).is_err(), "it is gone");

    // Others answer for the whole zone as well: nothing in it is handed on by that.
    set(&mut cloud, record("other", "example.org", ns("ns.example.net")));
    set(&mut cloud, record("second", "example.org", ns("ns2.example.net")));
    assert_eq!(cloud.foreign_servers("example.org").collect::<Vec<_>>(), ["ns.example.net", "ns2.example.net"]);
    assert!(cloud.check(&record("x", "example.org", ns("ns.example.net"))).is_err(), "twice");
    cloud.check(&record("x", "new.example.org", a())).unwrap();

    // Handed on, with two servers; only the address of one inside it is still said here.
    set(&mut cloud, record("sub1", "sub.example.org", ns("ns.sub.example.org")));
    set(&mut cloud, record("sub2", "sub.example.org", ns("ns.example.net")));
    set(&mut cloud, record("glue", "ns.sub.example.org", a()));
    assert!(cloud.check(&record("x", "www.sub.example.org", a())).is_err());

    // The zone stays as long as something is in it.
    assert!(cloud.check(&host(&[])).is_err() && cloud.check(&host(&["sub.example.org"])).is_err());
    assert!(cloud.check(&Change::HostRemoved { id: "g".into() }).is_err());
    set(&mut cloud, host(&["example.org", "example.net"]));

    // A web address and a record do not say two things about one name.
    set(&mut cloud, network("n", "inside", "10.10.0.0/24"));
    let machine = |name: &str| {
        let ways = vec![Way { name: name.into(), port: 80, host: "g".into() }];
        let interfaces = vec![Interface { network: "n".into(), address: [10, 10, 0, 2].into() }];
        Change::VmSet { vm: Vm { ways, interfaces, ..vm("w", "web") } }
    };
    assert!(cloud.check(&machine("www.example.org")).is_err() && cloud.check(&machine("a.sub.example.org")).is_err());
    set(&mut cloud, machine("example.org"));
    assert!(cloud.check(&record("x", "example.org", a())).is_err());
    assert!(cloud.check(&record("x", "example.org", txt("beside it"))).is_ok());

    for id in cloud.records.keys().cloned().collect::<Vec<_>>() {
        set(&mut cloud, Change::RecordRemoved { id });
    }
    set(&mut cloud, host(&[]));
}
