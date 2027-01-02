// SPDX-License-Identifier: AGPL-3.0-or-later
//! What hosts tell providers elsewhere (`uflosc_core::Announcement`), and the passwords for that. They are treated like the
//! secrets of keys: encrypted in the journal, sealed to the one host that needs them, and never shown.

use uflosc_core::{Announcement, Change, DomainError, Host, Provider};
use uflosc_protocol::{Announced, Told, key_context};

use crate::{Actor, AppError, Made, NewKey, Result, Role, Workspace, tsig};

/// How a provider is to be told.
#[derive(Debug, Clone)]
pub enum NewProvider {
    /// Over the web.
    Web {
        /// Where.
        url: String,
        /// The user name there.
        user: String,
        /// The password; none: the one from before, if it is still for the same user at the same place.
        password: Option<Password>,
    },
    /// By an update of DNS.
    Dns {
        /// The name server.
        server: String,
        /// The zone.
        zone: String,
        /// The key.
        key: NewKey,
    },
}

/// A password for somebody else. It is neither printed nor written by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Password(pub String);

impl std::fmt::Debug for Password {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Password(…)")
    }
}

/// What a password is sealed with: it opens for the same user at the same place only, and as no key.
fn what_for(id: &str, url: &str, user: &str) -> (String, &'static str) {
    (format!("{id} {user} {url}"), "password")
}

fn wrong(field: &str, text: &'static str) -> AppError {
    AppError::Field { field: field.to_owned(), error: DomainError::Size(text) }
}

impl Workspace {
    /// Lets a host tell a provider elsewhere where it is, or changes how. Returns the secret of the key if one was made.
    pub fn set_announcement(
        &mut self,
        actor: &Actor,
        (id, host, name): (String, String, String),
        to: NewProvider,
    ) -> Result<(Announcement, Made)> {
        actor.needs(Role::Admin)?;
        let before = self.cloud.announcements.get(&id).map(|before| before.to.clone());
        let (to, made) = match to {
            NewProvider::Web { url, user, password } => {
                let sealed = match (password, before) {
                    (Some(Password(password)), _) => {
                        if password.is_empty() || password.len() > 1000 {
                            return Err(wrong("web.password", "a password of 1 to 1000 characters"));
                        }
                        let (of, kind) = what_for(&id, &url, &user);
                        let sealed = tsig::seal_for_journal(
                            &self.keys().seed()[..],
                            &key_context(&of, kind),
                            password.as_bytes(),
                        );
                        sealed.ok_or_else(|| wrong("web.password", "the password cannot be encrypted here"))?
                    }
                    (None, Some(Provider::Web { url: at, user: who, sealed })) if (&at, &who) == (&url, &user) => {
                        sealed
                    }
                    // Otherwise whoever changes the address would get the password sent there.
                    _ => {
                        return Err(wrong(
                            "web.password",
                            "the password is needed for another user or another address",
                        ));
                    }
                };
                (Provider::Web { url, user, sealed }, Vec::new())
            }
            NewProvider::Dns { server, zone, key } => {
                let known = match before {
                    Some(Provider::Dns { key, .. }) => vec![key],
                    _ => vec![],
                };
                let (mut keys, made) = self.make_keys(&zone, &known, vec![key]).map_err(|error| match error {
                    AppError::Field { field, error } => {
                        AppError::Field { field: field.replace("keys.0", "dns.key"), error }
                    }
                    other => other,
                })?;
                let key = keys.pop().ok_or_else(|| wrong("dns.key", "a key"))?;
                (Provider::Dns { server, zone, key }, made)
            }
        };
        let announcement = Announcement { id, host, name, to };
        self.change(actor, Change::AnnouncementSet { announcement: announcement.clone() })?;
        Ok((announcement, made))
    }

    /// What a host says of that; none: it did not say anything of it yet, or its agent cannot.
    pub fn told(&self, announcement: &Announcement) -> Option<&Told> {
        self.hosts.get(&announcement.host)?.told.iter().find(|told| told.id == announcement.id)
    }

    /// What a host is to tell. What it cannot take the secret of is left out.
    pub(crate) fn announcements(&self, host: &Host) -> Vec<uflosc_protocol::Announcement> {
        let receiving = self.hosts.get(&host.id).and_then(|host| host.receiving.as_deref());
        let addresses: Vec<_> = self.moved_ms(host).into_iter().flat_map(|_| self.located(host).all()).collect();
        let seed = self.keys().seed();
        let one = |one: &Announcement| {
            let to = match &one.to {
                Provider::Web { url, user, sealed } => {
                    let (of, kind) = what_for(&one.id, url, user);
                    let password = self.handed.hand(&seed[..], &host.id, receiving?, (&of, kind), sealed)?;
                    Announced::Web { url: url.clone(), user: user.clone(), password }
                }
                Provider::Dns { server, zone, key } => {
                    let key = self.handed.to(&seed[..], &host.id, receiving?, key)?;
                    Announced::Dns { server: server.clone(), zone: zone.clone(), key }
                }
            };
            let (id, name, revision) = (one.id.clone(), one.name.clone(), self.revision(&one.id)?);
            Some(uflosc_protocol::Announcement { id, revision, name, addresses: addresses.clone(), to })
        };
        self.cloud.announcements.values().filter(|one| one.host == host.id).filter_map(one).collect()
    }
}
