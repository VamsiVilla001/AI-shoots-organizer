//! The server's own https certificate.
//!
//! An office server is rarely given a certificate by a public authority, so
//! `skwad-server tls create` makes one for the names clients use to reach this
//! PC, and `skwad-server tls show` prints its fingerprint. Clients do not add
//! it to the operating system's trust: each one shows the fingerprint the
//! first time it connects, the person compares it with what `tls show`
//! printed, and the client pins it (`skwad_app_core::tls_pin`).
//!
//! Making a new certificate changes the fingerprint, so every client has to
//! confirm again. That is why `create` refuses to replace an existing one
//! unless it is told to.

use std::net::{IpAddr, UdpSocket};
use std::path::{Path, PathBuf};

use rcgen::{CertificateParams, DistinguishedName, DnType, KeyPair, SanType};

/// Chooses the process's TLS crypto backend. The server is built with two
/// (axum-server brings aws-lc-rs, reqwest brings ring), and rustls then
/// refuses to pick one and panics on the first https setup. Called before
/// anything builds a TLS configuration; calling it again does nothing.
pub fn install_crypto_provider() {
    let _ = rustls::crypto::ring::default_provider().install_default();
}

/// Where `create` puts the files, inside the library folder.
pub const TLS_DIR: &str = "tls";
pub const CERT_FILE: &str = "server-cert.pem";
pub const KEY_FILE: &str = "server-key.pem";

/// How long a made certificate lasts. Long, because replacing it means
/// every client confirms a new fingerprint.
const VALID_DAYS: i64 = 5 * 365;

#[derive(Debug)]
pub struct Created {
    pub cert: PathBuf,
    pub key: PathBuf,
    pub fingerprint: String,
    pub names: Vec<String>,
}

/// The names a client on the office network might use for this PC: its
/// computer name, `localhost`, and the address it uses to reach the network.
pub fn default_names() -> Vec<String> {
    let mut names = Vec::new();
    for var in ["COMPUTERNAME", "HOSTNAME"] {
        if let Ok(name) = std::env::var(var) {
            let name = name.trim().to_lowercase();
            if !name.is_empty() && !names.contains(&name) {
                names.push(name);
            }
        }
    }
    names.push("localhost".to_string());
    names.push("127.0.0.1".to_string());
    if let Some(address) = network_address() {
        names.push(address.to_string());
    }
    names
}

/// The address this PC reaches the network from. Nothing is sent: a UDP
/// socket only asks the operating system which interface it would use.
fn network_address() -> Option<IpAddr> {
    let socket = UdpSocket::bind("0.0.0.0:0").ok()?;
    socket.connect("192.0.2.1:9").ok()?;
    let address = socket.local_addr().ok()?.ip();
    (!address.is_loopback() && !address.is_unspecified()).then_some(address)
}

/// Makes a certificate and key for `names` under `<library>/tls`.
pub fn create(library_root: &Path, names: &[String], replace: bool) -> Result<Created, String> {
    let mut names: Vec<String> = names
        .iter()
        .map(|n| n.trim().to_lowercase())
        .filter(|n| !n.is_empty())
        .collect();
    names.dedup();
    if names.is_empty() {
        return Err("give at least one name clients use to reach this server".into());
    }
    let dir = library_root.join(TLS_DIR);
    let cert_path = dir.join(CERT_FILE);
    let key_path = dir.join(KEY_FILE);
    if !replace && (cert_path.exists() || key_path.exists()) {
        return Err(format!(
            "{} already holds a certificate. A new one has a new fingerprint and every client must confirm it \
             again; run with --force if that is what you want",
            dir.display()
        ));
    }

    let mut params = CertificateParams::default();
    params.subject_alt_names = names
        .iter()
        .map(|name| match name.parse::<IpAddr>() {
            Ok(address) => Ok(SanType::IpAddress(address)),
            Err(_) => name
                .clone()
                .try_into()
                .map(SanType::DnsName)
                .map_err(|error| format!("`{name}` is not a usable name: {error}")),
        })
        .collect::<Result<_, _>>()?;
    let mut subject = DistinguishedName::new();
    subject.push(DnType::CommonName, format!("SKWAD server {}", names[0]));
    subject.push(DnType::OrganizationName, "SKWAD Media Organiser");
    params.distinguished_name = subject;
    let now = time::OffsetDateTime::now_utc();
    params.not_before = now - time::Duration::days(1);
    params.not_after = now + time::Duration::days(VALID_DAYS);

    let key = KeyPair::generate().map_err(|error| format!("could not make a key: {error}"))?;
    let cert = params
        .self_signed(&key)
        .map_err(|error| format!("could not make the certificate: {error}"))?;

    std::fs::create_dir_all(&dir).map_err(|error| format!("could not create {}: {error}", dir.display()))?;
    write_private(&key_path, key.serialize_pem().as_bytes())?;
    std::fs::write(&cert_path, cert.pem())
        .map_err(|error| format!("could not write {}: {error}", cert_path.display()))?;
    Ok(Created {
        fingerprint: skwad_app_core::tls_pin::fingerprint(cert.der()),
        cert: cert_path,
        key: key_path,
        names,
    })
}

/// The SHA-256 fingerprint of the first certificate in a PEM file.
pub fn fingerprint_of(cert_path: &Path) -> Result<String, String> {
    let text = std::fs::read_to_string(cert_path)
        .map_err(|error| format!("could not read {}: {error}", cert_path.display()))?;
    let der = first_pem_certificate(&text).ok_or_else(|| format!("{} holds no certificate", cert_path.display()))?;
    Ok(skwad_app_core::tls_pin::fingerprint(&der))
}

fn first_pem_certificate(text: &str) -> Option<Vec<u8>> {
    use base64::Engine;
    let start = text.find("-----BEGIN CERTIFICATE-----")? + "-----BEGIN CERTIFICATE-----".len();
    let end = start + text[start..].find("-----END CERTIFICATE-----")?;
    let body: String = text[start..end].chars().filter(|c| !c.is_whitespace()).collect();
    base64::engine::general_purpose::STANDARD.decode(body).ok()
}

/// The key file, readable by its owner only where the platform supports it.
/// On Windows it inherits the library folder's permissions; keep that folder
/// to the service account and administrators.
fn write_private(path: &Path, bytes: &[u8]) -> Result<(), String> {
    use std::io::Write;
    let mut options = std::fs::OpenOptions::new();
    options.write(true).create(true).truncate(true);
    #[cfg(unix)]
    {
        use std::os::unix::fs::OpenOptionsExt;
        options.mode(0o600);
    }
    let mut file = options
        .open(path)
        .map_err(|error| format!("could not write {}: {error}", path.display()))?;
    file.write_all(bytes)
        .map_err(|error| format!("could not write {}: {error}", path.display()))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_made_certificate_reads_back_with_the_fingerprint_it_was_made_with() {
        let dir = tempfile::tempdir().unwrap();
        let made = create(dir.path(), &["Studio-PC".into(), "192.168.1.20".into()], false).unwrap();
        assert_eq!(made.names, ["studio-pc", "192.168.1.20"]);
        assert!(made.cert.is_file() && made.key.is_file());
        assert_eq!(fingerprint_of(&made.cert).unwrap(), made.fingerprint);
        assert!(std::fs::read_to_string(&made.key).unwrap().contains("PRIVATE KEY"));
    }

    #[test]
    fn an_existing_certificate_is_not_replaced_unless_asked() {
        let dir = tempfile::tempdir().unwrap();
        let first = create(dir.path(), &["studio-pc".into()], false).unwrap();
        let refused = create(dir.path(), &["studio-pc".into()], false);
        assert!(refused.unwrap_err().contains("--force"));
        assert_eq!(
            fingerprint_of(&first.cert).unwrap(),
            first.fingerprint,
            "the first one is untouched"
        );
        let second = create(dir.path(), &["studio-pc".into()], true).unwrap();
        assert_ne!(second.fingerprint, first.fingerprint);
    }

    #[test]
    fn names_are_checked_and_the_defaults_include_loopback() {
        let dir = tempfile::tempdir().unwrap();
        assert!(create(dir.path(), &[], false).is_err());
        assert!(create(dir.path(), &["  ".into()], false).is_err());
        let defaults = default_names();
        assert!(defaults.contains(&"localhost".to_string()) && defaults.contains(&"127.0.0.1".to_string()));
    }

    /// The certificate made here is one a pinned client accepts, end to end,
    /// through the same TLS stack the server serves with.
    #[test]
    fn a_pinned_client_accepts_the_made_certificate() {
        let dir = tempfile::tempdir().unwrap();
        let made = create(dir.path(), &["localhost".into(), "127.0.0.1".into()], false).unwrap();
        install_crypto_provider();
        let runtime = tokio::runtime::Runtime::new().unwrap();
        let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let port = listener.local_addr().unwrap().port();
        let (cert, key) = (made.cert.clone(), made.key.clone());
        runtime.spawn(async move {
            let config = axum_server::tls_rustls::RustlsConfig::from_pem_file(cert, key)
                .await
                .unwrap();
            let app = axum::Router::new().route("/health", axum::routing::get(|| async { "ok" }));
            axum_server::from_tcp_rustls(listener, config)
                .serve(app.into_make_service())
                .await
                .unwrap();
        });
        let url = format!("https://127.0.0.1:{port}/health");
        let seen = std::thread::spawn(move || {
            let client = |pin: Option<&str>| {
                reqwest::blocking::Client::builder()
                    .use_preconfigured_tls(skwad_app_core::tls_pin::client_config(pin).unwrap())
                    .build()
                    .unwrap()
            };
            let mut pinned = None;
            for _ in 0..50 {
                if let Ok(answer) = client(Some(&made.fingerprint)).get(&url).send() {
                    pinned = Some(answer.text().unwrap());
                    break;
                }
                std::thread::sleep(std::time::Duration::from_millis(100));
            }
            let unpinned = client(None).get(&url).send();
            (pinned, unpinned.is_err())
        })
        .join()
        .unwrap();
        assert_eq!(seen.0.as_deref(), Some("ok"));
        assert!(seen.1, "a client that has not pinned it refuses the certificate");
    }
}
