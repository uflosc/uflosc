// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line signs in at a running management layer: `uflosc` itself on both sides, and a provider that answers like
//! kernoid – refresh tokens count once, and using one twice ends the login.

use std::{
    collections::{HashMap, HashSet},
    path::{Path, PathBuf},
    process::{Child, Command, Output, Stdio},
    sync::{Arc, Mutex},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use aws_lc_rs::{
    rand::SystemRandom,
    rsa::{KeyPair, KeySize},
    signature::{KeyPair as _, RSA_PKCS1_SHA256},
};
use axum::{
    Form, Json, Router,
    extract::State,
    http::StatusCode,
    routing::{get, post},
};
use kernoid_base::base64url;
use serde_json::{Value, json};

const SECRET: &str = "kss1.a-secret-nobody-may-see";

/// What the provider knows, and what it is to do next.
#[derive(Default)]
struct Known {
    /// Roles of the person who signs in.
    roles: Vec<&'static str>,
    /// How often a device was told to wait.
    polls: usize,
    /// Refresh tokens that count.
    good: HashSet<String>,
    used: HashSet<String>,
    refreshed: usize,
    revoked: usize,
    reused: bool,
    made: usize,
}

#[derive(Clone)]
struct Provider {
    issuer: String,
    key: Arc<KeyPair>,
    known: Arc<Mutex<Known>>,
}

impl Provider {
    async fn start() -> Self {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let issuer = format!("http://{}", listener.local_addr().unwrap());
        let key = Arc::new(KeyPair::generate(KeySize::Rsa2048).unwrap());
        let provider = Provider { issuer, key, known: Arc::default() };
        let app = Router::new()
            .route("/.well-known/openid-configuration", get(about))
            .route("/keys", get(keys))
            .route("/device", post(device))
            .route("/token", post(token))
            .route("/revoke", post(revoke))
            .with_state(provider.clone());
        tokio::spawn(async move { axum::serve(listener, app).await.unwrap() });
        provider
    }

    fn sign(&self, subject: &str, client: &str, audience: &Value, roles: &[&str]) -> String {
        let now = SystemTime::now().duration_since(UNIX_EPOCH).unwrap().as_secs();
        let roles: serde_json::Map<_, _> = roles.iter().map(|r| ((*r).to_owned(), json!({ "t": "T" }))).collect();
        let claims = json!({ "iss": self.issuer, "sub": subject, "client_id": client, "aud": audience, "iat": now,
            "exp": now + 300, "urn:kernoid:project:roles": roles });
        let part = |value: &Value| base64url(value.to_string().as_bytes());
        let input = format!("{}.{}", part(&json!({ "alg": "RS256", "kid": "k1", "typ": "at+jwt" })), part(&claims));
        let mut signature = vec![0; self.key.public_modulus_len()];
        self.key.sign(&RSA_PKCS1_SHA256, &SystemRandom::new(), input.as_bytes(), &mut signature).unwrap();
        format!("{input}.{}", base64url(&signature))
    }
}

async fn about(State(at): State<Provider>) -> Json<Value> {
    let i = &at.issuer;
    Json(
        json!({ "issuer": i, "authorization_endpoint": format!("{i}/authorize"), "token_endpoint": format!("{i}/token"),
        "jwks_uri": format!("{i}/keys"), "device_authorization_endpoint": format!("{i}/device"),
        "revocation_endpoint": format!("{i}/revoke") }),
    )
}

async fn keys(State(at): State<Provider>) -> Json<Value> {
    let key = at.key.public_key();
    Json(json!({ "keys": [{ "kty": "RSA", "kid": "k1", "use": "sig", "alg": "RS256",
        "n": base64url(key.modulus().big_endian_without_leading_zero()),
        "e": base64url(key.exponent().big_endian_without_leading_zero()) }] }))
}

type Fields = Form<HashMap<String, String>>;

async fn device(State(at): State<Provider>, Form(form): Fields) -> Json<Value> {
    assert_eq!(form["client_id"], "cli");
    assert_eq!(form["scope"], "openid offline_access urn:kernoid:project:roles");
    at.known.lock().unwrap().polls = 0;
    Json(
        json!({ "device_code": "dc", "user_code": "BCDF-GHJK", "verification_uri": "https://id.example/device\u{1b}[2J",
        "expires_in": 60, "interval": 1 }),
    )
}

async fn token(State(at): State<Provider>, Form(form): Fields) -> (StatusCode, Json<Value>) {
    let no = |error: &str| (StatusCode::BAD_REQUEST, Json(json!({ "error": error })));
    let mut known = at.known.lock().unwrap();
    match form["grant_type"].as_str() {
        "client_credentials" => {
            assert_eq!(form["scope"], "urn:kernoid:project:id:p1");
            if form["client_secret"] != SECRET {
                return no("invalid_client");
            }
            let token = at.sign("robot", "robot", &json!(["p1", "uflosc", "cli"]), &["viewer"]);
            return (StatusCode::OK, Json(json!({ "access_token": token, "expires_in": 3600 })));
        }
        "refresh_token" => {
            let sent = &form["refresh_token"];
            if known.used.contains(sent) {
                known.reused = true;
                known.good.clear();
            }
            if !known.good.remove(sent) {
                return no("invalid_grant");
            }
            known.used.insert(sent.clone());
            known.refreshed += 1;
        }
        _ => {
            assert_eq!(form["device_code"], "dc");
            known.polls += 1;
            if known.polls == 1 {
                return no("authorization_pending");
            }
        }
    }
    known.made += 1;
    let refresh = format!("krt1.{}", known.made);
    known.good.insert(refresh.clone());
    let access = at.sign("ada", "cli", &json!("cli"), &known.roles);
    // So short that every command has to renew it.
    (StatusCode::OK, Json(json!({ "access_token": access, "refresh_token": refresh, "expires_in": 30 })))
}

async fn revoke(State(at): State<Provider>, Form(form): Fields) -> StatusCode {
    let mut known = at.known.lock().unwrap();
    if known.good.remove(&form["token"]) {
        known.revoked += 1;
    }
    StatusCode::OK
}

/// A management layer with that login, and somebody's home.
struct Stage {
    folder: PathBuf,
    server: String,
    running: Child,
}

impl Drop for Stage {
    fn drop(&mut self) {
        let _ = self.running.kill();
        let _ = self.running.wait();
        let _ = std::fs::remove_dir_all(&self.folder);
    }
}

impl Stage {
    async fn start(name: &str, provider: &Provider) -> Self {
        let folder = std::env::temp_dir().join(format!("uflosc-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&folder);
        std::fs::create_dir_all(&folder).unwrap();
        let free = std::net::TcpListener::bind("127.0.0.1:0").unwrap().local_addr().unwrap();
        let server = format!("http://{free}");
        let config = format!(
            "listen = \"{free}\"\ncli_client_id = \"cli\"\n[login]\nissuer = \"{}\"\nclient_id = \"uflosc\"\n\
             redirect_uri = \"{server}/auth/callback\"\nallow_private = true\n",
            provider.issuer
        );
        std::fs::write(folder.join("uflosc.toml"), config).unwrap();
        let mut serve = Command::new(env!("CARGO_BIN_EXE_uflosc"));
        serve.arg("serve").arg("--data").arg(folder.join("cloud")).arg("--config").arg(folder.join("uflosc.toml"));
        let running = serve.stdout(Stdio::null()).stderr(Stdio::null()).spawn().unwrap();
        let stage = Stage { folder, server, running };
        for _ in 0..200 {
            if tokio::net::TcpStream::connect(free).await.is_ok() {
                return stage;
            }
            tokio::time::sleep(Duration::from_millis(50)).await;
        }
        panic!("the management layer does not start");
    }

    fn command(&self, arguments: &[&str], environment: &[(&str, &str)]) -> Command {
        let mut command = Command::new(env!("CARGO_BIN_EXE_uflosc"));
        command.args(arguments).env_clear().env("XDG_STATE_HOME", self.folder.join("state"));
        command.env("UFLOSC_SERVER", &self.server).envs(environment.iter().copied()).stdin(Stdio::null());
        command
    }

    async fn run(&self, arguments: &[&str], environment: &[(&str, &str)]) -> (bool, String) {
        let mut command = self.command(arguments, environment);
        said(&tokio::task::spawn_blocking(move || command.output().unwrap()).await.unwrap())
    }

    fn logins(&self) -> PathBuf {
        self.folder.join("state/uflosc/logins.json")
    }
}

fn said(output: &Output) -> (bool, String) {
    let text = String::from_utf8_lossy(&output.stdout).into_owned() + &String::from_utf8_lossy(&output.stderr);
    (output.status.success(), text)
}

#[cfg(unix)]
fn mode(path: &Path) -> u32 {
    std::os::unix::fs::PermissionsExt::mode(&std::fs::metadata(path).unwrap().permissions()) & 0o777
}

#[tokio::test(flavor = "multi_thread")]
async fn a_person_signs_in_and_out() {
    let provider = Provider::start().await;
    let stage = Stage::start("person", &provider).await;
    let (ok, text) = stage.run(&["describe"], &[]).await;
    assert!(!ok && text.contains(&format!("uflosc login --server {}", stage.server)), "{text}");

    // Somebody without a role here: nothing is kept.
    let (ok, text) = stage.run(&["login"], &[]).await;
    assert!(!ok && text.contains("no role"), "{text}");
    assert!(!stage.logins().exists() && provider.known.lock().unwrap().revoked == 1);

    provider.known.lock().unwrap().roles = vec!["operator"];
    let (ok, text) = stage.run(&["login"], &[]).await;
    assert!(ok && text.contains("BCDF-GHJK") && text.contains("as operator") && !text.contains('\u{1b}'), "{text}");
    #[cfg(unix)]
    assert_eq!((mode(&stage.logins()), mode(stage.logins().parent().unwrap())), (0o600, 0o700));

    let file = stage.folder.join("cloud.toml");
    let file = file.to_str().unwrap();
    std::fs::write(file, "uflosc = 1\n[network.inside]\n").unwrap();
    let (_, preview) = stage.run(&["preview", file, "--json"], &[]).await;
    let code = serde_json::from_str::<Value>(&preview).unwrap()["code"].as_str().unwrap().to_owned();
    let (ok, text) = stage.run(&["apply", file, "--preview", &code], &[]).await;
    assert!(ok, "{text}");

    // Many at once: each refresh token is used once all the same.
    let before = provider.known.lock().unwrap().refreshed;
    let all: Vec<_> = (0..6).map(|_| stage.command(&["describe"], &[])).collect();
    let all: Vec<_> =
        all.into_iter().map(|mut one| tokio::task::spawn_blocking(move || one.output().unwrap())).collect();
    for one in all {
        let (ok, text) = said(&one.await.unwrap());
        assert!(ok && text.contains("[network.inside]"), "{text}");
    }
    {
        let known = provider.known.lock().unwrap();
        assert_eq!((known.refreshed - before, known.reused), (6, false));
    }

    // Signing in again ends the login before.
    assert!(stage.run(&["login"], &[]).await.0);
    assert_eq!(provider.known.lock().unwrap().good.len(), 1);
    let (ok, text) = stage.run(&["logout"], &[]).await;
    assert!(ok && provider.known.lock().unwrap().good.is_empty(), "{text}");
    assert!(!std::fs::read_to_string(stage.logins()).unwrap().contains("krt1."));
    assert!(stage.run(&["describe"], &[]).await.1.contains("needs a login"));

    // The provider ended it.
    assert!(stage.run(&["login"], &[]).await.0);
    provider.known.lock().unwrap().good.clear();
    let (ok, text) = stage.run(&["describe"], &[]).await;
    assert!(!ok && text.contains("has ended"), "{text}");
    assert!(stage.run(&["logout"], &[]).await.1.contains("Nobody is signed in"));
}

#[tokio::test(flavor = "multi_thread")]
async fn a_service_account_needs_no_login() {
    let provider = Provider::start().await;
    let stage = Stage::start("service", &provider).await;
    let secret = stage.folder.join("secret");
    std::fs::write(&secret, format!("{SECRET}\n")).unwrap();
    let who =
        [("UFLOSC_ISSUER", provider.issuer.as_str()), ("UFLOSC_PROJECT", "p1"), ("UFLOSC_SERVICE_ACCOUNT", "robot")];
    let with = |name: &'static str, value: &str| -> Vec<(String, String)> {
        let mut all: Vec<_> = who.iter().map(|(name, value)| ((*name).to_owned(), (*value).to_owned())).collect();
        all.push((name.to_owned(), value.to_owned()));
        all
    };
    let run = async |arguments: &[&str], environment: Vec<(String, String)>| {
        let environment: Vec<_> = environment.iter().map(|(name, value)| (name.as_str(), value.as_str())).collect();
        let (ok, text) = stage.run(arguments, &environment).await;
        assert!(!text.contains(SECRET), "{text}");
        (ok, text)
    };
    let file = stage.folder.join("cloud.toml");
    let file = file.to_str().unwrap();
    std::fs::write(file, "uflosc = 1\n[network.inside]\n").unwrap();

    assert!(run(&["describe"], with("UFLOSC_SERVICE_SECRET", SECRET)).await.0);
    assert!(run(&["describe"], with("UFLOSC_SERVICE_SECRET_FILE", secret.to_str().unwrap())).await.0);
    let (_, preview) = run(&["preview", file, "--json"], with("UFLOSC_SERVICE_SECRET", SECRET)).await;
    let code = serde_json::from_str::<Value>(&preview).unwrap()["code"].as_str().unwrap().to_owned();
    let (ok, text) = run(&["apply", file, "--preview", &code], with("UFLOSC_SERVICE_SECRET", SECRET)).await;
    assert!(!ok && text.contains("403"), "a viewer applies nothing: {text}");
    let (ok, text) = run(&["describe"], with("UFLOSC_SERVICE_SECRET", "wrong")).await;
    assert!(!ok && text.contains("invalid_client"), "{text}");
    // CI sets a secret it does not have to nothing.
    let (ok, text) = run(&["describe"], with("UFLOSC_SERVICE_SECRET", "")).await;
    assert!(!ok && text.contains("needs UFLOSC_SERVICE_SECRET"), "{text}");
    assert!(!stage.logins().exists());
    // Never to where others listen.
    let mut elsewhere = with("UFLOSC_SERVICE_SECRET", SECRET);
    elsewhere.push(("UFLOSC_SERVER".into(), "http://cloud.example.org".into()));
    assert!(run(&["describe"], elsewhere).await.1.contains("no TLS"));
}
