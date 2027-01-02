// SPDX-License-Identifier: AGPL-3.0-or-later
//! The agent on a host between a real server of the management layer and a stand-in for omaflake's service that speaks
//! its protocol and keeps its machines in memory.

use std::{
    io::{BufRead, BufReader, Write},
    os::unix::net::{UnixListener, UnixStream},
    path::PathBuf,
    sync::{Arc, Mutex},
    time::Duration,
};

use kernoid_http::Method;
use serde_json::{Value, json};
use uflosc_api::{Access, Server, agents, router};
use uflosc_core::{Arch, Change, Driver, HostSystem, System, Vm};
use uflosc_host::{Agent, Host, omaflake::Omaflake};
use uflosc_service::{Actor, Workspace, new_id};

struct Folder(PathBuf);

impl Folder {
    fn new() -> Self {
        // Short: the path of a socket may have about a hundred characters only.
        let folder = std::path::Path::new("/tmp").join(format!("uflosc-{}", new_id()));
        std::fs::create_dir_all(&folder).unwrap();
        Folder(folder)
    }
}

impl Drop for Folder {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

/// The stand-in: its machines, and every call that changes something.
#[derive(Default)]
struct Fake {
    vms: Vec<Value>,
    calls: Vec<(String, Value)>,
    built: bool,
    /// Its build goes on until this is taken away.
    slow: bool,
}

impl Fake {
    fn vm(&mut self, params: &Value) -> Result<&mut Value, String> {
        let found = self.vms.iter_mut().find(|vm| vm["name"] == params["name"]);
        found.ok_or_else(|| format!("no virtual machine {}", params["name"]))
    }

    fn answer(&mut self, method: &str, params: &Value) -> Result<Value, String> {
        if !matches!(method, "initialize" | "vms.list" | "recipes.list" | "jobs.list") {
            self.calls.push((method.into(), params.clone()));
        }
        let recipe = |name: &str, kind: &str, here: bool, image: Value| json!({ "id": format!("{name}@one"), "base": name, "kind": kind, "runsHere": here, "image": image, "user": "ada" });
        let image = if self.built { json!("image-1") } else { Value::Null };
        Ok(match method {
            "initialize" => json!({ "apiVersion": 1, "omafVersion": "0.9.7" }),
            "vms.list" => json!({ "vms": self.vms, "unreadable": [] }),
            "recipes.list" => json!({ "recipes": [recipe("test.nixos.small", "nixos", true, image),
                recipe("test.macos.other", "macos", false, Value::Null)] }),
            "images.build" => json!({ "id": "j1", "state": "queued" }),
            "jobs.list" if self.slow => json!([{ "id": "j1", "state": "running", "logLines": 7,
                "lastOutput": "2026-12-23T10:00:00Z", "lastLine": "building 'small.drv'",
                "progress": { "step": 2, "total": 4, "title": "Building packages", "done": 3, "of": 12, "fraction": 0.3125 } }]),
            "jobs.list" => {
                self.built = true;
                json!([{ "id": "j1", "state": "finished", "result": { "image": "image-1", "removed": [] } }])
            }
            "vms.create" => {
                if self.vms.iter().any(|vm| vm["name"] == params["name"]) {
                    return Err("exists".into());
                }
                let name = params["name"].as_str().unwrap();
                let id = format!("vm:{name}:words-{}", self.calls.len());
                self.vms.push(json!({ "name": name, "omaflakeId": id, "status": "stopped" }));
                self.vms.last().unwrap().clone()
            }
            "vms.set" => json!({ "vm": self.vm(params)?, "takesEffectAtNextStart": true }),
            "vms.start" | "vms.stop" => {
                let vm = self.vm(params)?;
                vm["status"] = json!(if method == "vms.start" { "running" } else { "stopped" });
                vm.clone()
            }
            _ => return Err(format!("unknown method {method}")),
        })
    }
}

fn serve(stream: UnixStream, fake: &Mutex<Fake>) {
    let mut writer = stream.try_clone().unwrap();
    for line in BufReader::new(stream).lines() {
        let Ok(line) = line else { return };
        let request: Value = serde_json::from_str(&line).unwrap();
        let answer = fake.lock().unwrap().answer(request["method"].as_str().unwrap(), &request["params"]);
        let answer = match answer {
            Ok(result) => json!({ "jsonrpc": "2.0", "id": request["id"], "result": result }),
            Err(message) => {
                json!({ "jsonrpc": "2.0", "id": request["id"], "error": { "code": -32000, "message": message } })
            }
        };
        // An event in between is not an answer.
        let event = json!({ "jsonrpc": "2.0", "method": "vms.changed", "params": {} });
        if writer.write_all(format!("{event}\n{answer}\n").as_bytes()).is_err() {
            return;
        }
    }
}

struct Stage {
    folder: Folder,
    fake: Arc<Mutex<Fake>>,
    url: String,
    host: String,
    vm: String,
    agent: Agent,
}

/// A cloud with a host whose agent has joined, and the machine `web` placed there; and omaflake with a machine of
/// somebody else.
async fn stage() -> Stage {
    let folder = Folder::new();
    let fake = Arc::new(Mutex::new(Fake::default()));
    let private = json!({ "name": "private", "omaflakeId": "vm:private:not-yours", "status": "running" });
    fake.lock().unwrap().vms.push(private);
    let socket = folder.0.join("omaf.sock");
    let listener = UnixListener::bind(&socket).unwrap();
    let shared = fake.clone();
    std::thread::spawn(move || {
        for stream in listener.incoming() {
            let (stream, shared) = (stream.unwrap(), shared.clone());
            std::thread::spawn(move || serve(stream, &shared));
        }
    });

    let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
    let url = format!("http://{}", listener.local_addr().unwrap());
    let (mut workspace, me) = (Workspace::new(), Actor::local());
    let host = uflosc_core::Host {
        id: new_id(),
        name: "mini".into(),
        system: HostSystem::Linux,
        arch: Arch::X86_64,
        driver: Driver::Omaflake,
        link: None,
        ipv6: None,
        zones: vec![],
        name_servers: Default::default(),
        changing: None,
    };
    let host_id = host.id.clone();
    workspace.change(&me, Change::HostSet { host }).unwrap();
    let vm = Vm {
        id: new_id(),
        name: "web".into(),
        system: System::Nixos,
        arch: Arch::X86_64,
        cpus: 2,
        memory_mib: 2048,
        disk_gib: 20,
        host: Some(host_id.clone()),
        interfaces: vec![],
        ssh_keys: vec![],
        recipe: Some("test.nixos.small".into()),
        power: None,
        ways: vec![],
        ports: vec![],
        leaves_through: None,
    };
    let vm = workspace.set_vm(&me, vm, &[]).unwrap().id;
    let (invite, _) = workspace.invite_host(&me, &url, &host_id, 1).unwrap();
    let server = Server::new(workspace, Access::Local, None);
    let app = agents(server.clone()).fallback_service(router(server));
    tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });

    // An agent in a machine cannot use it.
    let error = uflosc_agent::Agent::join(None, &invite.encode(), true).await.unwrap_err();
    assert!(error.to_string().contains("for a host"), "{error}");
    let joined = Host::join(None, &invite.encode(), &no_link()).await.unwrap();
    joined.save(&folder.0).unwrap();
    assert_eq!(Host::load(&folder.0).unwrap().unwrap(), joined);
    let agent = Agent::new(joined, &folder.0, Omaflake { socket: Some(socket) }).unwrap();
    Stage { folder, fake, url, host: host_id, vm, agent }
}

impl Stage {
    async fn ask(&self, method: Method, path: &str, body: Value) -> (u16, Value) {
        let request =
            kernoid_http::Client::builder().build().unwrap().request(method, format!("{}/api/v1{path}", self.url));
        let request = request.header("kernoid-csrf", "1").header("content-type", "application/json");
        let answer = request.body(body.to_string()).send().await.unwrap();
        let status = answer.status().as_u16();
        (status, serde_json::from_slice(&answer.bytes(1 << 24).await.unwrap()).unwrap_or(Value::Null))
    }

    async fn power(&self, on: bool) -> u16 {
        self.ask(Method::PUT, &format!("/vms/{}/power", self.vm), json!({ "on": on })).await.0
    }

    /// Two rounds, with the work in between done: what was asked is taken up, and its end is reported.
    async fn settle(&mut self) -> Value {
        self.agent.round().await.unwrap();
        for _ in 0..500 {
            if !self.agent.busy() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(10)).await;
        }
        assert!(!self.agent.busy());
        tokio::time::sleep(Duration::from_millis(5)).await;
        self.agent.round().await.unwrap();
        self.ask(Method::GET, "/cloud", Value::Null).await.1["host_agents"][0].clone()
    }

    fn calls(&self) -> Vec<String> {
        std::mem::take(&mut self.fake.lock().unwrap().calls).into_iter().map(|(method, _)| method).collect()
    }

    fn private_is_untouched(&self) {
        let fake = self.fake.lock().unwrap();
        assert_eq!(fake.vms.iter().find(|vm| vm["name"] == "private").unwrap()["status"], "running");
    }
}

#[tokio::test]
async fn a_planned_machine_is_made_started_and_stopped() {
    let mut stage = stage().await;
    // A plan alone makes nothing, and other machines are not told of.
    let view = stage.settle().await;
    assert_eq!((&view["online"], &view["machines"]), (&json!(true), &json!([])));
    assert_eq!(view["facts"]["driver"], "omaflake 0.9.7");
    assert_eq!(view["facts"]["recipes"], json!([{ "id": "test.nixos.small", "system": "nixos", "built": false }]));
    assert!(stage.calls().is_empty());

    assert_eq!(stage.power(true).await, 200);
    let view = stage.settle().await;
    assert_eq!((&view["machines"][0]["phase"], &view["machines"][0]["problem"]), (&json!("running"), &Value::Null));
    let settings =
        stage.fake.lock().unwrap().calls.iter().find(|(method, _)| method == "vms.create").unwrap().1.clone();
    assert_eq!((&settings["settings"]["memoryGB"], &settings["settings"]["share"]), (&json!(2), &json!(false)));
    assert_eq!(stage.calls(), ["images.build", "vms.create", "vms.start"]);

    // Made there, it stays there.
    let moved = json!({ "name": "web", "system": "nixos", "arch": "x86_64", "cpus": 2, "memory_mib": 2048,
        "disk_gib": 20, "recipe": "test.nixos.small" });
    let uri = format!("/vms/{}", stage.vm);
    assert_eq!(stage.ask(Method::PUT, &uri, moved).await.0, 409);

    // Switched off by hand: that is shown, and not undone.
    stage.fake.lock().unwrap().vms[1]["status"] = json!("stopped");
    assert_eq!(stage.settle().await["machines"][0]["phase"], "stopped");
    assert!(stage.calls().is_empty());
    assert_eq!(stage.power(true).await, 200);
    assert_eq!(stage.settle().await["machines"][0]["phase"], "running");
    assert_eq!(stage.calls(), ["vms.set", "vms.start"]);

    assert_eq!(stage.power(false).await, 200);
    assert_eq!(stage.settle().await["machines"][0]["phase"], "stopped");
    assert_eq!(stage.calls(), ["vms.stop"]);
    stage.private_is_untouched();
}

#[tokio::test]
async fn an_answer_of_the_cloud_is_noted_and_only_that() {
    let mut stage = stage().await;
    let heard = stage.folder.0.join("heard");
    stage.agent.round().await.unwrap();
    assert!(!heard.exists(), "nobody asked for it");
    stage.agent.note_answers(&stage.folder.0);
    stage.agent.round().await.unwrap();
    assert!(std::fs::read_to_string(&heard).unwrap().parse::<u64>().unwrap() > 0);

    // The cloud does not know the host any more, so it does not answer it.
    std::fs::remove_file(&heard).unwrap();
    assert_eq!(stage.ask(Method::DELETE, &format!("/hosts/{}/agent", stage.host), Value::Null).await.0, 204);
    stage.agent.round().await.unwrap_err();
    assert!(!heard.exists());
}

#[tokio::test]
async fn a_build_that_goes_quiet_is_seen() {
    let mut stage = stage().await;
    stage.fake.lock().unwrap().slow = true;
    stage.power(true).await;
    stage.agent.round().await.unwrap();
    let mut machine = Value::Null;
    for _ in 0..100 {
        tokio::time::sleep(Duration::from_millis(100)).await;
        stage.agent.round().await.unwrap();
        machine = stage.ask(Method::GET, "/cloud", Value::Null).await.1["host_agents"][0]["machines"][0].clone();
        if machine["build"]["quiet_s"].as_u64() >= Some(2) {
            break;
        }
    }
    assert_eq!(machine["phase"], "working");
    assert_eq!(machine["doing"], "building the image 31 %: Building packages");
    let build = &machine["build"];
    assert!(build["quiet_s"].as_u64() >= Some(2), "{build}");
    assert_eq!((&build["packages_done"], &build["packages"]), (&json!(3), &json!(12)));
    assert_eq!(build["last_line"], "building 'small.drv'");

    // It ends: nothing of the build stays.
    stage.fake.lock().unwrap().slow = false;
    let machine = stage.settle().await["machines"][0].clone();
    assert_eq!((&machine["phase"], &machine["build"]), (&json!("running"), &Value::Null));
}

#[tokio::test]
async fn a_machine_out_of_the_plan_is_stopped_and_kept() {
    let mut stage = stage().await;
    stage.power(true).await;
    stage.settle().await;
    stage.calls();
    let uri = format!("/vms/{}", stage.vm);
    assert_eq!(stage.ask(Method::DELETE, &uri, Value::Null).await.0, 204);
    assert_eq!(stage.settle().await["machines"][0]["phase"], "stopped");
    stage.settle().await;
    assert_eq!(stage.calls(), ["vms.stop"], "stopped once, never removed");
    assert_eq!(stage.fake.lock().unwrap().vms.len(), 2);
    stage.private_is_untouched();
    // Put out, the agent is not heard any more.
    let uri = format!("/hosts/{}/agent", stage.host);
    assert_eq!(stage.ask(Method::DELETE, &uri, Value::Null).await.0, 204);
    assert!(stage.agent.round().await.is_err());
}

#[tokio::test]
async fn a_machine_of_the_same_name_is_not_taken_over() {
    let mut stage = stage().await;
    let other = json!({ "name": "web", "omaflakeId": "vm:web:not-yours", "status": "stopped" });
    stage.fake.lock().unwrap().vms.push(other.clone());
    stage.power(true).await;
    let view = stage.settle().await;
    assert_eq!(view["machines"][0]["phase"], "missing");
    assert!(view["machines"][0]["problem"].as_str().unwrap().contains("did not make"));
    assert!(stage.calls().is_empty());

    // Made after the other one is gone; then replaced behind the agent's back by one of the same name.
    stage.fake.lock().unwrap().vms.pop();
    stage.power(true).await;
    assert_eq!(stage.settle().await["machines"][0]["phase"], "running");
    stage.calls();
    stage.fake.lock().unwrap().vms[1] = other;
    stage.power(true).await;
    let view = stage.settle().await;
    assert!(view["machines"][0]["problem"].as_str().unwrap().contains("somebody removed it"));
    assert!(stage.calls().is_empty());
    assert!(stage.folder.0.join("machines.json").exists());
}

#[tokio::test]
async fn a_wish_waits_while_omaflake_is_away() {
    let mut stage = stage().await;
    let socket = stage.folder.0.join("omaf.sock");
    let away = stage.folder.0.join("away.sock");
    std::fs::rename(&socket, &away).unwrap();
    stage.power(true).await;
    let view = stage.settle().await;
    assert!(view["facts"]["problem"].is_string() && view["facts"]["driver"].is_null());
    std::fs::rename(&away, &socket).unwrap();
    assert_eq!(stage.settle().await["machines"][0]["phase"], "running");
}

/// For joins that need no link.
fn no_link() -> uflosc_host::link::Gateway {
    let nowhere = std::path::PathBuf::from("/nonexistent");
    let link = uflosc_host::link::Link { orders: nowhere.clone(), secrets: nowhere.clone(), keys: nowhere };
    uflosc_host::link::Gateway { link, units: std::sync::Arc::new(uflosc_host::units::Systemd) }
}

#[tokio::test]
async fn a_text_becomes_a_running_machine() {
    let mut stage = stage().await;
    stage.settle().await;
    let (_, mut text) = stage.ask(Method::GET, "/description", Value::Null).await;
    text["vm"]["web"]["running"] = json!(true);
    let mut db = text["vm"]["web"].clone();
    db["cpus"] = json!(4);
    text["vm"]["db"] = db;
    let (_, preview) = stage.ask(Method::POST, "/description/preview", text.clone()).await;
    let apply = format!("/description/apply?preview={}", preview["code"].as_str().unwrap());
    assert_eq!(stage.ask(Method::POST, &apply, text.clone()).await.0, 204);
    let (_, now) = stage.ask(Method::POST, "/description/preview", text.clone()).await;
    assert_eq!((&now["changes"], now["pending"].as_array().unwrap().len()), (&json!([]), 2), "{now}");

    let view = stage.settle().await;
    let phases: Vec<_> = view["machines"].as_array().unwrap().iter().map(|machine| &machine["phase"]).collect();
    assert_eq!(phases, ["running", "running"]);
    let (_, now) = stage.ask(Method::POST, "/description/preview", text.clone()).await;
    assert_eq!((&now["pending"], &now["apart"]), (&json!([]), &json!([])));

    // Made is made: what it is made of stays, and so does its data when it goes from the text.
    let mut other = text.clone();
    other["vm"]["db"]["recipe"] = json!("test.nixos.large");
    assert_eq!(stage.ask(Method::POST, "/description/preview", other).await.0, 422);
    text["vm"].as_object_mut().unwrap().remove("db");
    let (_, preview) = stage.ask(Method::POST, "/description/preview", text.clone()).await;
    let apply = format!("/description/apply?preview={}&remove=db", preview["code"].as_str().unwrap());
    assert_eq!(stage.ask(Method::POST, &apply, text).await.0, 204);
    stage.settle().await;
    let status =
        |name: &str| stage.fake.lock().unwrap().vms.iter().find(|vm| vm["name"] == name).unwrap()["status"].clone();
    assert_eq!((status("web"), status("db")), (json!("running"), json!("stopped")));
    stage.private_is_untouched();
}
