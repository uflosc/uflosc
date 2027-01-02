// SPDX-License-Identifier: AGPL-3.0-or-later
use aws_lc_rs::{
    rand::SystemRandom,
    rsa::{KeyPair, KeySize},
    signature::{KeyPair as _, RSA_PKCS1_SHA256},
};
use axum::{body::Body, http::Request};
use http_body_util::BodyExt;
use kernoid_core::base64url;
use serde_json::{Value, json};
use tower::ServiceExt;

use super::*;

/// Sends a request and reads the answer; `headers` come on top.
async fn call(app: &Router, method: &str, uri: &str, headers: &[(&str, &str)], body: Value) -> (StatusCode, Value) {
    let mut request = Request::builder().method(method).uri(uri).header(header::CONTENT_TYPE, "application/json");
    for (name, value) in headers {
        request = request.header(*name, *value);
    }
    let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
    let response = app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
    let status = response.status();
    let bytes = response.into_body().collect().await.unwrap().to_bytes();
    (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
}

const HERE: [(&str, &str); 2] = [("host", "127.0.0.1:18110"), ("kernoid-csrf", "1")];

fn local() -> Router {
    router(Server::new(Workspace::new(), Access::Local, Some("http://10.0.0.1:18111/".into())))
}

fn machine(name: &str, networks: &[&str]) -> Value {
    json!({ "name": name, "system": "nixos", "arch": "aarch64", "cpus": 2, "memory_mib": 2048, "disk_gib": 20,
        "networks": networks })
}

#[tokio::test]
async fn a_cloud_is_planned_through_the_api() {
    let app = local();
    let (status, network) = call(&app, "POST", "/api/v1/networks", &HERE, json!({ "name": "inside" })).await;
    assert_eq!((status, &network["cidr"]), (StatusCode::CREATED, &json!("10.10.0.0/24")));
    let id = network["id"].as_str().unwrap();
    let (status, vm) = call(&app, "POST", "/api/v1/vms", &HERE, machine("web", &[id])).await;
    assert_eq!((status, &vm["interfaces"][0]["address"]), (StatusCode::CREATED, &json!("10.10.0.2")));
    assert_eq!(call(&app, "POST", "/api/v1/vms", &HERE, machine("web", &[])).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, "POST", "/api/v1/vms", &HERE, machine("Web", &[])).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let vm_uri = format!("/api/v1/vms/{}", vm["id"].as_str().unwrap());
    let network_uri = format!("/api/v1/networks/{id}");
    assert_eq!(call(&app, "DELETE", &network_uri, &HERE, Value::Null).await.0, StatusCode::CONFLICT);
    let place = format!("/api/v1/places/{id}");
    assert_eq!(call(&app, "PUT", &place, &HERE, json!({ "x": -5, "y": 40 })).await.0, StatusCode::NO_CONTENT);
    let host = json!({ "name": "mac", "system": "macos", "arch": "aarch64", "driver": "omaflake" });
    let (_, host) = call(&app, "POST", "/api/v1/hosts", &HERE, host).await;
    let mut placed = machine("web", &[]);
    placed["host"] = host["id"].clone();
    assert_eq!(call(&app, "PUT", &vm_uri, &HERE, placed).await.0, StatusCode::OK);
    assert_eq!(call(&app, "DELETE", &network_uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);

    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    let me = json!({ "name": null, "email": null, "role": "admin", "console": true, "login": false, "account": null,
        "account_url": null });
    assert_eq!((&cloud["me"], &cloud["version"]), (&me, &json!(env!("CARGO_PKG_VERSION"))));
    assert_eq!((&cloud["networks"], &cloud["places"]), (&json!([]), &json!([])));
    assert_eq!(cloud["vms"][0]["host"], host["id"]);
    let (_, history) = call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await;
    assert_eq!((&history[0]["kind"], history.as_array().unwrap().len()), (&json!("network_removed"), 6));
    assert_eq!(
        (&history[0]["what"], &history[0]["by"], &history[0]["by_name"]),
        (&json!("inside"), &json!("local"), &Value::Null)
    );
    let (_, older) = call(&app, "GET", "/api/v1/history?before=6&limit=2", &HERE, Value::Null).await;
    let older: Vec<_> = older.as_array().unwrap().iter().map(|change| change["entry"].as_u64().unwrap()).collect();
    assert_eq!(older, [5, 4]);
    assert_eq!(
        call(&app, "GET", "/api/v1/events?after=7&limit=5", &HERE, Value::Null).await,
        (StatusCode::OK, json!([]))
    );
    let (_, access) = call(&app, "GET", "/api/v1/access", &HERE, Value::Null).await;
    assert_eq!(access, json!({ "source": "local", "manage_url": null }));
    assert_eq!(call(&app, "GET", "/api/v1/nothing", &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn nobody_overwrites_what_they_have_not_seen() {
    let app = local();
    let (_, network) = call(&app, "POST", "/api/v1/networks", &HERE, json!({ "name": "inside" })).await;
    let inside = network["id"].as_str().unwrap();
    let (_, web) = call(&app, "POST", "/api/v1/vms", &HERE, machine("web", &[inside])).await;
    let host = json!({ "name": "mac", "system": "macos", "arch": "aarch64", "driver": "omaflake" });
    let (_, mac) = call(&app, "POST", "/api/v1/hosts", &HERE, host.clone()).await;
    let side = |vm: &Value| json!({ "kind": "vm", "id": vm["id"] });
    let rule =
        json!({ "from": side(&web), "to": { "kind": "network", "id": inside }, "services": [{ "kind": "ping" }] });
    let (_, allowed) = call(&app, "POST", "/api/v1/rules", &HERE, rule.clone()).await;
    let revision = async |of: &Value| -> String {
        let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
        cloud["revisions"][of["id"].as_str().unwrap()].as_str().unwrap().to_owned()
    };
    let mut note = rule.clone();
    note["note"] = json!("why");
    let bigger = |cpus: u32| {
        let mut vm = machine("web", &[inside]);
        vm["cpus"] = json!(cpus);
        vm
    };
    let all = [
        ("rules", &allowed, note),
        ("vms", &web, bigger(4)),
        ("networks", &network, json!({ "name": "within" })),
        ("hosts", &mac, json!({ "name": "book", "system": "macos", "arch": "aarch64", "driver": "omaflake" })),
    ];
    for (kind, thing, new) in all {
        let uri = format!("/api/v1/{kind}/{}", thing["id"].as_str().unwrap());
        let seen = revision(thing).await;
        let quoted = format!("\"{seen}\"");
        let meant = [HERE[0], HERE[1], ("if-match", &quoted)];
        assert_eq!(call(&app, "PUT", &uri, &meant, new.clone()).await.0, StatusCode::OK, "{kind}");
        assert_ne!(revision(thing).await, seen, "{kind}");
        let (status, said) = call(&app, "PUT", &uri, &meant, new.clone()).await;
        assert_eq!((status, said["error"].is_string()), (StatusCode::PRECONDITION_FAILED, true), "{kind}");
        assert_eq!(call(&app, "DELETE", &uri, &meant, Value::Null).await.0, StatusCode::PRECONDITION_FAILED, "{kind}");
        // Without it, and for any version, the last one wins as before.
        assert_eq!(call(&app, "PUT", &uri, &HERE, new.clone()).await.0, StatusCode::OK, "{kind}");
        let any = [HERE[0], HERE[1], ("if-match", "*")];
        assert_eq!(call(&app, "PUT", &uri, &any, new).await.0, StatusCode::OK, "{kind}");
    }
    // Asked to run is not changed.
    let seen = revision(&web).await;
    let power = format!("/api/v1/vms/{}", web["id"].as_str().unwrap());
    let mut placed = bigger(4);
    placed["host"] = mac["id"].clone();
    assert_eq!(call(&app, "PUT", &power, &HERE, placed).await.0, StatusCode::OK);
    let placed = revision(&web).await;
    assert_ne!(placed, seen);
    call(&app, "PUT", &format!("{power}/power"), &HERE, json!({ "on": true })).await;
    assert_eq!(revision(&web).await, placed);
}

/// What an error says it is about.
async fn field(app: &Router, method: &str, uri: &str, body: Value) -> Value {
    let (status, answer) = call(app, method, uri, &HERE, body).await;
    assert!(status.is_client_error() && answer["error"].is_string(), "{uri}: {status} {answer}");
    answer["field"].clone()
}

#[tokio::test]
async fn an_error_says_which_field_it_is_about() {
    let app = local();
    let (_, network) = call(&app, "POST", "/api/v1/networks", &HERE, json!({ "name": "inside" })).await;
    let inside = network["id"].as_str().unwrap();
    let gate = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway",
        "endpoint": "203.0.113.7:51820", "zones": ["example.org"] });
    let (_, host) = call(&app, "POST", "/api/v1/hosts", &HERE, gate.clone()).await;
    let host = host["id"].as_str().unwrap();
    let way = |name: &str, port: u16, host: &str| json!({ "name": name, "port": port, "host": host });
    let port = |outside: u16, inside: u16| json!({ "host": host, "outside": outside, "inside": inside });
    let key = "ssh-ed25519 AAAAC3NzaC1lZDI1NTE5AAAAIB8Zk2NxFYv0a7";
    let cases = [
        ("name", json!("Web"), "name"),
        ("cpus", json!(0), "cpus"),
        ("memory_mib", json!(1), "memory_mib"),
        ("disk_gib", json!(0), "disk_gib"),
        ("host", json!("gone"), "host"),
        ("networks", json!([inside, "gone"]), "networks.1"),
        ("ssh_keys", json!(["", key, "nonsense"]), "ssh_keys.1"),
        ("ways", json!([way("a.example.org", 80, host), way("b", 80, host)]), "ways.1.name"),
        ("ways", json!([way("a.example.org", 0, host)]), "ways.0.port"),
        ("ways", json!([way("a.example.org", 80, "gone")]), "ways.0.host"),
        ("ways", json!([way("ns.example.org", 80, host)]), "ways.0.name"),
        ("ports", json!([port(2222, 22), port(53, 53)]), "ports.1.outside"),
        ("ports", json!([port(2222, 0)]), "ports.0.inside"),
        ("recipe", json!("nonsense"), "recipe"),
    ];
    for (name, value, expected) in cases {
        let mut vm = machine("web", &[inside]);
        vm[name] = value.clone();
        assert_eq!(field(&app, "POST", "/api/v1/vms", vm).await, json!(expected), "{name}: {value}");
    }
    let hosts = [
        ("name", json!("gate"), "name"),
        ("endpoint", json!("nonsense"), "endpoint"),
        ("ipv6", json!("nonsense"), "ipv6"),
        ("ipv6", json!("fd00::1"), "ipv6"),
        ("link_key", json!("nonsense"), "link_key"),
        ("zones", json!(["example.net", "a.example.org"]), "zones.1"),
        ("name_servers", json!({ "example.net": ["a_b"] }), "name_servers.example.net"),
    ];
    for (name, value, expected) in hosts {
        let mut other = gate.clone();
        (other["name"], other["endpoint"], other["zones"]) =
            (json!("other"), json!("203.0.113.8:51820"), json!(["example.net"]));
        other[name] = value.clone();
        assert_eq!(field(&app, "POST", "/api/v1/hosts", other).await, json!(expected), "{name}: {value}");
    }
    let side = json!({ "kind": "network", "id": inside });
    let rule = |to: Value, last: u16| {
        let services = json!([{ "kind": "ping" }, { "kind": "tcp", "from": 9, "to": last }]);
        json!({ "from": side, "to": to, "services": services })
    };
    assert_eq!(field(&app, "POST", "/api/v1/rules", rule(side.clone(), 1)).await, "services.1");
    let gone = json!({ "kind": "network", "id": "gone" });
    assert_eq!(field(&app, "POST", "/api/v1/rules", rule(gone, 9)).await, "to");
    let record =
        |name: &str, server: &str| json!({ "name": name, "data": { "type": "MX", "preference": 1, "server": server } });
    assert_eq!(field(&app, "POST", "/api/v1/records", record("example.net", "mail.example.org")).await, "name");
    assert_eq!(field(&app, "POST", "/api/v1/records", record("example.org", "mail")).await, "data.server");
    let again = json!({ "name": "other", "cidr": "10.10.0.0/24" });
    assert_eq!(field(&app, "POST", "/api/v1/networks", again).await, "cidr");
    assert_eq!(field(&app, "POST", "/api/v1/networks", json!({ "name": "other", "cidr": "x" })).await, "cidr");
    // A web address says how it is doing; what was not looked up yet is not known. Nobody is asked about other names.
    let mut web = machine("web", &[inside]);
    web["ways"] = json!([way("www.example.org", 80, host)]);
    let (status, web) = call(&app, "POST", "/api/v1/vms", &HERE, web).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    let doing = json!({ "name": "www.example.org", "vm": web["id"], "host": host, "certificate": null, "problem": null,
        "dns": { "checked_ms": null, "state": "unknown", "found": [] } });
    assert_eq!(cloud["ways"], json!([doing]));
    for other in ["/api/v1/ways/example.net/check", "/api/v1/zones/example.net/check"] {
        assert_eq!(call(&app, "POST", other, &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
    }
    // Not about a field of the request: nothing is said of one.
    assert_eq!(field(&app, "DELETE", "/api/v1/networks/gone", Value::Null).await, Value::Null);
}

#[tokio::test]
async fn names_are_sent_on_to_a_web_address() {
    let app = local();
    let gate = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway",
        "endpoint": "203.0.113.7:51820", "zones": ["example.org"] });
    let (_, host) = call(&app, "POST", "/api/v1/hosts", &HERE, gate).await;
    let new = |names: Value, target: &str| json!({ "names": names, "target": target, "host": host["id"] });
    let add = "/api/v1/redirects";
    // Names and servers as others write them, with capitals; of the path they stay.
    let wanted = new(json!(["Example.org.", " www.example.org", ""]), " HTTPS://Falkoss.org/A ");
    let (status, made) = call(&app, "POST", add, &HERE, wanted).await;
    let web = |name: &str| {
        json!({ "name": name, "host": host["id"], "certificate": null, "problem": null,
        "dns": { "checked_ms": null, "state": "unknown", "found": [] } })
    };
    let expected = json!({ "id": made["id"], "names": ["example.org", "www.example.org"], "target": "https://falkoss.org/A",
        "host": host["id"], "path": true, "permanent": false, "web": [web("example.org"), web("www.example.org")] });
    assert_eq!((status, &made), (StatusCode::CREATED, &expected));
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    assert_eq!(cloud["redirects"], json!([expected]));

    let wrong = [
        (new(json!([]), "https://falkoss.org"), "names"),
        (new(json!(["a.org", "", "b"]), "https://falkoss.org"), "names.1"),
        (new(json!(["www.example.org"]), "https://falkoss.org"), "names.0"),
        (new(json!(["a.org"]), "falkoss.org"), "target"),
        (new(json!(["a.org"]), "https://me:secret@falkoss.org"), "target"),
        (new(json!(["a.org"]), "https://A.org/b"), "target"),
        (json!({ "names": ["a.org"], "target": "https://falkoss.org", "host": "gone" }), "host"),
    ];
    for (body, expected) in wrong {
        assert_eq!(field(&app, "POST", add, body.clone()).await, json!(expected), "{body}");
    }

    let id = made["id"].as_str().unwrap();
    let uri = format!("{add}/{id}");
    let revision = cloud["revisions"][id].as_str().unwrap();
    let mut other = new(json!(["example.org"]), "https://falkoss.org/?a=b");
    (other["path"], other["permanent"]) = (json!(false), json!(true));
    let (status, changed) = call(&app, "PUT", &uri, &[HERE[0], HERE[1], ("if-match", revision)], other.clone()).await;
    assert_eq!((status, &changed["permanent"], &changed["path"]), (StatusCode::OK, &json!(true), &json!(false)));
    let late = call(&app, "PUT", &uri, &[HERE[0], HERE[1], ("if-match", revision)], other.clone()).await.0;
    assert_eq!(late, StatusCode::PRECONDITION_FAILED);
    assert_eq!(call(&app, "PUT", "/api/v1/redirects/x", &HERE, other).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "POST", "/api/v1/redirects/x/check", &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    let (_, history) = call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await;
    assert_eq!((&history[0]["kind"], &history[0]["what"]), (&json!("redirect_removed"), &json!("example.org")));
}

#[tokio::test]
async fn records_are_written_into_a_zone() {
    let app = local();
    let gate = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway",
        "endpoint": "203.0.113.7:51820", "ipv6": " 2001:DB8::7", "zones": ["Example.org."] });
    let mut bad = gate.clone();
    bad["ipv6"] = json!("203.0.113.7");
    assert_eq!(call(&app, "POST", "/api/v1/hosts", &HERE, bad).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, host) = call(&app, "POST", "/api/v1/hosts", &HERE, gate).await;
    assert_eq!(status, StatusCode::CREATED);
    let mail =
        |name: &str| json!({ "name": name, "data": { "type": "MX", "preference": 10, "server": "Mail.Example.org." } });
    let (status, record) = call(&app, "POST", "/api/v1/records", &HERE, mail("Example.org.")).await;
    assert_eq!((status, &record["name"]), (StatusCode::CREATED, &json!("example.org")));
    assert_eq!(record["data"]["server"], "mail.example.org");
    let (status, problem) = call(&app, "POST", "/api/v1/records", &HERE, mail("example.net")).await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(problem["error"].as_str().unwrap().contains("add the zone there first"), "{problem}");
    let uri = format!("/api/v1/records/{}", record["id"].as_str().unwrap());
    let text = json!({ "name": "example.org", "data": { "type": "TXT", "text": "v=spf1 mx -all" } });
    assert_eq!(call(&app, "PUT", &uri, &HERE, text).await.0, StatusCode::OK);
    assert_eq!(call(&app, "PUT", "/api/v1/records/x", &HERE, mail("example.org")).await.0, StatusCode::NOT_FOUND);
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    assert_eq!(cloud["records"][0]["data"]["type"], "TXT");
    let zone = &cloud["zones"][0];
    let server = json!({ "name": "ns.example.org", "host": host["id"], "address": "203.0.113.7", "ipv6": "2001:db8::7",
        "signed": false, "keys": false });
    assert_eq!((&zone["name"], &zone["servers"]), (&json!("example.org"), &json!([server])));
    assert!(zone["ds"].as_str().unwrap().contains(" 13 2 "), "{zone}");
    assert!(zone["dnskey"].as_str().unwrap().starts_with("257 3 13 "), "{zone}");
    assert_eq!(zone["foreign"], json!([]));
    // With one elsewhere beside it, the entry for DNSSEC waits until that was asked.
    let elsewhere = json!({ "name": "example.org", "data": { "type": "NS", "server": "NS.Example.net." } });
    let (status, other) = call(&app, "POST", "/api/v1/records", &HERE, elsewhere).await;
    assert_eq!(status, StatusCode::CREATED);
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    let waits = json!({ "name": "example.org", "servers": zone["servers"], "ds": null, "dnskey": null,
        "foreign": [{ "name": "ns.example.net", "problem": "it was not asked yet" }],
        "changing": [],
        "delegation": { "checked_ms": null, "state": "unknown", "found": [], "ds": null, "problem": null } });
    assert_eq!(cloud["zones"][0], waits);
    let other = format!("/api/v1/records/{}", other["id"].as_str().unwrap());
    assert_eq!(call(&app, "DELETE", &other, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    let host = format!("/api/v1/hosts/{}", host["id"].as_str().unwrap());
    // Its address can change by itself. Whoever does not know of that leaves it as it is, and nobody is asked by default.
    let (_, before) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    let before =
        &before["hosts"].as_array().unwrap().iter().find(|one| host.ends_with(one["id"].as_str().unwrap())).unwrap();
    let plain = json!({ "name": before["name"], "system": before["system"], "arch": before["arch"], "driver": before["driver"],
        "endpoint": "203.0.113.7:51820", "ipv6": "2001:db8::7", "zones": ["example.org"] });
    let with = |more: Value| {
        let mut asked = plain.clone();
        asked.as_object_mut().unwrap().extend(more.as_object().unwrap().clone());
        asked
    };
    let service = "https://address.example.net/";
    for (more, kept) in [
        (json!({}), Value::Null),
        (json!({ "address_service": service }), Value::Null),
        (json!({ "changing": true }), json!({})),
        (json!({ "address_service": service }), json!({ "asks": service })),
        (json!({}), json!({ "asks": service })),
        (json!({ "address_service": "" }), json!({})),
    ] {
        let (status, said) = call(&app, "PUT", &host, &HERE, with(more)).await;
        assert_eq!((status, &said["changing"]), (StatusCode::OK, &kept), "{said}");
    }
    let (status, said) =
        call(&app, "PUT", &host, &HERE, with(json!({ "address_service": "http://example.net" }))).await;
    assert_eq!((status, &said["field"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!("address_service")));
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    assert_eq!(cloud["changing"][0]["ipv4"], "203.0.113.7", "until it was found");
    assert_eq!(cloud["zones"][0]["changing"], json!([cloud["changing"][0]["host"]]));
    // It tells a provider elsewhere. The password is in no answer.
    let mine = cloud["changing"][0]["host"].clone();
    let web = json!({ "url": "https://dyn.example.net/nic/update", "user": "me", "password": "geheim" });
    let new = json!({ "host": mine, "name": "Home.example.net.", "web": web });
    let (status, said) = call(&app, "POST", "/api/v1/announcements", &HERE, new.clone()).await;
    assert_eq!((status, &said["announcement"]["name"]), (StatusCode::CREATED, &json!("home.example.net")), "{said}");
    assert!(!said.to_string().contains("geheim"));
    let told = format!("/api/v1/announcements/{}", said["announcement"]["id"].as_str().unwrap());
    let mut both = new.clone();
    both["dns"] = json!({ "server": "203.0.113.5", "zone": "example.net", "key": { "name": "k" } });
    assert_eq!(call(&app, "PUT", &told, &HERE, both.clone()).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    both["web"] = Value::Null;
    let (status, said) = call(&app, "PUT", &told, &HERE, both).await;
    assert_eq!((status, &said["secrets"][0]["name"]), (StatusCode::OK, &json!("k")), "{said}");
    assert_eq!(said["announcement"]["dns"]["key"], json!({ "name": "k", "algorithm": "hmac-sha256" }));
    let mut bad = new;
    bad["web"]["url"] = json!("http://dyn.example.net/");
    let (_, said) = call(&app, "PUT", &told, &HERE, bad).await;
    assert_eq!(said["field"], "web.url");
    let stays = call(&app, "PUT", &host, &HERE, with(json!({ "changing": false }))).await;
    assert_eq!((stays.0, &stays.1["field"]), (StatusCode::CONFLICT, &json!("changing")), "{}", stays.1);
    assert_eq!(call(&app, "DELETE", &told, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    let (_, said) = call(&app, "PUT", &host, &HERE, with(json!({ "changing": false }))).await;
    assert_eq!(said["changing"], Value::Null);
    // Its name servers can have other names, short or whole. Whoever does not know of them leaves them alone.
    let names = async || -> Vec<String> {
        let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
        let servers = cloud["zones"][0]["servers"].as_array().unwrap().clone();
        servers.iter().map(|server| server["name"].as_str().unwrap().to_owned()).collect()
    };
    let asked = |names: Value| {
        json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway",
            "endpoint": "203.0.113.7:51820", "zones": ["example.org"], "name_servers": names })
    };
    let two = json!({ "Example.org.": ["NS1", "ns2.example.org."] });
    assert_eq!(call(&app, "PUT", &host, &HERE, asked(two)).await.0, StatusCode::OK);
    assert_eq!(names().await, ["ns1.example.org", "ns2.example.org"]);
    assert_eq!(call(&app, "PUT", &host, &HERE, asked(Value::Null)).await.0, StatusCode::OK);
    assert_eq!(names().await, ["ns1.example.org", "ns2.example.org"]);
    let far = json!({ "example.org": ["ns1.example.net"] });
    assert_eq!(call(&app, "PUT", &host, &HERE, asked(far)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    assert_eq!(call(&app, "PUT", &host, &HERE, asked(json!({ "example.org": [] }))).await.0, StatusCode::OK);
    assert_eq!(names().await, ["ns.example.org"]);
    // The host does not go with something in its zone.
    assert_eq!(call(&app, "DELETE", &host, &HERE, Value::Null).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &host, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn rules_say_who_reaches_whom() {
    let app = local();
    let mut machines = Vec::new();
    let mut networks = Vec::new();
    for (network, name) in [("front", "web"), ("back", "db")] {
        let (_, made) = call(&app, "POST", "/api/v1/networks", &HERE, json!({ "name": network })).await;
        assert_eq!(made["closed"], json!(false));
        let id = made["id"].as_str().unwrap().to_owned();
        machines.push(call(&app, "POST", "/api/v1/vms", &HERE, machine(name, &[&id])).await.1["id"].clone());
        networks.push(id);
    }
    let (web, db) = (machines[0].as_str().unwrap(), machines[1].as_str().unwrap());
    let ask = |service: &str| format!("/api/v1/reach?from={web}&to={db}&service={service}");
    let (status, no) = call(&app, "GET", &ask("tcp/5432"), &HERE, Value::Null).await;
    assert_eq!((status, no), (StatusCode::OK, json!({ "allowed": false, "why": { "kind": "no_rule" } })));
    assert_eq!(call(&app, "GET", &ask("smtp"), &HERE, Value::Null).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    for (address, allowed, kind) in [("192.168.1.1", false, "not_outside"), ("9.9.9.9", true, "outside")] {
        let uri = format!("/api/v1/reach?from={web}&to={address}&service=ping");
        let (_, said) = call(&app, "GET", &uri, &HERE, Value::Null).await;
        assert_eq!(said, json!({ "allowed": allowed, "why": { "kind": kind, "id": networks[0] } }));
    }
    let nobody = format!("/api/v1/reach?from={web}&to=x&service=ping");
    assert_eq!(call(&app, "GET", &nobody, &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);

    let new = |from: u16| {
        json!({ "from": { "kind": "vm", "id": web }, "to": { "kind": "network", "id": networks[1] },
            "services": [{ "kind": "tcp", "from": from, "to": 5432 }], "note": " the shop " })
    };
    assert_eq!(call(&app, "POST", "/api/v1/rules", &HERE, new(0)).await.0, StatusCode::UNPROCESSABLE_ENTITY);
    let (status, rule) = call(&app, "POST", "/api/v1/rules", &HERE, new(5432)).await;
    assert_eq!((status, &rule["note"]), (StatusCode::CREATED, &json!("the shop")));
    let (_, yes) = call(&app, "GET", &ask("tcp/5432"), &HERE, Value::Null).await;
    assert_eq!(yes, json!({ "allowed": true, "why": { "kind": "rule", "id": rule["id"] } }));
    let vm_uri = format!("/api/v1/vms/{db}");
    assert_eq!(call(&app, "DELETE", &format!("/api/v1/vms/{web}"), &HERE, Value::Null).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, "DELETE", &vm_uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);

    let uri = format!("/api/v1/rules/{}", rule["id"].as_str().unwrap());
    assert_eq!(call(&app, "PUT", &uri, &HERE, new(5000)).await.1["services"][0]["from"], json!(5000));
    assert_eq!(call(&app, "PUT", "/api/v1/rules/x", &HERE, new(1)).await.0, StatusCode::NOT_FOUND);
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    assert_eq!(cloud["rules"][0]["id"], rule["id"]);
    let (_, history) = call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await;
    assert_eq!((&history[0]["kind"], &history[0]["what"]), (&json!("rule_set"), &json!("web → back")));
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_cloud_is_described_in_json_and_toml() {
    let app = local();
    call(&app, "POST", "/api/v1/networks", &HERE, json!({ "name": "inside" })).await;
    let uri = "/api/v1/description";
    let (status, said) = call(&app, "GET", uri, &HERE, Value::Null).await;
    let inside = json!({ "cidr": "10.10.0.0/24", "closed": false, "outside": "internet" });
    assert_eq!((status, &said["uflosc"], &said["network"]["inside"]), (StatusCode::OK, &json!(1), &inside));
    let request = Request::get(uri).header("host", "127.0.0.1").header(header::ACCEPT, TOML);
    let response = app.clone().oneshot(request.body(Body::empty()).unwrap()).await.unwrap();
    assert_eq!(response.headers()[header::CONTENT_TYPE], TOML);
    let text = response.into_body().collect().await.unwrap().to_bytes();
    let read: Description = std::str::from_utf8(&text).unwrap().parse().unwrap();
    assert_eq!(serde_json::to_value(read).unwrap(), said);
    assert_eq!(call(&app, "GET", uri, &[("host", "evil.example")], Value::Null).await.0, StatusCode::FORBIDDEN);
}

#[tokio::test]
async fn a_description_is_looked_at_before_it_counts() {
    let app = local();
    call(&app, "POST", "/api/v1/networks", &HERE, json!({ "name": "inside" })).await;
    let uri = "/api/v1/description/preview";
    let toml = async |text: &str| {
        let request = Request::post(uri).header("host", "localhost").header(CSRF_HEADER, "1");
        let request = request.header(header::CONTENT_TYPE, TOML).body(Body::from(text.to_owned())).unwrap();
        let response = app.clone().oneshot(request).await.unwrap();
        let status = response.status();
        let bytes = response.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice::<Value>(&bytes).unwrap())
    };
    let (status, said) = toml("uflosc = 1\n[network.lan]\nwas = \"inside\"").await;
    assert_eq!((status, said["changes"].as_array().unwrap().len()), (StatusCode::OK, 1));
    let field = json!({ "name": "name", "before": "inside", "after": "lan" });
    assert_eq!((&said["changes"][0]["happens"], &said["changes"][0]["fields"][0]), (&json!("changed"), &field));
    assert_eq!(said["picture"]["networks"][0]["name"], json!("lan"));
    let (status, said) = toml("uflosc = 1\n[network.inside]\nclosd = true").await;
    assert_eq!(status, StatusCode::UNPROCESSABLE_ENTITY);
    assert!(said["error"].as_str().unwrap().contains("line 3"), "{said}");
    let two = json!({ "uflosc": 1, "rule": [{ "from": "vm.a", "to": "b", "allow": [] }, { "from": "x", "to": "x", "allow": [] }] });
    let (status, said) = call(&app, "POST", uri, &HERE, two).await;
    assert_eq!((status, said["error"].as_str().unwrap().lines().count()), (StatusCode::UNPROCESSABLE_ENTITY, 2));
    // Nothing of this happened.
    let history = async || call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await.1;
    assert_eq!(history().await.as_array().unwrap().len(), 1);

    let two = json!({ "uflosc": 1, "network": { "lan": { "was": "inside" }, "back": { "closed": true } } });
    let (_, said) = call(&app, "POST", uri, &HERE, two.clone()).await;
    let apply = |code: &str| format!("/api/v1/description/apply?preview={code}");
    assert_eq!(call(&app, "POST", &apply("x"), &HERE, two.clone()).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, "POST", "/api/v1/description/apply", &HERE, two.clone()).await.0, StatusCode::BAD_REQUEST);
    let code = said["code"].as_str().unwrap();
    let since = "/api/v1/description/since";
    assert_eq!(call(&app, "GET", since, &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
    assert_eq!(call(&app, "POST", &apply(code), &HERE, two).await.0, StatusCode::NO_CONTENT);
    let (status, said) = call(&app, "GET", since, &HERE, Value::Null).await;
    assert_eq!((status, &said["changes"], &said["picture"]["happens"]), (StatusCode::OK, &json!([]), &json!({})));
    // One entry of the journal, shown as what is in it.
    let history = history().await;
    let whats: Vec<_> = history.as_array().unwrap().iter().map(|change| change["what"].as_str().unwrap()).collect();
    assert_eq!((whats.len(), whats[..2].contains(&"lan"), whats[..2].contains(&"back")), (3, true, true));

    // Machines go by their names only.
    call(&app, "POST", "/api/v1/vms", &HERE, machine("web", &[])).await;
    let none = json!({ "uflosc": 1 });
    let code = call(&app, "POST", uri, &HERE, none.clone()).await.1["code"].as_str().unwrap().to_owned();
    let (status, said) = call(&app, "POST", &apply(&code), &HERE, none.clone()).await;
    assert_eq!((status, said["error"].as_str().unwrap().ends_with(": web")), (StatusCode::CONFLICT, true));
    let named = format!("{}&remove=db,web", apply(&code));
    assert_eq!(call(&app, "POST", &named, &HERE, none).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn a_client_that_does_not_know_closed_networks_opens_none() {
    let app = local();
    let new = json!({ "name": "inside", "closed": true });
    let (_, network) = call(&app, "POST", "/api/v1/networks", &HERE, new).await;
    let uri = format!("/api/v1/networks/{}", network["id"].as_str().unwrap());
    for (body, closed) in [
        (json!({ "name": "other" }), true),
        (json!({ "name": "other", "closed": false }), false),
        (json!({ "name": "inside" }), false),
    ] {
        assert_eq!(call(&app, "PUT", &uri, &HERE, body).await.1["closed"], json!(closed));
    }
    // The same for what they reach outside: a new network leads to the internet only.
    assert_eq!(network["outside"], json!("internet"));
    for (body, outside) in [
        (json!({ "name": "inside", "outside": "nothing" }), "nothing"),
        (json!({ "name": "inside" }), "nothing"),
        (json!({ "name": "inside", "outside": "all" }), "all"),
    ] {
        assert_eq!(call(&app, "PUT", &uri, &HERE, body).await.1["outside"], json!(outside));
    }
}

#[tokio::test]
async fn the_web_app_answers_what_the_api_does_not() {
    let app = local();
    for path in ["/", "/anything"] {
        let page = app.clone().oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(page.status(), StatusCode::OK, "{path}");
        assert_eq!(page.headers()["content-type"], "text/html; charset=utf-8");
        assert_eq!(page.headers()["cache-control"], "no-cache");
        assert!(page.headers().contains_key("content-security-policy"));
    }
    if crate::WEB_APP.get("index.html").is_some() {
        for (path, status) in [("/assets/of-another-build.js", 404), ("/licenses.txt", 200)] {
            let answer = app.clone().oneshot(Request::get(path).body(Body::empty()).unwrap()).await.unwrap();
            assert_eq!(answer.status(), status, "{path}");
        }
    }
}

#[tokio::test]
async fn without_a_login_only_this_computer_is_answered() {
    let app = local();
    for host in ["localhost", "localhost:18110", "[::1]:18110"] {
        assert_eq!(call(&app, "GET", "/api/v1/cloud", &[("host", host)], Value::Null).await.0, StatusCode::OK);
    }
    for host in ["evil.example", "localhost.evil.example:18110", "192.168.1.10:18110", ""] {
        assert_eq!(call(&app, "GET", "/api/v1/cloud", &[("host", host)], Value::Null).await.0, StatusCode::FORBIDDEN);
    }
    // A page of another site can post to localhost, but not with the header.
    let body = json!({ "name": "a" });
    assert_eq!(call(&app, "POST", "/api/v1/networks", &HERE[..1], body).await.0, StatusCode::FORBIDDEN);
    let server = Server::new(Workspace::new(), Access::Local, None);
    let everywhere = Listen { people: ([0, 0, 0, 0], 0).into(), agents: None, updates: None };
    assert!(serve(server, everywhere, |_| {}).await.is_err());
}

#[tokio::test]
async fn agents_have_no_way_to_the_rest() {
    let app = agents(Server::new(Workspace::new(), Access::Local, None));
    assert_eq!(call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
    let nobody = json!({ "body": "{}", "key": "", "signature": "" });
    assert_eq!(call(&app, "POST", REPORT_PATH, &[], nobody).await.0, StatusCode::BAD_REQUEST);
}

/// A provider that signs tokens like kernoid's, with one RSA key – enough for access tokens.
struct Provider {
    issuer: String,
    key: Arc<KeyPair>,
}

impl Provider {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let key = Arc::new(KeyPair::generate(KeySize::Rsa2048).unwrap());
        let public = key.public_key();
        let keys = json!({ "keys": [{ "kty": "RSA", "kid": "k1", "use": "sig", "alg": "RS256",
            "n": base64url(public.modulus().big_endian_without_leading_zero()),
            "e": base64url(public.exponent().big_endian_without_leading_zero()) }] });
        let about = json!({ "issuer": issuer, "authorization_endpoint": format!("{issuer}/authorize"),
            "token_endpoint": format!("{issuer}/token"), "jwks_uri": format!("{issuer}/keys"),
            "introspection_endpoint": format!("{issuer}/introspect"),
            "authorization_response_iss_parameter_supported": true });
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(|| async { Json(about) }))
            .route("/keys", get(|| async { Json(keys) }))
            // Whoever asks about a token now: it is the robot's, which is no admin any more.
            .route("/introspect", axum::routing::post(|| async {
                Json(json!({ "active": true, "sub": "robot", "client_id": "robot", "urn:kernoid:project:roles": { "operator": {} } }))
            }));
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        Provider { issuer, key }
    }

    /// An access token of somebody with these roles in uflosc's project.
    fn token(&self, roles: &[&str]) -> String {
        self.token_with(roles, &json!({}))
    }

    /// The same, with other claims.
    fn token_with(&self, roles: &[&str], other: &Value) -> String {
        let now = i64::try_from(now_ms() / 1000).unwrap();
        let roles: serde_json::Map<_, _> = roles.iter().map(|r| ((*r).to_owned(), json!({ "t": "T" }))).collect();
        let mut claims = json!({ "iss": self.issuer, "sub": "ada", "aud": "uflosc", "iat": now, "exp": now + 300,
            "name": "Ada", "urn:kernoid:tenant": "t", "urn:kernoid:project:roles": roles });
        for (name, value) in other.as_object().unwrap() {
            claims[name] = value.clone();
        }
        let part = |value: &Value| base64url(value.to_string().as_bytes());
        let input = format!("{}.{}", part(&json!({ "alg": "RS256", "kid": "k1", "typ": "at+jwt" })), part(&claims));
        let mut signature = vec![0; self.key.public_modulus_len()];
        self.key.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), input.as_bytes(), &mut signature).unwrap();
        format!("Bearer {input}.{}", base64url(&signature))
    }
}

#[tokio::test]
async fn the_roles_of_kernoid_say_who_may_do_what() {
    let provider = Provider::start().await;
    let settings = serde_json::from_value(json!({ "issuer": provider.issuer, "client_id": "uflosc",
        "redirect_uri": "http://uflosc.test/auth/callback", "allow_private": true }));
    let login = Login::new(RelyingParty::new(settings.unwrap()).unwrap(), Arc::new(MemorySessions::new()));
    let app = router(Server::new(Workspace::new(), Access::Login(login, None), Some("http://10.0.0.1:1".into())));

    // Sitting at the computer is no login.
    assert_eq!(call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await.0, StatusCode::UNAUTHORIZED);
    assert_eq!(
        call(&app, "GET", "/api/v1/cloud", &[("authorization", "Bearer x.y.z")], Value::Null).await.0,
        StatusCode::UNAUTHORIZED
    );
    let start = Request::get("/auth/login").body(Body::empty()).unwrap();
    let start = app.clone().oneshot(start).await.unwrap();
    assert!(start.status().is_redirection());
    // The provider says that it names itself in its answer (RFC 9207): without that, or with another's name, it is not its.
    let cookie = start.headers()["set-cookie"].to_str().unwrap().split(';').next().unwrap().to_owned();
    let to = start.headers()["location"].to_str().unwrap();
    let state = to.split(['?', '&']).find_map(|pair| pair.strip_prefix("state=")).unwrap();
    let own = format!("&iss={}", provider.issuer);
    for (named, status) in [
        ("", StatusCode::BAD_REQUEST),
        ("&iss=https://other.example", StatusCode::BAD_REQUEST),
        ("&code=c2", StatusCode::BAD_REQUEST),
        // As it should be: uflosc asks for the token, which this provider does not give.
        (&own, StatusCode::BAD_GATEWAY),
    ] {
        let back = Request::get(format!("/auth/callback?code=c1&state={state}{named}")).header("cookie", &cookie);
        let answer = app.clone().oneshot(back.body(Body::empty()).unwrap()).await.unwrap();
        assert_eq!(answer.status(), status, "{named}");
    }

    let network = || json!({ "name": "inside" });
    for (roles, sees, networks, invites) in [
        (&[][..], 403, 403, 403),
        (&["librarian"][..], 403, 403, 403),
        (&["viewer"][..], 200, 403, 403),
        (&["viewer", "operator"][..], 200, 201, 403),
        (&["admin"][..], 200, 409, 201),
    ] {
        let token = provider.token(roles);
        let who = [("authorization", token.as_str())];
        assert_eq!(call(&app, "GET", "/api/v1/cloud", &who, Value::Null).await.0, sees, "{roles:?}");
        assert_eq!(call(&app, "POST", "/api/v1/networks", &who, network()).await.0, networks, "{roles:?}");
        assert_eq!(call(&app, "POST", "/api/v1/invites", &who, json!({})).await.0, invites, "{roles:?}");
        // A preview changes nothing: whoever sees the cloud may ask for one.
        let nothing = json!({ "uflosc": 1 });
        assert_eq!(call(&app, "POST", "/api/v1/description/preview", &who, nothing.clone()).await.0, sees, "{roles:?}");
        let applies = if networks == 403 { 403 } else { 409 };
        let apply = "/api/v1/description/apply?preview=x";
        assert_eq!(call(&app, "POST", apply, &who, nothing).await.0, applies, "{roles:?}");
        // Whoever may change networks may change rules; the network of this one is not there.
        let rule = json!({ "from": { "kind": "network", "id": "x" }, "to": { "kind": "network", "id": "x" },
            "services": [{ "kind": "ping" }] });
        let rules = if networks == 403 { 403 } else { 404 };
        assert_eq!(call(&app, "POST", "/api/v1/rules", &who, rule).await.0, rules, "{roles:?}");
        let reach = "/api/v1/reach?from=x&to=x&service=ping";
        assert_eq!(call(&app, "GET", reach, &who, Value::Null).await.0, if sees == 200 { 404 } else { 403 });
    }
    let token = provider.token(&["admin"]);
    let (_, history) = call(&app, "GET", "/api/v1/history", &[("authorization", &token)], Value::Null).await;
    assert_eq!((&history[0]["by"], &history[0]["what"]), (&json!("ada"), &json!("inside")));
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &[("authorization", &token)], Value::Null).await;
    let page = format!("{}/app/#/account", provider.issuer);
    assert_eq!((&cloud["me"]["account"], &cloud["me"]["account_url"]), (&json!("ada"), &json!(page)));
}

#[tokio::test]
async fn programs_and_the_command_line_come_in_with_tokens() {
    let provider = Provider::start().await;
    let relying = |client: &str| {
        let settings = json!({ "issuer": provider.issuer, "client_id": client,
            "redirect_uri": "http://uflosc.test/auth/callback", "allow_private": true });
        RelyingParty::new(serde_json::from_value(settings).unwrap()).unwrap()
    };
    let app = |cli: Option<&str>| {
        let login = Login::new(relying("uflosc"), Arc::new(MemorySessions::new()));
        router(Server::new(Workspace::new(), Access::Login(login, cli.map(relying)), None))
    };
    let (with, without) = (app(Some("cli")), app(None));
    let about = |client: Value| json!({ "login": true, "issuer": provider.issuer, "client_id": client });
    assert_eq!(call(&with, "GET", "/api/v1/login", &[], Value::Null).await, (StatusCode::OK, about(json!("cli"))));
    assert_eq!(call(&without, "GET", "/api/v1/login", &[], Value::Null).await.1, about(Value::Null));
    let none = json!({ "login": false, "issuer": null, "client_id": null });
    assert_eq!(call(&local(), "GET", "/api/v1/login", &[], Value::Null).await.1, none);

    let person = json!({ "aud": "cli", "client_id": "cli" });
    // A service account's token is for all applications of its project.
    let robot = json!({ "aud": ["project", "uflosc", "cli"], "sub": "robot", "client_id": "robot" });
    let elsewhere = json!({ "aud": ["another"], "sub": "robot", "client_id": "robot" });
    let old = json!({ "aud": "cli", "exp": 1_000_000 });
    for (claims, roles, at_with, at_without) in [
        (&person, &["operator"][..], 201, 401),
        (&person, &["viewer"][..], 403, 401),
        (&person, &[][..], 403, 401),
        (&robot, &["operator"][..], 201, 201),
        (&robot, &["viewer"][..], 403, 403),
        (&robot, &[][..], 403, 403),
        (&elsewhere, &["admin"][..], 401, 401),
        (&old, &["admin"][..], 401, 401),
    ] {
        let token = provider.token_with(roles, claims);
        let who = [("authorization", token.as_str())];
        for (app, expected) in [(&with, at_with), (&without, at_without)] {
            let new = json!({ "name": format!("n{}", new_id()) });
            assert_eq!(call(app, "POST", "/api/v1/networks", &who, new).await.0, expected, "{claims} {roles:?}");
        }
    }
    let token = provider.token_with(&["viewer"], &robot);
    let (_, history) = call(&with, "GET", "/api/v1/history", &[("authorization", &token)], Value::Null).await;
    assert_eq!(history[0]["by"], json!("robot"));
}

#[tokio::test]
async fn what_a_service_account_may_do_by_now_is_asked() {
    let provider = Provider::start().await;
    let relying = |client: &str| {
        let settings = json!({ "issuer": provider.issuer, "client_id": client, "client_secret": "secret",
            "redirect_uri": "http://uflosc.test/auth/callback", "allow_private": true });
        RelyingParty::new(serde_json::from_value(settings).unwrap()).unwrap()
    };
    let robot = json!({ "aud": ["project", "uflosc", "cli"], "sub": "robot", "client_id": "robot",
        "urn:kernoid:project": "project" });
    let mut headers = HeaderMap::new();
    headers.insert(header::AUTHORIZATION, provider.token_with(&["admin"], &robot).parse().unwrap());
    // Also where a command line has an application of its own, which the token is for as well.
    for cli in [None, Some(relying("cli"))] {
        let login = Login::new(relying("uflosc"), Arc::new(MemorySessions::new()));
        let server = Server::new(Workspace::new(), Access::Login(login, cli), None);
        assert!(actor(&server, &Method::GET, &headers, false).await.unwrap().opens_consoles());
        assert!(!actor(&server, &Method::GET, &headers, true).await.unwrap().opens_consoles());
    }
}

#[test]
fn the_description_names_every_route() {
    let description = openapi();
    for path in [
        "login",
        "cloud",
        "description",
        "description/preview",
        "description/since",
        "description/apply",
        "history",
        "networks/{id}",
        "vms/{id}",
        "vms/{id}/console",
        "vms/{id}/console/stream",
        "consoles",
        "rules/{id}",
        "reach",
        "dynamics",
        "dynamics/{id}/password",
        "updates",
        "vpn",
        "devices",
        "devices/{id}/setup",
        "hosts/{id}",
        "places/{id}",
        "invites",
        "guests/{id}",
    ] {
        assert!(description.contains(&format!("\"/api/v1/{path}\"")), "{path}");
    }
}

#[tokio::test]
async fn a_zone_from_elsewhere_is_shown_with_its_hosts() {
    let app = local();
    let gate = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway",
        "endpoint": "203.0.113.7:51820", "zones": ["example.net"] });
    let (_, gate) = call(&app, "POST", "/api/v1/hosts", &HERE, gate).await;
    let asked = |from: &str, keys: Value| json!({ "zone": "Example.org.", "hosts": [gate["id"]], "from": [from], "keys": keys });
    let (status, wrong) = call(&app, "POST", "/api/v1/copies", &HERE, asked("somewhere", json!([]))).await;
    assert_eq!((status, &wrong["field"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!("from.0")));
    let (status, made) = call(&app, "POST", "/api/v1/copies", &HERE, asked("198.51.100.1", json!([{}]))).await;
    assert_eq!(status, StatusCode::CREATED, "{made}");
    let shown = made["secrets"][0]["secret"].as_str().unwrap().to_owned();
    let host = &made["copy"]["hosts"][0];
    assert_eq!((&host["address"], &host["serial"]), (&json!("203.0.113.7"), &Value::Null));
    assert!(host["problem"].as_str().unwrap().contains("not said anything"));
    // Nothing is entered in it here, and the answer says where.
    let record = json!({ "name": "www.example.org", "data": { "type": "A", "address": "203.0.113.9" } });
    let (status, said) = call(&app, "POST", "/api/v1/records", &HERE, record).await;
    assert_eq!((status, &said["field"]), (StatusCode::UNPROCESSABLE_ENTITY, &json!("name")));
    assert!(said.to_string().contains("198.51.100.1"), "{said}");
    let uri = format!("/api/v1/copies/{}", made["copy"]["id"].as_str().unwrap());
    let kept = json!([{ "name": made["secrets"][0]["name"] }]);
    let (status, said) = call(&app, "PUT", &uri, &HERE, asked("198.51.100.2", kept)).await;
    assert_eq!((status, &said["secrets"]), (StatusCode::OK, &json!([])));
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    assert_eq!(cloud["copies"], json!([said["copy"]]));
    assert!(cloud["revisions"][said["copy"]["id"].as_str().unwrap()].is_string());
    let (_, history) = call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await;
    assert_eq!((&history[0]["kind"], &history[0]["what"]), (&json!("copy_set"), &json!("example.org")));
    assert!(!cloud.to_string().contains(&shown) && !history.to_string().contains(&shown));
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_device_reports_its_address() {
    let server = Server::new(Workspace::new(), Access::Local, None);
    let (app, reports) = (router(server.clone()), updates(server.clone()));
    let gate = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway",
        "endpoint": "9.9.9.1:51820", "zones": ["example.org"] });
    let (_, gate) = call(&app, "POST", "/api/v1/hosts", &HERE, gate).await;
    let at = |name: &str| json!({ "name": name });
    assert_eq!(field(&app, "POST", "/api/v1/dynamics", at("home.example.net")).await, "name");
    let (status, early) = call(&app, "POST", "/api/v1/dynamics", &HERE, at("Home.Example.org.")).await;
    assert_eq!(
        (status, &early["url"], &early["dynamic"]["name"]),
        (StatusCode::CREATED, &Value::Null, &json!("home.example.org"))
    );
    let place = json!({ "name": "dyn.example.org", "host": gate["id"] });
    assert_eq!(call(&app, "PUT", "/api/v1/updates", &HERE, place).await.0, StatusCode::NO_CONTENT);
    let (_, made) = call(&app, "POST", "/api/v1/dynamics", &HERE, at("cabin.example.org")).await;
    assert_eq!(made["url"], "https://dyn.example.org/nic/update");

    let says = async |query: &str, of: &Value, more: &[(&str, &str)]| {
        let who = format!("{}:{}", of["dynamic"]["user"].as_str().unwrap(), of["password"].as_str().unwrap());
        let who = format!("Basic {}", kernoid_codec::base64::STANDARD.encode(who));
        let mut request = Request::builder().uri(format!("/nic/update?{query}")).header("authorization", who);
        for (name, value) in more {
            request = request.header(*name, *value);
        }
        let mut request = request.body(Body::empty()).unwrap();
        request.extensions_mut().insert(axum::extract::ConnectInfo::<SocketAddr>("10.201.0.2:999".parse().unwrap()));
        let answer = reports.clone().oneshot(request).await.unwrap();
        let status = answer.status().as_u16();
        let text = answer.into_body().collect().await.unwrap().to_bytes();
        (status, String::from_utf8(text.to_vec()).unwrap())
    };
    let ok = |text: &str| (200, text.to_owned());
    let (_, before) = call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await;
    let home = "hostname=home.example.org";
    let v6 = "2620:fe::9";
    assert_eq!(says(&format!("{home}&myip=9.9.9.9,{v6}"), &early, &[]).await, ok(&format!("good 9.9.9.9,{v6}")));
    assert_eq!(says(&format!("{home}&myip=9.9.9.9,{v6}"), &early, &[]).await, ok(&format!("nochg 9.9.9.9,{v6}")));
    // One of a kind leaves the other; a comma says that this is all.
    assert_eq!(says(&format!("{home}&myip=9.9.9.10"), &early, &[]).await, ok(&format!("good 9.9.9.10,{v6}")));
    assert_eq!(says(&format!("{home}&myip=9.9.9.10,"), &early, &[]).await, ok("good 9.9.9.10"));
    // Without an address it is the one it comes from, as the host in front says.
    assert_eq!(says(home, &early, &[("x-forwarded-for", "9.9.9.11")]).await, ok("good 9.9.9.11"));
    assert_eq!(says(home, &early, &[]).await, ok("911"), "the link between the hosts is not on the internet");
    for inside in [
        "192.168.178.20",
        "100.64.0.9",
        "203.0.113.9",
        "fd00::1",
        "fe80::1",
        "2001:db8::1",
        "rubbish",
        "9.9.9.9,9.9.9.8",
    ] {
        assert_eq!(says(&format!("{home}&myip={inside}"), &early, &[]).await, ok("911"), "{inside}");
    }
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    let shown =
        cloud["dynamics"].as_array().unwrap().iter().find(|one| one["name"] == "home.example.org").unwrap().clone();
    assert_eq!((&shown["ipv4"], &shown["ipv6"]), (&json!("9.9.9.11"), &Value::Null));
    assert!(shown["problem"].as_str().unwrap().contains("two addresses"), "{shown}");
    assert!(cloud["updates"]["url"] == made["url"] && cloud["updates"]["listens"] == false);
    // Asked for twice in ten seconds it is looked up once.
    server.workspace().look_again("way dyn.example.org", uflosc_service::now_ms());
    let (status, looked) = call(&app, "POST", "/api/v1/updates/check", &HERE, Value::Null).await;
    assert_eq!((status, &looked), (StatusCode::OK, &cloud["updates"]));

    // Its own name and no other, with its own password.
    assert_eq!(says("hostname=cabin.example.org&myip=9.9.9.9", &early, &[]).await, ok("nohost"));
    assert_eq!(
        says("hostname=home.example.org,cabin.example.org&myip=9.9.9.11", &early, &[]).await,
        ok("nochg 9.9.9.11\nnohost")
    );
    assert_eq!(says("myip=9.9.9.9", &early, &[]).await, ok("notfqdn"));
    assert_eq!(says(&format!("hostname={}", ["a"; 21].join(",")), &early, &[]).await, ok("numhost"));
    let mixed = json!({ "dynamic": early["dynamic"], "password": made["password"] });
    assert_eq!(says(&format!("{home}&myip=9.9.9.9"), &mixed, &[]).await, (401, "badauth".into()));
    // Another password: the one before is worth nothing.
    let id = early["dynamic"]["id"].as_str().unwrap();
    let (status, renewed) = call(&app, "POST", &format!("/api/v1/dynamics/{id}/password"), &HERE, Value::Null).await;
    assert_eq!((status, &renewed["dynamic"]["ipv4"]), (StatusCode::OK, &json!("9.9.9.11")));
    assert_eq!(says(home, &early, &[]).await.0, 401);
    assert_eq!(says(&format!("{home}&myip=9.9.9.11"), &renewed, &[]).await, ok("nochg 9.9.9.11"));
    let uri = format!("/api/v1/dynamics/{id}");
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(says(&format!("{home}&myip=9.9.9.11"), &renewed, &[]).await.0, 401);

    // There is no other way at this address.
    for (method, path) in [("GET", "/api/v1/cloud"), ("GET", "/"), ("GET", "/nic"), ("POST", REPORT_PATH)] {
        assert_eq!(call(&reports, method, path, &HERE, Value::Null).await.0, StatusCode::NOT_FOUND, "{path}");
    }
    assert_eq!(call(&reports, "POST", "/nic/update", &HERE, Value::Null).await.0, StatusCode::METHOD_NOT_ALLOWED);
    // What was reported is not in the history, and no password anywhere.
    let (_, history) = call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await;
    let (now, then) = (history.as_array().unwrap(), before.as_array().unwrap());
    assert_eq!(now.len(), then.len() + 2, "another password, and the end");
    assert_eq!((&now[0]["kind"], &now[0]["what"]), (&json!("dynamic_removed"), &json!("home.example.org")));
    for made in [&early, &made, &renewed] {
        let password = made["password"].as_str().unwrap();
        assert!(
            password.len() == 43 && !cloud.to_string().contains(password) && !history.to_string().contains(password)
        );
    }
    assert_eq!(call(&app, "DELETE", "/api/v1/updates", &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "POST", "/api/v1/updates/check", &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn a_secret_is_shown_once() {
    let app = local();
    let gate = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway",
        "endpoint": "203.0.113.7:51820", "zones": ["example.org"] });
    call(&app, "POST", "/api/v1/hosts", &HERE, gate).await;
    let transfers = "/api/v1/transfers";
    let asked = |keys: Value| {
        json!({ "zone": "Example.org.", "name": "Registrar", "addresses": ["198.51.100.1", " 2001:DB8::1", "198.51.100.1"],
            "notify": ["198.51.100.1"], "keys": keys })
    };
    let (status, made) = call(&app, "POST", transfers, &HERE, asked(json!([{}]))).await;
    assert_eq!(status, StatusCode::CREATED);
    let (transfer, secret) = (&made["transfer"], &made["secrets"][0]);
    assert_eq!(transfer["addresses"], json!(["198.51.100.1", "2001:db8::1"]));
    assert_eq!(transfer["keys"], json!([{ "name": secret["name"], "algorithm": "hmac-sha256" }]));
    let shown = secret["secret"].as_str().unwrap().to_owned();
    assert_eq!(shown.len(), 44);
    // Kept by its name, with one of theirs beside it: nothing to show.
    let theirs = "dGhlaXIgb3duIHNlY3JldCBvZiAzMiBieXRlcyBoZXJl";
    let uri = format!("{transfers}/{}", transfer["id"].as_str().unwrap());
    let both = json!([{ "name": secret["name"] }, { "name": "Theirs.", "algorithm": "hmac-sha512", "secret": theirs }]);
    let (status, said) = call(&app, "PUT", &uri, &HERE, asked(both)).await;
    assert_eq!(
        (status, &said["secrets"], &said["transfer"]["keys"][1]["name"]),
        (StatusCode::OK, &json!([]), &json!("theirs"))
    );
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    assert_eq!(cloud["transfers"], json!([said["transfer"]]));
    assert!(cloud["revisions"][transfer["id"].as_str().unwrap()].is_string());
    let (_, history) = call(&app, "GET", "/api/v1/history", &HERE, Value::Null).await;
    assert_eq!((&history[0]["kind"], &history[0]["what"]), (&json!("transfer_set"), &json!("example.org → Registrar")));
    for text in [cloud.to_string(), history.to_string(), said.to_string()] {
        assert!(!text.contains(&shown) && !text.contains(theirs), "{text}");
    }
    let bad = [
        (json!([{ "secret": "dG9vIHNob3J0" }]), "keys.0.secret"),
        (json!([{ "name": "a b" }]), "keys.0.name"),
        (json!([{}, {}, {}]), "keys"),
    ];
    for (keys, about) in bad {
        assert_eq!(field(&app, "PUT", &uri, asked(keys)).await, about);
    }
    for (what, about) in [("addresses", "addresses.0"), ("notify", "notify.0")] {
        let mut wrong = asked(json!([{}]));
        wrong[what] = json!(["ns.example.net"]);
        assert_eq!(field(&app, "PUT", &uri, wrong).await, about);
    }
    let old = json!([{ "algorithm": "hmac-md5" }]);
    assert!(call(&app, "PUT", &uri, &HERE, asked(old)).await.0.is_client_error());
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NO_CONTENT);
    assert_eq!(call(&app, "DELETE", &uri, &HERE, Value::Null).await.0, StatusCode::NOT_FOUND);
}

#[tokio::test]
async fn devices_get_in_by_a_login_only() {
    let app = local();
    let host = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway", "zones": ["example.org"],
        "endpoint": "9.9.9.1:51820", "link_key": format!("{}=", "A".repeat(43)) });
    let (status, host) = call(&app, "POST", "/api/v1/hosts", &HERE, host.clone()).await;
    assert_eq!(status, StatusCode::CREATED, "{host}");
    let vpn = json!({ "name": "Cloud.Example.org", "host": host["id"] });
    assert_eq!(call(&app, "PUT", "/api/v1/vpn", &HERE, vpn).await.0, StatusCode::CONFLICT);
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &HERE, Value::Null).await;
    assert_eq!((&cloud["vpn"], &cloud["vpn_offered"]), (&Value::Null, &json!(false)));
}

#[tokio::test]
async fn a_device_is_let_in_with_half_a_key() {
    let provider = Provider::start().await;
    let settings = json!({ "issuer": provider.issuer, "client_id": "uflosc",
        "redirect_uri": "http://uflosc.test/auth/callback", "allow_private": true });
    let login = Login::new(
        RelyingParty::new(serde_json::from_value(settings).unwrap()).unwrap(),
        Arc::new(MemorySessions::new()),
    );
    let mut workspace = Workspace::new();
    workspace.offer(Some(([127, 0, 0, 1], 18110).into()));
    let app = router(Server::new(workspace, Access::Login(login, None), None));
    let (admin, operator) = (provider.token(&["admin"]), provider.token(&["operator"]));
    let [admin, operator] = [&admin, &operator].map(|token| [("authorization", token.as_str())]);
    let key = |letter: &str| format!("{}=", letter.repeat(43));
    let host = json!({ "name": "gate", "system": "linux", "arch": "x86_64", "driver": "gateway", "zones": ["example.org"],
        "endpoint": "9.9.9.1:51820", "link_key": key("A") });
    let (_, host) = call(&app, "POST", "/api/v1/hosts", &admin, host).await;
    let vpn = json!({ "name": "Cloud.Example.org.", "host": host["id"] });
    assert_eq!(call(&app, "PUT", "/api/v1/vpn", &operator, vpn.clone()).await.0, StatusCode::FORBIDDEN);
    let (status, vpn) = call(&app, "PUT", "/api/v1/vpn", &admin, vpn).await;
    // The management layer runs on no host of this cloud.
    assert_eq!((status, &vpn["name"], &vpn["lacks"]), (StatusCode::OK, &json!("cloud.example.org"), &json!("home")));

    let new = json!({ "name": "MacBook", "key": key("B") });
    assert_eq!(call(&app, "POST", "/api/v1/devices", &operator, new.clone()).await.0, StatusCode::FORBIDDEN);
    let (status, device) = call(&app, "POST", "/api/v1/devices", &admin, new.clone()).await;
    assert_eq!((status, &device["address"]), (StatusCode::CREATED, &json!("10.202.1.0")));
    assert_ne!(call(&app, "POST", "/api/v1/devices", &admin, new).await.0, StatusCode::CREATED);
    let at = format!("/api/v1/devices/{}", device["id"].as_str().unwrap());
    let (_, setup) = call(&app, "GET", &format!("{at}/setup"), &admin, Value::Null).await;
    assert_eq!(setup["url"], json!("https://cloud.example.org"));
    let of = |at: usize| (setup["systems"][at]["configuration"].as_str().unwrap(), &setup["systems"][at]["command"]);
    let phone = format!(
        "[Interface]\nPrivateKey = {PRIVATE_KEY}\nAddress = 10.202.1.0/32\nDNS = 10.202.0.1\n\n[Peer]\nPublicKey = {}\n\
         Endpoint = 9.9.9.1:51820\nAllowedIPs = 10.202.0.1/32, 10.202.0.2/32\n",
        key("A")
    );
    assert_eq!(of(0), (phone.as_str(), &Value::Null));
    // A Mac with a name server in there would ask it for everything.
    assert!(!of(1).0.contains("DNS") && of(1).1.as_str().unwrap().ends_with("/etc/resolver/cloud.example.org"));
    assert!(of(2).0.contains("resolvectl domain %i ~cloud.example.org\n"));

    let network = json!({ "name": "inside", "cidr": "10.20.0.0/24" });
    let (_, network) = call(&app, "POST", "/api/v1/networks", &admin, network).await;
    let rule = json!({ "from": { "kind": "device", "id": device["id"] }, "to": { "kind": "network", "id": network["id"] },
        "services": [{ "kind": "tcp", "from": 80, "to": 80 }], "note": "" });
    assert_eq!(call(&app, "POST", "/api/v1/rules", &operator, rule.clone()).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&app, "POST", "/api/v1/rules", &admin, rule).await.0, StatusCode::CREATED);
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &admin, Value::Null).await;
    assert_eq!(cloud["devices"][0]["routes"], json!([network["cidr"]]));
    let (_, setup) = call(&app, "GET", &format!("{at}/setup"), &admin, Value::Null).await;
    let text = setup["systems"][0]["configuration"].as_str().unwrap();
    assert!(text.contains(&format!("10.202.0.2/32, {}\n", network["cidr"].as_str().unwrap())));
    assert_eq!(text.matches(PRIVATE_KEY).count(), 1);

    let name = json!({ "name": "Laptop" });
    let stale = [admin[0], ("if-match", "\"x\"")];
    assert_eq!(call(&app, "PUT", &at, &stale, name.clone()).await.0, StatusCode::PRECONDITION_FAILED);
    assert_eq!(call(&app, "PUT", &at, &admin, name).await.1["name"], json!("Laptop"));
    assert_eq!(call(&app, "DELETE", "/api/v1/vpn", &admin, Value::Null).await.0, StatusCode::CONFLICT);
    assert_eq!(call(&app, "DELETE", &at, &operator, Value::Null).await.0, StatusCode::FORBIDDEN);
    assert_eq!(call(&app, "DELETE", &at, &admin, Value::Null).await.0, StatusCode::NO_CONTENT);
    // Nobody heard from the gateway: it may still let it in.
    let (_, cloud) = call(&app, "GET", "/api/v1/cloud", &admin, Value::Null).await;
    assert_eq!((&cloud["devices"], &cloud["vpn"]["still_in"]), (&json!([]), &json!(["Laptop"])));
    let (_, history) = call(&app, "GET", "/api/v1/history", &admin, Value::Null).await;
    assert_eq!((&history[0]["kind"], &history[0]["what"]), (&json!("device_removed"), &json!("Laptop")));
    assert_eq!(call(&app, "DELETE", "/api/v1/vpn", &admin, Value::Null).await.0, StatusCode::NO_CONTENT);
}

#[tokio::test]
async fn people_log_in_at_the_name_and_at_this_computer() {
    let provider = Provider::start().await;
    let sessions = Arc::new(MemorySessions::new());
    let [named, here] = ["https://cloud.example.org", "http://127.0.0.1:18110"].map(|at| {
        let settings = json!({ "issuer": provider.issuer, "client_id": "uflosc",
            "redirect_uri": format!("{at}/auth/callback"), "allow_private": true });
        Login::new(RelyingParty::new(serde_json::from_value(settings).unwrap()).unwrap(), sessions.clone())
    });
    let app = router(Server::new(Workspace::new(), Access::Login(named, None), None).with_here(here));
    for (host, back) in [
        ("cloud.example.org", "redirect_uri=https%3A%2F%2Fcloud.example.org%2F"),
        ("127.0.0.1:18110", "redirect_uri=http%3A%2F%2F127.0.0.1%3A18110%2F"),
        ("elsewhere.example", "redirect_uri=https%3A%2F%2Fcloud.example.org%2F"),
    ] {
        let start = Request::get("/auth/login").header("host", host).body(Body::empty()).unwrap();
        let start = app.clone().oneshot(start).await.unwrap();
        let to = start.headers()[header::LOCATION].to_str().unwrap().to_owned();
        assert!(to.contains(back), "{host}: {to}");
        let secure = start.headers()[header::SET_COOKIE].to_str().unwrap().contains("Secure");
        assert_eq!(secure, host != "127.0.0.1:18110");
    }
}
