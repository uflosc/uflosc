// SPDX-License-Identifier: AGPL-3.0-or-later
//! The web addresses a host takes requests for, and the names it sends on elsewhere. Caddy does that, with certificates it gets by itself; here is what it is
//! told, as its JSON: whatever a name holds, it stays a name there.

use serde_json::{Value, json};
use uflosc_protocol::{Designer, LinkOrders, Redirect, UPDATES_PATH, Way, WayProblem};

use crate::designer::Files;

/// Who makes the certificates unless somebody else is named.
pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

/// The folder Caddy keeps its keys and certificates in, and the one for the socket it is told new things through.
const KEPT: &str = "/var/lib/uflosc-ways";
const SOCKET: &str = "unix//run/uflosc-ways/admin.sock";

/// What Caddy says about its certificates, for the agent.
pub const LOG: &str = "/run/uflosc-ways/certificates.log";

/// The names a host has certificates for: those of the machines, those it sends on, and where devices report.
pub fn names(orders: &LinkOrders) -> Vec<String> {
    let redirected = orders.redirects.iter().flat_map(|redirect| &redirect.names);
    let ways = orders.ways.iter().chain(&orders.updates);
    ways.map(|way| &way.name).chain(redirected).cloned().collect()
}

/// The addresses whose last news is that there is no certificate, in what Caddy said: one object of JSON per line.
pub fn problems(names: &[String], log: &str) -> Vec<WayProblem> {
    let mut last = std::collections::BTreeMap::new();
    for line in log.lines().filter_map(|line| serde_json::from_str::<Value>(line).ok()) {
        let Some(name) = line["identifier"].as_str() else { continue };
        match (line["error"].as_str(), line["msg"].as_str()) {
            (Some(error), _) => {
                // Caddy says the time in seconds, with what is after the point.
                let time_ms = line["ts"].as_f64().filter(|at| *at > 0.0).map(|at| (at * 1000.0) as u64);
                last.insert(name.to_owned(), (crate::book::shorten(error), time_ms));
            }
            (None, Some("certificate obtained successfully")) => drop(last.remove(name)),
            _ => {}
        }
    }
    let problem = |name: &String| {
        let (problem, time_ms) = last.get(name)?.clone();
        Some(WayProblem { name: name.clone(), problem, time_ms })
    };
    names.iter().filter_map(problem).collect()
}

/// How Caddy sends names on. It fills in what stands in braces, so the target has none: the cloud takes no such target, and
/// what is filled in here is not looked at again.
fn sent_on(redirect: &Redirect) -> Vec<Value> {
    let target = redirect.target.replace('{', "%7B").replace('}', "%7D");
    let status = if redirect.permanent { 301 } else { 302 };
    let to = |place: String, asked: Value| {
        json!({
            "match": [asked],
            "handle": [{ "handler": "static_response", "status_code": status, "headers": { "Location": [place] } }],
            "terminal": true,
        })
    };
    let fixed = to(target.clone(), json!({ "host": redirect.names }));
    if !redirect.path {
        return vec![fixed];
    }
    // Only what begins with a slash goes behind the name of the target: HTTP knows requests for something else, such as
    // `x:.example.org`, and together the two would be the name of another server.
    let along = format!("{}{{http.request.uri}}", target.trim_end_matches('/'));
    vec![to(along, json!({ "host": redirect.names, "path": ["/*"] })), fixed]
}

/// The configuration of Caddy. It answers at port 80 too and sends everybody on to HTTPS, because it makes certificates.
/// Where devices report, one path is passed on and nothing else.
pub fn configuration(ways: &[Way], redirects: &[Redirect], updates: Option<&Way>, authority: &str) -> Value {
    let to = |way: &Way| {
        json!({
            "handler": "reverse_proxy",
            "upstreams": [{ "dial": format!("{}:{}", way.address, way.port) }],
        })
    };
    let route = |way: &Way| json!({ "match": [{ "host": [way.name] }], "handle": [to(way)], "terminal": true });
    let reports = |way: &Way| {
        let only = json!([{ "host": [way.name], "path": [UPDATES_PATH], "method": ["GET"] }]);
        let nothing = json!({ "handler": "static_response", "status_code": 404 });
        [
            json!({ "match": only, "handle": [to(way)], "terminal": true }),
            json!({ "match": [{ "host": [way.name] }], "handle": [nothing], "terminal": true }),
        ]
    };
    let routes = ways.iter().map(route).chain(redirects.iter().flat_map(sent_on));
    let routes = routes.chain(updates.into_iter().flat_map(reports));
    let issuer = match authority {
        "internal" => json!({ "module": "internal" }),
        directory => json!({ "module": "acme", "ca": directory }),
    };
    json!({
        "admin": { "listen": SOCKET, "config": { "persist": false } },
        "logging": { "logs": { "certificates": {
            "writer": { "output": "file", "filename": LOG, "mode": "0640", "roll_size_mb": 1, "roll_keep": 1 },
            "encoder": { "format": "json" },
            "include": ["tls.obtain", "tls.renew"],
        } } },
        "storage": { "module": "file_system", "root": KEPT },
        "apps": {
            "http": { "servers": { "ways": {
                "listen": [":443"],
                "protocols": ["h1", "h2"],
                "routes": routes.collect::<Vec<_>>(),
            } } },
            "tls": { "automation": { "policies": [{ "issuers": [issuer] }] } },
            "pki": { "certificate_authorities": { "local": { "install_trust": false } } },
        },
    })
}

/// Adds the designer for devices: at its own address in the link, where nobody else gets to, and for its one name. Its
/// certificate is in `files`; without them Caddy makes one itself, which only an authority of its own can.
pub fn add_designer(told: &mut Value, designer: &Designer, files: Option<&Files>) {
    let Designer { name, address, to } = designer;
    let host = json!([{ "host": [name] }]);
    let nobody = json!({ "handle": [{ "handler": "static_response", "abort": true }] });
    let on = json!({ "handler": "static_response", "status_code": 308,
        "headers": { "Location": [format!("https://{name}{{http.request.uri}}")] } });
    let proxy = json!({ "handler": "reverse_proxy", "upstreams": [{ "dial": to.to_string() }] });
    let servers = &mut told["apps"]["http"]["servers"];
    servers["designer"] = json!({
        "listen": [format!("{address}:443")],
        "protocols": ["h1", "h2"],
        "routes": [{ "match": host, "handle": [proxy], "terminal": true }, nobody],
        "automatic_https": { "disable": files.is_some(), "disable_redirects": true },
        "tls_connection_policies": [{}],
    });
    // Whoever types the name without https:// gets there as well.
    servers["designer_http"] = json!({
        "listen": [format!("{address}:80")],
        "routes": [{ "match": host, "handle": [on], "terminal": true }, nobody],
        "automatic_https": { "disable": true },
    });
    if let Some(Files { certificate, key, mark }) = files {
        // The mark is another one for a new certificate: Caddy does not read files again for the same configuration.
        let pair = json!({ "certificate": certificate, "key": key, "tags": [mark] });
        told["apps"]["tls"]["certificates"] = json!({ "load_files": [pair] });
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_designer_is_at_its_own_address_only() {
        let designer = Designer {
            name: "cloud.example.org".into(),
            address: [10, 202, 0, 2].into(),
            to: ([127, 0, 0, 1], 18110).into(),
        };
        let files = Files { certificate: "/c.crt".into(), key: "/c.key".into(), mark: "one".into() };
        let mut told = configuration(&[], &[], None, LETS_ENCRYPT);
        add_designer(&mut told, &designer, Some(&files));
        let servers = &told["apps"]["http"]["servers"];
        assert_eq!(servers["designer"]["listen"], json!(["10.202.0.2:443"]));
        let routes = servers["designer"]["routes"].as_array().unwrap();
        assert_eq!(routes[0]["match"], json!([{ "host": ["cloud.example.org"] }]));
        assert_eq!(routes[0]["handle"][0]["upstreams"], json!([{ "dial": "127.0.0.1:18110" }]));
        assert_eq!((routes.len(), &routes[1]["handle"][0]["abort"]), (2, &json!(true)));
        // Nobody outside asks for this name, and nobody is asked for a certificate the usual way.
        assert!(servers["ways"]["routes"].as_array().unwrap().is_empty());
        assert_eq!(servers["designer"]["automatic_https"]["disable"], true);
        assert_eq!(told["apps"]["tls"]["certificates"]["load_files"][0]["tags"], json!(["one"]));
        let mut own = configuration(&[], &[], None, "internal");
        add_designer(&mut own, &designer, None);
        assert_eq!(own["apps"]["http"]["servers"]["designer"]["automatic_https"]["disable"], false);
        assert!(own["apps"]["tls"].get("certificates").is_none());
    }

    #[test]
    fn a_name_leads_to_its_machine_only() {
        let way = Way { name: "www.example.org".into(), address: [10, 10, 0, 2].into(), port: 8080 };
        let told = configuration(&[way], &[], None, LETS_ENCRYPT);
        let route = &told["apps"]["http"]["servers"]["ways"]["routes"][0];
        assert_eq!(route["match"][0]["host"], json!(["www.example.org"]));
        assert_eq!(route["handle"][0]["upstreams"], json!([{ "dial": "10.10.0.2:8080" }]));
        // Of the place devices report at, the one path leads on.
        let place = Way { name: "dyn.example.org".into(), address: [10, 10, 0, 2].into(), port: 80 };
        let reports = configuration(&[], &[], Some(&place), "internal");
        let routes = reports["apps"]["http"]["servers"]["ways"]["routes"].as_array().unwrap();
        assert_eq!(routes[0]["match"][0]["path"], json!(["/nic/update"]));
        assert_eq!(routes[1]["match"], json!([{ "host": ["dyn.example.org"] }]));
        assert_eq!((routes.len(), &routes[1]["handle"][0]["status_code"]), (2, &json!(404)));
        let log = "x\n{\"ts\":1800000000.25,\"identifier\":\"a.org\",\"error\":\"HTTP 400\"}\n{\"identifier\":\"b.org\",\"error\":\"no\"}\n\
            {\"identifier\":\"b.org\",\"msg\":\"certificate obtained successfully\"}\n";
        let found = problems(&["a.org", "b.org", "c.org"].map(Into::into), log);
        assert_eq!(
            found,
            [WayProblem { name: "a.org".into(), problem: "HTTP 400".into(), time_ms: Some(1_800_000_000_250) }]
        );
        let issuer = |told: &Value| told["apps"]["tls"]["automation"]["policies"][0]["issuers"][0].clone();
        assert_eq!(issuer(&told)["ca"], LETS_ENCRYPT);
        assert_eq!(issuer(&configuration(&[], &[], None, "internal")), json!({ "module": "internal" }));
    }

    #[test]
    fn a_name_is_sent_on_and_never_to_another_server() {
        let redirect = |target: &str, path, permanent| Redirect {
            names: vec!["example.org".into(), "www.example.org".into()],
            target: target.into(),
            path,
            permanent,
        };
        let routes = |redirect| {
            let told = configuration(&[], &[redirect], None, "internal");
            told["apps"]["http"]["servers"]["ways"]["routes"].as_array().unwrap().clone()
        };
        let says = |route: &Value| {
            let answer = &route["handle"][0];
            (answer["status_code"].as_u64().unwrap(), answer["headers"]["Location"][0].as_str().unwrap().to_owned())
        };
        let hosts = json!(["example.org", "www.example.org"]);
        let along = routes(redirect("https://falkoss.org/", true, false));
        assert_eq!(along[0]["match"], json!([{ "host": hosts, "path": ["/*"] }]));
        assert_eq!(says(&along[0]), (302, "https://falkoss.org{http.request.uri}".into()));
        // What has no path is led to the target alone.
        assert_eq!(along[1]["match"], json!([{ "host": hosts }]));
        assert_eq!(says(&along[1]), (302, "https://falkoss.org/".into()));
        let fixed = routes(redirect("https://falkoss.org/a?b=c", false, true));
        assert_eq!((fixed.len(), says(&fixed[0])), (1, (301, "https://falkoss.org/a?b=c".into())));
        // The cloud takes no such target. If one came anyhow, nothing would be filled in.
        let told = says(&routes(redirect("https://falkoss.org/{env.HOME}", false, false))[0]).1;
        assert_eq!(told, "https://falkoss.org/%7Benv.HOME%7D");
    }
}
