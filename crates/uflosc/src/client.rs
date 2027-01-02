// SPDX-License-Identifier: AGPL-3.0-or-later
//! The command line as a client of the API, and how it signs in at a management layer with a login.
//!
//! People sign in once with `uflosc login`, as a device (RFC 8628): a short code, entered in a browser anywhere. The login
//! is kept in a file only its user can read, one for each management layer. Programs, such as CI, are service accounts of
//! kernoid (the client credentials grant); who they are stands in the environment, and nothing of it is kept.

use std::{
    collections::BTreeMap,
    fs::File,
    path::{Path, PathBuf},
    time::{Duration, SystemTime, UNIX_EPOCH},
};

use kernoid_runtime::{
    bail,
    error::{Context, Error, Result},
    format_err,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

use kernoid_http::{Method, Response, Url};
use uflosc_api::LoginView;

const JSON: &str = "application/json";
/// What a person's login asks for; the provider leaves out what the application may not have.
const SCOPES: &str = "openid offline_access urn:kernoid:project:roles";
/// Kernoid's scope for a service account's token, followed by the project.
const PROJECT_SCOPE: &str = "urn:kernoid:project:id:";
/// The most an answer may be: far more than the largest cloud needs.
const ANSWER_MAX: usize = 256 * 1024 * 1024;
/// A token that ends within these seconds is not used any more.
const MARGIN: u64 = 60;

/// A management layer, and the token to ask it with.
pub struct Client {
    http: kernoid_http::Client,
    server: String,
    who: Who,
    token: Option<Token>,
}

/// Where the token comes from.
enum Who {
    /// A program, from the environment.
    Account(ServiceAccount),
    /// Somebody who signed in before – or nobody.
    Kept,
    /// Somebody who signs in just now.
    New(Token),
}

/// An access token and when it ends, in seconds since 1970.
#[derive(Clone, Serialize, Deserialize)]
struct Token {
    access_token: String,
    until: u64,
}

impl Token {
    fn lasts(&self) -> bool {
        self.until > now() + MARGIN
    }
}

/// Software that acts on its own, from the environment.
struct ServiceAccount {
    issuer: String,
    project: String,
    id: String,
    secret: String,
}

/// A person's login at one management layer.
#[derive(Clone, Serialize, Deserialize)]
struct Saved {
    client_id: String,
    token_endpoint: String,
    revocation_endpoint: Option<String>,
    refresh_token: Option<String>,
    #[serde(flatten)]
    token: Token,
}

/// What a provider says about itself.
#[derive(Deserialize)]
struct Provider {
    issuer: String,
    token_endpoint: String,
    device_authorization_endpoint: Option<String>,
    revocation_endpoint: Option<String>,
}

#[derive(Deserialize)]
struct Device {
    device_code: String,
    user_code: String,
    verification_uri: String,
    verification_uri_complete: Option<String>,
    expires_in: u64,
    interval: Option<u64>,
}

#[derive(Deserialize)]
struct Tokens {
    access_token: String,
    expires_in: Option<u64>,
    refresh_token: Option<String>,
}

impl Tokens {
    fn token(&self) -> Token {
        Token { access_token: self.access_token.clone(), until: now() + self.expires_in.unwrap_or(300) }
    }
}

/// An answer of the provider that is an error of OAuth (RFC 6749, 5.2), or none at all.
#[derive(Debug)]
enum Refusal {
    Said { error: String, description: Option<String> },
    Silent(Error),
}

impl Refusal {
    fn is(&self, code: &str) -> bool {
        matches!(self, Refusal::Said { error, .. } if error == code)
    }
}

impl From<Refusal> for Error {
    fn from(refusal: Refusal) -> Self {
        match refusal {
            Refusal::Said { error, description } => {
                let said = description.map(|text| format!(" – {text}")).unwrap_or_default();
                format_err!("the provider refused: {}", harmless(&format!("{error}{said}")))
            }
            Refusal::Silent(error) => error,
        }
    }
}

fn now() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map_or(0, |since| since.as_secs())
}

/// A text of somebody else for a terminal: without what would steer it.
pub fn harmless(text: &str) -> String {
    text.chars().filter(|c| *c == '\n' || !c.is_control()).collect()
}

fn http() -> kernoid_http::Result<kernoid_http::Client> {
    // Follows no redirect: what it sends is for the address it was given.
    kernoid_http::Client::builder()
        .timeout(Duration::from_secs(20))
        .user_agent(concat!("uflosc/", env!("CARGO_PKG_VERSION")))
        .build()
}

/// The text of an answer. Something else than uflosc may have answered, in any encoding.
async fn text(answer: Response) -> kernoid_http::Result<String> {
    Ok(String::from_utf8_lossy(&answer.bytes(ANSWER_MAX).await?).into_owned())
}

/// A variable of the environment that says something: CI sets those it has no value for to nothing.
fn variable(name: &str) -> Option<String> {
    std::env::var(name).ok().map(|value| value.trim().to_owned()).filter(|value| !value.is_empty())
}

/// Whether secrets may go to this address: with TLS, or on this computer.
fn is_private(url: &str) -> bool {
    let Ok(url) = Url::parse(url) else { return false };
    let host = url.host_str().unwrap_or_default().trim_matches(['[', ']']);
    let here = host == "localhost" || host.parse::<std::net::IpAddr>().is_ok_and(|address| address.is_loopback());
    url.scheme() == "https" || (url.scheme() == "http" && here)
}

fn private(url: &str) -> Result<()> {
    if is_private(url) || variable("UFLOSC_ALLOW_HTTP").is_some_and(|value| value == "1") {
        return Ok(());
    }
    let url = harmless(url);
    bail!("{url} has no TLS, so no login goes there (UFLOSC_ALLOW_HTTP=1 allows it, in a network of your own)")
}

impl ServiceAccount {
    /// The one in the environment, if there is one: all of it, or it is a mistake.
    fn from_environment() -> Result<Option<Self>> {
        let secret = match (variable("UFLOSC_SERVICE_SECRET"), variable("UFLOSC_SERVICE_SECRET_FILE")) {
            (Some(_), Some(_)) => bail!("UFLOSC_SERVICE_SECRET or UFLOSC_SERVICE_SECRET_FILE, not both"),
            (secret, None) => secret,
            (None, Some(file)) => {
                let text = std::fs::read_to_string(&file).with_context(|| format!("cannot read {file}"))?;
                Some(text.trim().to_owned()).filter(|secret| !secret.is_empty())
            }
        };
        let (issuer, project) = (variable("UFLOSC_ISSUER"), variable("UFLOSC_PROJECT"));
        let id = variable("UFLOSC_SERVICE_ACCOUNT");
        if [&issuer, &project, &id, &secret].into_iter().all(Option::is_none) {
            return Ok(None);
        }
        let missing = |name: &str| format!("a service account needs {name}, too");
        Ok(Some(ServiceAccount {
            issuer: issuer.with_context(|| missing("UFLOSC_ISSUER"))?,
            project: project.with_context(|| missing("UFLOSC_PROJECT"))?,
            id: id.with_context(|| missing("UFLOSC_SERVICE_ACCOUNT"))?,
            secret: secret.with_context(|| missing("UFLOSC_SERVICE_SECRET"))?,
        }))
    }

    async fn token(&self, http: &kernoid_http::Client) -> Result<Token> {
        let provider = Provider::of(http, &self.issuer).await?;
        let scope = format!("{PROJECT_SCOPE}{}", self.project);
        let form = [
            ("grant_type", "client_credentials"),
            ("client_id", &self.id),
            ("client_secret", &self.secret),
            ("scope", &scope),
        ];
        let tokens: Tokens = post(http, &provider.token_endpoint, &form).await?;
        Ok(tokens.token())
    }
}

impl Provider {
    /// Asks a provider for its addresses. It has to call itself what it was called.
    async fn of(http: &kernoid_http::Client, issuer: &str) -> Result<Self> {
        private(issuer)?;
        let issuer = issuer.trim_end_matches('/');
        let url = format!("{issuer}/.well-known/openid-configuration");
        let answer = http.get(url).header("accept", JSON).send().await;
        let answer = answer.with_context(|| format!("no answer from the provider {}", harmless(issuer)))?;
        let text = text(answer).await?;
        let provider: Provider = serde_json::from_str(&text)
            .ok()
            .filter(|provider: &Provider| provider.issuer.trim_end_matches('/') == issuer)
            .with_context(|| format!("{} is not a provider of OpenID Connect", harmless(issuer)))?;
        private(&provider.token_endpoint)?;
        for endpoint in [&provider.device_authorization_endpoint, &provider.revocation_endpoint].into_iter().flatten() {
            private(endpoint)?;
        }
        Ok(provider)
    }
}

/// Sends a form to the provider and reads its answer.
async fn form(http: &kernoid_http::Client, url: &str, fields: &[(&str, &str)]) -> Result<String, Refusal> {
    let silent =
        |error: kernoid_http::Error| Refusal::Silent(Error::from(error).context("no answer from the provider"));
    let answer = http.post(url).form(fields).header("accept", JSON).send().await.map_err(silent)?;
    let status = answer.status();
    let text = text(answer).await.map_err(silent)?;
    if status.is_success() {
        return Ok(text);
    }
    #[derive(Deserialize)]
    struct Said {
        error: String,
        error_description: Option<String>,
    }
    Err(match serde_json::from_str::<Said>(&text) {
        Ok(Said { error, error_description: description }) => Refusal::Said { error, description },
        Err(_) => Refusal::Silent(format_err!("the provider answered {}", status.as_u16())),
    })
}

async fn post<T: DeserializeOwned>(
    http: &kernoid_http::Client,
    url: &str,
    fields: &[(&str, &str)],
) -> Result<T, Refusal> {
    let text = form(http, url, fields).await?;
    // What it said may be a token, so the error does not repeat it.
    serde_json::from_str(&text).map_err(|_| Refusal::Silent(format_err!("the provider's answer makes no sense")))
}

/// The logins kept on this computer. While it is open, no other command changes them: a refresh token counts once, and
/// using one twice ends the login.
struct Logins {
    file: PathBuf,
    all: BTreeMap<String, Saved>,
    _lock: File,
}

impl Logins {
    fn folder() -> Result<PathBuf> {
        let state = std::env::var_os("XDG_STATE_HOME").filter(|path| !path.is_empty()).map(PathBuf::from);
        let home = || Some(PathBuf::from(std::env::var_os("HOME")?).join(".local/state"));
        Ok(state.or_else(home).context("no home folder to keep the login in")?.join("uflosc"))
    }

    /// Whether any were ever kept, so that nothing is made for who needs no login.
    fn exist() -> bool {
        Self::folder().is_ok_and(|folder| folder.join("logins.json").exists())
    }

    fn open() -> Result<Self> {
        Self::open_in(&Self::folder()?)
    }

    fn open_in(folder: &Path) -> Result<Self> {
        let failed = || format!("cannot keep logins in {}", folder.display());
        let mut builder = std::fs::DirBuilder::new();
        builder.recursive(true);
        #[cfg(unix)]
        std::os::unix::fs::DirBuilderExt::mode(&mut builder, 0o700);
        builder.create(folder).with_context(failed)?;
        let lock = File::options().create(true).append(true).open(folder.join("logins.lock")).with_context(failed)?;
        lock.lock().with_context(failed)?;
        let file = folder.join("logins.json");
        let all = match std::fs::read_to_string(&file) {
            Ok(text) => serde_json::from_str(&text)
                .map_err(|_| format_err!("{} holds no logins; remove it and sign in again", file.display()))?,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => BTreeMap::new(),
            Err(error) => return Err(error).with_context(|| format!("cannot read {}", file.display())),
        };
        Ok(Logins { file, all, _lock: lock })
    }

    fn write(&self) -> Result<()> {
        crate::write_private(&self.file, &serde_json::to_string_pretty(&self.all)?)
    }
}

/// The token of the login kept for this server, renewed if it has to be.
async fn kept(http: &kernoid_http::Client, server: &str) -> Result<Option<Token>> {
    if !Logins::exist() {
        return Ok(None);
    }
    let mut logins = Logins::open()?;
    let Some(saved) = logins.all.get(server).cloned() else { return Ok(None) };
    if saved.token.lasts() {
        return Ok(Some(saved.token));
    }
    let answer = match &saved.refresh_token {
        None => Err(Refusal::Said { error: "invalid_grant".into(), description: None }),
        Some(refresh) => {
            let fields = [("grant_type", "refresh_token"), ("refresh_token", refresh), ("client_id", &saved.client_id)];
            post::<Tokens>(http, &saved.token_endpoint, &fields).await
        }
    };
    let ended = answer.as_ref().is_err_and(|refusal| refusal.is("invalid_grant"));
    if ended {
        logins.all.remove(server);
        logins.write()?;
        bail!("the login at {server} has ended – sign in again: uflosc login --server {server}");
    }
    let tokens = answer?;
    let token = tokens.token();
    let saved = Saved { refresh_token: tokens.refresh_token.or(saved.refresh_token), token: token.clone(), ..saved };
    logins.all.insert(server.to_owned(), saved);
    logins.write()?;
    Ok(Some(token))
}

/// A server as people write it, in the one way it is kept.
fn address(server: &str) -> Result<String> {
    let url = Url::parse(server).ok().filter(|url| matches!(url.scheme(), "http" | "https") && url.has_host());
    let url = url.filter(|url| url.query().is_none() && url.fragment().is_none() && url.username().is_empty());
    let url = url.with_context(|| format!("{server} is not an address such as https://cloud.example.org"))?;
    Ok(url.as_str().trim_end_matches('/').to_owned())
}

impl Client {
    pub fn new(server: &str) -> Result<Self> {
        let who = ServiceAccount::from_environment()?.map_or(Who::Kept, Who::Account);
        Ok(Client { http: http()?, server: address(server)?, who, token: None })
    }

    /// The token to ask with, if somebody signed in.
    async fn token(&mut self) -> Result<Option<&Token>> {
        if !self.token.as_ref().is_some_and(Token::lasts) {
            self.token = match &self.who {
                Who::Account(account) => {
                    private(&self.server)?;
                    Some(account.token(&self.http).await.context("the service account gets no token")?)
                }
                Who::Kept => kept(&self.http, &self.server).await?,
                Who::New(token) => Some(token.clone()),
            };
        }
        Ok(self.token.as_ref())
    }

    /// Asks the management layer and gives back its answer, which has to be of the type `accept`.
    pub async fn ask(&mut self, path: &str, accept: &str, toml: Option<&str>) -> Result<String> {
        let method = if toml.is_some() { Method::POST } else { Method::GET };
        self.send(method, path, accept, toml.map(|text| (uflosc_api::TOML, text.to_owned())), None).await
    }

    /// The same with any method and body; `meant`: only if what is changed is still this version.
    pub async fn send(
        &mut self,
        method: Method,
        path: &str,
        accept: &str,
        body: Option<(&str, String)>,
        meant: Option<&str>,
    ) -> Result<String> {
        let changes = method != Method::GET;
        let mut request = self.http.request(method, format!("{}/api/v1/{path}", self.server));
        if changes {
            request = request.header(uflosc_api::CSRF_HEADER, "1");
        }
        if let Some((kind, body)) = body {
            request = request.header("content-type", kind).body(body);
        }
        if let Some(revision) = meant {
            request = request.header("if-match", format!("\"{revision}\""));
        }
        if let Some(token) = self.token().await? {
            request = request.bearer_auth(&token.access_token);
        }
        let server = &self.server;
        let response = request.header("accept", accept).send().await;
        let response = response.with_context(|| format!("no answer from {server} – does `uflosc serve` run there?"))?;
        let status = response.status();
        let kind = response.headers().get("content-type").unwrap_or_default();
        // Something else may answer with a page.
        let ours = kind.starts_with(accept);
        let text = text(response).await?;
        match status.as_u16() {
            200 | 201 if ours => Ok(text),
            204 => Ok(String::new()),
            401 if matches!(self.who, Who::Account(_)) => {
                bail!("{server} does not take the token of this service account")
            }
            // The provider knows them, so it is not for them to try again.
            401 if matches!(self.who, Who::New(_)) => bail!(
                "{server} does not take the provider's token – does the application hand out JWTs, and is it cli_client_id?"
            ),
            401 if self.token.is_some() => {
                bail!("{server} does not take this login – sign in again: uflosc login --server {server}")
            }
            401 => bail!("{server} needs a login: uflosc login --server {server}"),
            code => {
                /// Uflosc says `error`, the login in front of it `detail`.
                #[derive(Deserialize)]
                struct Problem {
                    #[serde(alias = "detail")]
                    error: String,
                }
                let said = serde_json::from_str::<Problem>(&text);
                let route = |problem: &Problem| problem.error == "no such route of the API";
                if code == 404 && said.as_ref().map_or(true, route) {
                    bail!("{server} does not know this: it is not uflosc, or an older one");
                }
                let said = said.map_or(text, |problem| problem.error);
                let said: String = said.chars().take(10_000).collect();
                match code {
                    404 | 422 => bail!("{}", harmless(&said)),
                    _ => bail!("{server} refused ({code}): {}", harmless(&said)),
                }
            }
        }
    }
}

/// Signs a person in and keeps the login.
pub async fn login(server: &str) -> Result<()> {
    let server = address(server)?;
    private(&server)?;
    let mut client = Client { http: http()?, server: server.clone(), who: Who::Kept, token: None };
    let about = client.http.get(format!("{server}/api/v1/login")).header("accept", JSON).send().await;
    let about = about.with_context(|| format!("no answer from {server} – does `uflosc serve` run there?"))?;
    let about: LoginView = serde_json::from_str(&text(about).await?)
        .map_err(|_| format_err!("{server} does not know this: it is not uflosc, or an older one"))?;
    if !about.login {
        crate::say(&format!("{server} needs no login."))?;
        return Ok(());
    }
    let (Some(issuer), Some(client_id)) = (about.issuer, about.client_id) else {
        bail!("{server} has no login for the command line: its configuration names no cli_client_id");
    };
    let provider = Provider::of(&client.http, &issuer).await?;
    let device = provider.device_authorization_endpoint.as_deref();
    let device = device.with_context(|| format!("{} signs in no command line (RFC 8628)", harmless(&issuer)))?;
    let begun: Device = post(&client.http, device, &[("client_id", &client_id), ("scope", SCOPES)]).await?;
    let mut text = format!("Open {} and enter the code {}", begun.verification_uri, begun.user_code);
    if let Some(complete) = &begun.verification_uri_complete {
        text += &format!("\nor open {complete}");
    }
    crate::say(&harmless(&text))?;
    let tokens = wait(&client.http, &provider.token_endpoint, &client_id, &begun).await?;
    let saved = Saved {
        client_id,
        token_endpoint: provider.token_endpoint,
        revocation_endpoint: provider.revocation_endpoint,
        refresh_token: tokens.refresh_token.clone(),
        token: tokens.token(),
    };
    // Kept only if it is good for something here.
    client.who = Who::New(saved.token.clone());
    let role = match role(&mut client).await {
        Ok(role) => role,
        Err(error) => {
            let _ = end(&client.http, &saved).await;
            return Err(error.context("signed in at the provider, but not here"));
        }
    };
    let before = {
        let mut logins = Logins::open()?;
        let before = logins.all.insert(server.clone(), saved);
        logins.write()?;
        before
    };
    if let Some(before) = before {
        let _ = end(&client.http, &before).await;
    }
    crate::say(&harmless(&format!("Signed in at {server} as {role}.")))?;
    Ok(())
}

/// The role somebody has at the management layer.
async fn role(client: &mut Client) -> Result<String> {
    #[derive(Deserialize)]
    struct Me {
        role: String,
    }
    #[derive(Deserialize)]
    struct Cloud {
        me: Me,
    }
    let cloud = client.ask("cloud", JSON, None).await?;
    Ok(serde_json::from_str::<Cloud>(&cloud).context("not a cloud of uflosc")?.me.role)
}

/// Waits until the person has entered the code, asking as often as the provider allows (RFC 8628, 3.5).
async fn wait(http: &kernoid_http::Client, endpoint: &str, client_id: &str, begun: &Device) -> Result<Tokens> {
    let until = now() + begun.expires_in;
    let mut interval = begun.interval.unwrap_or(5).clamp(1, 60);
    let fields = [
        ("grant_type", "urn:ietf:params:oauth:grant-type:device_code"),
        ("device_code", &begun.device_code),
        ("client_id", client_id),
    ];
    loop {
        tokio::time::sleep(Duration::from_secs(interval)).await;
        match post::<Tokens>(http, endpoint, &fields).await {
            Ok(tokens) => return Ok(tokens),
            Err(refusal) if refusal.is("access_denied") => bail!("the login was declined"),
            Err(refusal) if refusal.is("expired_token") => break,
            Err(refusal) if refusal.is("authorization_pending") => {}
            Err(refusal) if refusal.is("slow_down") => interval += 5,
            // The network may be gone for a moment.
            Err(Refusal::Silent(_)) if now() < until => interval = (interval * 2).min(60),
            Err(refusal) => return Err(refusal.into()),
        }
        if now() >= until {
            break;
        }
    }
    bail!("nobody entered the code in time")
}

/// Ends a login at the provider (RFC 7009).
async fn end(http: &kernoid_http::Client, saved: &Saved) -> Result<()> {
    let endpoint = saved.revocation_endpoint.as_deref().context("it has no way to end a login")?;
    let token = saved.refresh_token.as_ref().unwrap_or(&saved.token.access_token);
    form(http, endpoint, &[("token", token), ("client_id", &saved.client_id)]).await?;
    Ok(())
}

/// Forgets the login at a server, and ends it at the provider.
pub async fn logout(server: &str) -> Result<()> {
    let server = address(server)?;
    let saved = match Logins::exist() {
        true => {
            let mut logins = Logins::open()?;
            let saved = logins.all.remove(&server);
            logins.write()?;
            saved
        }
        false => None,
    };
    let Some(saved) = saved else {
        crate::say(&format!("Nobody is signed in at {server} here."))?;
        return Ok(());
    };
    end(&http()?, &saved).await.context("the login is forgotten here, but the provider did not end it")?;
    crate::say(&format!("Signed out at {server}."))?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn secrets_go_only_where_nobody_listens() {
        for yes in ["https://id.example.org", "http://127.0.0.1:18110", "http://localhost", "http://[::1]:1"] {
            assert!(is_private(yes), "{yes}");
        }
        for no in
            ["http://id.example.org", "http://localhost.example.org", "http://192.168.1.10", "ftp://127.0.0.1", "x"]
        {
            assert!(!is_private(no), "{no}");
        }
    }

    #[test]
    fn a_server_is_kept_in_one_way() {
        assert_eq!(address("https://Cloud.example.org/").unwrap(), "https://cloud.example.org");
        assert_eq!(address("https://cloud.example.org:443").unwrap(), "https://cloud.example.org");
        assert_eq!(address("http://127.0.0.1:18110").unwrap(), "http://127.0.0.1:18110");
        for no in ["cloud.example.org", "file:///etc", "https://a@b.example", "https://b.example/?x=1"] {
            assert!(address(no).is_err(), "{no}");
        }
    }
}
