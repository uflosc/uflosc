// SPDX-License-Identifier: AGPL-3.0-or-later
//! Where devices elsewhere, such as a router at home, report their address: the protocol every provider of changing
//! addresses speaks (`dyndns2`), at an address of its own that knows this one path. A host of the cloud passes it on from
//! the internet, so neither the API nor the designer can be reached that way, whatever that host is told.

use std::net::{IpAddr, SocketAddr};

use axum::{
    Router,
    extract::{ConnectInfo, Query, State},
    http::{HeaderMap, StatusCode, Uri, header},
    response::{IntoResponse, Response},
    routing::get,
};
use kernoid_codec::base64::STANDARD;
use uflosc_protocol::UPDATES_PATH;
use uflosc_service::{Outcome, Reported, Stranger, now_ms};

use crate::Server;

/// How many names one request may be about. Every device has one.
const NAMES_MAX: usize = 20;

/// The one route. It is served with the address of whoever connects.
pub fn updates(server: Server) -> Router {
    Router::new()
        .route(UPDATES_PATH, get(update).head(|| async { StatusCode::METHOD_NOT_ALLOWED }))
        .fallback(|| async { StatusCode::NOT_FOUND })
        .with_state(server)
}

/// Who asks: a host of the cloud passes it on, and says for whom. It writes the last one in the list itself.
fn from(headers: &HeaderMap, peer: SocketAddr) -> IpAddr {
    let said = headers.get_all("x-forwarded-for").iter().next_back().and_then(|value| value.to_str().ok());
    let last = said.and_then(|value| value.rsplit(',').next());
    last.and_then(|address| address.trim().parse().ok()).unwrap_or_else(|| peer.ip())
}

fn credentials(headers: &HeaderMap) -> Option<(String, String)> {
    let sent = headers.get(header::AUTHORIZATION)?.to_str().ok()?;
    let (_, sent) = sent.split_once(' ').filter(|(kind, _)| kind.eq_ignore_ascii_case("basic"))?;
    let sent = String::from_utf8(STANDARD.decode(sent.trim()).ok()?).ok()?;
    sent.split_once(':').map(|(user, password)| (user.to_owned(), password.to_owned()))
}

/// What is asked for. A list with a comma is all the addresses a device has, also when a part of it is empty: so a router
/// writes that it has none of this kind.
fn reported(uri: &Uri) -> Reported {
    let (mut names, mut addresses) = (Vec::new(), None::<Vec<String>>);
    let mut all = false;
    let asked = Query::<Vec<(String, String)>>::try_from_uri(uri).map(|Query(asked)| asked).unwrap_or_default();
    for (key, value) in asked {
        match key.as_str() {
            "hostname" => names.extend(value.split(',').map(str::to_owned).filter(|name| !name.trim().is_empty())),
            "myip" | "myipv6" => {
                all |= value.contains(',');
                let some = value.split(',').map(str::trim).filter(|address| !address.is_empty()).map(str::to_owned);
                addresses.get_or_insert_default().extend(some);
            }
            _ => {}
        }
    }
    // Written down, but empty: the same as not at all, unless it says that these are all.
    let addresses = addresses.filter(|addresses| all || !addresses.is_empty());
    Reported { names, addresses, all }
}

/// One line for each name, as the protocol has it.
fn line(outcome: &Outcome) -> String {
    let with = |word: &str, addresses: &[IpAddr]| {
        let addresses: Vec<_> = addresses.iter().map(IpAddr::to_string).collect();
        format!("{word} {}", addresses.join(","))
    };
    match outcome {
        Outcome::Good(addresses) => with("good", addresses),
        Outcome::Unchanged(addresses) => with("nochg", addresses),
        Outcome::NoSuchName => "nohost".into(),
        Outcome::TooOften => "abuse".into(),
        Outcome::Refused => "911".into(),
    }
}

async fn update(
    State(server): State<Server>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    uri: Uri,
) -> Response {
    let text = |status: StatusCode, text: String| (status, [(header::CACHE_CONTROL, "no-store")], text).into_response();
    let stranger = || {
        let ask = [(header::WWW_AUTHENTICATE, "Basic realm=\"uflosc\"")];
        (ask, text(StatusCode::UNAUTHORIZED, "badauth".into())).into_response()
    };
    let Some((user, password)) = credentials(&headers) else { return stranger() };
    let reported = reported(&uri);
    if reported.names.len() > NAMES_MAX {
        return text(StatusCode::OK, "numhost".into());
    }
    let from = from(&headers, peer);
    let said = server.workspace().report_address((&user, &password), from, &reported, now_ms());
    match said {
        Err(Stranger::Wrong) => stranger(),
        Err(Stranger::TooOften) => text(StatusCode::TOO_MANY_REQUESTS, "abuse".into()),
        Ok(said) if said.is_empty() => text(StatusCode::OK, "notfqdn".into()),
        Ok(said) => text(StatusCode::OK, said.iter().map(line).collect::<Vec<_>>().join("\n")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_router_says_all_its_addresses_at_once() {
        let of = |query: &str| {
            let Reported { names, addresses, all } = reported(&format!("/nic/update?{query}").parse().unwrap());
            (names.join("+"), addresses.map(|all| all.join("+")), all)
        };
        let name = || "home.example.org".to_owned();
        assert_eq!(
            of("hostname=home.example.org&myip=9.9.9.9,2620:fe::9"),
            (name(), Some("9.9.9.9+2620:fe::9".into()), true)
        );
        assert_eq!(of("hostname=home.example.org&myip=9.9.9.9%2C"), (name(), Some("9.9.9.9".into()), true));
        assert_eq!(of("hostname=home.example.org&myip=9.9.9.9"), (name(), Some("9.9.9.9".into()), false));
        assert_eq!(of("system=dyndns&hostname=home.example.org&myip="), (name(), None, false));
        assert_eq!(of("hostname=home.example.org"), (name(), None, false));
        assert_eq!(of("hostname=home.example.org&myip=,"), (name(), Some(String::new()), true));
        assert_eq!(of("hostname=a.org,b.org").0, "a.org+b.org");
        assert_eq!(of("").0, "");
    }

    #[test]
    fn the_host_in_front_says_who_asks() {
        let peer: SocketAddr = "10.201.0.1:4000".parse().unwrap();
        let mut headers = HeaderMap::new();
        assert_eq!(from(&headers, peer), peer.ip());
        headers.insert("x-forwarded-for", "1.1.1.1, 9.9.9.9".parse().unwrap());
        assert_eq!(from(&headers, peer).to_string(), "9.9.9.9", "what others claim is before it");
    }
}
