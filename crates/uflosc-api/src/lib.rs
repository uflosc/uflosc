// SPDX-License-Identifier: AGPL-3.0-or-later
//! The open API of uflosc: HTTP and JSON under `/api/v1`, described in OpenAPI (`api/openapi.json`), and the web app
//! around it. Like every interface, it works through the workspace of `uflosc-service` only.
//!
//! Who asks is known in one of two ways ([`Access`]): through a login with kernoid – or another OpenID provider –, or
//! not at all, which is for one person at their own computer and only answers there. With a login, programs come in as
//! service accounts, and people at a command line with tokens of an application of its own. Agents have routes of their own
//! ([`agents`]): they prove who they are with their keys, and can be served at another address than the people.

use std::{
    net::SocketAddr,
    sync::{Arc, Mutex, MutexGuard},
};

use axum::{
    Json, Router,
    extract::{DefaultBodyLimit, FromRequestParts, Path, Query, Request, State},
    http::{HeaderMap, Method, StatusCode, header, request::Parts},
    response::{IntoResponse, Response},
    routing::{any, delete, get, post, put},
};
use kernoid_auth::relying::Principal;
use tower::ServiceExt;
use utoipa::OpenApi;

use uflosc_core::{Change, Description, DomainError, Guest, Host, Network, Place, Record, Rule, Vm};
use uflosc_protocol::{Envelope, HOST_CONSOLE_PATH, HOST_JOIN_PATH, HOST_REPORT_PATH, JOIN_PATH, REPORT_PATH};
use uflosc_service::{Actor, AppError, Role, Workspace, new_id, now_ms};

mod console;
mod foreign;
mod lookup;
mod updates;
mod views;
mod vpn;
mod web;

pub use updates::updates;
pub use web::WEB_APP;

pub use kernoid_auth::{
    relying::{AuthError, RelyingParty, Settings as LoginSettings},
    sessions::MemorySessions,
    web::{Auth as Login, CSRF_HEADER},
};
pub use views::*;
pub use vpn::{
    DeviceName, DeviceSetup, DeviceSystem, DeviceView, NewDevice, NewVpn, PRIVATE_KEY, SetupView, VpnLacks, VpnView,
};

/// The description of the API in OpenAPI. The agents' routes are not in it: they are uflosc's own, and may change.
#[derive(Debug, OpenApi)]
#[openapi(
    info(
        title = "uflosc",
        description = "The open API of uflosc: one way to run every machine and every cloud.",
        license(name = "MIT", identifier = "MIT")
    ),
    paths(
        login,
        cloud,
        description,
        preview,
        since,
        apply,
        history,
        events,
        access,
        add_network,
        set_network,
        remove_network,
        add_vm,
        set_vm,
        remove_vm,
        power_vm,
        console::ask_console,
        console::stream_console,
        console::set_console,
        console::set_consoles,
        add_rule,
        set_rule,
        remove_rule,
        add_record,
        set_record,
        remove_record,
        add_transfer,
        set_transfer,
        remove_transfer,
        add_copy,
        set_copy,
        remove_copy,
        add_dynamic,
        renew_dynamic,
        remove_dynamic,
        set_updates,
        add_announcement,
        set_announcement,
        remove_announcement,
        remove_updates,
        check_updates,
        add_redirect,
        set_redirect,
        remove_redirect,
        check_redirect,
        vpn::set_vpn,
        vpn::remove_vpn,
        vpn::add_device,
        vpn::set_device,
        vpn::remove_device,
        vpn::device_setup,
        reach,
        check_zone,
        check_way,
        add_host,
        set_host,
        remove_host,
        remove_host_agent,
        set_home,
        set_place,
        add_invite,
        set_guest,
        remove_guest
    ),
    components(schemas(Problem))
)]
pub struct ApiDoc;

/// The description of the API in OpenAPI, as pretty JSON – what `api/openapi.json` holds.
pub fn openapi() -> String {
    ApiDoc::openapi().to_pretty_json().expect("the description in JSON")
}

/// An answer that went wrong: a status, what to say, and which field of the request it is about.
#[derive(Debug)]
pub struct ApiError(StatusCode, String, Option<String>);

impl ApiError {
    fn new(status: StatusCode, text: impl Into<String>) -> Self {
        ApiError(status, text.into(), None)
    }

    /// Says which field of the request is not right.
    fn at(field: &str) -> impl FnOnce(DomainError) -> Self {
        let field = field.to_owned();
        |error| AppError::Field { field, error }.into()
    }
}

impl From<AppError> for ApiError {
    fn from(error: AppError) -> Self {
        let status = match &error {
            AppError::Invalid(error) | AppError::Field { error, .. } => match error {
                DomainError::Missing(..) => StatusCode::NOT_FOUND,
                DomainError::InUse(..) | DomainError::NameTaken(_) => StatusCode::CONFLICT,
                _ => StatusCode::UNPROCESSABLE_ENTITY,
            },
            AppError::Description(_) => StatusCode::UNPROCESSABLE_ENTITY,
            AppError::Forbidden(_) | AppError::Refused(_) => StatusCode::FORBIDDEN,
            AppError::Conflict(_) | AppError::Changed | AppError::Unnamed(_) => StatusCode::CONFLICT,
            AppError::Protocol(_) => StatusCode::BAD_REQUEST,
            AppError::Store(_) => StatusCode::INTERNAL_SERVER_ERROR,
        };
        let text = error.to_string();
        let field = if let AppError::Field { field, .. } = error { Some(field) } else { None };
        ApiError(status, text, field)
    }
}

impl From<DomainError> for ApiError {
    fn from(error: DomainError) -> Self {
        AppError::from(error).into()
    }
}

impl IntoResponse for ApiError {
    fn into_response(self) -> Response {
        (self.0, Json(Problem { error: self.1, field: self.2 })).into_response()
    }
}

/// How people get in.
#[derive(Debug, Clone)]
pub enum Access {
    /// Whoever sits at this computer is the admin. Answers only to addresses of the computer itself.
    Local,
    /// With a login; the roles `viewer`, `operator` and `admin` say who may do what. The second is the application of the
    /// command line at the same provider: a public one, whose tokens count here, too.
    Login(Login, Option<RelyingParty>),
}

impl Access {
    /// The address of a page of kernoid's web app. None without a login, and with other providers: uflosc does not know theirs.
    fn page(&self, page: &str) -> Option<String> {
        let Access::Login(login, _) = self else { return None };
        let settings = login.relying_party().settings();
        // kernoid's roles are read unless another claim is named.
        settings.roles_claim.is_none().then(|| format!("{}/app/#/{page}", settings.issuer.trim_end_matches('/')))
    }
}

/// The state of the server.
#[derive(Debug, Clone)]
pub struct Server {
    workspace: Arc<Mutex<Workspace>>,
    access: Access,
    /// The same login for whoever comes at an address of the computer itself, while the other is for a name.
    here: Option<Login>,
    /// Where agents reach it; what invites carry.
    agents_url: Option<String>,
    /// Whether devices can report their address.
    listens: bool,
    consoles: Arc<console::Consoles>,
}

impl Server {
    /// A server of a workspace.
    pub fn new(workspace: Workspace, access: Access, agents_url: Option<String>) -> Self {
        let agents_url = agents_url.map(|url| url.trim_end_matches('/').to_owned());
        // Service accounts need a role like everybody else (`Who`).
        let access = match access {
            Access::Login(login, cli) => Access::Login(login.with_service_accounts(), cli),
            local => local,
        };
        let workspace = Arc::new(Mutex::new(workspace));
        Server { workspace, access, here: None, agents_url, listens: false, consoles: Arc::default() }
    }

    /// Lets people log in at an address of the computer itself as well, with a relying party of its own: a provider sends
    /// everybody back to the one address it was asked for. The way in when the name does not work.
    pub fn with_here(mut self, login: Login) -> Self {
        self.here = Some(login.with_service_accounts());
        self
    }

    /// The login somebody with these headers uses.
    fn login<'a>(&'a self, login: &'a Login, headers: &HeaderMap) -> &'a Login {
        self.here.as_ref().filter(|_| names_here(headers)).unwrap_or(login)
    }

    fn workspace(&self) -> MutexGuard<'_, Workspace> {
        self.workspace.lock().expect("the workspace")
    }
}

type Result<T> = std::result::Result<T, ApiError>;

/// The versions a request is meant for (`If-Match`), as the revisions of the cloud name them; none: whatever is there.
struct Meant(Option<Vec<String>>);

impl<S: Sync> FromRequestParts<S> for Meant {
    type Rejection = std::convert::Infallible;

    async fn from_request_parts(parts: &mut Parts, _: &S) -> std::result::Result<Self, Self::Rejection> {
        let said = parts.headers.get_all(header::IF_MATCH).iter();
        // What is not text is no version of ours, and fits nothing.
        let texts: Vec<_> = said.map(|value| value.to_str().unwrap_or_default()).collect();
        let versions = texts.iter().flat_map(|text| text.split(',')).map(|one| one.trim().trim_matches('"').to_owned());
        let versions: Vec<_> = versions.collect();
        Ok(Meant((!texts.is_empty() && versions != ["*"]).then_some(versions)))
    }
}

impl Meant {
    /// Refuses to go on if somebody changed it since. What is not there at all, the change itself says.
    fn holds(&self, workspace: &Workspace, id: &str) -> Result<()> {
        match (&self.0, workspace.revision(id)) {
            (Some(meant), Some(is)) if !meant.contains(&is) => {
                let text = "it was changed in the meantime: look at it again";
                Err(ApiError::new(StatusCode::PRECONDITION_FAILED, text))
            }
            _ => Ok(()),
        }
    }
}

/// With a secret in the answer: no browser keeps it.
const UNKEPT: [(header::HeaderName, &str); 1] = [(header::CACHE_CONTROL, "no-store")];

/// What `If-Match` is for, in the description of the API.
const MEANT: &str = "The revision it has in the cloud one looked at: if somebody changed it since, nothing happens and the \
    answer is 412. Without it the last one wins.";

/// What a description in TOML is sent as.
pub const TOML: &str = "application/toml";

/// Who asks, for a handler; anyone who may not even look gets an error instead.
struct Who(Actor);

/// The role somebody has: the highest of the roles in their token.
fn role(principal: &Principal) -> Option<Role> {
    [Role::Admin, Role::Operator, Role::Viewer].into_iter().find(|role| principal.has_role(role.name()))
}

/// Whether a request without a login comes from this computer's own pages and programs: its `Host` is the computer
/// itself – not a name somebody points here (DNS rebinding) –, and what changes something carries a header no page of
/// another site can send.
fn is_local(method: &Method, headers: &HeaderMap) -> bool {
    let reads = matches!(*method, Method::GET | Method::HEAD);
    names_here(headers) && (reads || headers.contains_key(CSRF_HEADER))
}

/// Whether a request names the computer itself as where it goes.
fn names_here(headers: &HeaderMap) -> bool {
    let host = headers.get(header::HOST).and_then(|host| host.to_str().ok()).unwrap_or_default();
    let name = host.rsplit_once(':').filter(|(_, port)| port.bytes().all(|b| b.is_ascii_digit()));
    let name = name.map_or(host, |(name, _)| name);
    matches!(name, "localhost" | "127.0.0.1" | "[::1]")
}

/// Who is behind a request at a server with a login: a token of the command line's application, or what the login itself
/// takes – a session of the browser, a token of its own application, a service account's.
#[allow(clippy::result_large_err, reason = "the error is the finished answer, as in kernoid-auth")]
async fn principal(
    login: &Login,
    cli: Option<&RelyingParty>,
    method: &Method,
    headers: &HeaderMap,
    again: bool,
) -> std::result::Result<Principal, Response> {
    let sent = headers.get(header::AUTHORIZATION).and_then(|value| value.to_str().ok());
    let token = sent.and_then(|value| value.split_once(' ')).filter(|(kind, _)| kind.eq_ignore_ascii_case("bearer"));
    if let (Some(cli), Some((_, token))) = (cli, token)
        && let Ok(principal) = cli.verify_access_token(token.trim()).await
        // The token of a service account is for this application as well; what it may do by now, only the login can ask.
        && !(again && principal.service)
    {
        return Ok(principal);
    }
    let principal = login.principal(method, headers).await?;
    match token {
        // Of a service account the provider can be asked what it may do by now.
        Some((_, token)) if again && principal.service => {
            login.relying_party().current_service(token.trim()).await.map_err(|error| {
                let status = match error {
                    AuthError::Token(_) => StatusCode::UNAUTHORIZED,
                    _ => StatusCode::BAD_GATEWAY,
                };
                ApiError::new(status, "the access token cannot be checked, or does not count any more").into_response()
            })
        }
        _ => Ok(principal),
    }
}

/// Who asks with these headers, and what they may do. `again`: this was asked before, and is about what counts by now.
#[allow(clippy::result_large_err, reason = "the error is the finished answer, as in kernoid-auth")]
async fn actor(
    server: &Server,
    method: &Method,
    headers: &HeaderMap,
    again: bool,
) -> std::result::Result<Actor, Response> {
    let refused = |text: &str| ApiError::new(StatusCode::FORBIDDEN, text).into_response();
    match &server.access {
        Access::Local if is_local(method, headers) => Ok(Actor::local()),
        Access::Local => Err(refused("without a login, uflosc answers this computer only (header kernoid-csrf)")),
        Access::Login(login, cli) => {
            let login = server.login(login, headers);
            let principal = principal(login, cli.as_ref(), method, headers, again).await?;
            let role = role(&principal).ok_or_else(|| refused("you have no role in this cloud"))?;
            let Principal { subject, name, email, .. } = principal;
            Ok(Actor { id: subject, name: name.or_else(|| email.clone()), email, role })
        }
    }
}

impl FromRequestParts<Server> for Who {
    type Rejection = Response;

    async fn from_request_parts(parts: &mut Parts, server: &Server) -> std::result::Result<Self, Response> {
        actor(server, &parts.method, &parts.headers, false).await.map(Who)
    }
}

/// Whether there is a login, and where a command line signs people in. Anybody may ask.
#[utoipa::path(get, path = "/api/v1/login", responses((status = 200, body = LoginView)))]
async fn login(State(server): State<Server>) -> Json<LoginView> {
    Json(match &server.access {
        Access::Local => LoginView { login: false, issuer: None, client_id: None },
        Access::Login(login, cli) => LoginView {
            login: true,
            issuer: Some(login.relying_party().settings().issuer.clone()),
            client_id: cli.as_ref().map(|cli| cli.settings().client_id.clone()),
        },
    })
}

/// The whole cloud: what should be, and what its agents say.
#[utoipa::path(get, path = "/api/v1/cloud", responses((status = 200, body = CloudView)))]
async fn cloud(State(server): State<Server>, Who(actor): Who) -> Json<CloudView> {
    let workspace = server.workspace();
    let login = matches!(server.access, Access::Login(..));
    let me = MeView {
        name: actor.name.clone(),
        email: actor.email.clone(),
        role: actor.role.name().to_owned(),
        console: actor.opens_consoles(),
        login,
        account: login.then_some(actor.id),
        account_url: server.access.page("account"),
    };
    let user = |vm: &str| server.consoles.user(vm);
    Json(CloudView::of(&workspace, me, (server.agents_url.is_some(), server.listens), now_ms(), user))
}

/// The networks, machines and rules as a text to keep says them, by name: in JSON, or in TOML for who accepts
/// `application/toml`.
#[utoipa::path(get, path = "/api/v1/description", responses((status = 200, content(
    (Description = "application/json"), (String = "application/toml")))))]
async fn description(State(server): State<Server>, _: Who, headers: HeaderMap) -> Response {
    let description = server.workspace().cloud().describe();
    let accepts = headers.get(header::ACCEPT).and_then(|accept| accept.to_str().ok()).unwrap_or_default();
    match accepts.contains(TOML) {
        true => ([(header::CONTENT_TYPE, TOML)], description.to_string()).into_response(),
        false => Json(description).into_response(),
    }
}

/// The description in the body of a request.
fn read(headers: &HeaderMap, text: &str) -> Result<Description> {
    let kind = headers.get(header::CONTENT_TYPE).and_then(|kind| kind.to_str().ok()).unwrap_or_default();
    let read: std::result::Result<Description, String> = match kind.starts_with(TOML) {
        true => text.parse().map_err(|error: toml::de::Error| error.to_string()),
        false => serde_json::from_str(text).map_err(|error| error.to_string()),
    };
    read.map_err(|error| ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, error))
}

/// What would change if this description were the plan, and what follows from it. Changes nothing. Takes TOML as
/// `application/toml`, else JSON; what is not right in it is said all at once, one line each.
#[utoipa::path(post, path = "/api/v1/description/preview", request_body(content(
    (Description = "application/json"), (String = "application/toml"))),
    responses((status = 200, body = PreviewView), (status = 422, body = Problem)))]
async fn preview(State(server): State<Server>, _: Who, headers: HeaderMap, text: String) -> Result<Json<PreviewView>> {
    let description = read(&headers, &text)?;
    let (preview, picture) = server.workspace().picture(&description)?;
    Ok(Json(PreviewView { preview, picture }))
}

/// What was changed since a description was last applied, in the designer or another way.
#[utoipa::path(get, path = "/api/v1/description/since",
    responses((status = 200, body = SinceView), (status = 404, body = Problem)))]
async fn since(State(server): State<Server>, _: Who) -> Result<Json<SinceView>> {
    let since = server.workspace().since_applied();
    let (time_ms, preview, picture) =
        since.ok_or_else(|| ApiError::new(StatusCode::NOT_FOUND, "no text was applied yet"))?;
    Ok(Json(SinceView { time_ms, changes: preview.changes, reach: preview.reach, picture }))
}

/// Makes this description the plan, all of it at once or nothing – and only if it does what the preview with this code has
/// shown. Takes the same as the preview.
#[utoipa::path(post, path = "/api/v1/description/apply", params(ApplyQuery), request_body(content(
    (Description = "application/json"), (String = "application/toml"))),
    responses((status = 204), (status = 409, body = Problem), (status = 422, body = Problem)))]
async fn apply(
    State(server): State<Server>,
    Who(actor): Who,
    Query(asked): Query<ApplyQuery>,
    headers: HeaderMap,
    text: String,
) -> Result<StatusCode> {
    let description = read(&headers, &text)?;
    let names = |text: &str| -> Vec<String> {
        text.split(',').map(str::trim).filter(|name| !name.is_empty()).map(str::to_owned).collect()
    };
    let (remove, start) = (names(&asked.remove), names(&asked.start));
    server.workspace().apply(&actor, &description, &asked.preview, &remove, &start)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Who decides who gets in, and where. For administrators.
#[utoipa::path(get, path = "/api/v1/access", responses((status = 200, body = AccessView), (status = 403, body = Problem)))]
async fn access(State(server): State<Server>, Who(actor): Who) -> Result<Json<AccessView>> {
    if actor.role < Role::Admin {
        return Err(AppError::Forbidden(Role::Admin.name()).into());
    }
    let manage_url = server.access.page("admin/projects");
    let source = match &server.access {
        Access::Local => AccessSource::Local,
        Access::Login(..) if manage_url.is_some() => AccessSource::Kernoid,
        Access::Login(..) => AccessSource::Login,
    };
    Ok(Json(AccessView { source, manage_url }))
}

/// What happened by itself, oldest first: agents that come and go, machines that start and stop, and what goes wrong. Only the
/// latest are kept, and none over a restart of the management layer.
#[utoipa::path(get, path = "/api/v1/events", params(EventQuery), responses((status = 200, body = Vec<EventView>)))]
async fn events(State(server): State<Server>, _: Who, Query(asked): Query<EventQuery>) -> Json<Vec<EventView>> {
    let mut workspace = server.workspace();
    let latest = workspace.events(asked.after.unwrap_or(0), asked.limit.unwrap_or(500).clamp(1, 2000));
    Json(latest.into_iter().map(|event| EventView::of(event, &workspace)).collect())
}

/// The latest entries of the journal, newest first; changes made together stand one after the other.
#[utoipa::path(get, path = "/api/v1/history", params(HistoryQuery), responses((status = 200, body = Vec<ChangeView>)))]
async fn history(State(server): State<Server>, _: Who, Query(asked): Query<HistoryQuery>) -> Json<Vec<ChangeView>> {
    let workspace = server.workspace();
    let latest = workspace.history_before(asked.before, asked.limit.unwrap_or(100).clamp(1, 500));
    Json(latest.iter().flat_map(|entry| ChangeView::of(entry, &workspace)).collect())
}

/// Makes a network.
#[utoipa::path(post, path = "/api/v1/networks", request_body = NewNetwork,
    responses((status = 201, body = Network), (status = 409, body = Problem), (status = 422, body = Problem)))]
async fn add_network(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewNetwork>,
) -> Result<(StatusCode, Json<Network>)> {
    let cidr = new.cidr.filter(|cidr| !cidr.trim().is_empty()).map(|cidr| cidr.trim().parse()).transpose();
    let cidr = cidr.map_err(ApiError::at("cidr"))?;
    let network = server.workspace().add_network(&actor, &new.name, cidr, new.closed.unwrap_or(false), new.outside)?;
    Ok((StatusCode::CREATED, Json(network)))
}

/// Changes a network.
#[utoipa::path(put, path = "/api/v1/networks/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)), request_body = NewNetwork,
    responses((status = 200, body = Network), (status = 404, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_network(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewNetwork>,
) -> Result<Json<Network>> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    let before = workspace.cloud().networks.get(&id).ok_or_else(|| DomainError::Missing("network", id.clone()))?;
    let cidr = new.cidr.map_or(Ok(before.cidr), |cidr| cidr.trim().parse()).map_err(ApiError::at("cidr"))?;
    let closed = new.closed.unwrap_or(before.closed);
    let outside = new.outside.unwrap_or(before.outside);
    let network = Network { id, name: new.name.trim().to_owned(), cidr, closed, outside };
    workspace.change(&actor, Change::NetworkSet { network: network.clone() })?;
    Ok(Json(network))
}

/// Removes a network no machine is in and no rule names.
#[utoipa::path(delete, path = "/api/v1/networks/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem), (status = 409, body = Problem)))]
async fn remove_network(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::NetworkRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Plans a virtual machine.
#[utoipa::path(post, path = "/api/v1/vms", request_body = NewVm,
    responses((status = 201, body = Vm), (status = 409, body = Problem), (status = 422, body = Problem)))]
async fn add_vm(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewVm>,
) -> Result<(StatusCode, Json<Vm>)> {
    let (vm, networks) = new.vm(new_id());
    Ok((StatusCode::CREATED, Json(server.workspace().set_vm(&actor, vm, &networks)?)))
}

/// Changes a virtual machine.
#[utoipa::path(put, path = "/api/v1/vms/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)), request_body = NewVm,
    responses((status = 200, body = Vm), (status = 404, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_vm(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewVm>,
) -> Result<Json<Vm>> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    let before = workspace.cloud().vms.get(&id).ok_or_else(|| DomainError::Missing("machine", id.clone()))?;
    // Whoever does not know of it does not take it back.
    let kept = new.leaves_through.is_none().then(|| before.leaves_through.clone()).flatten();
    let (mut vm, networks) = new.vm(id);
    vm.leaves_through = vm.leaves_through.or(kept);
    Ok(Json(workspace.set_vm(&actor, vm, &networks)?))
}

/// Takes a virtual machine out of the plan. One uflosc made is stopped by its host and stays there; nothing is deleted. One that a rule
/// names stays.
#[utoipa::path(delete, path = "/api/v1/vms/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem), (status = 409, body = Problem)))]
async fn remove_vm(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::VmRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Asks for a virtual machine to run or to stop. Its host makes it the first time. Every request is done once.
#[utoipa::path(put, path = "/api/v1/vms/{id}/power", params(("id" = String, Path)), request_body = NewPower,
    responses((status = 200, body = Vm), (status = 404, body = Problem), (status = 409, body = Problem),
        (status = 422, body = Problem)))]
async fn power_vm(
    State(server): State<Server>,
    Who(actor): Who,
    Path(id): Path<String>,
    Json(new): Json<NewPower>,
) -> Result<Json<Vm>> {
    Ok(Json(server.workspace().power(&actor, &id, new.on)?))
}

/// Allows a machine or network to reach another. The hypervisors of both enforce it, and for one that links
/// itself to its networks, such as in omaflake, the host it goes to.
#[utoipa::path(post, path = "/api/v1/rules", request_body = NewRule,
    responses((status = 201, body = Rule), (status = 404, body = Problem), (status = 422, body = Problem)))]
async fn add_rule(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewRule>,
) -> Result<(StatusCode, Json<Rule>)> {
    let rule = new.rule(new_id());
    server.workspace().change(&actor, Change::RuleSet { rule: rule.clone() })?;
    Ok((StatusCode::CREATED, Json(rule)))
}

/// Changes a rule.
#[utoipa::path(put, path = "/api/v1/rules/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)), request_body = NewRule,
    responses((status = 200, body = Rule), (status = 404, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_rule(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewRule>,
) -> Result<Json<Rule>> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.cloud().rules.get(&id).ok_or_else(|| DomainError::Missing("rule", id.clone()))?;
    let rule = new.rule(id);
    workspace.change(&actor, Change::RuleSet { rule: rule.clone() })?;
    Ok(Json(rule))
}

/// Takes a rule back.
#[utoipa::path(delete, path = "/api/v1/rules/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
async fn remove_rule(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::RuleRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Writes a record of DNS into a zone a host answers for. Web addresses of machines need none. For administrators.
#[utoipa::path(post, path = "/api/v1/records", request_body = NewRecord,
    responses((status = 201, body = Record), (status = 422, body = Problem)))]
async fn add_record(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewRecord>,
) -> Result<(StatusCode, Json<Record>)> {
    let record = new.record(new_id());
    server.workspace().change(&actor, Change::RecordSet { record: record.clone() })?;
    Ok((StatusCode::CREATED, Json(record)))
}

/// Changes a record of DNS. For administrators.
#[utoipa::path(put, path = "/api/v1/records/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)), request_body = NewRecord,
    responses((status = 200, body = Record), (status = 404, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_record(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewRecord>,
) -> Result<Json<Record>> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.cloud().records.get(&id).ok_or_else(|| DomainError::Missing("record", id.clone()))?;
    let record = new.record(id);
    workspace.change(&actor, Change::RecordSet { record: record.clone() })?;
    Ok(Json(record))
}

/// Takes a record of DNS out of its zone. For administrators.
#[utoipa::path(delete, path = "/api/v1/records/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
async fn remove_record(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::RecordRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets somebody elsewhere fetch a zone as a whole. Secrets that are made for that are in the answer, and nowhere else
/// later. For administrators.
#[utoipa::path(post, path = "/api/v1/transfers", request_body = NewTransfer,
    responses((status = 201, body = TransferMade), (status = 404, body = Problem), (status = 409, body = Problem),
        (status = 422, body = Problem)))]
async fn add_transfer(State(server): State<Server>, Who(actor): Who, Json(new): Json<NewTransfer>) -> Result<Response> {
    let (transfer, keys) = new.transfer(new_id()).map_err(|(field, error)| ApiError::at(&field)(error))?;
    let (transfer, secrets) = server.workspace().set_transfer(&actor, transfer, keys)?;
    Ok((StatusCode::CREATED, UNKEPT, Json(TransferMade::of(&transfer, &secrets))).into_response())
}

/// Changes who may fetch a zone, and how. Keys that are not named any more are gone; of those that stay, the name is
/// enough. For administrators.
#[utoipa::path(put, path = "/api/v1/transfers/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    request_body = NewTransfer, responses((status = 200, body = TransferMade), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_transfer(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewTransfer>,
) -> Result<Response> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.cloud().transfers.get(&id).ok_or_else(|| DomainError::Missing("transfer", id.clone()))?;
    let (transfer, keys) = new.transfer(id).map_err(|(field, error)| ApiError::at(&field)(error))?;
    let (transfer, secrets) = workspace.set_transfer(&actor, transfer, keys)?;
    Ok((UNKEPT, Json(TransferMade::of(&transfer, &secrets))).into_response())
}

/// Lets somebody not fetch a zone any more. What they have, they keep. For administrators.
#[utoipa::path(delete, path = "/api/v1/transfers/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
async fn remove_transfer(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::TransferRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Sends names on to a web address elsewhere. The host gets certificates for them, and in the zones of the hosts they get
/// their addresses.
#[utoipa::path(post, path = "/api/v1/redirects", request_body = NewRedirect,
    responses((status = 201, body = RedirectView), (status = 404, body = Problem), (status = 409, body = Problem),
        (status = 422, body = Problem)))]
async fn add_redirect(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewRedirect>,
) -> Result<(StatusCode, Json<RedirectView>)> {
    let redirect = new.redirect(new_id());
    let mut workspace = server.workspace();
    workspace.change(&actor, Change::RedirectSet { redirect: redirect.clone() })?;
    Ok((StatusCode::CREATED, Json(RedirectView::of(&workspace, &redirect))))
}

/// Changes which names lead where, and how.
#[utoipa::path(put, path = "/api/v1/redirects/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    request_body = NewRedirect, responses((status = 200, body = RedirectView), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_redirect(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewRedirect>,
) -> Result<Json<RedirectView>> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.cloud().redirects.get(&id).ok_or_else(|| DomainError::Missing("redirect", id.clone()))?;
    let redirect = new.redirect(id);
    workspace.change(&actor, Change::RedirectSet { redirect: redirect.clone() })?;
    Ok(Json(RedirectView::of(&workspace, &redirect)))
}

/// Does not send the names on any more. Browsers that remember a permanent one go on for a while.
#[utoipa::path(delete, path = "/api/v1/redirects/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
async fn remove_redirect(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::RedirectRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Looks now where the names of a redirect lead for others, instead of waiting for the next time. Within ten seconds after
/// the last time it says what came of that.
#[utoipa::path(post, path = "/api/v1/redirects/{id}/check", params(("id" = String, Path)),
    responses((status = 200, body = RedirectView), (status = 404, body = Problem)))]
async fn check_redirect(State(server): State<Server>, _: Who, Path(id): Path<String>) -> Result<Json<RedirectView>> {
    let view = |workspace: &Workspace| {
        let redirect = workspace.cloud().redirects.get(&id);
        redirect
            .map(|redirect| RedirectView::of(workspace, redirect))
            .ok_or_else(|| DomainError::Missing("redirect", id.clone()))
    };
    let (names, again) = {
        let mut workspace = server.workspace();
        (view(&workspace)?.redirect.names, workspace.look_again(&format!("redirect {id}"), now_ms()))
    };
    if again {
        let mut looks = tokio::task::JoinSet::new();
        for name in names {
            let server = server.clone();
            looks.spawn(async move { lookup::look_way(&server, &name).await });
        }
        looks.join_all().await;
    }
    let view = view(&server.workspace())?;
    Ok(Json(view))
}

/// Lets hosts fetch a zone that is managed elsewhere, and answer for it. Secrets that are made for that are in the answer, and
/// nowhere else later. For administrators.
#[utoipa::path(post, path = "/api/v1/copies", request_body = NewCopy,
    responses((status = 201, body = CopyMade), (status = 404, body = Problem), (status = 409, body = Problem),
        (status = 422, body = Problem)))]
async fn add_copy(State(server): State<Server>, Who(actor): Who, Json(new): Json<NewCopy>) -> Result<Response> {
    let (copy, keys) = new.copy(new_id()).map_err(|(field, error)| ApiError::at(&field)(error))?;
    let mut workspace = server.workspace();
    let (copy, secrets) = workspace.set_copy(&actor, copy, keys)?;
    Ok((StatusCode::CREATED, UNKEPT, Json(CopyMade::of(&workspace, &copy, &secrets))).into_response())
}

/// Changes which hosts fetch a zone from elsewhere, and how. Keys that are not named any more are gone; of those that stay,
/// the name is enough. For administrators.
#[utoipa::path(put, path = "/api/v1/copies/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    request_body = NewCopy, responses((status = 200, body = CopyMade), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_copy(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewCopy>,
) -> Result<Response> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.cloud().copies.get(&id).ok_or_else(|| DomainError::Missing("zone from elsewhere", id.clone()))?;
    let (copy, keys) = new.copy(id).map_err(|(field, error)| ApiError::at(&field)(error))?;
    let (copy, secrets) = workspace.set_copy(&actor, copy, keys)?;
    Ok((UNKEPT, Json(CopyMade::of(&workspace, &copy, &secrets))).into_response())
}

/// Lets no host fetch a zone from elsewhere any more, or answer for it. For administrators.
#[utoipa::path(delete, path = "/api/v1/copies/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
async fn remove_copy(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::CopyRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets a device elsewhere say where a name leads, as providers of changing addresses do. Its password is in the answer, and
/// nowhere else later. For administrators.
#[utoipa::path(post, path = "/api/v1/dynamics", request_body = NewDynamic,
    responses((status = 201, body = DynamicMade), (status = 409, body = Problem), (status = 422, body = Problem)))]
async fn add_dynamic(State(server): State<Server>, Who(actor): Who, Json(new): Json<NewDynamic>) -> Result<Response> {
    let mut workspace = server.workspace();
    let made = workspace.add_dynamic(&actor, new.name())?;
    Ok((StatusCode::CREATED, UNKEPT, Json(DynamicMade::of(&workspace, made))).into_response())
}

/// Gives a device another password; the one before counts no more at once. Its name keeps its address. For administrators.
#[utoipa::path(post, path = "/api/v1/dynamics/{id}/password", params(("id" = String, Path)),
    responses((status = 200, body = DynamicMade), (status = 404, body = Problem)))]
async fn renew_dynamic(State(server): State<Server>, Who(actor): Who, Path(id): Path<String>) -> Result<Response> {
    let mut workspace = server.workspace();
    let made = workspace.renew_dynamic(&actor, &id)?;
    Ok((UNKEPT, Json(DynamicMade::of(&workspace, made))).into_response())
}

/// Lets a device report no more. Its name has no address from now on. For administrators.
#[utoipa::path(delete, path = "/api/v1/dynamics/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
async fn remove_dynamic(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::DynamicRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets a host whose address changes tell a provider elsewhere each new one. If a key was made for that, its secret is in the
/// answer, and nowhere else later. For administrators.
#[utoipa::path(post, path = "/api/v1/announcements", request_body = NewAnnouncement,
    responses((status = 201, body = AnnouncementMade), (status = 404, body = Problem), (status = 409, body = Problem),
        (status = 422, body = Problem)))]
async fn add_announcement(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewAnnouncement>,
) -> Result<Response> {
    let (host, name, to) = new.provider().map_err(|(field, error)| ApiError::at(&field)(error))?;
    let mut workspace = server.workspace();
    let (made, secrets) = workspace.set_announcement(&actor, (new_id(), host, name), to)?;
    Ok((StatusCode::CREATED, UNKEPT, Json(AnnouncementMade::of(&workspace, &made, &secrets))).into_response())
}

/// Changes what a provider elsewhere is told, and how. It is told anew, also if it had refused. For administrators.
#[utoipa::path(put, path = "/api/v1/announcements/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    request_body = NewAnnouncement, responses((status = 200, body = AnnouncementMade), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_announcement(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewAnnouncement>,
) -> Result<Response> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.cloud().announcements.get(&id).ok_or_else(|| DomainError::Missing("announcement", id.clone()))?;
    let (host, name, to) = new.provider().map_err(|(field, error)| ApiError::at(&field)(error))?;
    let (made, secrets) = workspace.set_announcement(&actor, (id, host, name), to)?;
    Ok((UNKEPT, Json(AnnouncementMade::of(&workspace, &made, &secrets))).into_response())
}

/// Tells a provider elsewhere nothing any more. What it was told last stays there. For administrators.
#[utoipa::path(delete, path = "/api/v1/announcements/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
async fn remove_announcement(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::AnnouncementRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Says where devices elsewhere report their address: at a web address of a host, which passes on that and nothing else. For
/// administrators.
#[utoipa::path(put, path = "/api/v1/updates", request_body = NewUpdates,
    responses((status = 204), (status = 404, body = Problem), (status = 409, body = Problem), (status = 422, body = Problem)))]
async fn set_updates(State(server): State<Server>, Who(actor): Who, Json(new): Json<NewUpdates>) -> Result<StatusCode> {
    server.workspace().set_updates(&actor, Some(new.into()))?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets no device report its address any more. The names keep those they have. For administrators.
#[utoipa::path(delete, path = "/api/v1/updates", responses((status = 204)))]
async fn remove_updates(State(server): State<Server>, Who(actor): Who) -> Result<StatusCode> {
    server.workspace().set_updates(&actor, None)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Looks now where the address for devices leads for others, instead of waiting for the next time. Within ten seconds after the
/// last time it says what came of that.
#[utoipa::path(post, path = "/api/v1/updates/check",
    responses((status = 200, body = UpdatesView), (status = 404, body = Problem)))]
async fn check_updates(State(server): State<Server>, _: Who) -> Result<Json<UpdatesView>> {
    let missing = || DomainError::Missing("address for devices", "updates".into());
    let (name, again) = {
        let mut workspace = server.workspace();
        let name = workspace.cloud().updates.as_ref().map(|updates| updates.name.clone()).ok_or_else(missing)?;
        let again = workspace.look_again(&format!("way {name}"), now_ms());
        (name, again)
    };
    if again {
        lookup::look_way(&server, &name).await;
    }
    let workspace = server.workspace();
    let view = workspace.cloud().updates.as_ref().map(|updates| UpdatesView::of(&workspace, updates, server.listens));
    Ok(Json(view.ok_or_else(missing)?))
}

/// Looks now how a zone is entered where the domain above it is managed, and how its name servers elsewhere are, instead of
/// waiting for the next time. Within ten seconds after the last time it says what came of that.
#[utoipa::path(post, path = "/api/v1/zones/{name}/check", params(("name" = String, Path)),
    responses((status = 200, body = ZoneView), (status = 404, body = Problem)))]
async fn check_zone(State(server): State<Server>, _: Who, Path(name): Path<String>) -> Result<Json<ZoneView>> {
    let there = |view: Option<ZoneView>| view.ok_or_else(|| DomainError::Missing("zone", name.clone()));
    let again = {
        let mut workspace = server.workspace();
        there(ZoneView::of(&workspace, &name))?;
        workspace.look_again(&format!("zone {name}"), now_ms())
    };
    if again {
        lookup::look_zone_whole(&server, &name).await;
    }
    let view = ZoneView::of(&server.workspace(), &name);
    Ok(Json(there(view)?))
}

/// Looks now where a web address leads for others, instead of waiting for the next time. Within ten seconds after the last
/// time it says what came of that.
#[utoipa::path(post, path = "/api/v1/ways/{name}/check", params(("name" = String, Path)),
    responses((status = 200, body = WayView), (status = 404, body = Problem)))]
async fn check_way(State(server): State<Server>, _: Who, Path(name): Path<String>) -> Result<Json<WayView>> {
    let there = |view: Option<WayView>| view.ok_or_else(|| DomainError::Missing("web address", name.clone()));
    let again = {
        let mut workspace = server.workspace();
        there(WayView::all(&workspace).find(|way| way.name == name))?;
        workspace.look_again(&format!("way {name}"), now_ms())
    };
    if again {
        lookup::look_way(&server, &name).await;
    }
    let view = WayView::all(&server.workspace()).find(|way| way.name == name);
    Ok(Json(there(view)?))
}

/// Whether the plan lets a machine reach another, or an address outside the cloud, and why. It says what should be, not
/// whether the hosts can enforce it.
#[utoipa::path(get, path = "/api/v1/reach", params(ReachQuery),
    responses((status = 200, body = ReachView), (status = 404, body = Problem), (status = 422, body = Problem)))]
async fn reach(State(server): State<Server>, _: Who, Query(asked): Query<ReachQuery>) -> Result<Json<ReachView>> {
    let (workspace, probe) = (server.workspace(), asked.service.parse()?);
    let cloud = workspace.cloud();
    let why = match asked.to.parse() {
        Ok(address) if !cloud.vms.contains_key(&asked.to) => cloud.leaves(&asked.from, address, probe)?,
        _ => cloud.may(&asked.from, &asked.to, probe)?,
    };
    Ok(Json(ReachView { allowed: why.allowed(), why }))
}

/// Adds a host.
#[utoipa::path(post, path = "/api/v1/hosts", request_body = NewHost,
    responses((status = 201, body = Host), (status = 409, body = Problem), (status = 422, body = Problem)))]
async fn add_host(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewHost>,
) -> Result<(StatusCode, Json<Host>)> {
    let host = new.host(new_id(), None).map_err(ApiError::at("ipv6"))?;
    let host = server.workspace().set_host(&actor, host, new.endpoint, new.link_key)?;
    Ok((StatusCode::CREATED, Json(host)))
}

/// Changes a host.
#[utoipa::path(put, path = "/api/v1/hosts/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)), request_body = NewHost,
    responses((status = 200, body = Host), (status = 404, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
async fn set_host(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<NewHost>,
) -> Result<Json<Host>> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    let before = workspace.cloud().hosts.get(&id).ok_or_else(|| DomainError::Missing("host", id.clone()))?;
    let host = new.host(id, Some(before)).map_err(ApiError::at("ipv6"))?;
    Ok(Json(workspace.set_host(&actor, host, new.endpoint, new.link_key)?))
}

/// Removes a host no machine is placed on.
#[utoipa::path(delete, path = "/api/v1/hosts/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem), (status = 409, body = Problem)))]
async fn remove_host(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::HostRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Puts the agent on a host out: it is not heard any more. What runs there keeps running.
#[utoipa::path(delete, path = "/api/v1/hosts/{id}/agent", params(("id" = String, Path)),
    responses((status = 204), (status = 404, body = Problem)))]
async fn remove_host_agent(
    State(server): State<Server>,
    Who(actor): Who,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    server.workspace().change(&actor, Change::HostAgentRemoved { host: id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Says which host the management layer itself runs on: hosts without another way are then linked to it.
#[utoipa::path(put, path = "/api/v1/home", request_body = HomeIs,
    responses((status = 204), (status = 404, body = Problem)))]
async fn set_home(State(server): State<Server>, Who(actor): Who, Json(home): Json<HomeIs>) -> Result<StatusCode> {
    server.workspace().change(&actor, Change::HomeSet { host: home.host })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Moves a network, machine or host in the designer.
#[utoipa::path(put, path = "/api/v1/places/{id}", params(("id" = String, Path)), request_body = Place,
    responses((status = 204), (status = 404, body = Problem)))]
async fn set_place(
    State(server): State<Server>,
    Who(actor): Who,
    Path(id): Path<String>,
    Json(place): Json<Place>,
) -> Result<StatusCode> {
    server.workspace().place(&actor, &id, place)?;
    Ok(StatusCode::NO_CONTENT)
}

/// Opens an invite: one line that lets one machine's agent join, once.
#[utoipa::path(post, path = "/api/v1/invites", request_body = NewInvite,
    responses((status = 201, body = InviteView), (status = 404, body = Problem), (status = 409, body = Problem)))]
async fn add_invite(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewInvite>,
) -> Result<(StatusCode, Json<InviteView>)> {
    let missing = "no address for agents – start with --agents <address>, or set agents_url";
    let url = server.agents_url.as_deref().ok_or_else(|| ApiError::new(StatusCode::CONFLICT, missing))?;
    let hours = new.hours.unwrap_or(1);
    let (invite, until_ms) = match (new.vm, new.host) {
        (Some(_), Some(_)) => {
            let both = "an invite is for a machine or for a host";
            return Err(ApiError::new(StatusCode::UNPROCESSABLE_ENTITY, both));
        }
        (None, Some(host)) => server.workspace().invite_host(&actor, url, &host, hours)?,
        (vm, None) => server.workspace().invite(&actor, url, vm, hours)?,
    };
    Ok((StatusCode::CREATED, Json(InviteView { invite: invite.encode(), until_ms })))
}

/// Says which machine of the plan a guest is.
#[utoipa::path(put, path = "/api/v1/guests/{id}", params(("id" = String, Path)), request_body = GuestIs,
    responses((status = 204), (status = 404, body = Problem), (status = 409, body = Problem)))]
async fn set_guest(
    State(server): State<Server>,
    Who(actor): Who,
    Path(id): Path<String>,
    Json(is): Json<GuestIs>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    let before = workspace.cloud().guests.get(&id).ok_or(DomainError::Missing("guest", id))?;
    let guest = Guest { vm: is.vm, ..before.clone() };
    workspace.change(&actor, Change::GuestSet { guest })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Puts a guest out: its agent is not heard any more.
#[utoipa::path(delete, path = "/api/v1/guests/{id}", params(("id" = String, Path)),
    responses((status = 204), (status = 404, body = Problem)))]
async fn remove_guest(State(server): State<Server>, Who(actor): Who, Path(id): Path<String>) -> Result<StatusCode> {
    server.workspace().change(&actor, Change::GuestRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

async fn openapi_json() -> Json<utoipa::openapi::OpenApi> {
    Json(ApiDoc::openapi())
}

async fn join(State(server): State<Server>, Json(envelope): Json<Envelope>) -> Result<Json<Envelope>> {
    Ok(Json(server.workspace().join(&envelope)?))
}

async fn report(State(server): State<Server>, Json(envelope): Json<Envelope>) -> Result<Json<Envelope>> {
    Ok(Json(server.workspace().report(&envelope)?))
}

async fn join_host(State(server): State<Server>, Json(envelope): Json<Envelope>) -> Result<Json<Envelope>> {
    Ok(Json(server.workspace().join_host(&envelope)?))
}

async fn report_host(State(server): State<Server>, Json(envelope): Json<Envelope>) -> Result<Json<Envelope>> {
    Ok(Json(server.workspace().report_host(&envelope)?))
}

/// The routes of the agents alone, for an address machines reach but people do not need.
pub fn agents(server: Server) -> Router {
    Router::new()
        .route(JOIN_PATH, post(join))
        .route(REPORT_PATH, post(report))
        .route(HOST_JOIN_PATH, post(join_host))
        .layer(DefaultBodyLimit::max(64 * 1024))
        // A host lists its machines and recipes, up to HOST_LIST_MAX of each.
        .merge(
            Router::new()
                .route(HOST_CONSOLE_PATH, post(console::host_console))
                .layer(DefaultBodyLimit::max(128 * 1024)),
        )
        .merge(Router::new().route(HOST_REPORT_PATH, post(report_host)).layer(DefaultBodyLimit::max(1024 * 1024)))
        .with_state(server)
}

/// The API under `/api/v1`, the login and the web app around it.
pub fn router(server: Server) -> Router {
    let api = Router::new()
        .route("/openapi.json", get(openapi_json))
        .route("/login", get(login))
        .route("/cloud", get(cloud))
        .route("/description", get(description))
        .route("/description/preview", post(preview))
        .route("/description/since", get(since))
        .route("/description/apply", post(apply))
        .route("/history", get(history))
        .route("/events", get(events))
        .route("/access", get(access))
        .route("/networks", post(add_network))
        .route("/networks/{id}", put(set_network).delete(remove_network))
        .route("/vms", post(add_vm))
        .route("/vms/{id}", put(set_vm).delete(remove_vm))
        .route("/vms/{id}/power", put(power_vm))
        .route("/vms/{id}/console", post(console::ask_console).put(console::set_console))
        .route("/vms/{id}/console/stream", get(console::stream_console))
        .route("/consoles", put(console::set_consoles))
        .route("/rules", post(add_rule))
        .route("/rules/{id}", put(set_rule).delete(remove_rule))
        .route("/records", post(add_record))
        .route("/records/{id}", put(set_record).delete(remove_record))
        .route("/transfers", post(add_transfer))
        .route("/transfers/{id}", put(set_transfer).delete(remove_transfer))
        .route("/copies", post(add_copy))
        .route("/copies/{id}", put(set_copy).delete(remove_copy))
        .route("/announcements", post(add_announcement))
        .route("/announcements/{id}", put(set_announcement).delete(remove_announcement))
        .route("/dynamics", post(add_dynamic))
        .route("/dynamics/{id}", delete(remove_dynamic))
        .route("/dynamics/{id}/password", post(renew_dynamic))
        .route("/updates", put(set_updates).delete(remove_updates))
        .route("/updates/check", post(check_updates))
        .route("/redirects", post(add_redirect))
        .route("/redirects/{id}", put(set_redirect).delete(remove_redirect))
        .route("/redirects/{id}/check", post(check_redirect))
        .route("/vpn", put(vpn::set_vpn).delete(vpn::remove_vpn))
        .route("/devices", post(vpn::add_device))
        .route("/devices/{id}", put(vpn::set_device).delete(vpn::remove_device))
        .route("/devices/{id}/setup", get(vpn::device_setup))
        .route("/reach", get(reach))
        .route("/zones/{name}/check", post(check_zone))
        .route("/ways/{name}/check", post(check_way))
        .route("/hosts", post(add_host))
        .route("/hosts/{id}", put(set_host).delete(remove_host))
        .route("/hosts/{id}/agent", delete(remove_host_agent))
        .route("/home", put(set_home))
        .route("/places/{id}", put(set_place))
        .route("/invites", post(add_invite))
        .route("/guests/{id}", put(set_guest).delete(remove_guest))
        .fallback(|| async { ApiError::new(StatusCode::NOT_FOUND, "no such route of the API") })
        .with_state(server.clone());
    let router = Router::new().nest("/api/v1", api).fallback(web::web_app);
    match server.access {
        Access::Local => router,
        Access::Login(login, _) => {
            let Some(here) = server.here else { return router.merge(Login::routes().with_state(login)) };
            let [named, here] = [login, here].map(|login| Login::routes::<Login>().with_state(login));
            router.route(
                "/auth/{*rest}",
                any(async move |request: Request| {
                    let routes = if names_here(request.headers()) { here } else { named };
                    routes.oneshot(request).await
                }),
            )
        }
    }
}

/// Where a server listens.
#[derive(Debug, Clone, Copy)]
pub struct Listen {
    /// For people.
    pub people: SocketAddr,
    /// For agents, if they have an address of their own.
    pub agents: Option<SocketAddr>,
    /// For devices elsewhere that report their address, if they can. A host of the cloud passes them on to here.
    pub updates: Option<SocketAddr>,
}

/// Serves until interrupted; `ready` is told the addresses. Without a login only on the device itself.
pub async fn serve(mut server: Server, listen: Listen, ready: impl FnOnce(Listen)) -> std::io::Result<()> {
    if matches!(server.access, Access::Local) && !listen.people.ip().is_loopback() {
        return Err(std::io::Error::other("without a login uflosc listens on this computer only"));
    }
    let interrupted = || async {
        let _ = tokio::signal::ctrl_c().await;
    };
    let people = tokio::net::TcpListener::bind(listen.people).await?;
    let for_agents = match listen.agents {
        Some(address) => Some(tokio::net::TcpListener::bind(address).await?),
        None => None,
    };
    let for_devices = match listen.updates {
        Some(address) => Some(tokio::net::TcpListener::bind(address).await?),
        None => None,
    };
    server.listens = for_devices.is_some();
    let at = |listener: &Option<tokio::net::TcpListener>| {
        listener.as_ref().map(tokio::net::TcpListener::local_addr).transpose()
    };
    ready(Listen { people: people.local_addr()?, agents: at(&for_agents)?, updates: at(&for_devices)? });
    // With one address, agents come in at the people's.
    let app = match for_agents {
        Some(_) => router(server.clone()),
        None => agents(server.clone()).fallback_service(router(server.clone())),
    };
    let served = axum::serve(people, app).with_graceful_shutdown(interrupted());
    let asking = [tokio::spawn(foreign::keep(server.clone())), tokio::spawn(lookup::keep(server.clone()))];
    let for_devices = for_devices.map(|listener| (listener, updates(server.clone())));
    let devices_served = async {
        let Some((listener, app)) = for_devices else { return Ok(()) };
        let app = app.into_make_service_with_connect_info::<SocketAddr>();
        axum::serve(listener, app).with_graceful_shutdown(interrupted()).await
    };
    let agents_served = async {
        match for_agents {
            Some(listener) => axum::serve(listener, agents(server)).with_graceful_shutdown(interrupted()).await,
            None => Ok(()),
        }
    };
    let done = tokio::try_join!(async { served.await }, agents_served, devices_served).map(drop);
    asking.iter().for_each(tokio::task::JoinHandle::abort);
    done
}

#[cfg(test)]
mod tests;
