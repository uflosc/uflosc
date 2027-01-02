// SPDX-License-Identifier: AGPL-3.0-or-later
//! Names that lead to a web address somewhere else: a gateway answers for them over HTTPS and says where to go on.
//!
//! What is written down as the target goes into an answer to everybody, so it is read strictly here: where it leads has to be
//! plain from the text, and nothing behind it may change that.

use serde::{Deserialize, Serialize};

use crate::{
    Change, Checked, Cloud, DomainError, domain,
    misfit::{At, misfit},
    missing,
};

/// How many redirects a cloud has at most.
pub const REDIRECTS_MAX: usize = 256;
/// How many names one of them has at most.
pub const REDIRECT_NAMES_MAX: usize = 64;
/// The longest target.
pub const TARGET_MAX: usize = 2048;

/// One or several names that lead to a web address.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Redirect {
    /// Unique in the cloud.
    pub id: String,
    /// The domain names, the one it is called by first.
    #[cfg_attr(feature = "schema", schema(example = json!(["example.org", "www.example.org"])))]
    pub names: Vec<String>,
    /// Where they lead: a web address with `https://` or `http://`.
    #[cfg_attr(feature = "schema", schema(example = "https://www.example.com"))]
    pub target: String,
    /// The host that takes the requests: one with an endpoint.
    pub host: String,
    /// Whether the path and the query somebody asks for go along, behind the target.
    #[serde(default = "yes")]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub path: bool,
    /// Whether browsers may remember it. They do for long, also after it was changed.
    #[serde(default)]
    #[cfg_attr(feature = "schema", schema(required = true))]
    pub permanent: bool,
}

pub(crate) fn yes() -> bool {
    true
}

impl Redirect {
    /// What to call it: its first name.
    pub fn called(&self) -> &str {
        self.names.first().map_or(self.id.as_str(), String::as_str)
    }

    /// The name it leads to, if that is one a gateway would be asked for: at the usual port.
    fn leads_to(&self) -> Option<&str> {
        let Target { secure, host, port, .. } = read(&self.target).ok()?;
        port.is_none_or(|port| port == if secure { 443 } else { 80 }).then_some(host)
    }
}

/// A web address, taken apart.
struct Target<'a> {
    secure: bool,
    host: &'a str,
    port: Option<u16>,
    /// What comes behind the host and the port.
    rest: &'a str,
}

/// Reads a web address; the error says what it needs.
fn read(text: &str) -> Result<Target<'_>, &'static str> {
    if text.len() > TARGET_MAX {
        return Err("a shorter web address: at most 2048 characters");
    }
    let (secure, after) = match (text.strip_prefix("https://"), text.strip_prefix("http://")) {
        (Some(after), _) => (true, after),
        (_, Some(after)) => (false, after),
        _ => return Err("a whole web address with https:// or http:// to lead to, such as https://www.example.com"),
    };
    // Browsers read a backslash as a slash, and Caddy fills in what stands in braces.
    let plain =
        |b: u8| b.is_ascii_graphic() && !matches!(b, b'\\' | b'{' | b'}' | b'"' | b'<' | b'>' | b'^' | b'`' | b'|');
    if !text.bytes().all(plain) {
        return Err("a web address of plain characters: no spaces, \\, { or }, and others as %20 or xn--…");
    }
    let (authority, rest) = after.split_at(after.find(['/', '?', '#']).unwrap_or(after.len()));
    if authority.contains('@') {
        return Err("a web address without a user or a password: everybody would see them");
    }
    let wrong = "the name of a server in lower case behind https://, such as https://www.example.com";
    // An address of IPv6 has colons of its own.
    let end = authority.rfind(']').map_or(0, |at| at + 1);
    let (host, port) = match authority[end..].find(':') {
        Some(at) => (&authority[..end + at], Some(&authority[end + at + 1..])),
        None => (authority, None),
    };
    let port = match port {
        Some(port) if port.bytes().all(|b| b.is_ascii_digit()) => {
            Some(port.parse().ok().filter(|port| *port > 0).ok_or("a port from 1 to 65535")?)
        }
        Some(_) => return Err("a port from 1 to 65535"),
        None => None,
    };
    let v6 = host.strip_prefix('[').and_then(|host| host.strip_suffix(']'));
    let known = match v6 {
        Some(address) => address.parse::<std::net::Ipv6Addr>().is_ok(),
        None => domain(host) || host.parse::<std::net::Ipv4Addr>().is_ok(),
    };
    if known { Ok(Target { secure, host, port, rest }) } else { Err(wrong) }
}

impl Cloud {
    /// The names web addresses are at, each with the host that takes its requests: those of the machines, those that
    /// lead somewhere else, and where addresses are reported.
    pub fn web_names(&self) -> impl Iterator<Item = (&String, &String)> {
        let ways = self.vms.values().flat_map(|vm| &vm.ways).map(|way| (&way.name, &way.host));
        let redirects = self.redirects.values().flat_map(|one| one.names.iter().map(move |name| (name, &one.host)));
        ways.chain(redirects).chain(self.updates.iter().map(|updates| (&updates.name, &updates.host)))
    }

    /// The redirect a name belongs to.
    pub fn redirect_of(&self, name: &str) -> Option<&Redirect> {
        self.redirects.values().find(|redirect| redirect.names.iter().any(|one| one == name))
    }

    /// Why a web address, a record or a name server cannot have this name: it is redirected.
    pub(crate) fn redirected(&self, name: &str) -> Option<String> {
        self.redirect_of(name).map(|redirect| format!("the redirect to {}", redirect.target))
    }

    /// The way from one redirect over others back to itself, if it is one.
    fn circle(&self, redirect: &Redirect) -> Option<String> {
        let mut way = vec![redirect.called()];
        let mut next = redirect.leads_to()?;
        // A journal may have a circle from somewhere else: this ends in any case.
        for _ in 0..=self.redirects.len() {
            way.push(next);
            if redirect.names.iter().any(|name| name == next) {
                return Some(way.join(" → "));
            }
            let other = self.redirect_of(next).filter(|other| other.id != redirect.id)?;
            next = other.leads_to()?;
        }
        None
    }

    fn check_redirect(&self, redirect: &Redirect) -> Checked {
        let Redirect { id, names, target, host, path, .. } = redirect;
        if names.is_empty() || names.len() > REDIRECT_NAMES_MAX {
            return misfit("names", DomainError::Size("a redirect has 1 to 64 names"));
        }
        for (at, name) in names.iter().enumerate() {
            let field = format!("names.{at}");
            if !domain(name) {
                return misfit(field, DomainError::Domain(name.clone()));
            }
            if let Some(error) = self.elsewhere(name) {
                return misfit(field, error);
            }
            let others = || self.redirects.values().filter(|other| other.id != *id);
            if names[..at].contains(name) || others().any(|other| other.names.contains(name)) {
                return misfit(field, DomainError::NameTaken(name.clone()));
            }
            let machine = self.vms.values().find(|vm| vm.ways.iter().any(|way| way.name == *name));
            let machine = machine.map(|vm| format!("the machine {}, as its web address", vm.name));
            if let Some(by) = machine.or_else(|| self.recorded(name)) {
                return misfit(field, DomainError::InUse(name.clone(), by));
            }
        }
        let needs = |field, what| misfit(field, DomainError::Redirect(redirect.called().to_owned(), what));
        match read(target) {
            Err(what) => return needs("target", what),
            Ok(Target { rest, .. }) if *path && rest.contains(['?', '#']) => {
                return needs("target", "a web address without ? and #: the path somebody asks for goes behind it");
            }
            Ok(_) => {}
        }
        if let Some(way) = self.circle(redirect) {
            return misfit("target", DomainError::Circle(way));
        }
        if !missing(self.hosts.get(host), "host", host).at("host")?.open() {
            return needs("host", "a host that is reached from everywhere, such as a gateway");
        }
        if self.redirects.len() >= REDIRECTS_MAX && !self.redirects.contains_key(id) {
            return Err(DomainError::Size("a cloud has at most 256 redirects").into());
        }
        Ok(())
    }

    pub(crate) fn check_redirect_change(&self, change: &Change) -> Checked {
        match change {
            Change::RedirectSet { redirect } => self.check_redirect(redirect),
            Change::RedirectRemoved { id } => Ok(missing(self.redirects.get(id), "redirect", id).map(drop)?),
            _ => Ok(()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{Record, RecordData, Way};

    /// A cloud with a gateway `g` that answers for `example.org`.
    fn cloud() -> Cloud {
        let host = r#"{"kind": "host_set", "host": {"id": "g", "name": "gate", "system": "linux", "arch": "x86_64",
            "driver": "gateway", "link": {"address": "10.99.0.1", "endpoint": "203.0.113.7:51820"},
            "zones": ["example.org"]}}"#;
        let inside = r#"{"kind": "host_set", "host": {"id": "h", "name": "metal", "system": "linux", "arch": "x86_64",
            "driver": "hypervisor"}}"#;
        let mut cloud = Cloud::default();
        cloud.apply(serde_json::from_str(host).unwrap());
        cloud.apply(serde_json::from_str(inside).unwrap());
        cloud
    }

    fn redirect(id: &str, names: &[&str], target: &str) -> Redirect {
        Redirect {
            id: id.into(),
            names: names.iter().map(ToString::to_string).collect(),
            target: target.into(),
            host: "g".into(),
            path: true,
            permanent: false,
        }
    }

    fn set(redirect: &Redirect) -> Change {
        Change::RedirectSet { redirect: redirect.clone() }
    }

    fn wrong(cloud: &Cloud, redirect: &Redirect) -> (String, String) {
        let misfit = cloud.look_over(&set(redirect)).unwrap_err();
        (misfit.field.unwrap_or_default(), misfit.error.to_string())
    }

    #[test]
    fn it_is_read_as_it_was_written_and_path_is_the_usual() {
        let short =
            r#"{"kind":"redirect_set","redirect":{"id":"a","names":["a.org"],"target":"https://b.org","host":"g"}}"#;
        let change: Change = serde_json::from_str(short).unwrap();
        assert_eq!(change, set(&redirect("a", &["a.org"], "https://b.org")));
        let text = serde_json::to_string(&change).unwrap();
        assert_eq!(serde_json::from_str::<Change>(&text).unwrap(), change);
    }

    #[test]
    fn only_plain_web_addresses_are_led_to() {
        let cloud = cloud();
        for target in [
            "https://falkoss.org",
            "http://falkoss.org/",
            "https://falkoss.org:8443/a/b%20c",
            "https://192.0.2.7",
            "https://[2001:db8::7]:8443/x",
            "https://xn--bcher-kva.example/~me",
            // A user in the path is none.
            "https://example.com/@me",
        ] {
            cloud
                .check(&set(&redirect("a", &["example.org"], target)))
                .unwrap_or_else(|error| panic!("{target}: {error}"));
        }
        for target in [
            "",
            "falkoss.org",
            "//falkoss.org",
            "HTTPS://falkoss.org",
            "ftp://falkoss.org",
            "javascript:alert(1)",
            "data:text/html,x",
            "https:falkoss.org",
            "https://",
            "https:///falkoss.org",
            "https://me@falkoss.org",
            "https://me:secret@falkoss.org",
            "https://falkoss.org\\@evil.example",
            "https://falkoss.org\\.evil.example",
            "https://Falkoss.org",
            "https://falkoss.org.",
            "https://falkoss",
            "https://falkoss.org:",
            "https://falkoss.org:0",
            "https://falkoss.org:65536",
            "https://falkoss.org:+80",
            "https://[::1",
            "https://[::1]x",
            "https://x[::1]",
            "https://falkoss.org/a b",
            "https://falkoss.org/\r\nSet-Cookie: a=b",
            "https://falkoss.org/\t",
            "https://falkoss.org/\0",
            "https://bücher.example",
            "https://falkoss.org/{env.HOME}",
            "https://{http.request.host}/",
            "https://falkoss.org/?a=b",
            "https://falkoss.org#top",
        ] {
            assert_eq!(wrong(&cloud, &redirect("a", &["example.org"], target)).0, "target", "{target:?}");
        }
        let long = format!("https://falkoss.org/{}", "a".repeat(TARGET_MAX));
        assert_eq!(wrong(&cloud, &redirect("a", &["example.org"], &long)).0, "target");
        // Without the path behind it, a query and a place in the page can be.
        let fixed = Redirect { path: false, ..redirect("a", &["example.org"], "https://falkoss.org/?a=b#top") };
        cloud.check(&set(&fixed)).unwrap();
    }

    #[test]
    fn a_name_is_one_thing_only() {
        let mut cloud = cloud();
        let good = redirect("a", &["example.org", "www.example.org", "elsewhere.net"], "https://falkoss.org");
        assert_eq!(wrong(&cloud, &redirect("a", &[], "https://falkoss.org")).0, "names");
        assert_eq!(
            wrong(&cloud, &redirect("a", &["example.org", "*.example.org"], "https://falkoss.org")).0,
            "names.1"
        );
        assert_eq!(wrong(&cloud, &redirect("a", &["example.org", "example.org"], "https://falkoss.org")).0, "names.1");
        assert_eq!(wrong(&cloud, &redirect("a", &["ns.example.org"], "https://falkoss.org")).0, "names.0");
        assert_eq!(wrong(&cloud, &Redirect { host: "h".into(), ..good.clone() }).0, "host");
        assert_eq!(wrong(&cloud, &Redirect { host: "x".into(), ..good.clone() }).0, "host");
        cloud.check(&set(&good)).unwrap();
        cloud.apply(set(&good));
        cloud.check(&set(&good)).unwrap();
        assert_eq!(wrong(&cloud, &redirect("b", &["www.example.org"], "https://falkoss.org")).0, "names.0");

        let record =
            |name: &str, data| Change::RecordSet { record: Record { id: "r".into(), name: name.into(), data } };
        let address = || RecordData::A { address: [203, 0, 113, 8].into() };
        for data in [address(), RecordData::Cname { target: "falkoss.org".into() }] {
            let misfit = cloud.look_over(&record("www.example.org", data)).unwrap_err();
            assert_eq!(misfit.field.as_deref(), Some("name"));
            assert!(misfit.error.to_string().contains("redirect"), "{misfit}");
        }
        // Mail and other texts get along with it.
        cloud.check(&record("example.org", RecordData::Txt { text: "v=spf1 -all".into() })).unwrap();
        // Handing on would take the name away.
        assert!(cloud.check(&record("www.example.org", RecordData::Ns { server: "ns.other.net".into() })).is_err());
        cloud.apply(Change::RecordSet {
            record: Record {
                id: "s".into(),
                name: "sub.example.org".into(),
                data: RecordData::Ns { server: "ns.other.net".into() },
            },
        });
        cloud.apply(record("old.example.org", address()));
        for name in ["old.example.org", "a.sub.example.org"] {
            assert_eq!(wrong(&cloud, &redirect("b", &[name], "https://falkoss.org")).0, "names.0");
        }

        let machine = r#"{"id": "v", "name": "web", "system": "nixos", "arch": "x86_64", "cpus": 1, "memory_mib": 1024,
            "disk_gib": 10, "interfaces": [{"network": "n", "address": "10.10.0.2"}]}"#;
        let network = r#"{"kind": "network_set", "network": {"id": "n", "name": "inside", "cidr": "10.10.0.0/24"}}"#;
        cloud.apply(serde_json::from_str(network).unwrap());
        let mut vm: crate::Vm = serde_json::from_str(machine).unwrap();
        vm.ways = vec![Way { name: "www.example.org".into(), port: 80, host: "g".into() }];
        let misfit = cloud.look_over(&Change::VmSet { vm: vm.clone() }).unwrap_err();
        assert_eq!(misfit.field.as_deref(), Some("ways.0.name"));
        assert!(misfit.error.to_string().contains("the redirect to https://falkoss.org"), "{misfit}");
        vm.ways[0].name = "shop.example.org".into();
        cloud.check(&Change::VmSet { vm: vm.clone() }).unwrap();
        cloud.apply(Change::VmSet { vm });
        let taken = wrong(&cloud, &redirect("b", &["shop.example.org"], "https://falkoss.org"));
        assert_eq!(taken.0, "names.0");
        assert!(taken.1.contains("the machine web"), "{}", taken.1);

        // The host stays as long as it is needed, and no name server takes the name.
        let mut gate = cloud.hosts["g"].clone();
        gate.name_servers.insert("example.org".into(), vec!["www".into()]);
        assert!(cloud.check(&Change::HostSet { host: gate.clone() }).is_err());
        gate.name_servers.clear();
        gate.link.as_mut().unwrap().endpoint = None;
        gate.zones.clear();
        cloud.records.clear();
        cloud.vms.clear();
        assert!(cloud.check(&Change::HostSet { host: gate }).is_err());
        assert!(cloud.check(&Change::HostRemoved { id: "g".into() }).is_err());
        cloud.check(&Change::RedirectRemoved { id: "a".into() }).unwrap();
        cloud.apply(Change::RedirectRemoved { id: "a".into() });
        assert!(cloud.check(&Change::RedirectRemoved { id: "a".into() }).is_err());
        cloud.check(&Change::HostRemoved { id: "g".into() }).unwrap();
    }

    #[test]
    fn nothing_leads_in_a_circle() {
        let mut cloud = cloud();
        for target in
            ["https://www.example.org/a", "http://example.org", "https://example.org:443", "http://example.org:80/"]
        {
            let (field, error) = wrong(&cloud, &redirect("a", &["example.org", "www.example.org"], target));
            assert_eq!(field, "target", "{target}");
            assert!(error.contains("example.org → "), "{error}");
        }
        // Something else answers at another port.
        cloud.check(&set(&redirect("a", &["example.org"], "https://example.org:8443"))).unwrap();
        cloud.apply(set(&redirect("a", &["a.org"], "https://b.org")));
        // One may lead to the next.
        cloud.check(&set(&redirect("b", &["b.org"], "https://c.org"))).unwrap();
        cloud.apply(set(&redirect("b", &["b.org"], "https://c.org")));
        let (field, error) = wrong(&cloud, &redirect("c", &["c.org"], "https://a.org"));
        assert_eq!(field, "target");
        assert!(error.contains("c.org → a.org → b.org → c.org"), "{error}");
        // A circle that is there from somewhere else does not keep it from ending.
        cloud.apply(set(&redirect("b", &["b.org"], "https://a.org")));
        cloud.check(&set(&redirect("c", &["c.org"], "https://a.org"))).unwrap();
        // Together, what they lead to counts: they may trade their places.
        let turned =
            vec![set(&redirect("a", &["b.org"], "https://d.org")), set(&redirect("b", &["a.org"], "https://b.org"))];
        cloud.check(&Change::Many { changes: turned }).unwrap();
        let round =
            vec![set(&redirect("c", &["c.org"], "https://d.org")), set(&redirect("d", &["d.org"], "https://c.org"))];
        assert!(cloud.check(&Change::Many { changes: round }).is_err());
    }

    #[test]
    fn a_text_says_it_and_a_preview_what_changes() {
        let mut cloud = cloud();
        cloud.apply(set(&redirect("a", &["example.org", "www.example.org"], "https://falkoss.org")));
        let fixed =
            Redirect { path: false, permanent: true, ..redirect("b", &["old.net"], "https://falkoss.org/?a=b") };
        cloud.apply(set(&fixed));
        let text = cloud.describe().to_string();
        let said = "[[redirect]]\nnames = [\n  \"example.org\",\n  \"www.example.org\",\n]\n\
            to = \"https://falkoss.org\"\nthrough = \"gate\"\n\n\
            [[redirect]]\nnames = [\"old.net\"]\nto = \"https://falkoss.org/?a=b\"\nthrough = \"gate\"\n\
            path = false\npermanent = true\n";
        assert!(text.ends_with(said), "{text}");

        let mut number = 0;
        let mut plan = |cloud: &Cloud, text: &str| {
            cloud.planned(&text.parse().unwrap(), &Default::default(), 0, || {
                number += 1;
                format!("new{number}")
            })
        };
        assert_eq!(plan(&cloud, &text).unwrap(), cloud);

        // One of its names is enough to know it by; what is missing is gone.
        let next = "uflosc = 1\n[[redirect]]\nnames = [\"www.example.org\", \"a.org\"]\nto = \"https://b.org\"\nthrough = \"gate\"\n\
            [[redirect]]\nnames = [\"example.org\"]\nto = \"https://c.org\"\nthrough = \"gate\"\n";
        let after = plan(&cloud, next).unwrap();
        assert_eq!(after.redirects["a"].names, ["www.example.org", "a.org"]);
        assert_eq!(after.redirects.len(), 2);
        let steps = cloud.steps_to(&after);
        assert_eq!(steps[0], Change::RedirectRemoved { id: "b".into() });
        cloud.check(&Change::Many { changes: steps.clone() }).unwrap();
        let mut then = cloud.clone();
        then.apply(Change::Many { changes: steps });
        assert_eq!(then, after);
        let preview = cloud.preview(&after, &Default::default()).to_string();
        for line in [
            "3 changes",
            "+ redirect example.org",
            "- redirect old.net",
            "    ! browsers that were led there before may remember it, as it was permanent",
            "~ redirect www.example.org",
            "    to        https://falkoss.org → https://b.org",
        ] {
            assert!(preview.lines().any(|one| one == line), "{line}: {preview}");
        }

        let wrong = "uflosc = 1\n[[redirect]]\nnames = [\"example.org\"]\nto = \"https://example.org\"\nthrough = \"gate\"\n\
            [[redirect]]\nnames = [\"b.org\"]\nto = \"https://c.org\"\nthrough = \"nobody\"\n";
        let problems = plan(&cloud, wrong).unwrap_err().0;
        assert_eq!(problems, ["redirect b.org: there is no host \"nobody\""]);
        let wrong = plan(&cloud, wrong.split("[[redirect]]\nnames = [\"b.org").next().unwrap()).unwrap_err().0;
        assert_eq!(wrong, ["redirect example.org: it would lead in a circle: example.org → example.org"]);

        // Made anew with the same content, nothing is different.
        let mut anew = cloud.clone();
        anew.apply(Change::RedirectRemoved { id: "a".into() });
        anew.apply(set(&redirect("z", &["example.org", "www.example.org"], "https://falkoss.org")));
        assert!(anew.since(&cloud).0.changes.is_empty());
        anew.apply(Change::RedirectRemoved { id: "b".into() });
        let changes = anew.since(&cloud).0.changes;
        assert_eq!(changes.len(), 1);
        assert_eq!(changes[0].what, "redirect old.net");
    }
}
