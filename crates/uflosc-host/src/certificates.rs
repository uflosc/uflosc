// SPDX-License-Identifier: AGPL-3.0-or-later
//! Which certificates the web server of this host shows. It is asked like everybody asks it, at this computer: what
//! it answers counts, and nobody has to be let at its keys.

use std::{
    net::{Ipv4Addr, SocketAddr, TcpStream},
    sync::Arc,
    time::{Duration, Instant},
};

use rustls::{
    ClientConfig, ClientConnection, DigitallySignedStruct, SignatureScheme,
    client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier},
    crypto::{CryptoProvider, verify_tls12_signature, verify_tls13_signature},
    pki_types::{CertificateDer, ServerName, UnixTime},
};
use uflosc_protocol::{Certificate, Way};
use x509_cert::der::Decode;

/// How long one answer, and all of them together, may take.
const PATIENCE: Duration = Duration::from_secs(2);
const ALL: Duration = Duration::from_secs(5);

/// The certificates there are for these web addresses.
pub fn shown(ways: &[Way]) -> Vec<Certificate> {
    asked(ways, (Ipv4Addr::LOCALHOST, 443).into())
}

fn asked(ways: &[Way], at: SocketAddr) -> Vec<Certificate> {
    let Some(config) = config().filter(|_| !ways.is_empty()) else { return Vec::new() };
    let began = Instant::now();
    let in_time = ways.iter().take_while(|_| began.elapsed() < ALL);
    in_time.filter_map(|way| ask(&way.name, at, config.clone())).collect()
}

fn config() -> Option<Arc<ClientConfig>> {
    let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
    let builder = ClientConfig::builder_with_provider(provider.clone()).with_safe_default_protocol_versions().ok()?;
    let any = Arc::new(Whoever(provider));
    Some(Arc::new(builder.dangerous().with_custom_certificate_verifier(any).with_no_client_auth()))
}

/// Who the server at `at` says it is when it is asked for `name`. Nothing else is said to it.
fn ask(name: &str, at: SocketAddr, config: Arc<ClientConfig>) -> Option<Certificate> {
    let server = ServerName::try_from(name.to_owned()).ok()?;
    let mut connection = ClientConnection::new(config, server).ok()?;
    let mut stream = TcpStream::connect_timeout(&at, PATIENCE).ok()?;
    stream.set_read_timeout(Some(PATIENCE)).ok()?;
    stream.set_write_timeout(Some(PATIENCE)).ok()?;
    while connection.is_handshaking() {
        connection.complete_io(&mut stream).ok()?;
    }
    read(name, connection.peer_certificates()?.first()?)
}

fn read(name: &str, certificate: &[u8]) -> Option<Certificate> {
    let whole = x509_cert::Certificate::from_der(certificate).ok()?;
    let says = whole.tbs_certificate();
    let (maker, place) = (says.issuer().organization().ok().flatten(), says.issuer().common_name().ok().flatten());
    let mut called = [maker, place].into_iter().flatten().map(|text| crate::book::shorten(text.value().trim()));
    let ms = |time: x509_cert::time::Time| u64::try_from(time.to_unix_duration().as_millis()).ok();
    Some(Certificate {
        name: name.to_owned(),
        issuer: called.find(|text| !text.is_empty()).unwrap_or_else(|| "unknown".into()),
        not_before_ms: ms(says.validity().not_before)?,
        not_after_ms: ms(says.validity().not_after)?,
    })
}

/// Takes any certificate: the question is which one there is, not whether to trust it. Nothing is sent to whom it names.
#[derive(Debug)]
struct Whoever(Arc<CryptoProvider>);

impl ServerCertVerifier for Whoever {
    fn verify_server_cert(
        &self,
        _: &CertificateDer<'_>,
        _: &[CertificateDer<'_>],
        _: &ServerName<'_>,
        _: &[u8],
        _: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls12_signature(message, certificate, signed, &self.0.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        certificate: &CertificateDer<'_>,
        signed: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        verify_tls13_signature(message, certificate, signed, &self.0.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.0.signature_verification_algorithms.supported_schemes()
    }
}

#[cfg(test)]
mod tests {
    use std::net::TcpListener;

    use rustls::{ServerConfig, ServerConnection, pki_types::PrivatePkcs8KeyDer};

    use super::*;

    // Made with openssl for this test only, and trusted by nobody: a key on P-256 and the certificate of an authority called
    // "Test authority" for www.example.org, good for 3650 days.
    const CERTIFICATE: &[u8] = include_bytes!("testdata/certificate.der");
    const KEY: &[u8] = include_bytes!("testdata/key.der");

    #[test]
    fn the_server_says_which_certificate_it_has() {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let at = listener.local_addr().unwrap();
        let provider = Arc::new(rustls::crypto::aws_lc_rs::default_provider());
        let config = ServerConfig::builder_with_provider(provider).with_safe_default_protocol_versions().unwrap();
        let key = PrivatePkcs8KeyDer::from(KEY).into();
        let config = config.with_no_client_auth().with_single_cert(vec![CERTIFICATE.into()], key).unwrap();
        let served = std::thread::spawn(move || {
            let (mut stream, _) = listener.accept().unwrap();
            let mut connection = ServerConnection::new(Arc::new(config)).unwrap();
            while connection.is_handshaking() && connection.complete_io(&mut stream).is_ok() {}
            connection.server_name().map(str::to_owned)
        });
        let way = Way { name: "www.example.org".into(), address: [10, 10, 0, 2].into(), port: 80 };
        let found = asked(std::slice::from_ref(&way), at);
        assert_eq!(served.join().unwrap().as_deref(), Some("www.example.org"));
        assert_eq!((found[0].name.as_str(), found[0].issuer.as_str()), ("www.example.org", "Test authority"));
        assert_eq!(found[0].not_after_ms - found[0].not_before_ms, 3650 * 24 * 3600 * 1000);
        // Nobody listens any more: there is none, and that is no error.
        assert_eq!(asked(&[way], at), []);
        assert!(read("x", b"no certificate").is_none() && read("x", &CERTIFICATE[..40]).is_none());
    }
}
