// SPDX-License-Identifier: AGPL-3.0-or-later
//! The web addresses a host takes requests for. Caddy does that, with certificates it gets by itself; here is what it is
//! told, as its JSON: whatever a name holds, it stays a name there.

use serde_json::{Value, json};
use uflosc_protocol::{Way, WayProblem};

/// Who makes the certificates unless somebody else is named.
pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

/// The folder Caddy keeps its keys and certificates in, and the one for the socket it is told new things through.
const KEPT: &str = "/var/lib/uflosc-ways";
const SOCKET: &str = "unix//run/uflosc-ways/admin.sock";

/// What Caddy says about its certificates, for the agent.
pub const LOG: &str = "/run/uflosc-ways/certificates.log";

/// The addresses whose last news is that there is no certificate, in what Caddy said: one object of JSON per line.
pub fn problems(ways: &[Way], log: &str) -> Vec<WayProblem> {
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
    let problem = |way: &Way| {
        let (problem, time_ms) = last.get(&way.name)?.clone();
        Some(WayProblem { name: way.name.clone(), problem, time_ms })
    };
    ways.iter().filter_map(problem).collect()
}

/// The configuration of Caddy. It answers at port 80 too and sends everybody on to HTTPS, because it makes certificates.
pub fn configuration(ways: &[Way], authority: &str) -> Value {
    let routes = ways.iter().map(|way| {
        json!({
            "match": [{ "host": [way.name] }],
            "handle": [{
                "handler": "reverse_proxy",
                "upstreams": [{ "dial": format!("{}:{}", way.address, way.port) }],
            }],
            "terminal": true,
        })
    });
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

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_name_leads_to_its_machine_only() {
        let way = Way { name: "www.example.org".into(), address: [10, 10, 0, 2].into(), port: 8080 };
        let told = configuration(&[way], LETS_ENCRYPT);
        let route = &told["apps"]["http"]["servers"]["ways"]["routes"][0];
        assert_eq!(route["match"][0]["host"], json!(["www.example.org"]));
        assert_eq!(route["handle"][0]["upstreams"], json!([{ "dial": "10.10.0.2:8080" }]));
        let way = |name: &str| Way { name: name.into(), address: [10, 10, 0, 2].into(), port: 80 };
        let log = "x\n{\"ts\":1800000000.25,\"identifier\":\"a.org\",\"error\":\"HTTP 400\"}\n{\"identifier\":\"b.org\",\"error\":\"no\"}\n\
            {\"identifier\":\"b.org\",\"msg\":\"certificate obtained successfully\"}\n";
        let found = problems(&[way("a.org"), way("b.org"), way("c.org")], log);
        assert_eq!(
            found,
            [WayProblem { name: "a.org".into(), problem: "HTTP 400".into(), time_ms: Some(1_800_000_000_250) }]
        );
        let issuer = |told: &Value| told["apps"]["tls"]["automation"]["policies"][0]["issuers"][0].clone();
        assert_eq!(issuer(&told)["ca"], LETS_ENCRYPT);
        assert_eq!(issuer(&configuration(&[], "internal")), json!({ "module": "internal" }));
    }
}
