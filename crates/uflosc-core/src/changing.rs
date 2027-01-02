// SPDX-License-Identifier: AGPL-3.0-or-later
//! Hosts whose address changes by itself, as most at home do. The plan says that it does; where the host is now is measured
//! and no part of the plan.

use serde::{Deserialize, Serialize};

use crate::{Checked, Cloud, DomainError, Host, domain, misfit::misfit};

/// How the address of a host is found out. First it looks at its own network card, then the other hosts say from where it
/// talks to them.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Changing {
    /// A service elsewhere that answers with the address a question came from, and nothing else. None: nobody outside the
    /// cloud is asked.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    #[cfg_attr(feature = "schema", schema(example = "https://address.example.net/"))]
    pub asks: Option<String>,
}

/// Whether this is an address of the web with a certificate, without a user name in it.
pub(crate) fn web(text: &str) -> bool {
    let Some(rest) = text.strip_prefix("https://") else { return false };
    let host = rest.split(['/', '?', '#']).next().unwrap_or_default();
    let (name, port) = host.split_once(':').map_or((host, None), |(name, port)| (name, Some(port)));
    let plain = |b: u8| b.is_ascii_graphic() && !matches!(b, b'"' | b'<' | b'>' | b'\\' | b'^' | b'`' | b'{' | b'}');
    text.len() <= 255
        && text.bytes().all(plain)
        && domain(name)
        && port.is_none_or(|port| port.parse::<u16>().is_ok_and(|port| port > 0))
}

impl Cloud {
    pub(crate) fn check_changing(&self, host: &Host) -> Checked {
        let Some(changing) = &host.changing else { return Ok(()) };
        if !host.open() {
            // Where it is at first, and the port: both are in there.
            return misfit("endpoint", DomainError::Endpoint(String::new()));
        }
        match &changing.asks {
            Some(asks) if !web(asks) => misfit(
                "address_service",
                DomainError::Size("an address that starts with https://, without a user name"),
            ),
            _ => Ok(()),
        }
    }

    /// The hosts that answer for a zone and whose address changes: the domain above it does not follow.
    pub fn changing_servers<'a>(&'a self, zone: &'a str) -> impl Iterator<Item = &'a Host> {
        self.hosts.values().filter(move |host| host.changing.is_some() && host.zones.iter().any(|there| there == zone))
    }
}

#[cfg(test)]
mod tests {
    use super::web;

    #[test]
    fn a_service_is_asked_with_a_certificate_only() {
        for good in ["https://address.example.net", "https://address.example.net:8443/ip?format=text"] {
            assert!(web(good), "{good}");
        }
        for bad in [
            "",
            "http://example.net",
            "https://",
            "https://me:secret@example.net/",
            "https://example.net:0/",
            "https://a b.net/",
        ] {
            assert!(!web(bad), "{bad}");
        }
    }
}
