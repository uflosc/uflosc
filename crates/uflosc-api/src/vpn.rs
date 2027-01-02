// SPDX-License-Identifier: AGPL-3.0-or-later
//! The way in for devices of people: where it is, which devices there are, and how each is set up. Only administrators change
//! any of it. The private key of a device is never asked for and never said: the texts have a place for it, which whoever
//! made the key fills in.

use axum::{
    Json,
    extract::{Path, State},
    http::StatusCode,
};
use serde::{Deserialize, Serialize};
use utoipa::ToSchema;

use uflosc_core::{Change, Device, DomainError, VPN_NAMES, Vpn};
use uflosc_service::{Lacks, WayIn, Workspace, new_id};

use crate::{
    ApiError, CertificateView, MEANT, Meant, Problem, Result, Server, WayProblemView, WebView, Who, views::plain,
};

/// What stands in a configuration for the private key.
pub const PRIVATE_KEY: &str = "PRIVATE_KEY_OF_THIS_DEVICE";

/// Where devices get in, and whether they do.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct VpnView {
    /// The name of the designer, for devices alone.
    #[schema(example = "cloud.example.org")]
    pub name: String,
    /// The host they link themselves to.
    pub host: String,
    /// What is still missing; none: nothing the management layer knows of.
    pub lacks: Option<VpnLacks>,
    /// The devices that were put out and may still get in, by name: their host has not said yet that it let go of them. Within
    /// two reports, some twenty seconds, it has, unless nobody hears from it.
    pub still_in: Vec<String>,
    /// The certificate the designer shows there; none: none yet, or nobody said.
    pub certificate: Option<CertificateView>,
    /// Why there is none, or no new one.
    pub problem: Option<WayProblemView>,
}

/// What keeps devices out.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum VpnLacks {
    /// The management layer has no login, or listens where its own computer does not reach it.
    Login,
    /// It runs on no host of the cloud, or that has no link.
    Home,
    /// The host the devices go to has no link yet.
    Link,
    /// The agent of that host is too old, or was not heard of yet.
    Agent,
}

impl From<Lacks> for VpnLacks {
    fn from(lacks: Lacks) -> Self {
        match lacks {
            Lacks::Login => VpnLacks::Login,
            Lacks::Home => VpnLacks::Home,
            Lacks::Link => VpnLacks::Link,
            Lacks::Agent => VpnLacks::Agent,
        }
    }
}

impl VpnView {
    pub(crate) fn of(workspace: &Workspace, vpn: &Vpn) -> Self {
        let home = workspace.cloud().home.as_deref().unwrap_or_default();
        let WebView { certificate, problem, .. } = WebView::of(workspace, &vpn.name, home);
        let lacks = workspace.entry_lacks(vpn).map(Into::into);
        let still_in = workspace.still_in().map(str::to_owned).collect();
        VpnView { name: vpn.name.clone(), host: vpn.host.clone(), lacks, still_in, certificate, problem }
    }
}

/// A device that is let in.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeviceView {
    /// Its id.
    pub id: String,
    /// What people call it.
    pub name: String,
    /// The public half of its key.
    pub key: String,
    /// Its address in the cloud.
    #[schema(value_type = String, example = "10.202.1.0")]
    pub address: std::net::Ipv4Addr,
    /// The networks and machines rules let it to. Its configuration needs them in `AllowedIPs`, beside what every device has.
    pub routes: Vec<String>,
}

impl DeviceView {
    pub(crate) fn of(workspace: &Workspace, device: &Device) -> Self {
        let Device { id, name, key, address } = device.clone();
        DeviceView { routes: workspace.cloud().device_routes(&id), id, name, key, address }
    }
}

/// Where devices are to get in.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewVpn {
    /// The name the designer gets for them: in a zone of the cloud, and nothing else has it.
    #[schema(example = "cloud.example.org")]
    pub name: String,
    /// The host they link themselves to, by id: a gateway with an address that is reached from everywhere.
    pub host: String,
}

/// A device to let in.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewDevice {
    /// What to call it.
    #[schema(example = "MacBook")]
    pub name: String,
    /// The public half of its key. The private half stays where it was made.
    pub key: String,
}

/// What to call a device from now on.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeviceName {
    /// The name.
    pub name: String,
}

/// What a device runs on: each sets its name server another way.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "snake_case")]
pub enum DeviceSystem {
    /// iOS and iPadOS, or Android: the app of WireGuard. While it is on, it asks the cloud for all names.
    Phone,
    /// macOS, with the app of WireGuard.
    Mac,
    /// Linux, with `wg-quick` and systemd-resolved.
    Linux,
    /// Windows, with the program of WireGuard.
    Windows,
}

/// How a device on one system is set up.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct SetupView {
    /// The system.
    pub system: DeviceSystem,
    /// The configuration of WireGuard. In place of the private key it has `PRIVATE_KEY_OF_THIS_DEVICE`.
    pub configuration: String,
    /// What to run there once besides, as an administrator; none: nothing.
    pub command: Option<String>,
}

/// How a device is set up on every system.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DeviceSetup {
    /// What it then opens.
    #[schema(example = "https://cloud.example.org")]
    pub url: String,
    /// One for each system.
    pub systems: Vec<SetupView>,
}

/// The name has passed `uflosc_core::domain`, so it has nothing in it a shell would read.
fn setups(name: &str, device: &Device, way: &WayIn) -> Vec<SetupView> {
    let (routes, address) = (way.routes.join(", "), device.address);
    let configuration = |more: &str| {
        format!(
            "[Interface]\nPrivateKey = {PRIVATE_KEY}\nAddress = {address}/32\n{more}\n[Peer]\nPublicKey = {}\n\
             Endpoint = {}\nAllowedIPs = {routes}\n",
            way.key, way.endpoint
        )
    };
    let view = |system, more: &str, command| SetupView { system, configuration: configuration(more), command };
    let split = format!("PostUp = resolvectl dns %i {VPN_NAMES}; resolvectl domain %i ~{name}\n");
    let mac = format!("sudo mkdir -p /etc/resolver && echo 'nameserver {VPN_NAMES}' | sudo tee /etc/resolver/{name}");
    let windows = format!("Add-DnsClientNrptRule -Namespace '{name}' -NameServers '{VPN_NAMES}'");
    vec![
        view(DeviceSystem::Phone, &format!("DNS = {VPN_NAMES}\n"), None),
        view(DeviceSystem::Mac, "", Some(mac)),
        view(DeviceSystem::Linux, &split, None),
        view(DeviceSystem::Windows, "", Some(windows)),
    ]
}

/// Lets devices of people in: they link themselves to a host with WireGuard and find the designer there under a name that
/// has an address for nobody else. Needs a login. For administrators.
#[utoipa::path(put, path = "/api/v1/vpn", request_body = NewVpn,
    responses((status = 200, body = VpnView), (status = 404, body = Problem), (status = 409, body = Problem), (status = 422, body = Problem)))]
pub(crate) async fn set_vpn(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewVpn>,
) -> Result<Json<VpnView>> {
    let vpn = Vpn { name: plain(&new.name), host: new.host };
    let mut workspace = server.workspace();
    workspace.change(&actor, Change::VpnSet { vpn: Some(vpn.clone()) })?;
    Ok(Json(VpnView::of(&workspace, &vpn)))
}

/// Ends the way in. Its devices have to be put out first. For administrators.
#[utoipa::path(delete, path = "/api/v1/vpn", responses((status = 204), (status = 409, body = Problem)))]
pub(crate) async fn remove_vpn(State(server): State<Server>, Who(actor): Who) -> Result<StatusCode> {
    server.workspace().change(&actor, Change::VpnSet { vpn: None })?;
    Ok(StatusCode::NO_CONTENT)
}

/// Lets a device in. It reaches the designer and nothing else until a rule says so. For administrators.
#[utoipa::path(post, path = "/api/v1/devices", request_body = NewDevice,
    responses((status = 201, body = Device), (status = 409, body = Problem), (status = 422, body = Problem)))]
pub(crate) async fn add_device(
    State(server): State<Server>,
    Who(actor): Who,
    Json(new): Json<NewDevice>,
) -> Result<(StatusCode, Json<Device>)> {
    let device = server.workspace().set_device(&actor, &new_id(), &new.name, Some(&new.key))?;
    Ok((StatusCode::CREATED, Json(device)))
}

/// Calls a device something else. For administrators.
#[utoipa::path(put, path = "/api/v1/devices/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    request_body = DeviceName, responses((status = 200, body = Device), (status = 404, body = Problem),
        (status = 409, body = Problem), (status = 412, body = Problem), (status = 422, body = Problem)))]
pub(crate) async fn set_device(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
    Json(new): Json<DeviceName>,
) -> Result<Json<Device>> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    Ok(Json(workspace.set_device(&actor, &id, &new.name, None)?))
}

/// Puts a device out, with the rules about it: for one that was lost. Its host lets go of it with its next report, within
/// seconds. For administrators.
#[utoipa::path(delete, path = "/api/v1/devices/{id}", params(("id" = String, Path), ("If-Match" = Option<String>, Header, description = MEANT)),
    responses((status = 204), (status = 404, body = Problem), (status = 412, body = Problem)))]
pub(crate) async fn remove_device(
    State(server): State<Server>,
    Who(actor): Who,
    meant: Meant,
    Path(id): Path<String>,
) -> Result<StatusCode> {
    let mut workspace = server.workspace();
    meant.holds(&workspace, &id)?;
    workspace.change(&actor, Change::DeviceRemoved { id })?;
    Ok(StatusCode::NO_CONTENT)
}

/// How a device is set up as things are now: with a new rule about it, it needs the routes in here again.
#[utoipa::path(get, path = "/api/v1/devices/{id}/setup", params(("id" = String, Path)),
    responses((status = 200, body = DeviceSetup), (status = 404, body = Problem), (status = 409, body = Problem)))]
pub(crate) async fn device_setup(
    State(server): State<Server>,
    _: Who,
    Path(id): Path<String>,
) -> Result<Json<DeviceSetup>> {
    let workspace = server.workspace();
    let cloud = workspace.cloud();
    let device = cloud.devices.get(&id).ok_or_else(|| DomainError::Missing("device", id.clone()))?;
    let name = cloud.vpn.as_ref().map(|vpn| &vpn.name);
    let (Some(name), Some(way)) = (name, workspace.device_entry(device)) else {
        let text = "the host devices go to has no link yet: wait for its agent";
        return Err(ApiError::new(StatusCode::CONFLICT, text));
    };
    Ok(Json(DeviceSetup { url: format!("https://{name}"), systems: setups(name, device, &way) }))
}
