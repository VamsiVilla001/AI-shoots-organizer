//! Trusting a SKWAD server's own https certificate, for one server only.
//!
//! An office server usually has a certificate it made itself, which no
//! public authority vouches for. Rather than add it to the operating system's
//! trust (which would affect every program on the PC), a client *pins* it:
//! the person compares the certificate's fingerprint with the one the server
//! prints (`skwad-server tls show`), and the client then accepts that exact
//! certificate from that server.
//!
//! The rule every connection follows ([`client_config`]):
//!
//! * a certificate the built-in list of public authorities vouches for, for
//!   the name connected to, is accepted as usual;
//! * otherwise it is accepted only if its SHA-256 fingerprint equals the pin.
//!
//! Everything else is refused, including a certificate that changed since it
//! was pinned. The handshake signatures are always checked, so a pinned
//! certificate only works for whoever holds its private key.
//!
//! [`inspect`] fetches a server's certificate without trusting it, so the
//! person has a fingerprint to compare before anything is pinned.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::Arc;
use std::time::Duration;

use parking_lot::Mutex;
use rustls::client::danger::{HandshakeSignatureValid, ServerCertVerified, ServerCertVerifier};
use rustls::client::WebPkiServerVerifier;
use rustls::crypto::CryptoProvider;
use rustls::pki_types::{CertificateDer, ServerName, UnixTime};
use rustls::{DigitallySignedStruct, RootCertStore, SignatureScheme};
use serde::Serialize;
use sha2::{Digest, Sha256};

const CONNECT_TIMEOUT: Duration = Duration::from_secs(10);

/// The SHA-256 fingerprint of a DER certificate, as people see it elsewhere:
/// upper-case hex in pairs separated by colons.
pub fn fingerprint(der: &[u8]) -> String {
    Sha256::digest(der)
        .iter()
        .map(|byte| format!("{byte:02X}"))
        .collect::<Vec<_>>()
        .join(":")
}

/// Reads a fingerprint however it was written: with or without colons or
/// spaces, in either case. `None` unless it is exactly 32 bytes of hex.
pub fn parse_fingerprint(text: &str) -> Option<[u8; 32]> {
    let hex: String = text.chars().filter(|c| !matches!(c, ':' | ' ' | '-')).collect();
    if hex.len() != 64 {
        return None;
    }
    let mut out = [0u8; 32];
    for (i, byte) in out.iter_mut().enumerate() {
        *byte = u8::from_str_radix(&hex[i * 2..i * 2 + 2], 16).ok()?;
    }
    Some(out)
}

/// The same fingerprint in its one canonical spelling, or `None` if it is
/// not a fingerprint at all.
pub fn canonical_fingerprint(text: &str) -> Option<String> {
    parse_fingerprint(text).map(|bytes| {
        bytes
            .iter()
            .map(|byte| format!("{byte:02X}"))
            .collect::<Vec<_>>()
            .join(":")
    })
}

/// One explicit provider. The workspace builds rustls with more than one
/// crypto backend, and then rustls refuses to guess.
fn provider() -> Arc<CryptoProvider> {
    Arc::new(rustls::crypto::ring::default_provider())
}

fn public_roots() -> Arc<RootCertStore> {
    let mut roots = RootCertStore::empty();
    roots.extend(webpki_roots::TLS_SERVER_ROOTS.iter().cloned());
    Arc::new(roots)
}

#[derive(Debug)]
struct PinnedVerifier {
    pin: Option<[u8; 32]>,
    public: Arc<WebPkiServerVerifier>,
    provider: Arc<CryptoProvider>,
}

impl PinnedVerifier {
    fn new(pin: Option<[u8; 32]>) -> Result<Self, String> {
        let provider = provider();
        let public = WebPkiServerVerifier::builder_with_provider(public_roots(), Arc::clone(&provider))
            .build()
            .map_err(|error| format!("could not set up certificate checks: {error}"))?;
        Ok(Self { pin, public, provider })
    }
}

impl ServerCertVerifier for PinnedVerifier {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        server_name: &ServerName<'_>,
        ocsp_response: &[u8],
        now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        if let Some(pin) = &self.pin {
            if Sha256::digest(end_entity.as_ref()).as_slice() == pin {
                return Ok(ServerCertVerified::assertion());
            }
        }
        self.public
            .verify_server_cert(end_entity, intermediates, server_name, ocsp_response, now)
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// The TLS settings every connection to a SKWAD server uses: the public
/// authorities, plus `pin` when there is one. A pin that is not a valid
/// fingerprint is an error, not silently ignored.
pub fn client_config(pin: Option<&str>) -> Result<rustls::ClientConfig, String> {
    let pin = match pin {
        Some(text) => {
            Some(parse_fingerprint(text).ok_or_else(|| format!("`{text}` is not a certificate fingerprint"))?)
        }
        None => None,
    };
    let verifier = PinnedVerifier::new(pin)?;
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|error| format!("could not set up TLS: {error}"))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::new(verifier))
        .with_no_client_auth();
    Ok(config)
}

/// What a client is told about a server's certificate before trusting it.
#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct ServerCertificate {
    /// The address checked, as given.
    pub url: String,
    /// `false` for an `http://` address: there is no certificate to check.
    pub https: bool,
    /// SHA-256 of the certificate the server presented.
    pub fingerprint: Option<String>,
    /// Whether a public authority vouches for it, for this name.
    pub trusted_publicly: bool,
    /// Whether it matches the pin passed in.
    pub matches_pin: bool,
}

impl ServerCertificate {
    /// Whether a connection under `pin` would be accepted.
    pub fn accepted(&self) -> bool {
        !self.https || self.trusted_publicly || self.matches_pin
    }
}

/// Records the certificate a server presents and accepts it, so it can be
/// shown. Used only by [`inspect`], which sends no data over the connection.
#[derive(Debug)]
struct Recorder {
    seen: Mutex<Option<Vec<CertificateDer<'static>>>>,
    provider: Arc<CryptoProvider>,
}

impl ServerCertVerifier for Recorder {
    fn verify_server_cert(
        &self,
        end_entity: &CertificateDer<'_>,
        intermediates: &[CertificateDer<'_>],
        _server_name: &ServerName<'_>,
        _ocsp_response: &[u8],
        _now: UnixTime,
    ) -> Result<ServerCertVerified, rustls::Error> {
        let mut chain = vec![end_entity.clone().into_owned()];
        chain.extend(intermediates.iter().map(|cert| cert.clone().into_owned()));
        *self.seen.lock() = Some(chain);
        Ok(ServerCertVerified::assertion())
    }

    fn verify_tls12_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls12_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn verify_tls13_signature(
        &self,
        message: &[u8],
        cert: &CertificateDer<'_>,
        dss: &DigitallySignedStruct,
    ) -> Result<HandshakeSignatureValid, rustls::Error> {
        rustls::crypto::verify_tls13_signature(message, cert, dss, &self.provider.signature_verification_algorithms)
    }

    fn supported_verify_schemes(&self) -> Vec<SignatureScheme> {
        self.provider.signature_verification_algorithms.supported_schemes()
    }
}

/// Connects to `url`, completes a TLS handshake and reports the certificate,
/// without trusting it and without sending a request.
pub fn inspect(url: &str, pin: Option<&str>) -> Result<ServerCertificate, String> {
    let parsed = reqwest::Url::parse(url.trim()).map_err(|error| format!("`{url}` is not an address: {error}"))?;
    let shown = parsed.as_str().trim_end_matches('/').to_string();
    if parsed.scheme() == "http" {
        return Ok(ServerCertificate {
            url: shown,
            https: false,
            fingerprint: None,
            trusted_publicly: false,
            matches_pin: false,
        });
    }
    if parsed.scheme() != "https" {
        return Err(format!("`{url}` must start with https:// or http://"));
    }
    let host = parsed.host_str().ok_or_else(|| format!("`{url}` has no host"))?;
    let host = host.trim_start_matches('[').trim_end_matches(']').to_string();
    let port = parsed.port_or_known_default().unwrap_or(443);
    let pin_bytes = match pin {
        Some(text) => {
            Some(parse_fingerprint(text).ok_or_else(|| format!("`{text}` is not a certificate fingerprint"))?)
        }
        None => None,
    };

    let address = (host.as_str(), port)
        .to_socket_addrs()
        .map_err(|error| format!("could not find {host}: {error}"))?
        .next()
        .ok_or_else(|| format!("could not find {host}"))?;
    let mut socket = TcpStream::connect_timeout(&address, CONNECT_TIMEOUT)
        .map_err(|error| format!("nothing answered at {host}:{port}: {error}"))?;
    socket.set_read_timeout(Some(CONNECT_TIMEOUT)).ok();
    socket.set_write_timeout(Some(CONNECT_TIMEOUT)).ok();

    let recorder = Arc::new(Recorder {
        seen: Mutex::new(None),
        provider: provider(),
    });
    let config = rustls::ClientConfig::builder_with_provider(provider())
        .with_safe_default_protocol_versions()
        .map_err(|error| format!("could not set up TLS: {error}"))?
        .dangerous()
        .with_custom_certificate_verifier(Arc::clone(&recorder) as Arc<dyn ServerCertVerifier>)
        .with_no_client_auth();
    let server_name =
        ServerName::try_from(host.clone()).map_err(|error| format!("`{host}` is not a usable server name: {error}"))?;
    let mut connection = rustls::ClientConnection::new(Arc::new(config), server_name.clone())
        .map_err(|error| format!("could not start TLS: {error}"))?;
    while connection.is_handshaking() {
        connection
            .complete_io(&mut socket)
            .map_err(|error| format!("{host}:{port} did not complete a TLS handshake: {error}"))?;
    }
    connection.send_close_notify();
    let _ = connection.complete_io(&mut socket);
    let _ = socket.flush();
    let mut sink = [0u8; 1];
    let _ = socket.read(&mut sink);

    let chain = recorder
        .seen
        .lock()
        .take()
        .ok_or_else(|| format!("{host}:{port} presented no certificate"))?;
    let end_entity = &chain[0];
    let public = PinnedVerifier::new(None)?;
    let trusted_publicly = public
        .verify_server_cert(end_entity, &chain[1..], &server_name, &[], UnixTime::now())
        .is_ok();
    let matches_pin = pin_bytes.is_some_and(|pin| Sha256::digest(end_entity.as_ref()).as_slice() == pin);
    Ok(ServerCertificate {
        url: shown,
        https: true,
        fingerprint: Some(fingerprint(end_entity.as_ref())),
        trusted_publicly,
        matches_pin,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use std::net::TcpListener;

    /// A certificate for `localhost` and 127.0.0.1, and its private key.
    pub(crate) fn self_signed() -> (CertificateDer<'static>, rustls::pki_types::PrivateKeyDer<'static>) {
        let issued = rcgen::generate_simple_self_signed(vec!["localhost".to_string(), "127.0.0.1".to_string()])
            .expect("a test certificate");
        let cert = issued.cert.der().clone();
        let key = rustls::pki_types::PrivateKeyDer::Pkcs8(issued.signing_key.serialize_der().into());
        (cert, key)
    }

    /// An https server on a free port that answers `requests` plain requests
    /// with `200 ok`, then stops. Returns its address.
    pub(crate) fn serve_https(
        cert: CertificateDer<'static>,
        key: rustls::pki_types::PrivateKeyDer<'static>,
        requests: usize,
    ) -> String {
        let config = rustls::ServerConfig::builder_with_provider(provider())
            .with_safe_default_protocol_versions()
            .unwrap()
            .with_no_client_auth()
            .with_single_cert(vec![cert], key)
            .unwrap();
        let config = Arc::new(config);
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        std::thread::spawn(move || {
            for stream in listener.incoming().take(requests) {
                let Ok(mut stream) = stream else { continue };
                let Ok(mut connection) = rustls::ServerConnection::new(Arc::clone(&config)) else {
                    continue;
                };
                let mut tls = rustls::Stream::new(&mut connection, &mut stream);
                let mut buffer = [0u8; 2048];
                // A failed handshake (a client that refused us) just ends here.
                if tls.read(&mut buffer).is_ok() {
                    let _ = tls.write_all(b"HTTP/1.1 200 OK\r\ncontent-length: 2\r\nconnection: close\r\n\r\nok");
                    let _ = tls.flush();
                }
            }
        });
        format!("https://127.0.0.1:{port}")
    }

    #[test]
    fn fingerprints_read_back_however_they_were_written() {
        let printed = fingerprint(b"some certificate bytes");
        assert_eq!(printed.len(), 32 * 3 - 1);
        assert!(printed
            .chars()
            .all(|c| c == ':' || c.is_ascii_hexdigit() && !c.is_ascii_lowercase()));
        let bytes = parse_fingerprint(&printed).unwrap();
        assert_eq!(parse_fingerprint(&printed.to_lowercase()), Some(bytes));
        assert_eq!(parse_fingerprint(&printed.replace(':', "")), Some(bytes));
        assert_eq!(parse_fingerprint(&printed.replace(':', " ")), Some(bytes));
        assert_eq!(
            canonical_fingerprint(&printed.replace(':', "").to_lowercase()),
            Some(printed)
        );
        assert_eq!(parse_fingerprint("AB:CD"), None);
        assert_eq!(parse_fingerprint(&"ZZ".repeat(32)), None);
        assert!(client_config(Some("not a fingerprint")).is_err());
    }

    #[test]
    fn a_self_made_certificate_is_refused_unless_it_is_the_pinned_one() {
        let (cert, _) = self_signed();
        let (other, _) = self_signed();
        let name = ServerName::try_from("localhost").unwrap();
        let check = |pin: Option<&str>, presented: &CertificateDer<'_>| {
            let verifier = PinnedVerifier::new(pin.map(|p| parse_fingerprint(p).unwrap())).unwrap();
            verifier
                .verify_server_cert(presented, &[], &name, &[], UnixTime::now())
                .is_ok()
        };
        let pin = fingerprint(cert.as_ref());
        assert!(!check(None, &cert), "nobody vouches for a self-made certificate");
        assert!(check(Some(&pin), &cert));
        assert!(!check(Some(&pin), &other), "a different certificate is refused");
        assert!(!check(Some(&fingerprint(other.as_ref())), &cert));
    }

    #[test]
    fn inspecting_a_server_shows_its_fingerprint_without_trusting_it() {
        let (cert, key) = self_signed();
        let expected = fingerprint(cert.as_ref());
        let url = serve_https(cert, key, 2);

        let unpinned = inspect(&url, None).unwrap();
        assert!(unpinned.https);
        assert_eq!(unpinned.fingerprint.as_deref(), Some(expected.as_str()));
        assert!(!unpinned.trusted_publicly);
        assert!(!unpinned.matches_pin);
        assert!(!unpinned.accepted());

        let pinned = inspect(&url, Some(&expected.to_lowercase())).unwrap();
        assert!(pinned.matches_pin && pinned.accepted());
    }

    #[test]
    fn plain_http_has_nothing_to_inspect() {
        let answer = inspect("http://127.0.0.1:9/", None).unwrap();
        assert!(!answer.https && answer.fingerprint.is_none() && answer.accepted());
        assert!(inspect("ftp://server", None).is_err());
    }

    #[test]
    fn a_pinned_client_talks_to_the_server_and_an_unpinned_one_refuses() {
        let (cert, key) = self_signed();
        let pin = fingerprint(cert.as_ref());
        let url = serve_https(cert, key, 3);
        let client = |pin: Option<&str>| {
            reqwest::blocking::Client::builder()
                .use_preconfigured_tls(client_config(pin).unwrap())
                .timeout(Duration::from_secs(10))
                .build()
                .unwrap()
        };

        let answer = client(Some(&pin)).get(format!("{url}/health")).send().unwrap();
        assert_eq!(answer.status(), 200);
        assert_eq!(answer.text().unwrap(), "ok");

        assert!(client(None).get(format!("{url}/health")).send().is_err());
        let wrong = fingerprint(b"a different certificate");
        assert!(client(Some(&wrong)).get(format!("{url}/health")).send().is_err());
    }
}
