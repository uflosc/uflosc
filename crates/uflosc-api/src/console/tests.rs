// SPDX-License-Identifier: AGPL-3.0-or-later
//! A console from the browser to the host: this test is both of them.

use axum::{Router, body::Body, http::Request};
use http_body_util::BodyExt;
use kernoid_auth::{
    relying::{Principal, RelyingParty},
    sessions::{MemorySessions, Session as Login, Sessions},
};
use kernoid_crypt::pq::HybridKeys;
use serde_json::{Value, json};
use tokio::{
    io::{AsyncReadExt, AsyncWriteExt},
    net::TcpStream,
};
use tower::ServiceExt;
use uflosc_core::{Arch, Power, System, Vm};
use uflosc_protocol::{
    CLOUD, ConsoleAsk, HOST, HOST_CONSOLE_PATH, HOST_REPORT_PATH, HostFacts, HostOrders, HostReport, Machine, Message,
    Phase, console_context, key_text,
};
use uflosc_service::Workspace;

use super::*;
use crate::{agents, router};

/// A cloud with a machine `web` on a host, served at a port; the host is played here.
struct Stage {
    server: Server,
    app: Router,
    at: String,
    keys: HybridKeys,
}

impl Stage {
    async fn new(access: Access) -> Self {
        let keys = HybridKeys::generate(HOST);
        let mut workspace = Workspace::new();
        let me = Actor::local();
        let host = json!({ "id": "h", "name": "mini", "system": "linux", "arch": "aarch64", "driver": "hypervisor" });
        let host = serde_json::from_value(host).unwrap();
        workspace.change(&me, Change::HostSet { host }).unwrap();
        let key = key_text(keys.verifying());
        workspace.change(&me, Change::HostAgentSet { host: "h".into(), key }).unwrap();
        for id in ["web", "db"] {
            let vm = Vm {
                id: id.into(),
                name: id.into(),
                system: System::Nixos,
                arch: Arch::Aarch64,
                cpus: 1,
                memory_mib: 1024,
                disk_gib: 4,
                host: Some("h".into()),
                interfaces: vec![],
                ssh_keys: vec![],
                ways: vec![],
                ports: vec![],
                leaves_through: None,
                recipe: Some("test.nixos.small".into()),
                power: Some(Power { on: true, asked: 1 }),
            };
            workspace.change(&me, Change::VmSet { vm }).unwrap();
        }
        let server = Server::new(workspace, access, None);
        let app = agents(server.clone()).fallback_service(router(server.clone()));
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let at = listener.local_addr().unwrap().to_string();
        let served = app.clone();
        tokio::spawn(async move { axum::serve(listener, served).await.unwrap() });
        Stage { server, app, at, keys }
    }

    async fn post<M: Message, A: Message>(&self, path: &str, message: &M) -> std::result::Result<A, StatusCode> {
        let body = serde_json::to_vec(&Envelope::seal(message, &self.keys)).unwrap();
        let request = Request::post(path).header("content-type", "application/json").body(Body::from(body)).unwrap();
        let answer = self.app.clone().oneshot(request).await.unwrap();
        if !answer.status().is_success() {
            return Err(answer.status());
        }
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        Ok(serde_json::from_slice::<Envelope>(&bytes).unwrap().open::<A>(CLOUD).unwrap().0)
    }

    /// The host says how its machine is.
    async fn report(&self, phase: Phase, console: bool, can: bool) {
        let machine = json!({ "id": "web", "name": "web", "phase": phase, "answered": 1, "doing": null, "problem": null,
            "console": console });
        let machines: Vec<Machine> = vec![serde_json::from_value(machine).unwrap()];
        tokio::time::sleep(Duration::from_millis(2)).await;
        let report = HostReport {
            host: "h".into(),
            time_ms: now_ms(),
            facts: HostFacts::default(),
            machines,
            receiving: None,
            serials: BTreeMap::new(),
            copies: None,
            consoles: can.then(|| base64url(&self.keys.receiving().0)),
            here: None,
            seen: vec![],
            tried: vec![],
            told: vec![],
            challenge: None,
        };
        self.post::<_, HostOrders>(HOST_REPORT_PATH, &report).await.unwrap();
    }

    async fn ask(&self, about: ConsoleAbout) -> std::result::Result<ConsoleAnswer, StatusCode> {
        let ask = ConsoleAsk { host: "h".into(), ask: "a".into(), time_ms: now_ms(), about };
        self.post(HOST_CONSOLE_PATH, &ask).await
    }

    /// What the host is offered next, opened.
    async fn offered(&self) -> (String, Key) {
        let open = self.ask(ConsoleAbout::Wait { known: vec![] }).await.unwrap().open.remove(0);
        let sealed = from_base64url(&open.key).unwrap();
        let key = self.keys.open(&console_context(&open.session, &open.vm), &sealed).unwrap();
        (open.session, Key::from_slice(&key).unwrap())
    }

    async fn writes(&self, session: &str, key: &Key, at: u64, text: &[u8]) -> std::result::Result<bool, StatusCode> {
        let data = base64url(&seal::seal(key, &piece_context(session, Direction::Out, at), text).unwrap());
        self.ask(ConsoleAbout::Output { session: session.into(), at, data }).await.map(|answer| answer.over)
    }

    async fn call(&self, method: &str, uri: &str, headers: &[(&str, &str)], body: Value) -> (StatusCode, Value) {
        let mut request = Request::builder().method(method).uri(uri).header("host", &self.at);
        request = request.header("content-type", "application/json").header("kernoid-csrf", "1");
        for (name, value) in headers {
            request = request.header(*name, *value);
        }
        let body = if body.is_null() { Body::empty() } else { Body::from(body.to_string()) };
        let answer = self.app.clone().oneshot(request.body(body).unwrap()).await.unwrap();
        let status = answer.status();
        let bytes = answer.into_body().collect().await.unwrap().to_bytes();
        (status, serde_json::from_slice(&bytes).unwrap_or(Value::Null))
    }

    async fn ticket(&self, headers: &[(&str, &str)]) -> String {
        let (status, answer) = self.call("POST", "/api/v1/vms/web/console", headers, Value::Null).await;
        assert_eq!(status, StatusCode::OK, "{answer}");
        answer["ticket"].as_str().unwrap().to_owned()
    }

    /// Opens the WebSocket as a browser does; the status, if that is refused.
    async fn browse(
        &self,
        vm: &str,
        ticket: &str,
        origin: Option<&str>,
        other: &str,
    ) -> std::result::Result<Browser, u16> {
        let mut stream = TcpStream::connect(&self.at).await.unwrap();
        let origin = origin.map(|origin| format!("origin: {origin}\r\n")).unwrap_or_default();
        let request = format!(
            "GET /api/v1/vms/{vm}/console/stream?ticket={ticket} HTTP/1.1\r\nhost: {}\r\n{origin}{other}upgrade: websocket\r\n\
             connection: upgrade\r\nsec-websocket-version: 13\r\nsec-websocket-key: AAAAAAAAAAAAAAAAAAAAAA==\r\n\r\n",
            self.at
        );
        stream.write_all(request.as_bytes()).await.unwrap();
        let mut head = Vec::new();
        while !head.ends_with(b"\r\n\r\n") {
            head.push(stream.read_u8().await.unwrap());
        }
        let status = String::from_utf8(head).unwrap().split(' ').nth(1).unwrap().parse().unwrap();
        if status == 101 { Ok(Browser(stream)) } else { Err(status) }
    }

    async fn last(&self, kind: &str) -> Option<ConsoleEnd> {
        for _ in 0..50 {
            let history = self.server.workspace().history(1);
            match &history[0].1.change {
                Change::ConsoleClosed { why, .. } if kind == "closed" => return Some(*why),
                Change::ConsoleOpened { .. } if kind == "opened" => return None,
                _ => tokio::time::sleep(Duration::from_millis(50)).await,
            }
        }
        panic!("nothing was written down");
    }
}

/// Just enough of a WebSocket.
struct Browser(TcpStream);

impl Browser {
    async fn types(&mut self, bytes: &[u8]) {
        assert!(bytes.len() < 126);
        self.0.write_all(&[0x82, 0x80 | bytes.len() as u8, 0, 0, 0, 0]).await.unwrap();
        self.0.write_all(bytes).await.unwrap();
    }

    /// The next message that is not a question whether it is still there: its bytes, or why it was closed.
    async fn sees(&mut self) -> std::result::Result<Vec<u8>, String> {
        loop {
            let (kind, size) = (self.0.read_u8().await.unwrap() & 0xf, self.0.read_u8().await.unwrap());
            let size = if size == 126 { self.0.read_u16().await.unwrap() } else { size.into() };
            let mut bytes = vec![0; size.into()];
            self.0.read_exact(&mut bytes).await.unwrap();
            match kind {
                2 => return Ok(bytes),
                8 => {
                    assert_eq!(u16::from_be_bytes([bytes[0], bytes[1]]), CLOSED);
                    return Err(String::from_utf8(bytes[2..].to_vec()).unwrap());
                }
                _ => {}
            }
        }
    }
}

#[tokio::test]
async fn a_console_goes_from_the_browser_to_the_host_and_back() {
    let stage = Stage::new(Access::Local).await;
    let own = format!("http://{}", stage.at);
    let uri = "/api/v1/vms/web/console";
    // As long as it cannot be opened, the API says why.
    for (phase, console, can, why) in [
        (Phase::Running, true, false, "from before"),
        (Phase::Stopped, false, true, "is off"),
        (Phase::Running, false, true, "next start"),
    ] {
        stage.report(phase, console, can).await;
        let (status, said) = stage.call("POST", uri, &[], Value::Null).await;
        assert_eq!(status, StatusCode::CONFLICT);
        assert!(said["error"].as_str().unwrap().contains(why), "{said}");
    }
    assert_eq!(stage.call("POST", "/api/v1/vms/x/console", &[], Value::Null).await.0, StatusCode::NOT_FOUND);
    assert_eq!(stage.call("POST", "/api/v1/vms/db/console", &[], Value::Null).await.0, StatusCode::CONFLICT);
    stage.report(Phase::Running, true, true).await;

    // A ticket counts for its machine, from the own page, once – also if it was refused.
    assert_eq!(stage.browse("web", "x", Some(&own), "").await.err(), Some(403));
    let ticket = stage.ticket(&[]).await;
    assert_eq!(stage.browse("db", &ticket, Some(&own), "").await.err(), Some(403));
    assert_eq!(stage.browse("web", &ticket, Some(&own), "").await.err(), Some(403));
    let foreign = ["https://evil.example", "null", "http://127.0.0.1:1"].map(|origin| (Some(origin), ""));
    for (origin, other) in foreign.into_iter().chain([(None, "cookie: a=b\r\n")]) {
        let ticket = stage.ticket(&[]).await;
        assert_eq!(stage.browse("web", &ticket, origin, other).await.err(), Some(403), "{origin:?}");
        assert_eq!(stage.browse("web", &ticket, Some(&own), "").await.err(), Some(403), "used up by {origin:?}");
    }
    let ticket = stage.ticket(&[]).await;
    let mut browser = stage.browse("web", &ticket, Some(&own), "").await.unwrap();
    assert_eq!(stage.browse("web", &ticket, Some(&own), "").await.err(), Some(403));

    let (session, key) = stage.offered().await;
    stage.last("opened").await;
    let (_, cloud) = stage.call("GET", "/api/v1/cloud", &[], Value::Null).await;
    assert_eq!(cloud["consoles"][1], json!({ "vm": "web", "on": true, "problem": null, "by": "local" }));
    assert_eq!(stage.call("POST", uri, &[], Value::Null).await.0, StatusCode::CONFLICT, "one at a time");

    browser.types(b"root\r").await;
    let input = async |next| stage.ask(ConsoleAbout::Input { session: session.clone(), next }).await.unwrap();
    let opened = |at, sealed: &str| {
        let sealed = from_base64url(sealed).unwrap();
        seal::open(&key, &piece_context(&session, Direction::In, at), &sealed).map(|piece| piece.to_vec())
    };
    let first = input(0).await;
    assert_eq!(opened(0, &first.input[0]).unwrap(), b"root\r");
    assert!(opened(1, &first.input[0]).is_err(), "a piece counts at its place only");
    browser.types(b"secret\r").await;
    // What was taken is not sent again.
    assert_eq!(opened(1, &input(1).await.input[0]).unwrap(), b"secret\r");

    assert_eq!(stage.writes(&session, &key, 0, b"login: ").await, Ok(false));
    // Sent again, since the answer was lost: shown once.
    assert_eq!(stage.writes(&session, &key, 0, b"login: ").await, Ok(false));
    assert_eq!(stage.writes(&session, &key, 2, b"?").await, Err(StatusCode::BAD_REQUEST));
    let other = Key::random().unwrap();
    assert_eq!(stage.writes(&session, &other, 1, b"?").await, Err(StatusCode::BAD_REQUEST));
    assert_eq!(stage.writes(&session, &key, 1, b"\x1b[1mhi").await, Ok(false));
    assert_eq!(browser.sees().await.unwrap(), b"login: ");
    assert_eq!(browser.sees().await.unwrap(), b"\x1b[1mhi");

    // The machine goes off: what it wrote last is still shown.
    assert_eq!(stage.writes(&session, &key, 2, b"bye").await, Ok(false));
    stage.ask(ConsoleAbout::End { session: session.clone(), off: true }).await.unwrap();
    assert_eq!(browser.sees().await.unwrap(), b"bye");
    assert_eq!(browser.sees().await, Err("off".into()));
    assert_eq!(stage.last("closed").await, Some(ConsoleEnd::Off));
    assert_eq!(stage.writes(&session, &key, 3, b"?").await, Ok(true));
    // Who and when is in the journal, and nothing of what was typed or shown.
    let history = format!("{:?}", stage.server.workspace().history(100));
    assert!(history.contains("ConsoleOpened") && !history.contains("secret") && !history.contains("login"));

    // Closed in the browser, and switched off for all.
    let browser = stage.browse("web", &stage.ticket(&[]).await, Some(&own), "").await.unwrap();
    let (session, _) = stage.offered().await;
    drop(browser);
    assert_eq!(stage.last("closed").await, Some(ConsoleEnd::Left));
    assert!(stage.ask(ConsoleAbout::Input { session, next: 0 }).await.unwrap().over);
    let mut browser = stage.browse("web", &stage.ticket(&[]).await, Some(&own), "").await.unwrap();
    let (session, _) = stage.offered().await;
    let waits = stage.ask(ConsoleAbout::Input { session: session.clone(), next: 0 });
    let off = stage.call("PUT", "/api/v1/consoles", &[], json!({ "on": false }));
    let (waits, off) = tokio::join!(waits, off);
    assert!(waits.unwrap().over && off.0 == StatusCode::NO_CONTENT);
    assert_eq!(browser.sees().await, Err("switched_off".into()));
    let (_, said) = stage.call("POST", uri, &[], Value::Null).await;
    assert!(said["error"].as_str().unwrap().contains("switched off"));
    stage.call("PUT", "/api/v1/consoles", &[], json!({ "on": true })).await;

    // The same for one machine.
    let mut browser = stage.browse("web", &stage.ticket(&[]).await, Some(&own), "").await.unwrap();
    stage.offered().await;
    let other = stage.call("PUT", "/api/v1/vms/db/console", &[], json!({ "on": false })).await;
    assert_eq!(other.0, StatusCode::NO_CONTENT);
    assert_eq!(stage.call("PUT", uri, &[], json!({ "on": false })).await.0, StatusCode::NO_CONTENT);
    assert_eq!(browser.sees().await, Err("switched_off".into()));
    let (_, said) = stage.call("POST", uri, &[], Value::Null).await;
    assert!(said["error"].as_str().unwrap().contains("of this machine is switched off"), "{said}");
    stage.call("PUT", uri, &[], json!({ "on": true })).await;
    let (_, cloud) = stage.call("GET", "/api/v1/cloud", &[], Value::Null).await;
    assert_eq!((&cloud["consoles"][0]["on"], &cloud["consoles"][1]["on"]), (&json!(false), &json!(true)));
    let none = stage.call("PUT", "/api/v1/vms/x/console", &[], json!({ "on": false })).await;
    assert_eq!(none.0, StatusCode::NOT_FOUND);

    // An agent that was restarted does not know its sessions any more.
    let mut browser = stage.browse("web", &stage.ticket(&[]).await, Some(&own), "").await.unwrap();
    let (session, key) = stage.offered().await;
    assert_eq!(stage.writes(&session, &key, 0, b"x").await, Ok(false));
    assert_eq!(browser.sees().await.unwrap(), b"x");
    let (again, closed) = tokio::join!(stage.ask(ConsoleAbout::Wait { known: vec![] }), browser.sees());
    assert!(again.unwrap().open.is_empty());
    assert_eq!(closed, Err("host".into()));
}

#[tokio::test]
async fn a_console_ends_with_the_login_or_the_role() {
    let settings = json!({ "issuer": "http://127.0.0.1:1", "client_id": "uflosc",
        "redirect_uri": "https://cloud.example/auth/callback", "allow_private": true });
    let relying = RelyingParty::new(serde_json::from_value(settings).unwrap()).unwrap();
    let sessions = Arc::new(MemorySessions::new());
    let login = crate::Login::new(relying, sessions.clone());
    let stage = Stage::new(Access::Login(login, None)).await;
    stage.report(Phase::Running, true, true).await;
    let logs_in = async |roles: &[&str]| {
        let principal: Principal = serde_json::from_value(json!({ "subject": "ada", "tenant": null, "roles": roles,
            "name": "Ada", "email": null, "session": null }))
        .unwrap();
        let expires_at = serde_json::from_value(json!("2999-01-01T00:00:00Z")).unwrap();
        sessions.put("s", Login { principal, id_token: String::new(), expires_at }).await.unwrap();
    };
    let cookie = [("cookie", "__Host-kernoid-auth=s"), ("origin", "https://cloud.example")];
    let uri = "/api/v1/vms/web/console";

    // Nobody but an admin.
    for roles in [&["viewer"][..], &["viewer", "operator"], &["console"], &["operator", "console"]] {
        logs_in(roles).await;
        assert_eq!(stage.call("POST", uri, &cookie, Value::Null).await.0, StatusCode::FORBIDDEN, "{roles:?}");
    }
    for switch in ["/api/v1/consoles", uri] {
        let said = stage.call("PUT", switch, &cookie, json!({ "on": false })).await;
        assert_eq!(said.0, StatusCode::FORBIDDEN, "an operator does not switch it");
    }
    let (_, cloud) = stage.call("GET", "/api/v1/cloud", &cookie, Value::Null).await;
    assert_eq!(cloud["me"]["console"], false);
    logs_in(&["admin"]).await;
    let (_, cloud) = stage.call("GET", "/api/v1/cloud", &cookie, Value::Null).await;
    assert_eq!(cloud["me"]["console"], true);

    let sent = "cookie: __Host-kernoid-auth=s\r\n";
    let own = Some("https://cloud.example");
    let here = format!("http://{}", stage.at);
    let ticket = stage.ticket(&cookie).await;
    assert_eq!(stage.browse("web", &ticket, Some(&here), sent).await.err(), Some(403));
    let ticket = stage.ticket(&cookie).await;
    assert_eq!(stage.browse("web", &ticket, own, "").await.err(), Some(401), "a ticket is no login");

    let mut browser = stage.browse("web", &ticket, own, sent).await.unwrap();
    stage.offered().await;
    logs_in(&["operator"]).await;
    assert_eq!(browser.sees().await, Err("no_role".into()));
    assert_eq!(stage.last("closed").await, Some(ConsoleEnd::NoRole));

    logs_in(&["admin"]).await;
    let mut browser = stage.browse("web", &stage.ticket(&cookie).await, own, sent).await.unwrap();
    stage.offered().await;
    sessions.remove("s").await.unwrap();
    assert_eq!(browser.sees().await, Err("logged_out".into()));
}

#[test]
fn an_origin_is_compared_as_browsers_write_it() {
    assert_eq!(origin_of("https://Cloud.Example:443/auth/callback").as_deref(), Some("https://cloud.example"));
    assert_eq!(origin_of("http://127.0.0.1:18110").as_deref(), Some("http://127.0.0.1:18110"));
    assert_eq!(origin_of("http://cloud.example:80?x").as_deref(), Some("http://cloud.example"));
    assert_eq!(origin_of("null"), None);
}
