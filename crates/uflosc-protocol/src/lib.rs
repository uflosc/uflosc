// SPDX-License-Identifier: AGPL-3.0-or-later
//! What the management layer of uflosc and its agents say to each other – no I/O.
//!
//! An agent joins with an [`Invite`], one line somebody copies into the machine's settings. The invite names the
//! cloud by the identity of its key, so the agent knows whom it talks to, even without TLS in between; its secret
//! never travels, only a proof made with it. From then on both sides sign every message ([`Envelope`]) with the
//! hybrid keys of `kernoid_crypt::pq`: the agent what it [`Report`]s, the cloud what it [`Orders`]. An agent asks, it
//! never listens. What is said is signed, not encrypted: over networks others can read, put TLS in front.

use kernoid_base::{Sha256Hash, base64url, from_base64url};
use kernoid_crypt::{
    Domain,
    pq::{HybridKeys, HybridVerifyingKey},
    secret,
};
use serde::{Deserialize, Serialize, de::DeserializeOwned};

/// What the keys of an agent are for.
pub const AGENT: Domain = Domain { label: "uflosc/agent", scheme: "uflosc" };

/// What the keys of a cloud are for: its journal and its answers to agents.
pub const CLOUD: Domain = Domain { label: "uflosc/cloud", scheme: "uflosc" };

/// How often an agent reports, in seconds.
pub const REPORT_EVERY_S: u64 = 30;

/// How far the clocks of an agent and its cloud may be apart, in milliseconds.
pub const CLOCK_SKEW_MS: u64 = 5 * 60 * 1000;

/// The path an agent joins at.
pub const JOIN_PATH: &str = "/api/v1/agent/join";

/// The path an agent reports at.
pub const REPORT_PATH: &str = "/api/v1/agent/report";

/// Why a message is refused.
#[derive(Debug, Clone, PartialEq, Eq, thiserror::Error)]
pub enum ProtocolError {
    /// An invite that is not one, or not whole.
    #[error("not an invite of uflosc – copy the whole line")]
    Invite,
    /// A message that cannot be read.
    #[error("the message cannot be read")]
    Format,
    /// A signature that is not the sender's.
    #[error("the signature is not valid")]
    Signature,
    /// The cloud that answered is not the one of the invite.
    #[error("this is not the cloud the invite is for")]
    Cloud,
    /// No randomness from the system.
    #[error("the system gives no randomness")]
    Random,
}

/// The mark in front of an invite, so that people and programs recognise one.
const INVITE_MARK: &str = "uflosc-invite-1.";

/// What lets one machine join: where the cloud is, which one it is, and a secret.
#[derive(Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Invite {
    /// Where agents reach the cloud, such as `http://192.168.1.10:18111`.
    pub url: String,
    /// Which invite it is.
    pub id: String,
    /// The secret, base64url.
    pub secret: String,
    /// The identity of the cloud's key.
    pub cloud: Sha256Hash,
}

impl std::fmt::Debug for Invite {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Invite").field("url", &self.url).field("id", &self.id).finish_non_exhaustive()
    }
}

impl Invite {
    /// The invite as one line.
    pub fn encode(&self) -> String {
        format!("{INVITE_MARK}{}", base64url(&serde_json::to_vec(self).expect("an invite is JSON")))
    }

    /// Reads the line.
    pub fn decode(line: &str) -> Result<Self, ProtocolError> {
        let data = line.trim().strip_prefix(INVITE_MARK).and_then(from_base64url).ok_or(ProtocolError::Invite)?;
        serde_json::from_slice(&data).map_err(|_| ProtocolError::Invite)
    }
}

/// What an agent sees of the machine it runs in.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
#[cfg_attr(feature = "schema", derive(utoipa::ToSchema))]
pub struct Facts {
    /// The name of the machine where it runs – the one omaflake gave it.
    pub vm: Option<String>,
    /// The computer it runs on, as omaflake says.
    pub host: Option<String>,
    /// Its own host name.
    pub hostname: String,
    /// The operating system with its version.
    pub system: String,
    /// The architecture, as Rust names it.
    pub arch: String,
    /// The address it reaches the cloud from.
    pub address: Option<String>,
    /// The version of the agent.
    pub agent: String,
}

impl Facts {
    /// What the machine is called: by omaflake, else by itself.
    pub fn name(&self) -> &str {
        self.vm.as_deref().unwrap_or(&self.hostname)
    }

    /// Whether no text is longer than it should be: it comes from a machine, and is kept and shown.
    pub fn is_short(&self) -> bool {
        let some = [&self.vm, &self.host, &self.address].into_iter().flatten();
        let mut all = some.chain([&self.hostname, &self.system, &self.arch, &self.agent]);
        all.all(|text| text.len() <= 255 && !text.chars().any(char::is_control))
    }
}

/// An agent asks to join.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Join {
    /// The invite's id.
    pub invite: String,
    /// When, in milliseconds since 1970.
    pub time_ms: u64,
    /// The machine.
    pub facts: Facts,
}

/// The cloud lets an agent in.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Welcome {
    /// The guest's id from now on.
    pub guest: String,
    /// The [`Join::time_ms`] this answers.
    pub answers_ms: u64,
}

/// An agent says how things are.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Report {
    /// The guest.
    pub guest: String,
    /// When, in milliseconds since 1970; later than the one before.
    pub time_ms: u64,
    /// The machine.
    pub facts: Facts,
    /// The settings it has applied, by [`Settings::revision`].
    pub applied: Option<Sha256Hash>,
    /// Why the settings could not be applied.
    pub problem: Option<String>,
}

/// What the cloud wants a machine to be like. Deliberately a list of things an agent knows how to do, never commands.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Settings {
    /// The SSH public keys let in, besides those the machine has already.
    pub ssh_keys: Vec<String>,
}

impl Settings {
    /// Which settings these are.
    pub fn revision(&self) -> Sha256Hash {
        Sha256Hash::of(&serde_json::to_vec(self).expect("settings are JSON"))
    }
}

/// The cloud's answer to a report.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Orders {
    /// The guest they are for.
    pub guest: String,
    /// The [`Report::time_ms`] this answers.
    pub answers_ms: u64,
    /// How the machine should be; none: it does not belong to a machine of the cloud yet.
    pub settings: Option<Settings>,
}

/// A kind of message; its name is signed with it, so that one is never taken for another.
pub trait Message: Serialize + DeserializeOwned {
    /// The name.
    const NAME: &'static str;
}

impl Message for Join {
    const NAME: &'static str = "join";
}
impl Message for Welcome {
    const NAME: &'static str = "welcome";
}
impl Message for Report {
    const NAME: &'static str = "report";
}
impl Message for Orders {
    const NAME: &'static str = "orders";
}

/// A signed message.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Envelope {
    /// The message as JSON – signed as it is written here.
    pub body: String,
    /// The sender's verifying key, base64url.
    pub key: String,
    /// The hybrid signature, base64url.
    pub signature: String,
    /// With a [`Join`]: the proof that the sender has the invite's secret, base64url.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub proof: Option<String>,
}

fn signed_text(name: &str, body: &str) -> Vec<u8> {
    format!("uflosc {name} v1\0{body}").into_bytes()
}

/// What the proof of an invite covers: the message and the key that joins.
fn proven_text(body: &str, key: &str) -> Vec<u8> {
    format!("uflosc invite v1\0{key}\0{body}").into_bytes()
}

/// A verifying key as text.
pub fn key_text(key: &HybridVerifyingKey) -> String {
    base64url(&key.0)
}

impl Envelope {
    /// Signs a message.
    pub fn seal<M: Message>(message: &M, keys: &HybridKeys) -> Self {
        let body = serde_json::to_string(message).expect("a message is JSON");
        let signature = base64url(&keys.sign(&signed_text(M::NAME, &body)));
        Envelope { body, key: key_text(keys.verifying()), signature, proof: None }
    }

    /// Adds the proof that the sender has the secret of an invite.
    pub fn with_proof(mut self, secret: &str) -> Self {
        self.proof = Some(base64url(&secret::keyed(secret.as_bytes(), &proven_text(&self.body, &self.key))));
        self
    }

    /// Whether the sender has the secret of an invite.
    pub fn proves(&self, secret: &str) -> bool {
        let proof = self.proof.as_deref().and_then(from_base64url).unwrap_or_default();
        secret::eq(&proof, &secret::keyed(secret.as_bytes(), &proven_text(&self.body, &self.key)))
    }

    /// Reads the message without believing it: who is meant to have signed it may stand in it.
    pub fn peek<M: Message>(&self) -> Result<M, ProtocolError> {
        serde_json::from_str(&self.body).map_err(|_| ProtocolError::Format)
    }

    /// The message, if the key in the envelope signed it. Whose key that is, the caller has to know.
    pub fn open<M: Message>(&self, domain: Domain) -> Result<(M, HybridVerifyingKey), ProtocolError> {
        let key = HybridVerifyingKey(from_base64url(&self.key).ok_or(ProtocolError::Format)?);
        let signature = from_base64url(&self.signature).ok_or(ProtocolError::Format)?;
        if !key.verify(domain, &signed_text(M::NAME, &self.body), &signature) {
            return Err(ProtocolError::Signature);
        }
        Ok((self.peek()?, key))
    }
}

/// A new secret of an invite.
pub fn new_secret() -> Result<String, ProtocolError> {
    secret::token().map_err(|_| ProtocolError::Random)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn join() -> Join {
        Join { invite: "i".into(), time_ms: 1, facts: Facts::default() }
    }

    #[test]
    fn an_invite_is_one_line() {
        let cloud = Sha256Hash::of(b"key");
        let invite = Invite { url: "http://10.0.0.1:1".into(), id: "i".into(), secret: "s3cret".into(), cloud };
        let line = invite.encode();
        assert_eq!(Invite::decode(&format!(" {line}\n")).unwrap(), invite);
        assert_eq!(Invite::decode(&line[..line.len() - 5]), Err(ProtocolError::Invite));
        assert!(!format!("{invite:?}").contains("s3cret"));
    }

    #[test]
    fn a_changed_message_is_refused() {
        let keys = HybridKeys::generate(AGENT);
        let envelope = Envelope::seal(&join(), &keys);
        let (read, key) = envelope.open::<Join>(AGENT).unwrap();
        assert_eq!((read, &key), (join(), keys.verifying()));
        let changed = Envelope { body: envelope.body.replace("\"i\"", "\"j\""), ..envelope.clone() };
        assert_eq!(changed.open::<Join>(AGENT).unwrap_err(), ProtocolError::Signature);
        // Not in another role, not as another message.
        assert!(envelope.open::<Join>(CLOUD).is_err());
        assert_eq!(envelope.open::<Report>(AGENT).unwrap_err(), ProtocolError::Signature);
    }

    #[test]
    fn a_proof_holds_for_one_key_and_message() {
        let (mine, other) = (HybridKeys::generate(AGENT), HybridKeys::generate(AGENT));
        let envelope = Envelope::seal(&join(), &mine).with_proof("secret");
        assert!(envelope.proves("secret"));
        assert!(!envelope.proves("other"));
        assert!(!Envelope::seal(&join(), &mine).proves("secret"));
        // Somebody in between signs the same message with a key of their own.
        let stolen = Envelope { proof: envelope.proof, ..Envelope::seal(&join(), &other) };
        assert!(!stolen.proves("secret"));
    }
}
