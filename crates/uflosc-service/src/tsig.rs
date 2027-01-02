// SPDX-License-Identifier: AGPL-3.0-or-later
//! The secrets of the keys for fetching zones (TSIG). Whoever has one is taken for the name server it was made for, so it is
//! shown once at most, when it is made here. In the journal it is encrypted with a key that comes from the one of the cloud,
//! and on its way to a host sealed to that host alone: the orders for hosts are signed, but lie there as they are.

use std::{
    collections::BTreeMap,
    sync::{Mutex, PoisonError},
};

use aws_lc_rs::hkdf::{HKDF_SHA256, Salt};
use kernoid_codec::base64::STANDARD;
use kernoid_core::{base64url, from_base64url};
use kernoid_crypt::{
    pq::{self, HybridReceivingKey},
    seal, secret,
};
use uflosc_core::{DomainError, TsigAlgorithm, TsigKey};
use uflosc_protocol::{HOST, SealedKey, key_context};

/// Shorter ones can be guessed; longer ones than a block of SHA-512 gain nothing.
const SECRET: std::ops::RangeInclusive<usize> = 16..=128;

/// The secret of a key. It is neither printed nor written by accident.
#[derive(Clone, PartialEq, Eq)]
pub struct Secret(Vec<u8>);

impl std::fmt::Debug for Secret {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str("Secret(…)")
    }
}

impl Secret {
    /// A new one, as long as it should be.
    pub(crate) fn generate(algorithm: TsigAlgorithm) -> Result<Self, DomainError> {
        let mut bytes = vec![0; algorithm.bytes()];
        secret::fill(&mut bytes).map_err(|_| DomainError::Size("this computer gives no random numbers"))?;
        Ok(Secret(bytes))
    }

    /// One somebody else made, in base64 as name servers write it. The error does not repeat it.
    pub fn read(text: &str) -> Result<Self, DomainError> {
        let bytes = STANDARD.decode(text.trim()).ok().filter(|bytes| SECRET.contains(&bytes.len()));
        bytes.map(Secret).ok_or(DomainError::Size("the secret of a key is 16 to 128 bytes in base64"))
    }

    /// In base64, for the one time it is shown.
    pub fn reveal(&self) -> String {
        STANDARD.encode(&self.0)
    }
}

/// A key for the journal: everything about it is bound to its secret.
fn sealing(seed: &[u8]) -> Option<seal::Key> {
    let mut key = [0; seal::KEY_LEN];
    Salt::new(HKDF_SHA256, b"uflosc tsig")
        .extract(seed)
        .expand(&[b"journal"], HKDF_SHA256)
        .ok()?
        .fill(&mut key)
        .ok()?;
    Some(seal::Key::from_bytes(key))
}

/// A key as the journal has it.
pub(crate) fn sealed(
    seed: &[u8],
    name: &str,
    algorithm: TsigAlgorithm,
    secret: &Secret,
) -> Result<TsigKey, DomainError> {
    let sealed = sealing(seed).and_then(|key| seal::seal(&key, &key_context(name, algorithm.name()), &secret.0).ok());
    let sealed = sealed.ok_or(DomainError::Size("the secret cannot be encrypted here"))?;
    Ok(TsigKey { name: name.to_owned(), algorithm, sealed: base64url(&sealed) })
}

/// The keys as they were last sealed to a host: sealing is different every time, and new orders start a name server anew.
#[derive(Debug, Default)]
pub(crate) struct Handed(Mutex<BTreeMap<(String, String), Before>>);

/// What a key was sealed of and to, and what came of it.
type Before = (TsigKey, String, SealedKey);

impl Handed {
    /// A key for a host alone; none: it cannot be read, or the host has no key to seal it to.
    pub fn to(&self, seed: &[u8], host: &str, receiving: &str, key: &TsigKey) -> Option<SealedKey> {
        let mut handed = self.0.lock().unwrap_or_else(PoisonError::into_inner);
        let at = (host.to_owned(), key.name.clone());
        if let Some((before, to, sealed)) = handed.get(&at)
            && before == key
            && to == receiving
        {
            return Some(sealed.clone());
        }
        let context = key_context(&key.name, key.algorithm.name());
        let secret = seal::open(&sealing(seed)?, &context, &from_base64url(&key.sealed)?).ok()?;
        let to = HybridReceivingKey(from_base64url(receiving)?);
        let sealed = pq::seal(HOST, &to, &context, &secret).ok()?;
        let sealed = SealedKey {
            name: key.name.clone(),
            algorithm: key.algorithm.name().to_owned(),
            sealed: base64url(&sealed),
        };
        handed.insert(at, (key.clone(), receiving.to_owned(), sealed.clone()));
        Some(sealed)
    }
}

#[cfg(test)]
mod tests {
    use kernoid_crypt::pq::HybridKeys;

    use super::*;

    #[test]
    fn a_secret_is_read_by_one_host_only() {
        let secret = Secret::generate(TsigAlgorithm::Sha512).unwrap();
        assert_eq!((secret.0.len(), Secret::read(&secret.reveal()).unwrap() == secret), (64, true));
        assert_eq!(format!("{secret:?}"), "Secret(…)");
        for bad in ["", "short", "c2hvcnQ=", "not base64 at all, but long enough"] {
            let error = Secret::read(bad).unwrap_err().to_string();
            assert!(bad.is_empty() || !error.contains(bad), "{error}");
        }
        let key = sealed(&[7; 32], "a.example.org", TsigAlgorithm::Sha512, &secret).unwrap();
        assert!(!serde_json::to_string(&key).unwrap().contains(&secret.reveal()));
        let (host, other) = (HybridKeys::generate(HOST), HybridKeys::generate(HOST));
        let receiving = base64url(&host.receiving().0);
        let handed = Handed::default();
        let to = |seed: &[u8], key: &TsigKey| handed.to(seed, "gate", &receiving, key);
        let sent = to(&[7; 32], &key).unwrap();
        assert_eq!(to(&[7; 32], &key).unwrap(), sent, "the same as long as nothing changes");
        let bytes = from_base64url(&sent.sealed).unwrap();
        let context = key_context("a.example.org", "hmac-sha512");
        assert_eq!(host.open(&context, &bytes).unwrap(), secret.0);
        assert!(other.open(&context, &bytes).is_err() && host.open(b"another", &bytes).is_err());
        // Of another cloud, or under another name, it is nothing.
        let renamed = TsigKey { name: "b.example.org".into(), ..key.clone() };
        assert!(to(&[7; 32], &renamed).is_none() && Handed::default().to(&[8; 32], "gate", &receiving, &key).is_none());
    }
}
