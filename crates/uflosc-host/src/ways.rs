// SPDX-License-Identifier: AGPL-3.0-or-later
//! The web addresses a host takes requests for. Caddy does that, with certificates it gets by itself; here is what it is
//! told, as its JSON: whatever a name holds, it stays a name there.

use serde_json::{Value, json};
use uflosc_protocol::Way;

/// Who makes the certificates unless somebody else is named.
pub const LETS_ENCRYPT: &str = "https://acme-v02.api.letsencrypt.org/directory";

/// The folder Caddy keeps its keys and certificates in, and the one for the socket it is told new things through.
const KEPT: &str = "/var/lib/uflosc-ways";
const SOCKET: &str = "unix//run/uflosc-ways/admin.sock";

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
        let issuer = |told: &Value| told["apps"]["tls"]["automation"]["policies"][0]["issuers"][0].clone();
        assert_eq!(issuer(&told)["ca"], LETS_ENCRYPT);
        assert_eq!(issuer(&configuration(&[], "internal")), json!({ "module": "internal" }));
    }
}
