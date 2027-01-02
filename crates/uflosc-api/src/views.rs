// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the API takes and shows, where it is not a type of the domain itself.

use std::collections::BTreeMap;

use serde::{Deserialize, Serialize};
use utoipa::{IntoParams, ToSchema};

use crate::{DeviceView, VpnView};
use uflosc_core::{
    Announcement, Arch, Change, Copied, Difference, Driver, Dynamic, Host, HostSystem, Network, Outside, Picture,
    Place, Port, Preview, Provider, Reach, Record, RecordData, Redirect, Rule, Service, Side, System, Transfer,
    TsigAlgorithm, Updates, Vm, Way, Why,
};
use uflosc_protocol::{Facts, HostFacts, Machine, UPDATES_PATH};
use uflosc_service::{
    Delegation, Entry, Event, EventAbout, EventState, FoundBy, Handed, Leads, NewKey, NewProvider, Password, Presence,
    Secret, Vouched, Workspace,
};

/// An error: what was refused or went wrong.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct Problem {
    /// What happened, in English.
    pub error: String,
    /// The field of the request it is about, if it is about one: `name`, or `ways.0.name` for the first of several. Empty
    /// ones are not counted. The names of a name server stand under their zone: `name_servers.example.org`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[schema(example = "ways.0.name")]
    pub field: Option<String>,
}

/// What a description would change, and how the cloud would look.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct PreviewView {
    /// What would change.
    #[serde(flatten)]
    pub preview: Preview,
    /// The cloud as it would be, to draw it.
    pub picture: Picture,
}

/// How to sign in.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LoginView {
    /// Whether this cloud wants a login. Without one it answers its own computer only.
    pub login: bool,
    /// The provider that signs people in.
    pub issuer: Option<String>,
    /// The application of the command line there; none if it cannot sign anybody in.
    pub client_id: Option<String>,
}

/// Who decides who gets in.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum AccessSource {
    /// Nobody: without a login the cloud answers its own computer only, and whoever sits there is an administrator.
    Local,
    /// A provider other than kernoid, which says the roles.
    Login,
    /// kernoid: the roles of its project.
    Kernoid,
}

/// Who gets in, and where that is decided. uflosc itself keeps no list of people.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AccessView {
    /// Who decides.
    pub source: AccessSource,
    /// The page where roles are given; none: uflosc does not know it.
    pub manage_url: Option<String>,
}

/// Who asks.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct MeView {
    /// What to call them.
    pub name: Option<String>,
    /// Their address, if the login says it and has checked it.
    pub email: Option<String>,
    /// `viewer`, `operator` or `admin`.
    pub role: String,
    /// Whether they may open the consoles of machines, where they are root: every admin, and nobody else.
    pub console: bool,
    /// Whether they logged in – and can log out.
    pub login: bool,
    /// The id of their account, which stays when the name changes: the same as `by` in the history. None without a login.
    pub account: Option<String>,
    /// The page where they look after their account; none: uflosc does not know it.
    pub account_url: Option<String>,
}

/// A system whose agent has joined.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GuestView {
    /// Unique in the cloud.
    pub id: String,
    /// What it is called where it runs.
    pub name: String,
    /// The machine of the plan it is.
    pub vm: Option<String>,
    /// Whether its agent reported lately.
    pub online: bool,
    /// When it did last, in milliseconds since 1970; none since the start of the server.
    pub seen_ms: Option<u64>,
    /// What it said.
    pub facts: Option<Facts>,
    /// Whether it has applied the settings of its machine.
    pub settled: bool,
    /// Why not.
    pub problem: Option<String>,
}

/// The agent on a host.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HostAgentView {
    /// The host.
    pub host: String,
    /// Whether it reported lately.
    pub online: bool,
    /// When it did last, in milliseconds since 1970; none since the start of the server.
    pub seen_ms: Option<u64>,
    /// What it said.
    pub facts: Option<HostFacts>,
    /// The machines it made, also those no longer in the plan.
    pub machines: Vec<Machine>,
    /// Whether it enforces the rules and closed networks as they are now, for the machines it has or that link
    /// themselves to it; none: it cannot.
    pub ruled: Option<bool>,
}

/// A place in the designer.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct PlaceView {
    /// Of what.
    pub id: String,
    /// Where.
    #[serde(flatten)]
    pub place: Place,
}

/// A name server of a zone. It is entered where the domain above the zone is managed: `zone NS name` and `name A address`.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NameServerView {
    /// Its name in the zone. The host keeps it as long as it has the zone, or until others are chosen for it. A host that
    /// has several is here once for each.
    #[schema(example = "ns.cloud.example.org")]
    pub name: String,
    /// The host it is.
    pub host: String,
    /// The address of IPv4 it answers at.
    #[schema(value_type = String, example = "203.0.113.7")]
    pub address: std::net::Ipv4Addr,
    /// Its address of IPv6, for a record `AAAA` beside the `A`.
    #[schema(value_type = Option<String>, example = "2a01:db8::7")]
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// Whether its agent said that it answers with signatures.
    pub signed: bool,
    /// Whether its agent lets others fetch zones with a key. One from before lets nobody fetch any, not even by the address.
    pub keys: bool,
}

/// A name server of a zone that is no host of the cloud. It is entered where the domain above the zone is managed, without
/// an address.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ForeignServerView {
    /// Its name.
    #[schema(example = "ns.example.net")]
    pub name: String,
    /// Why others would not believe it if the zone had its entry for DNSSEC; none: they would.
    pub problem: Option<String>,
}

/// A zone of DNS the cloud answers for.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ZoneView {
    /// The domain name.
    #[schema(example = "cloud.example.org")]
    pub name: String,
    /// Its name servers.
    pub servers: Vec<NameServerView>,
    /// Its name servers that are no hosts of the cloud: the records `NS` of the zone itself.
    pub foreign: Vec<ForeignServerView>,
    /// The data of the record `DS`, to be entered where the domain above is managed – once all name servers answer with
    /// signatures, and not before. None while one that is no host of the cloud does not, or was not asked yet.
    #[schema(example = "4711 13 2 9F86D081884C7D659A2FEAA0C55AD015A3BF4F1B2B0B822CD15D6C15B0F00A08")]
    pub ds: Option<String>,
    /// The data of the record `DNSKEY`, for those who ask for that instead.
    pub dnskey: Option<String>,
    /// Its name servers whose address changes by itself, as hosts. Where the domain above is managed nobody follows that: after
    /// the next change the zone is not found until somebody enters the new address there. Better is a host that stays where
    /// it is.
    pub changing: Vec<String>,
    /// How it is entered where the domain above is managed.
    pub delegation: DelegationView,
}

impl ZoneView {
    /// A zone of the plan; none: there is none of this name.
    pub(crate) fn of(workspace: &Workspace, zone: &str) -> Option<Self> {
        workspace.cloud().name_servers.get(zone)?;
        let servers = workspace.cloud().servers_of(zone).filter_map(|(name, host)| {
            let said = workspace.host_presence().get(&host.id);
            let signed = said.is_some_and(|said| said.facts.zones.iter().any(|there| there == zone));
            let keys = said.is_some_and(|said| said.keeps_keys());
            let (place, host) = (workspace.located(host), host.id.clone());
            Some(NameServerView { name, host, address: place.ipv4?, ipv6: place.ipv6, signed, keys })
        });
        let foreign = workspace.foreign_servers(zone).map(|(name, known)| ForeignServerView {
            name: name.to_owned(),
            problem: known.map_or_else(|| Some("it was not asked yet".to_owned()), |known| known.problem.clone()),
        });
        let foreign: Vec<_> = foreign.collect();
        let believed = foreign.iter().all(|server| server.problem.is_none());
        let trust = workspace.trust(zone).filter(|_| believed);
        let (ds, dnskey) = trust.map(|trust| (trust.ds, trust.dnskey)).unzip();
        let delegation = workspace.delegation(zone).into();
        let changing = workspace.cloud().changing_servers(zone).map(|host| host.id.clone()).collect();
        Some(ZoneView { name: zone.to_owned(), servers: servers.collect(), foreign, ds, dnskey, changing, delegation })
    }
}

/// Somebody elsewhere who may fetch a zone as a whole.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct TransferView {
    /// Unique in the cloud.
    pub id: String,
    /// The zone.
    pub zone: String,
    /// What to call them.
    pub name: String,
    /// From where they fetch it; none: from everywhere, with a key.
    #[schema(value_type = Vec<String>, example = json!(["203.0.113.7"]))]
    pub addresses: Vec<std::net::IpAddr>,
    /// Whom to tell of changes.
    #[schema(value_type = Vec<String>, example = json!(["203.0.113.7"]))]
    pub notify: Vec<std::net::IpAddr>,
    /// The keys they show themselves with, any one of them. None: whoever has one of the addresses is believed.
    pub keys: Vec<KeyView>,
}

/// A key for fetching a zone, without its secret: nobody gets that here.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct KeyView {
    /// Its name, the same at both name servers.
    #[schema(example = "k0a1b2c3d4e5f.example.org")]
    pub name: String,
    /// What it is for.
    pub algorithm: TsigAlgorithm,
}

impl TransferView {
    pub(crate) fn of(transfer: &Transfer) -> Self {
        let Transfer { id, zone, name, addresses, notify, keys } = transfer.clone();
        let keys = KeyView::all(&keys);
        TransferView { id, zone, name, addresses, notify, keys }
    }
}

/// Who may fetch a zone, and the secrets that were made for that.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct TransferMade {
    /// Who may.
    pub transfer: TransferView,
    /// The secrets of the keys that were made now. They are not shown again.
    pub secrets: Vec<SecretView>,
}

/// The secret of a key, this once.
#[derive(Clone, Serialize, ToSchema)]
pub struct SecretView {
    /// The name of the key.
    pub name: String,
    /// What it is for.
    pub algorithm: TsigAlgorithm,
    /// The secret, in base64.
    pub secret: String,
}

impl std::fmt::Debug for SecretView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("SecretView").field("name", &self.name).finish_non_exhaustive()
    }
}

impl TransferMade {
    pub(crate) fn of(transfer: &Transfer, secrets: &[(String, Secret)]) -> Self {
        let secrets = shown(&transfer.keys, secrets);
        TransferMade { transfer: TransferView::of(transfer), secrets }
    }
}

/// Somebody elsewhere who is to fetch a zone, or how it should be.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewTransfer {
    /// The zone.
    pub zone: String,
    /// What to call them, such as the name of their company.
    pub name: String,
    /// From where they fetch it, at most 8; with a key it may be empty: from everywhere.
    #[serde(default)]
    #[schema(example = json!(["203.0.113.7"]))]
    pub addresses: Vec<String>,
    /// Whom to tell of changes, at most 8.
    #[serde(default)]
    #[schema(example = json!(["203.0.113.7"]))]
    pub notify: Vec<String>,
    /// All keys they are to have, at most two: one, and the next one while it changes. Without any, whoever has one of the
    /// addresses gets the zone, and an address can be forged or given to others.
    #[serde(default)]
    pub keys: Vec<NewKeyView>,
}

/// A key to make, to take over, or to keep.
#[derive(Clone, Deserialize, ToSchema)]
pub struct NewKeyView {
    /// Its name; none: one is made up. Of a key that is there already, the name alone keeps it.
    #[serde(default)]
    pub name: Option<String>,
    /// What it is for; none: `hmac-sha256`. MD5 and SHA-1 are not taken.
    #[serde(default)]
    pub algorithm: Option<TsigAlgorithm>,
    /// The secret in base64, if somebody else made it; none: a new one is made, and is in the answer.
    #[serde(default)]
    pub secret: Option<String>,
}

impl std::fmt::Debug for NewKeyView {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewKeyView").field("name", &self.name).finish_non_exhaustive()
    }
}

/// A field that is not right, and why.
type Wrong = (String, uflosc_core::DomainError);

pub(crate) fn plain(name: &str) -> String {
    name.trim().trim_end_matches('.').to_lowercase()
}

fn addresses(field: &str, texts: Vec<String>) -> Result<Vec<std::net::IpAddr>, Wrong> {
    let mut all: Vec<std::net::IpAddr> = Vec::new();
    for (at, text) in texts.iter().map(|text| text.trim()).filter(|text| !text.is_empty()).enumerate() {
        let wrong = uflosc_core::DomainError::Size("an address such as 203.0.113.7 or 2001:db8::7");
        let address = text.parse().map_err(|_| (format!("{field}.{at}"), wrong))?;
        if !all.contains(&address) {
            all.push(address);
        }
    }
    Ok(all)
}

fn keys(keys: Vec<NewKeyView>) -> Result<Vec<NewKey>, Wrong> {
    let key = |(at, key): (usize, NewKeyView)| {
        let secret = key.secret.filter(|secret| !secret.trim().is_empty());
        let secret = secret.map(|secret| Secret::read(&secret)).transpose();
        let secret = secret.map_err(|error| (format!("keys.{at}.secret"), error))?;
        Ok(NewKey { name: key.name.as_deref().map(plain), algorithm: key.algorithm, secret })
    };
    keys.into_iter().enumerate().map(key).collect()
}

/// The secrets that were made, with what their keys are for.
fn shown(keys: &[uflosc_core::TsigKey], secrets: &[(String, Secret)]) -> Vec<SecretView> {
    let algorithm = |name: &str| keys.iter().find(|key| key.name == name).map(|key| key.algorithm);
    let secret = |(name, secret): &(String, Secret)| SecretView {
        name: name.clone(),
        algorithm: algorithm(name).unwrap_or_default(),
        secret: secret.reveal(),
    };
    secrets.iter().map(secret).collect()
}

impl KeyView {
    fn all(keys: &[uflosc_core::TsigKey]) -> Vec<Self> {
        keys.iter().map(|key| KeyView { name: key.name.clone(), algorithm: key.algorithm }).collect()
    }
}

impl NewTransfer {
    pub(crate) fn transfer(self, id: String) -> Result<(Transfer, Vec<NewKey>), Wrong> {
        let keys = keys(self.keys)?;
        let transfer = Transfer {
            id,
            zone: plain(&self.zone),
            name: self.name.trim().to_owned(),
            addresses: addresses("addresses", self.addresses)?,
            notify: addresses("notify", self.notify)?,
            keys: vec![],
        };
        Ok((transfer, keys))
    }
}

/// A zone of DNS that is managed elsewhere. Hosts fetch it from there and answer for it as it is.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CopyView {
    /// Unique in the cloud.
    pub id: String,
    /// The zone.
    pub zone: String,
    /// The hosts that answer for it, and how they are doing with it.
    pub hosts: Vec<CopyHostView>,
    /// The name servers it is fetched from. They alone may say that it is new.
    #[schema(value_type = Vec<String>, example = json!(["203.0.113.7"]))]
    pub from: Vec<std::net::IpAddr>,
    /// The keys both sides show themselves with, any one of them. None: the addresses are believed.
    pub keys: Vec<KeyView>,
}

/// How a host is doing with a zone that is managed elsewhere.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CopyHostView {
    /// The host.
    pub host: String,
    /// The address it answers at, to be entered where the zone is managed.
    #[schema(value_type = Option<String>, example = "203.0.113.8")]
    pub address: Option<std::net::Ipv4Addr>,
    /// Its address of IPv6, if it has one.
    #[schema(value_type = Option<String>)]
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// The serial number of what it answers with; none: it has not got the zone.
    pub serial: Option<u32>,
    /// When it last heard that this is the newest, in milliseconds since 1970.
    pub checked_ms: Option<u64>,
    /// It did not hear that for so long that it does not answer for the zone any more.
    pub expired: bool,
    /// Why it does not get the zone; none: it does, or has only just begun.
    pub problem: Option<String>,
}

impl CopyView {
    pub(crate) fn of(workspace: &Workspace, copy: &Copied) -> Self {
        let Copied { id, zone, hosts, from, keys } = copy;
        let host = |host: &String| {
            let (known, said) = (workspace.cloud().hosts.get(host), workspace.host_presence().get(host));
            let states = said.map(|said| said.copies.as_deref());
            let state = states.flatten().and_then(|states| states.iter().find(|state| state.id == *id)).cloned();
            let problem = match states {
                None => Some("its agent has not said anything yet".to_owned()),
                Some(None) => Some("its agent is too old for that: update uflosc there".to_owned()),
                Some(Some(_)) => state.as_ref().and_then(|state| state.problem.clone()),
            };
            CopyHostView {
                host: host.clone(),
                address: known.and_then(|host| workspace.located(host).ipv4),
                ipv6: known.and_then(|host| workspace.located(host).ipv6),
                serial: state.as_ref().and_then(|state| state.serial),
                checked_ms: state.as_ref().and_then(|state| state.checked_ms),
                expired: state.is_some_and(|state| state.expired),
                problem,
            }
        };
        let hosts = hosts.iter().map(host).collect();
        CopyView { id: id.clone(), zone: zone.clone(), hosts, from: from.clone(), keys: KeyView::all(keys) }
    }
}

/// A zone that is fetched from elsewhere, and the secrets that were made for that.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct CopyMade {
    /// The zone.
    pub copy: CopyView,
    /// The secrets of the keys that were made now. They are not shown again.
    pub secrets: Vec<SecretView>,
}

impl CopyMade {
    pub(crate) fn of(workspace: &Workspace, copy: &Copied, secrets: &[(String, Secret)]) -> Self {
        CopyMade { copy: CopyView::of(workspace, copy), secrets: shown(&copy.keys, secrets) }
    }
}

/// A zone that is managed elsewhere and is to be fetched, or how that should be.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewCopy {
    /// The zone.
    #[schema(example = "example.org")]
    pub zone: String,
    /// The hosts that are to answer for it, 1 to 4, by id. Each needs an address that is reached from everywhere.
    pub hosts: Vec<String>,
    /// The name servers it is fetched from, 1 to 8 addresses. They alone may say that it is new.
    #[schema(example = json!(["203.0.113.7"]))]
    pub from: Vec<String>,
    /// All keys both sides are to have, at most two: one, and the next one while it changes. Without any, whoever has one of
    /// the addresses is believed, and an address can be forged or given to others.
    #[serde(default)]
    pub keys: Vec<NewKeyView>,
}

impl NewCopy {
    pub(crate) fn copy(self, id: String) -> Result<(Copied, Vec<NewKey>), Wrong> {
        let (zone, from, new) = (plain(&self.zone), addresses("from", self.from)?, keys(self.keys)?);
        Ok((Copied { id, zone, hosts: self.hosts, from, keys: vec![] }, new))
    }
}

/// How a zone is entered where the domain above it is managed. Its own name servers are asked, every hour, and every five
/// minutes while something is not as it should be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DelegationView {
    /// When that was looked up last, in milliseconds since 1970; none: not yet.
    pub checked_ms: Option<u64>,
    /// What came of it.
    pub state: DelegationState,
    /// The name servers entered there.
    #[schema(example = json!(["ns.cloud.example.org"]))]
    pub found: Vec<String>,
    /// What the entry for DNSSEC there says; none: it is not known.
    pub ds: Option<DsState>,
    /// What is wrong, in English.
    pub problem: Option<String>,
}

/// Whether a zone is entered above as the plan says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum DelegationState {
    /// Exactly the name servers of the plan, with their addresses.
    Right,
    /// Others, not all, or with another address.
    Other,
    /// Nothing is entered.
    Missing,
    /// Nobody was asked yet, or nobody could tell.
    Unknown,
}

/// What the entry for DNSSEC above a zone says.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum DsState {
    /// There is none.
    None,
    /// The key of the zone.
    Right,
    /// Another key: whoever checks signatures finds nothing in the zone.
    Wrong,
}

impl From<Delegation> for DelegationView {
    fn from(said: Delegation) -> Self {
        let state = match said.handed {
            Handed::Right => DelegationState::Right,
            Handed::Other => DelegationState::Other,
            Handed::Nowhere => DelegationState::Missing,
            Handed::Unknown => DelegationState::Unknown,
        };
        let ds = said.vouched.map(|vouched| match vouched {
            Vouched::None => DsState::None,
            Vouched::Right => DsState::Right,
            Vouched::Wrong => DsState::Wrong,
        });
        DelegationView { checked_ms: said.checked_ms, state, found: said.found, ds, problem: said.problem }
    }
}

/// A web address, and how it is doing.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WayView {
    /// The domain name.
    #[schema(example = "www.example.org")]
    pub name: String,
    /// The machine it belongs to.
    pub vm: String,
    /// The host that takes its requests.
    pub host: String,
    /// The certificate that host shows for it; none: it has none, or its agent did not say.
    pub certificate: Option<CertificateView>,
    /// Why there is none, or no new one.
    pub problem: Option<WayProblemView>,
    /// Where it leads for others.
    pub dns: WayDnsView,
}

/// A certificate.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CertificateView {
    /// Who made it.
    #[schema(example = "Let's Encrypt")]
    pub issuer: String,
    /// From when it is good, in milliseconds since 1970.
    pub not_before_ms: u64,
    /// Until when.
    pub not_after_ms: u64,
}

/// What went wrong the last time a host asked for a certificate.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WayProblemView {
    /// What, in English, as the web server of the host says it.
    pub text: String,
    /// When, in milliseconds since 1970; none: its agent is from before and does not say it.
    pub time_ms: Option<u64>,
}

/// Where a web address leads for others: as the resolver of the management layer finds it, every hour, and every five
/// minutes while it is not as it should be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WayDnsView {
    /// When that was looked up last, in milliseconds since 1970; none: not yet.
    pub checked_ms: Option<u64>,
    /// What came of it.
    pub state: WayDnsState,
    /// The addresses it was found at.
    #[schema(value_type = Vec<String>, example = json!(["203.0.113.7"]))]
    pub found: Vec<std::net::IpAddr>,
}

/// Whether a web address leads to its host.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum WayDnsState {
    /// To its host, and nowhere else.
    Here,
    /// Somewhere else, or also somewhere else.
    Elsewhere,
    /// It has no address.
    Missing,
    /// Nobody was asked yet, or nobody could tell.
    Unknown,
}

/// How a name is doing that leads to a host for web requests.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct WebView {
    /// The domain name.
    pub name: String,
    /// The host that takes its requests.
    pub host: String,
    /// The certificate that host shows; none: it has none yet, its agent is not heard from, or is from before and cannot tell.
    pub certificate: Option<CertificateView>,
    /// Why there is no certificate, or no new one.
    pub problem: Option<WayProblemView>,
    /// Where it leads.
    pub dns: WayDnsView,
}

impl WebView {
    pub(crate) fn of(workspace: &Workspace, name: &str, host: &str) -> Self {
        let facts = workspace.host_presence().get(host).map(|said| &said.facts);
        let certificate = facts.and_then(|facts| facts.certificates.iter().find(|one| one.name == name));
        let problem = facts.and_then(|facts| facts.ways.iter().find(|one| one.name == name));
        let looked = workspace.way_leads(name);
        let state = match looked.leads {
            Leads::Here => WayDnsState::Here,
            Leads::Elsewhere => WayDnsState::Elsewhere,
            Leads::Nowhere => WayDnsState::Missing,
            Leads::Unknown => WayDnsState::Unknown,
        };
        WebView {
            name: name.to_owned(),
            host: host.to_owned(),
            certificate: certificate.map(|one| CertificateView {
                issuer: one.issuer.clone(),
                not_before_ms: one.not_before_ms,
                not_after_ms: one.not_after_ms,
            }),
            problem: problem.map(|one| WayProblemView { text: one.problem.clone(), time_ms: one.time_ms }),
            dns: WayDnsView { checked_ms: looked.checked_ms, state, found: looked.found },
        }
    }
}

/// Names that lead to a web address elsewhere, and how each is doing.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct RedirectView {
    /// What was planned.
    #[serde(flatten)]
    pub redirect: Redirect,
    /// How every one of its names is doing, in their order.
    pub web: Vec<WebView>,
}

impl RedirectView {
    pub(crate) fn of(workspace: &Workspace, redirect: &Redirect) -> Self {
        let web = redirect.names.iter().map(|name| WebView::of(workspace, name, &redirect.host));
        RedirectView { redirect: redirect.clone(), web: web.collect() }
    }
}

/// Names to send on to a web address elsewhere, or how that should be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewRedirect {
    /// The whole domain names. In a zone of a host they get their addresses by themselves, also the zone itself.
    #[schema(example = json!(["example.org", "www.example.org"]))]
    pub names: Vec<String>,
    /// Where they lead: a web address with `https://` or `http://`, without a user or a password.
    #[schema(example = "https://www.example.com")]
    pub target: String,
    /// The host that takes the requests: one with an endpoint.
    pub host: String,
    /// Whether the path and the query go along, behind the target. They do unless it says no.
    #[serde(default = "along")]
    pub path: bool,
    /// Whether browsers may remember it. They do for long, also after it was changed here.
    #[serde(default)]
    pub permanent: bool,
}

fn along() -> bool {
    true
}

impl NewRedirect {
    pub(crate) fn redirect(self, id: String) -> Redirect {
        let target = self.target.trim();
        // The name of a server means the same with capitals, what comes behind it does not.
        let name = target.find("://").map_or(0, |at| at + 3);
        let end = target[name..].find(['/', '?', '#']).map_or(target.len(), |at| name + at);
        Redirect {
            id,
            names: self.names.iter().map(|name| lowered(name)).filter(|name| !name.is_empty()).collect(),
            target: target[..end].to_lowercase() + &target[end..],
            host: self.host,
            path: self.path,
            permanent: self.permanent,
        }
    }
}

impl WayView {
    /// Every web address of the plan.
    pub(crate) fn all(workspace: &Workspace) -> impl Iterator<Item = Self> {
        let ways = workspace.cloud().vms.values().flat_map(|vm| vm.ways.iter().map(move |way| (vm, way)));
        ways.map(|(vm, way)| {
            let WebView { name, host, certificate, problem, dns } = WebView::of(workspace, &way.name, &way.host);
            WayView { name, vm: vm.id.clone(), host, certificate, problem, dns }
        })
    }
}

/// A machine that leaves for the internet through another host than its own.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct LeavingView {
    /// The machine.
    pub vm: String,
    /// The host it leaves through.
    pub through: String,
    /// Why it does not, in English; none: nothing is known to be wrong.
    pub problem: Option<String>,
}

impl LeavingView {
    fn of(workspace: &Workspace, vm: &Vm) -> Option<Self> {
        let (through, problem) = (vm.leaves_through.clone()?, workspace.leaves_problem(vm));
        Some(LeavingView { vm: vm.id.clone(), through, problem })
    }
}

/// A name whose address a device elsewhere reports, such as a router at home.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct DynamicView {
    /// Unique in the cloud.
    pub id: String,
    /// The whole domain name.
    #[schema(example = "home.example.org")]
    pub name: String,
    /// The user name the device shows itself with.
    pub user: String,
    /// Its address of IPv4, as it was reported.
    #[schema(value_type = Option<String>, example = "198.51.100.7")]
    pub ipv4: Option<std::net::Ipv4Addr>,
    /// Its address of IPv6, likewise.
    #[schema(value_type = Option<String>, example = "2001:db8::7")]
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// Since when it has these, in milliseconds since 1970; none: it has reported nothing yet.
    pub changed_ms: Option<u64>,
    /// When it reported last; none: not since the management layer started.
    pub seen_ms: Option<u64>,
    /// Why what it said last was not taken, in English.
    pub problem: Option<String>,
}

impl DynamicView {
    pub(crate) fn of(workspace: &Workspace, dynamic: &Dynamic) -> Self {
        let (known, said) = (workspace.reported(&dynamic.id), workspace.said(&dynamic.id));
        DynamicView {
            id: dynamic.id.clone(),
            name: dynamic.name.clone(),
            user: dynamic.user.clone(),
            ipv4: known.and_then(|known| known.ipv4),
            ipv6: known.and_then(|known| known.ipv6),
            changed_ms: known.map(|known| known.changed_ms),
            seen_ms: said.map(|said| said.at_ms),
            problem: said.and_then(|said| said.problem.clone()),
        }
    }
}

/// A name whose address a device is to report.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewDynamic {
    /// The whole domain name, in a zone of the cloud. It has no other address.
    #[schema(example = "home.example.org")]
    pub name: String,
}

impl NewDynamic {
    pub(crate) fn name(&self) -> String {
        plain(&self.name)
    }
}

/// A name whose address a device reports, and the password that was made for that.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct DynamicMade {
    /// The name.
    pub dynamic: DynamicView,
    /// The password of the device. It is not shown again.
    pub password: String,
    /// Where it reports; none: no place for that is in the plan yet.
    #[schema(example = "https://dyn.example.org/nic/update")]
    pub url: Option<String>,
}

impl DynamicMade {
    pub(crate) fn of(workspace: &Workspace, (dynamic, password): (Dynamic, String)) -> Self {
        let url = workspace.cloud().updates.as_ref().map(updates_url);
        DynamicMade { dynamic: DynamicView::of(workspace, &dynamic), password, url }
    }
}

fn updates_url(updates: &Updates) -> String {
    format!("https://{}{UPDATES_PATH}", updates.name)
}

/// Where devices elsewhere report their address.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct UpdatesView {
    /// The domain name.
    #[schema(example = "dyn.example.org")]
    pub name: String,
    /// The host that takes the reports and passes them on.
    pub host: String,
    /// The whole address, for the device.
    #[schema(example = "https://dyn.example.org/nic/update")]
    pub url: String,
    /// Whether the management layer takes them. Otherwise it was started without an address for that.
    pub listens: bool,
    /// The certificate that host shows for it; none: it has none, or its agent did not say, or is too old for this.
    pub certificate: Option<CertificateView>,
    /// Why there is none, or no new one.
    pub problem: Option<WayProblemView>,
    /// Where it leads for others.
    pub dns: WayDnsView,
}

impl UpdatesView {
    pub(crate) fn of(workspace: &Workspace, updates: &Updates, listens: bool) -> Self {
        let WebView { certificate, problem, dns, .. } = WebView::of(workspace, &updates.name, &updates.host);
        let (name, host, url) = (updates.name.clone(), updates.host.clone(), updates_url(updates));
        UpdatesView { name, host, url, listens, certificate, problem, dns }
    }
}

/// Where devices elsewhere are to report their address.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewUpdates {
    /// The domain name: one of its own, which nothing else has.
    #[schema(example = "dyn.example.org")]
    pub name: String,
    /// The host that takes the reports, by id. It needs an address that is reached from everywhere.
    pub host: String,
}

impl From<NewUpdates> for Updates {
    fn from(new: NewUpdates) -> Self {
        Updates { name: plain(&new.name), host: new.host }
    }
}

/// A name at a provider elsewhere that leads to a host whose address changes. The host tells the provider each new one.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AnnouncementView {
    /// Unique in the cloud.
    pub id: String,
    /// The host.
    pub host: String,
    /// The name.
    pub name: String,
    /// How the provider is told, if that is over the web.
    pub web: Option<AnnouncedWebView>,
    /// The same, if that is by an update of DNS.
    pub dns: Option<AnnouncedDnsView>,
    /// The addresses the provider took last.
    #[schema(value_type = Vec<String>, example = json!(["198.51.100.7"]))]
    pub addresses: Vec<std::net::IpAddr>,
    /// When, in milliseconds since 1970; none: never yet.
    pub told_ms: Option<u64>,
    /// Why it did not take the newest ones, in English.
    pub problem: Option<String>,
    /// It refused in a way that will not change by itself: it is not told again until somebody changes something here.
    pub stopped: bool,
}

/// A provider that is told over the web, in the protocol all of them speak (dyndns2). Nobody sees the password.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AnnouncedWebView {
    /// Where.
    pub url: String,
    /// The user name there.
    pub user: String,
}

/// A provider that is told by an update of DNS (RFC 2136).
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AnnouncedDnsView {
    /// The name server.
    pub server: String,
    /// The zone.
    pub zone: String,
    /// The key.
    pub key: KeyView,
}

impl AnnouncementView {
    pub(crate) fn of(workspace: &Workspace, one: &Announcement) -> Self {
        let told = workspace.told(one).cloned();
        let (web, dns) = match &one.to {
            Provider::Web { url, user, .. } => (Some(AnnouncedWebView { url: url.clone(), user: user.clone() }), None),
            Provider::Dns { server, zone, key } => {
                let key = KeyView { name: key.name.clone(), algorithm: key.algorithm };
                (None, Some(AnnouncedDnsView { server: server.clone(), zone: zone.clone(), key }))
            }
        };
        AnnouncementView {
            id: one.id.clone(),
            host: one.host.clone(),
            name: one.name.clone(),
            web,
            dns,
            told_ms: told.as_ref().and_then(|told| told.told_ms),
            stopped: told.as_ref().is_some_and(|told| told.stopped),
            problem: told.as_ref().and_then(|told| told.problem.clone()),
            addresses: told.map(|told| told.addresses).unwrap_or_default(),
        }
    }
}

/// A name at a provider elsewhere, and the secret that was made for it.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct AnnouncementMade {
    /// The name.
    pub announcement: AnnouncementView,
    /// The secret of the key, if it was made now. It is not shown again.
    pub secrets: Vec<SecretView>,
}

impl AnnouncementMade {
    pub(crate) fn of(workspace: &Workspace, one: &Announcement, secrets: &[(String, Secret)]) -> Self {
        let keys = match &one.to {
            Provider::Dns { key, .. } => std::slice::from_ref(key),
            Provider::Web { .. } => &[],
        };
        AnnouncementMade { announcement: AnnouncementView::of(workspace, one), secrets: shown(keys, secrets) }
    }
}

/// A name at a provider elsewhere a host is to tell its address for, or how that should be: either `web` or `dns`.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewAnnouncement {
    /// The host, by id. Its address has to be one that changes.
    pub host: String,
    /// The whole domain name.
    #[schema(example = "home.example.net")]
    pub name: String,
    /// Over the web.
    #[serde(default)]
    pub web: Option<NewAnnouncedWeb>,
    /// By an update of DNS.
    #[serde(default)]
    pub dns: Option<NewAnnouncedDns>,
}

/// A provider to tell over the web.
#[derive(Clone, Deserialize, ToSchema)]
pub struct NewAnnouncedWeb {
    /// Where, without a question: that is added.
    #[schema(example = "https://dyn.example.net/nic/update")]
    pub url: String,
    /// The user name there.
    pub user: String,
    /// The password. Left out, it stays as it is, as long as the address and the user name do.
    #[serde(default)]
    pub password: Option<String>,
}

impl std::fmt::Debug for NewAnnouncedWeb {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("NewAnnouncedWeb").field("url", &self.url).finish_non_exhaustive()
    }
}

/// A provider to tell by an update of DNS.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct NewAnnouncedDns {
    /// The name server that takes them, by address or by name.
    #[schema(example = "203.0.113.5")]
    pub server: String,
    /// The zone the name is in.
    #[schema(example = "example.net")]
    pub zone: String,
    /// The key it knows this cloud by.
    pub key: NewKeyView,
}

impl NewAnnouncement {
    pub(crate) fn provider(self) -> Result<(String, String, NewProvider), Wrong> {
        let to = match (self.web, self.dns) {
            (Some(NewAnnouncedWeb { url, user, password }), None) => {
                let password = password.filter(|password| !password.is_empty()).map(Password);
                NewProvider::Web { url: url.trim().to_owned(), user: user.trim().to_owned(), password }
            }
            (None, Some(NewAnnouncedDns { server, zone, key })) => {
                let key = keys(vec![key]).map_err(|(field, error)| (field.replace("keys.0", "dns.key"), error))?;
                let key = key.into_iter().next().unwrap_or_default();
                NewProvider::Dns { server: plain(&server), zone: plain(&zone), key }
            }
            _ => return Err(("web".into(), uflosc_core::DomainError::Size("either `web` or `dns`"))),
        };
        Ok((self.host, plain(&self.name), to))
    }
}

/// Who said where a host is whose address changes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize, ToSchema)]
#[serde(rename_all = "lowercase")]
pub enum FoundByView {
    /// Its own network card.
    Card,
    /// Another host, which hears it from there.
    Host,
    /// The service elsewhere that is in the plan.
    Service,
}

/// Where a host is whose address changes by itself. Everything that leads to it follows: web addresses, the names of its
/// zones, and the links of the other hosts.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChangingView {
    /// The host.
    pub host: String,
    /// Its address of IPv4 now: where it was found last, before that the one of the plan.
    #[schema(value_type = Option<String>, example = "198.51.100.7")]
    pub ipv4: Option<std::net::Ipv4Addr>,
    /// Its address of IPv6, if the plan has one.
    #[schema(value_type = Option<String>, example = "2001:db8::7")]
    pub ipv6: Option<std::net::Ipv6Addr>,
    /// Since when it is there, in milliseconds since 1970; none: it was not found yet.
    pub changed_ms: Option<u64>,
    /// Who says so now; none: nobody.
    pub by: Option<FoundByView>,
    /// Why others do not reach it there, or nobody knows where it is, in English.
    pub problem: Option<String>,
}

impl ChangingView {
    fn of(workspace: &Workspace, host: &Host) -> Option<Self> {
        host.changing.as_ref()?;
        let (place, found) = (workspace.located(host), workspace.found(host));
        let by = found.by.map(|by| match by {
            FoundBy::Card => FoundByView::Card,
            FoundBy::Host => FoundByView::Host,
            FoundBy::Service => FoundByView::Service,
        });
        let (id, changed_ms) = (host.id.clone(), workspace.moved_ms(host));
        Some(ChangingView { host: id, ipv4: place.ipv4, ipv6: place.ipv6, changed_ms, by, problem: found.problem })
    }
}

/// The whole cloud.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct CloudView {
    /// Which version of uflosc answers.
    pub version: String,
    /// The identity of its key.
    pub identity: String,
    /// Who asks.
    pub me: MeView,
    /// Whether agents can join: the server has an address for them.
    pub agents: bool,
    /// The networks.
    pub networks: Vec<Network>,
    /// The virtual machines.
    pub vms: Vec<Vm>,
    /// The rules: what else than open networks allows.
    pub rules: Vec<Rule>,
    /// The records of DNS somebody wrote into the zones of the hosts.
    pub records: Vec<Record>,
    /// The zones of DNS the hosts answer for.
    pub zones: Vec<ZoneView>,
    /// Who elsewhere may fetch which of them. Nobody else may.
    pub transfers: Vec<TransferView>,
    /// The zones of DNS that are managed elsewhere, which hosts fetch from there and answer for as they are. Nothing can be
    /// entered in them here.
    pub copies: Vec<CopyView>,
    /// The names in these zones whose address a device elsewhere reports.
    pub dynamics: Vec<DynamicView>,
    /// Where such devices report; none: nowhere.
    pub updates: Option<UpdatesView>,
    /// The web addresses of the machines, and how they are doing.
    pub ways: Vec<WayView>,
    /// The names that lead to a web address elsewhere, and how they are doing.
    pub redirects: Vec<RedirectView>,
    /// Where devices of people get in; none: nowhere.
    #[serde(default)]
    #[schema(required = true)]
    pub vpn: Option<VpnView>,
    /// Whether they can be let in at all: the management layer has a login.
    #[serde(default)]
    #[schema(required = true)]
    pub vpn_offered: bool,
    /// Those devices.
    #[serde(default)]
    #[schema(required = true)]
    pub devices: Vec<DeviceView>,
    /// The hosts.
    pub hosts: Vec<Host>,
    /// Where those hosts are now whose address changes by itself.
    pub changing: Vec<ChangingView>,
    /// The machines that leave for the internet through another host.
    #[serde(default)]
    #[schema(required = true)]
    pub leaving: Vec<LeavingView>,
    /// The names at providers elsewhere that those hosts tell their address for.
    pub announcements: Vec<AnnouncementView>,
    /// The host the management layer runs on, if it is one.
    pub home: Option<String>,
    /// The systems that have joined.
    pub guests: Vec<GuestView>,
    /// The agents on the hosts.
    pub host_agents: Vec<HostAgentView>,
    /// Where things are drawn.
    pub places: Vec<PlaceView>,
    /// Whether the consoles of machines can be opened at all.
    pub consoles_on: bool,
    /// The console of every machine.
    pub consoles: Vec<ConsoleView>,
    /// The last text that was applied; none: never one.
    pub applied: Option<AppliedView>,
    /// Which version every network, machine, rule, record, transfer, copy, dynamic, announcement, redirect, device and host is, by id: for `If-Match` when one is changed or
    /// removed. It changes with what a request can write, not with `power` or the key of a link.
    pub revisions: BTreeMap<String, String>,
}

/// The console of a machine.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ConsoleView {
    /// The machine.
    pub vm: String,
    /// Whether it is switched on for this machine. It also has to be for the cloud.
    pub on: bool,
    /// Why it cannot be opened now; none: it can, by whoever may.
    pub problem: Option<String>,
    /// Who has it open, as the history calls them; none: nobody. One at a time can.
    pub by: Option<String>,
}

/// What opens the console of a machine, once.
#[derive(Clone, Serialize, ToSchema)]
pub struct ConsoleTicket {
    /// For `ticket` in the address of the WebSocket.
    pub ticket: String,
    /// Until when it counts, in milliseconds since 1970.
    pub expires_ms: u64,
}

impl std::fmt::Debug for ConsoleTicket {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("ConsoleTicket").field("expires_ms", &self.expires_ms).finish_non_exhaustive()
    }
}

/// Whether the consoles of machines can be opened, or that of one.
#[derive(Debug, Clone, Deserialize, ToSchema)]
pub struct ConsolesSwitch {
    /// Whether they can. Without this nobody may, and those that are open are closed.
    pub on: bool,
}

/// The last text that was made the plan.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AppliedView {
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
    /// How many networks, machines, rules and redirects are different since.
    pub changes: usize,
}

/// What was changed since a text was applied, and how that looks.
#[derive(Debug, Clone, Serialize, ToSchema)]
pub struct SinceView {
    /// When it was applied, in milliseconds since 1970.
    pub time_ms: u64,
    /// The changes since.
    pub changes: Vec<Difference>,
    /// Which machines reach others differently since.
    pub reach: Vec<Reach>,
    /// The cloud as it is, with what is gone since, to draw it.
    pub picture: Picture,
}

impl CloudView {
    /// The cloud of a workspace as `me` sees it.
    /// `agents` and `listens`: whether the server has an address for agents, and one for devices that report theirs. `user`:
    /// who has the console of a machine open.
    pub fn of(
        workspace: &Workspace,
        me: MeView,
        (agents, listens): (bool, bool),
        now_ms: u64,
        user: impl Fn(&str) -> Option<String>,
    ) -> Self {
        let cloud = workspace.cloud();
        let consoles = cloud.vms.keys().map(|vm| ConsoleView {
            vm: vm.clone(),
            on: !cloud.no_console.contains(vm),
            problem: workspace.console_problem(vm).map(str::to_owned),
            by: user(vm).map(|by| workspace.who(&by).unwrap_or(by)),
        });
        let guests = cloud.guests.values().map(|guest| {
            let presence: Option<&Presence> = workspace.presence().get(&guest.id);
            GuestView {
                id: guest.id.clone(),
                name: guest.name.clone(),
                vm: guest.vm.clone(),
                online: presence.is_some_and(|presence| presence.online(now_ms)),
                seen_ms: presence.map(|presence| presence.seen_ms),
                facts: presence.map(|presence| presence.facts.clone()),
                settled: presence.is_some_and(|presence| presence.settled),
                problem: presence.and_then(|presence| presence.problem.clone()),
            }
        });
        let host_agents = cloud.host_agents.keys().map(|host| {
            let presence = workspace.host_presence().get(host);
            HostAgentView {
                host: host.clone(),
                online: presence.is_some_and(|presence| presence.online(now_ms)),
                seen_ms: presence.map(|presence| presence.seen_ms),
                facts: presence.map(|presence| presence.facts.clone()),
                machines: presence.map(|presence| presence.machines.clone()).unwrap_or_default(),
                ruled: workspace.ruled(host),
            }
        });
        CloudView {
            version: env!("CARGO_PKG_VERSION").to_owned(),
            identity: workspace.identity(),
            me,
            agents,
            networks: cloud.networks.values().cloned().collect(),
            vms: cloud.vms.values().cloned().collect(),
            rules: cloud.rules.values().cloned().collect(),
            records: cloud.records.values().cloned().collect(),
            zones: cloud.name_servers.keys().filter_map(|zone| ZoneView::of(workspace, zone)).collect(),
            transfers: cloud.transfers.values().map(TransferView::of).collect(),
            copies: cloud.copies.values().map(|copy| CopyView::of(workspace, copy)).collect(),
            dynamics: cloud.dynamics.values().map(|one| DynamicView::of(workspace, one)).collect(),
            updates: cloud.updates.as_ref().map(|updates| UpdatesView::of(workspace, updates, listens)),
            ways: WayView::all(workspace).collect(),
            redirects: cloud.redirects.values().map(|one| RedirectView::of(workspace, one)).collect(),
            vpn: cloud.vpn.as_ref().map(|vpn| VpnView::of(workspace, vpn)),
            vpn_offered: workspace.is_offered(),
            devices: cloud.devices.values().map(|device| DeviceView::of(workspace, device)).collect(),
            hosts: cloud.hosts.values().cloned().collect(),
            changing: cloud.hosts.values().filter_map(|host| ChangingView::of(workspace, host)).collect(),
            leaving: cloud.vms.values().filter_map(|vm| LeavingView::of(workspace, vm)).collect(),
            announcements: cloud.announcements.values().map(|one| AnnouncementView::of(workspace, one)).collect(),
            home: cloud.home.clone(),
            guests: guests.collect(),
            host_agents: host_agents.collect(),
            consoles_on: !cloud.consoles_off,
            consoles: consoles.collect(),
            places: cloud.places.iter().map(|(id, place)| PlaceView { id: id.clone(), place: *place }).collect(),
            revisions: [
                cloud.networks.keys().collect::<Vec<_>>(),
                cloud.vms.keys().collect(),
                cloud.rules.keys().collect(),
                cloud.records.keys().collect(),
                cloud.transfers.keys().collect(),
                cloud.copies.keys().collect(),
                cloud.dynamics.keys().collect(),
                cloud.announcements.keys().collect(),
                cloud.redirects.keys().collect(),
                cloud.devices.keys().collect(),
                cloud.hosts.keys().collect(),
            ]
            .into_iter()
            .flatten()
            .filter_map(|id| Some((id.clone(), workspace.revision(id)?)))
            .collect(),
            applied: workspace
                .since_applied()
                .map(|(time_ms, since, _)| AppliedView { time_ms, changes: since.changes.len() }),
        }
    }
}

/// A change, as the history shows it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ChangeView {
    /// The number of its entry in the journal, from 1 on: for `before`. Changes made together have the same.
    pub entry: u64,
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
    /// Who: the subject of a login, a guest, or `local`.
    pub by: String,
    /// What to call them; none: nobody knows, or it is `local`.
    pub by_name: Option<String>,
    /// What, such as `vm_set`.
    pub kind: String,
    /// What it was about, by its name, also where it is gone since.
    pub what: String,
}

impl ChangeView {
    /// An entry of the journal of this workspace: one view for every change in it.
    pub fn of((number, time_ms, entry): &(u64, u64, Entry), workspace: &Workspace) -> Vec<Self> {
        let changes = match &entry.change {
            Change::Many { changes } => &changes[..],
            one => std::slice::from_ref(one),
        };
        let view = |change| {
            let (kind, what) = Self::about(change, workspace);
            let (by, by_name) = (entry.by.clone(), workspace.who(&entry.by));
            ChangeView { entry: *number, time_ms: *time_ms, by, by_name, kind: kind.into(), what }
        };
        changes.iter().map(view).collect()
    }

    fn about(change: &Change, workspace: &Workspace) -> (&'static str, String) {
        let name = |id: &str| workspace.name_of(id);
        let side = |side: &Side| match side {
            Side::Network { id } | Side::Vm { id } | Side::Device { id } => name(id),
        };
        match change {
            Change::NetworkSet { network } => ("network_set", network.name.clone()),
            Change::NetworkRemoved { id } => ("network_removed", name(id)),
            Change::VmSet { vm } => ("vm_set", vm.name.clone()),
            Change::VmRemoved { id } => ("vm_removed", name(id)),
            Change::RuleSet { rule } => ("rule_set", format!("{} → {}", side(&rule.from), side(&rule.to))),
            Change::RuleRemoved { id } => ("rule_removed", name(id)),
            Change::RecordSet { record } => ("record_set", record.name.clone()),
            Change::RecordRemoved { id } => ("record_removed", name(id)),
            Change::TransferSet { transfer } => ("transfer_set", transfer.called()),
            Change::TransferRemoved { id } => ("transfer_removed", name(id)),
            Change::CopySet { copy } => ("copy_set", copy.zone.clone()),
            Change::CopyRemoved { id } => ("copy_removed", name(id)),
            Change::DynamicSet { dynamic } => ("dynamic_set", dynamic.name.clone()),
            Change::DynamicRemoved { id } => ("dynamic_removed", name(id)),
            Change::UpdatesSet { updates } => {
                ("updates_set", updates.as_ref().map(|updates| updates.name.clone()).unwrap_or_default())
            }
            Change::AnnouncementSet { announcement } => ("announcement_set", announcement.name.clone()),
            Change::AnnouncementRemoved { id } => ("announcement_removed", name(id)),
            Change::RedirectSet { redirect } => ("redirect_set", redirect.called().to_owned()),
            Change::RedirectRemoved { id } => ("redirect_removed", name(id)),
            Change::VpnSet { vpn } => ("vpn_set", vpn.as_ref().map(|vpn| vpn.name.clone()).unwrap_or_default()),
            Change::DeviceSet { device } => ("device_set", device.name.clone()),
            Change::DeviceRemoved { id } => ("device_removed", name(id)),
            Change::HostSet { host } => ("host_set", host.name.clone()),
            Change::HostRemoved { id } => ("host_removed", name(id)),
            Change::GuestSet { guest } => ("guest_set", guest.name.clone()),
            Change::GuestRemoved { id } => ("guest_removed", name(id)),
            Change::HostAgentSet { host, .. } => ("host_agent_set", name(host)),
            Change::HostAgentRemoved { host } => ("host_agent_removed", name(host)),
            Change::HomeSet { host } => ("home_set", name(host)),
            Change::Moved { id, .. } => ("moved", name(id)),
            Change::ConsolesSet { vm: None, on } => (if *on { "consoles_on" } else { "consoles_off" }, String::new()),
            Change::ConsolesSet { vm: Some(vm), on } => (if *on { "console_on" } else { "console_off" }, name(vm)),
            Change::ConsoleOpened { vm, .. } => ("console_opened", name(vm)),
            Change::ConsoleClosed { vm, .. } => ("console_closed", name(vm)),
            Change::Many { changes } => ("many", changes.len().to_string()),
        }
    }
}

/// Which part of the history is asked for.
#[derive(Debug, Clone, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct HistoryQuery {
    /// Only what came before the entry with this number: the `entry` of the last change one has.
    #[serde(default)]
    pub before: Option<u64>,
    /// How many entries at most, 1 to 500; 100 without it.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// Something that happened by itself: nobody changed the cloud for it.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct EventView {
    /// Grows from one to the next: for `after`.
    pub id: u64,
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
    /// The host that said it, or that it is about, by its id; none: the agent in a machine did.
    pub host: Option<String>,
    /// About what.
    pub about: AboutView,
    /// How it is since.
    pub state: EventState,
    /// What is wrong, or what is being done, in the words of the agent.
    pub text: Option<String>,
}

/// What an event is about.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct AboutView {
    /// What it is.
    pub kind: EventAbout,
    /// Its id; of a web address the name, of a port the number.
    pub id: String,
    /// What it is or was called.
    pub name: String,
}

impl EventView {
    /// An event as it is shown, with names.
    pub fn of(event: Event, workspace: &Workspace) -> Self {
        let Event { id, time_ms, host, about: (kind, about), state, text } = event;
        let name = workspace.name_of(&about);
        EventView { id, time_ms, host, about: AboutView { kind, id: about, name }, state, text }
    }
}

/// Which events are asked for.
#[derive(Debug, Clone, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct EventQuery {
    /// Only what happened after the event with this `id`: the last one has.
    #[serde(default)]
    pub after: Option<u64>,
    /// How many at most, 1 to 2000: the latest of them; 500 without it.
    #[serde(default)]
    pub limit: Option<usize>,
}

/// A network to make, or how it should be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewNetwork {
    /// A label of DNS.
    pub name: String,
    /// Its addresses, such as `10.10.0.0/24`; without them a new network gets the next free ones.
    #[serde(default)]
    pub cidr: Option<String>,
    /// Whether its machines reach each other only where a rule allows it. Without it a new network is open, and one that is
    /// there stays as it is.
    #[serde(default)]
    pub closed: Option<bool>,
    /// What its machines reach outside the cloud. Without it a new network leads to the internet only, and one that is
    /// there stays as it is.
    #[serde(default)]
    pub outside: Option<Outside>,
}

/// A rule to make, or how it should be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewRule {
    /// Who begins.
    pub from: Side,
    /// Who is reached.
    pub to: Side,
    /// With what, 1 to 32.
    pub services: Vec<Service>,
    /// What it is for, on one line.
    #[serde(default)]
    pub note: String,
}

impl NewRule {
    pub(crate) fn rule(self, id: String) -> Rule {
        Rule { id, from: self.from, to: self.to, services: self.services, note: self.note.trim().to_owned() }
    }
}

/// How a description is to be applied.
#[derive(Debug, Clone, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ApplyQuery {
    /// The code of the preview somebody has looked at.
    pub preview: String,
    /// The names of the machines that may go, with commas between them. Others that would go stop all of it.
    #[serde(default)]
    pub remove: String,
    /// The names of machines to ask again to run, with commas between them: for those that were switched off by hand.
    #[serde(default)]
    pub start: String,
}

/// Who asks to reach whom.
#[derive(Debug, Clone, Serialize, Deserialize, IntoParams)]
#[into_params(parameter_in = Query)]
pub struct ReachQuery {
    /// The machine that begins.
    pub from: String,
    /// The machine that is reached, or an IPv4 address outside the cloud.
    pub to: String,
    /// With what: `tcp/5432`, `udp/53` or `ping`.
    #[param(example = "tcp/5432")]
    pub service: String,
}

/// Whether a machine may reach another, or an address.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct ReachView {
    /// Whether it may.
    pub allowed: bool,
    /// Why, or why not.
    pub why: Why,
}

/// A virtual machine to plan, or how it should be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewVm {
    /// A label of DNS.
    pub name: String,
    /// What runs in it.
    pub system: System,
    /// The architecture.
    pub arch: Arch,
    /// Processors.
    pub cpus: u32,
    /// Memory in MiB.
    pub memory_mib: u64,
    /// Disk in GiB.
    pub disk_gib: u64,
    /// The host it is meant for.
    #[serde(default)]
    pub host: Option<String>,
    /// The networks it is in; it gets an address in each.
    #[serde(default)]
    pub networks: Vec<String>,
    /// SSH public keys its agent lets in.
    #[serde(default)]
    pub ssh_keys: Vec<String>,
    /// The web addresses it is reached at from outside.
    #[serde(default)]
    pub ways: Vec<Way>,
    /// The ports of hosts that lead to it from outside, for TCP.
    #[serde(default)]
    pub ports: Vec<Port>,
    /// The host it leaves for the internet through, by id, and whose address others see then; null: the host it is on. Left
    /// out, a machine that is there keeps what it has.
    #[serde(default, deserialize_with = "said")]
    #[schema(value_type = Option<String>)]
    pub leaves_through: Option<Option<String>>,
    /// The recipe its host makes it from, such as `omaflake.nixos.neovim-minimal`.
    #[serde(default)]
    pub recipe: Option<String>,
}

/// Tells null from nothing at all.
fn said<'de, D: serde::Deserializer<'de>>(of: D) -> Result<Option<Option<String>>, D::Error> {
    Option::deserialize(of).map(Some)
}

/// A machine on or off.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewPower {
    /// Whether it should run.
    pub on: bool,
}

impl NewVm {
    pub(crate) fn vm(self, id: String) -> (Vm, Vec<String>) {
        let vm = Vm {
            id,
            name: self.name.trim().to_owned(),
            system: self.system,
            arch: self.arch,
            cpus: self.cpus,
            memory_mib: self.memory_mib,
            disk_gib: self.disk_gib,
            host: self.host,
            interfaces: Vec::new(),
            ssh_keys: self.ssh_keys.iter().map(|key| key.trim().to_owned()).filter(|key| !key.is_empty()).collect(),
            ways: self.ways.into_iter().map(|way| Way { name: way.name.trim().to_lowercase(), ..way }).collect(),
            ports: self.ports,
            leaves_through: self.leaves_through.flatten(),
            recipe: self.recipe.map(|name| name.trim().to_owned()).filter(|name| !name.is_empty()),
            power: None,
        };
        (vm, self.networks)
    }
}

/// A host to add, or how it is.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewHost {
    /// A label of DNS.
    pub name: String,
    /// Its system.
    pub system: HostSystem,
    /// Its architecture.
    pub arch: Arch,
    /// What runs its virtual machines.
    pub driver: Driver,
    /// Where every other host reaches it, such as `203.0.113.7:51820`; without one it goes to the others itself.
    #[serde(default)]
    pub endpoint: Option<String>,
    /// Its address of IPv6 on the internet, for web addresses and DNS, such as `2a01:db8::7`. Everybody has to reach it there.
    #[serde(default)]
    pub ipv6: Option<String>,
    /// The public key of its link, as `uflosc-host key` shows it. Needed only for a host that reaches the management layer
    /// through that link; the agents of others say it. Without one it stays as it is.
    #[serde(default)]
    pub link_key: Option<String>,
    /// The zones of DNS it answers for, such as `cloud.example.org`.
    #[serde(default)]
    pub zones: Vec<String>,
    /// What it is called as their name server, by zone: one to four names, short (`ns1`) or whole (`ns1.example.org`). None
    /// for a zone: the usual one, `ns`, or `ns2`, `ns3`, `ns4` at the next hosts. Left out altogether, they stay as they are:
    /// they are entered where the domain above is managed.
    #[serde(default)]
    #[schema(example = json!({ "example.org": ["ns1", "ns2"] }))]
    pub name_servers: Option<BTreeMap<String, Vec<String>>>,
    /// Whether its address changes by itself, as most at home do. Then `endpoint` and `ipv6` are where it is at first, and
    /// uflosc follows it from there. Left out, it stays as it is.
    #[serde(default)]
    pub changing: Option<bool>,
    /// A service elsewhere that answers with the address a question came from, and nothing else: for a host behind a router
    /// that no other host hears from outside. Empty: none. Left out, it stays as it is.
    #[serde(default)]
    #[schema(example = "https://address.example.net/")]
    pub address_service: Option<String>,
}

/// A domain name as the cloud keeps it.
fn lowered(name: &str) -> String {
    name.trim().trim_end_matches('.').to_lowercase()
}

impl NewHost {
    /// `before`: the host as it is, if there is one. Only the address of IPv6 can be wrong here already.
    pub(crate) fn host(&self, id: String, before: Option<&Host>) -> Result<Host, uflosc_core::DomainError> {
        let name = self.name.trim().to_owned();
        let zones: Vec<String> = self.zones.iter().map(|zone| lowered(zone)).filter(|zone| !zone.is_empty()).collect();
        let name_servers = match &self.name_servers {
            Some(asked) => {
                let named = |(zone, names): (&String, &Vec<String>)| {
                    let zone = lowered(zone);
                    let short = |name: &String| {
                        let name = lowered(name);
                        name.strip_suffix(&format!(".{zone}")).map(str::to_owned).unwrap_or(name)
                    };
                    let names: Vec<String> = names.iter().map(short).filter(|name| !name.is_empty()).collect();
                    (zone, names)
                };
                asked.iter().map(named).filter(|(_, names)| !names.is_empty()).collect()
            }
            None => {
                let mut kept = before.map(|host| host.name_servers.clone()).unwrap_or_default();
                kept.retain(|zone, _| zones.contains(zone));
                kept
            }
        };
        let ipv6 = self.ipv6.as_deref().map(str::trim).filter(|text| !text.is_empty());
        let ipv6 =
            ipv6.map(|text| text.parse().map_err(|_| uflosc_core::DomainError::Ipv6(text.into()))).transpose()?;
        let (system, arch, driver) = (self.system, self.arch, self.driver);
        let was = before.and_then(|host| host.changing.clone());
        let changing = self.changing.unwrap_or(was.is_some()).then(|| {
            let asks = self.address_service.as_deref().map(str::trim);
            let asks =
                asks.map_or_else(|| was.and_then(|was| was.asks), |new| (!new.is_empty()).then(|| new.to_owned()));
            uflosc_core::Changing { asks }
        });
        Ok(Host { id, name, system, arch, driver, link: None, ipv6, zones, name_servers, changing })
    }
}

/// A record of DNS to write, or how it should be.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewRecord {
    /// The whole domain name, in a zone of a host, such as `example.org` or `_dmarc.example.org`.
    pub name: String,
    /// What it says.
    pub data: RecordData,
}

impl NewRecord {
    /// Names as others write them, with capitals and a dot at the end, are taken too.
    pub(crate) fn record(self, id: String) -> Record {
        let plain = |name: String| match name.trim() {
            "." => ".".to_owned(),
            name => name.trim_end_matches('.').to_lowercase(),
        };
        let data = match self.data {
            RecordData::Cname { target } => RecordData::Cname { target: plain(target) },
            RecordData::Mx { preference, server } => RecordData::Mx { preference, server: plain(server) },
            RecordData::Srv { priority, weight, port, target } => {
                RecordData::Srv { priority, weight, port, target: plain(target) }
            }
            RecordData::Ns { server } => RecordData::Ns { server: plain(server) },
            RecordData::Txt { text } => RecordData::Txt { text: text.trim().to_owned() },
            RecordData::Caa { tag, value } => RecordData::Caa { tag, value: value.trim().to_owned() },
            // Long digests are given out in groups, and in capitals.
            RecordData::Tlsa { usage, selector, matching, digest } => {
                let digest = digest.split_whitespace().collect::<String>().to_lowercase();
                RecordData::Tlsa { usage, selector, matching, digest }
            }
            address => address,
        };
        Record { id, name: plain(self.name), data }
    }
}

/// An invite to open.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct NewInvite {
    /// The machine whose agent joins; without one, the machine of the same name, or none yet.
    #[serde(default)]
    pub vm: Option<String>,
    /// The host whose agent joins, instead of a machine's.
    #[serde(default)]
    pub host: Option<String>,
    /// How long it is open, 1 to 168 hours; 1 unless said.
    #[serde(default)]
    pub hours: Option<u64>,
}

/// An open invite. It is shown once.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct InviteView {
    /// The line to copy into the machine's settings. It holds a secret.
    pub invite: String,
    /// Until when, in milliseconds since 1970.
    pub until_ms: u64,
}

/// Which machine a guest is.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct GuestIs {
    /// The machine; none: not one of the plan.
    pub vm: Option<String>,
}

/// Which host the management layer runs on.
#[derive(Debug, Clone, Serialize, Deserialize, ToSchema)]
pub struct HomeIs {
    /// The host.
    pub host: String,
}
