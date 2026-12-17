//! Per-user sessions over the existing Argon2id accounts.
//!
//! The desktop remembers who signed in by keeping their device identity in
//! the operating-system credential store. A server has many users, so it keeps
//! one identity file per account under the library's `auth` folder and hands
//! each browser or client a session token instead.
//!
//! A token is presented one of three ways, in this order:
//!
//! * `Authorization: Bearer <token>` — `fetch` from any client.
//! * a `skwad_session` cookie — set at sign-in so `<img>`, `<video>` and
//!   `EventSource`, which cannot send headers, still authenticate from a page
//!   this server served.
//! * `?token=<token>` — for those same three from a page served elsewhere
//!   (the desktop client's webview), where a cookie is never sent.
//!
//! Only BLAKE3 token digests are stored in memory and on disk. The bearer
//! token is returned once when issued. Legacy plaintext sessions expire on
//! upgrade because their tokens were previously exposed in the session file.

use std::collections::HashMap;
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

use axum::extract::Request;
use axum::http::header;
use parking_lot::Mutex;
use serde::{Deserialize, Serialize};
use skwad_app_core::api::{ApiError, IdentityStore, SessionUser, StoredIdentity};

pub const COOKIE_NAME: &str = "skwad_session";
pub const SESSION_HEADER: &str = "x-skwad-session-token";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SessionRecord {
    pub(crate) token_hash: String,
    pub account_id: String,
    pub email: String,
    pub display_name: String,
    pub created_at: u64,
    pub last_seen: u64,
}

#[derive(Deserialize)]
#[serde(untagged)]
enum StoredSession {
    Hashed(SessionRecord),
    Legacy {
        #[serde(rename = "token")]
        _token: serde::de::IgnoredAny,
    },
}

impl SessionRecord {
    pub fn user(&self) -> SessionUser {
        SessionUser {
            account_id: self.account_id.clone(),
            email: self.email.clone(),
            display_name: self.display_name.clone(),
        }
    }
}

fn now_secs() -> u64 {
    SystemTime::now().duration_since(UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0)
}

fn new_token() -> String {
    // Two v4 UUIDs, with 244 random bits after version and variant fields.
    format!("{}{}", uuid::Uuid::new_v4().simple(), uuid::Uuid::new_v4().simple())
}

fn token_hash(token: &str) -> String {
    blake3::hash(token.as_bytes()).to_hex().to_string()
}

pub struct SessionStore {
    sessions: Mutex<HashMap<String, SessionRecord>>,
    path: PathBuf,
    ttl: Duration,
}

impl SessionStore {
    pub fn open(auth_dir: &Path, ttl: Duration) -> io::Result<Self> {
        let path = auth_dir.join("sessions.json");
        let records: Vec<StoredSession> = match std::fs::read(&path) {
            Ok(bytes) => serde_json::from_slice(&bytes)?,
            Err(error) if error.kind() == io::ErrorKind::NotFound => Vec::new(),
            Err(error) => return Err(error),
        };
        let original_count = records.len();
        let cutoff = now_secs().saturating_sub(ttl.as_secs());
        let sessions: HashMap<_, _> = records
            .into_iter()
            .filter_map(|entry| match entry {
                StoredSession::Hashed(record) if record.last_seen >= cutoff => {
                    Some((record.token_hash.clone(), record))
                }
                _ => None,
            })
            .collect();
        let store = Self {
            sessions: Mutex::new(sessions),
            path,
            ttl,
        };
        let sessions = store.sessions.lock();
        if sessions.len() != original_count {
            store.persist(&sessions)?;
        }
        drop(sessions);
        Ok(store)
    }

    fn persist(&self, sessions: &HashMap<String, SessionRecord>) -> io::Result<()> {
        let list: Vec<&SessionRecord> = sessions.values().collect();
        let parent = self.path.parent().unwrap_or_else(|| Path::new("."));
        std::fs::create_dir_all(parent)?;
        let mut temp = tempfile::NamedTempFile::new_in(parent)?;
        serde_json::to_writer_pretty(&mut temp, &list)?;
        temp.flush()?;
        temp.as_file().sync_all()?;
        temp.persist(&self.path)?;
        Ok(())
    }

    fn persist_idle_changes(&self, sessions: &HashMap<String, SessionRecord>) {
        if let Err(error) = self.persist(sessions) {
            tracing::warn!(%error, path = %self.path.display(), "could not persist session expiry state");
        }
    }

    pub fn create(&self, user: SessionUser) -> io::Result<String> {
        let now = now_secs();
        let token = new_token();
        let hash = token_hash(&token);
        let record = SessionRecord {
            token_hash: hash.clone(),
            account_id: user.account_id,
            email: user.email,
            display_name: user.display_name,
            created_at: now,
            last_seen: now,
        };
        let mut sessions = self.sessions.lock();
        sessions.insert(hash.clone(), record);
        if let Err(error) = self.persist(&sessions) {
            sessions.remove(&hash);
            return Err(error);
        }
        Ok(token)
    }

    /// The session behind a token, if it exists and has not idled out.
    pub fn resolve(&self, token: &str) -> Option<SessionRecord> {
        let mut sessions = self.sessions.lock();
        let cutoff = now_secs().saturating_sub(self.ttl.as_secs());
        let hash = token_hash(token);
        let record = sessions.get_mut(&hash)?;
        if record.last_seen < cutoff {
            sessions.remove(&hash);
            self.persist_idle_changes(&sessions);
            return None;
        }
        // Touch at most once a minute, so a busy grid does not rewrite the
        // file on every thumbnail.
        let now = now_secs();
        if now.saturating_sub(record.last_seen) > 60 {
            record.last_seen = now;
            let snapshot = record.clone();
            self.persist_idle_changes(&sessions);
            return Some(snapshot);
        }
        Some(record.clone())
    }

    pub fn revoke(&self, hash: &str) -> io::Result<()> {
        let mut sessions = self.sessions.lock();
        if let Some(record) = sessions.remove(hash) {
            if let Err(error) = self.persist(&sessions) {
                sessions.insert(record.token_hash.clone(), record);
                return Err(error);
            }
        }
        Ok(())
    }

    /// Every session of one account, for revoking a disabled user.
    pub fn revoke_account(&self, account_id: &str) -> io::Result<()> {
        let mut sessions = self.sessions.lock();
        let mut retained = sessions.clone();
        retained.retain(|_, s| s.account_id != account_id);
        if retained.len() != sessions.len() {
            self.persist(&retained)?;
            *sessions = retained;
        }
        Ok(())
    }

    pub fn count(&self) -> usize {
        self.sessions.lock().len()
    }
}

/// The token a request carries, if any: header, then cookie, then query.
pub fn presented_token(request: &Request) -> Option<String> {
    if let Some(value) = request.headers().get(header::AUTHORIZATION).and_then(|v| v.to_str().ok()) {
        if let Some(token) = value.strip_prefix("Bearer ").or_else(|| value.strip_prefix("bearer ")) {
            let token = token.trim();
            if !token.is_empty() {
                return Some(token.to_string());
            }
        }
    }
    if let Some(cookies) = request.headers().get(header::COOKIE).and_then(|v| v.to_str().ok()) {
        let found = cookies.split(';').find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name.trim() == COOKIE_NAME).then(|| value.trim().to_string())
        });
        if found.as_deref().is_some_and(|t| !t.is_empty()) {
            return found;
        }
    }
    request.uri().query().and_then(|query| {
        query.split('&').find_map(|pair| {
            let (name, value) = pair.split_once('=')?;
            (name == "token" && !value.is_empty()).then(|| value.to_string())
        })
    })
}

/// The `Set-Cookie` value for a fresh session. `Secure` only over TLS — on a
/// plain loopback deployment the browser would otherwise never send it back.
pub fn session_cookie(token: &str, ttl: Duration, secure: bool) -> String {
    format!(
        "{COOKIE_NAME}={token}; Path=/; HttpOnly; SameSite=Lax; Max-Age={}{}",
        ttl.as_secs(),
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_cookie() -> String {
    format!("{COOKIE_NAME}=; Path=/; HttpOnly; SameSite=Lax; Max-Age=0")
}

/// One account's device identity, as a file under `auth/identities`.
///
/// Holds the account's catalogue keypair, so the directory must be readable
/// by the service account only; `install` sets that ACL. Keyed by a hash of
/// the email rather than the email itself so an address never becomes a file
/// name.
pub struct FileIdentityStore {
    path: PathBuf,
}

impl FileIdentityStore {
    pub fn for_email(auth_dir: &Path, email: &str) -> Self {
        let key = blake3::hash(email.trim().to_lowercase().as_bytes()).to_hex();
        Self {
            path: auth_dir.join("identities").join(format!("{}.json", &key[..32])),
        }
    }
}

impl IdentityStore for FileIdentityStore {
    fn load(&self) -> skwad_app_core::api::Result<StoredIdentity> {
        let bytes = std::fs::read(&self.path).map_err(|_| ApiError::unauthorized("sign in first"))?;
        serde_json::from_slice(&bytes).map_err(|e| ApiError::internal(format!("the identity file is unreadable: {e}")))
    }

    fn save(&self, identity: &StoredIdentity) -> skwad_app_core::api::Result<()> {
        if let Some(parent) = self.path.parent() {
            std::fs::create_dir_all(parent).map_err(|e| ApiError::internal(e.to_string()))?;
        }
        let json = serde_json::to_vec_pretty(identity).map_err(|e| ApiError::internal(e.to_string()))?;
        std::fs::write(&self.path, json).map_err(|e| ApiError::internal(e.to_string()))
    }

    fn clear(&self) -> skwad_app_core::api::Result<()> {
        match std::fs::remove_file(&self.path) {
            Ok(()) => Ok(()),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
            Err(e) => Err(ApiError::internal(e.to_string())),
        }
    }
}

/// Only authentication commands can select an account by email. A logout
/// revokes the presented token in invoke(), never the shared device keypair.
/// Give the core no identity to clear, even on the last logout, so a racing
/// sign-in cannot lose its keys. Standalone desktop logout is unchanged.
pub fn store_for_request(
    auth_dir: &Path,
    command: &str,
    session: Option<&SessionRecord>,
    email_hint: Option<&str>,
) -> Arc<dyn IdentityStore> {
    let email = match command {
        "sign_out_skwad" | "clear_authenticated_session" => None,
        "sign_in_skwad" | "change_initial_password" => email_hint,
        _ => session.map(|s| s.email.as_str()),
    };
    match email {
        Some(email) => Arc::new(FileIdentityStore::for_email(auth_dir, email)),
        None => Arc::new(skwad_app_core::api::NoIdentity),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn user(email: &str) -> SessionUser {
        SessionUser {
            account_id: format!("acct-{email}"),
            email: email.into(),
            display_name: "Person".into(),
        }
    }

    #[test]
    fn sessions_round_trip_through_the_file() {
        let dir = tempfile::tempdir().unwrap();
        let ttl = Duration::from_secs(3600);
        let store = SessionStore::open(dir.path(), ttl).unwrap();
        let token = store.create(user("a@example.com")).unwrap();
        assert_eq!(token.len(), 64);
        let contents = std::fs::read_to_string(dir.path().join("sessions.json")).unwrap();
        let hash = token_hash(&token);
        assert!(!contents.contains(&token));
        assert!(contents.contains(&hash));
        drop(store);

        let reopened = SessionStore::open(dir.path(), ttl).unwrap();
        assert_eq!(reopened.resolve(&token).unwrap().email, "a@example.com");
        assert!(reopened.resolve(&hash).is_none());
        reopened.revoke(&hash).unwrap();
        assert!(reopened.resolve(&token).is_none());
        drop(reopened);
        assert!(SessionStore::open(dir.path(), ttl).unwrap().resolve(&token).is_none());
    }

    #[test]
    fn opening_the_store_discards_legacy_plaintext_sessions() {
        let dir = tempfile::tempdir().unwrap();
        let ttl = Duration::from_secs(3600);
        let store = SessionStore::open(dir.path(), ttl).unwrap();
        let active = store.create(user("active@example.com")).unwrap();
        drop(store);

        let path = dir.path().join("sessions.json");
        let mut entries: Vec<serde_json::Value> = serde_json::from_slice(&std::fs::read(&path).unwrap()).unwrap();
        entries.push(serde_json::json!({
            "token": "legacy-bearer",
            "accountId": "legacy",
            "email": "legacy@example.com",
            "displayName": "Legacy account",
            "createdAt": now_secs(),
            "lastSeen": now_secs(),
        }));
        std::fs::write(&path, serde_json::to_vec(&entries).unwrap()).unwrap();

        let reopened = SessionStore::open(dir.path(), ttl).unwrap();
        assert!(reopened.resolve("legacy-bearer").is_none());
        assert!(reopened.resolve(&active).is_some());
        assert!(!std::fs::read_to_string(path).unwrap().contains("legacy-bearer"));
    }

    #[test]
    fn a_failed_session_write_does_not_report_success() {
        let dir = tempfile::tempdir().unwrap();
        let ttl = Duration::from_secs(3600);
        let store = SessionStore::open(dir.path(), ttl).unwrap();
        let token = store.create(user("active@example.com")).unwrap();
        let path = dir.path().join("sessions.json");
        let backup = dir.path().join("saved-sessions.json");
        std::fs::rename(&path, &backup).unwrap();
        std::fs::create_dir(&path).unwrap();

        assert!(store.create(user("second@example.com")).is_err());
        assert!(store.revoke(&token_hash(&token)).is_err());
        assert_eq!(store.count(), 1);
        std::fs::remove_dir(&path).unwrap();
        std::fs::rename(&backup, &path).unwrap();
        assert!(store.resolve(&token).is_some());
        store.revoke(&token_hash(&token)).unwrap();
        assert!(SessionStore::open(dir.path(), ttl).unwrap().resolve(&token).is_none());
    }

    #[test]
    fn an_idle_session_expires() {
        let dir = tempfile::tempdir().unwrap();
        let store = SessionStore::open(dir.path(), Duration::from_secs(0)).unwrap();
        let token = store.create(user("a@example.com")).unwrap();
        // TTL zero: anything older than "now" is gone on the next look.
        std::thread::sleep(Duration::from_millis(1100));
        assert!(store.resolve(&token).is_none());
    }

    #[test]
    fn a_token_can_arrive_three_ways_and_the_header_wins() {
        let with_header = Request::builder()
            .uri("/api/invoke/x?token=from-query")
            .header(header::AUTHORIZATION, "Bearer from-header")
            .header(header::COOKIE, "skwad_session=from-cookie")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(presented_token(&with_header).as_deref(), Some("from-header"));

        let with_cookie = Request::builder()
            .uri("/media/thumb/7?token=from-query")
            .header(header::COOKIE, "other=1; skwad_session=from-cookie")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(presented_token(&with_cookie).as_deref(), Some("from-cookie"));

        let with_query = Request::builder()
            .uri("/api/events?token=from-query")
            .body(axum::body::Body::empty())
            .unwrap();
        assert_eq!(presented_token(&with_query).as_deref(), Some("from-query"));

        let none = Request::builder().body(axum::body::Body::empty()).unwrap();
        assert_eq!(presented_token(&none), None);
    }

    fn test_identity() -> StoredIdentity {
        StoredIdentity {
            account_id: "acct".into(),
            email: "person@example.com".into(),
            display_name: "Person".into(),
            workspace_id: "w".into(),
            access_token: String::new(),
            refresh_token: String::new(),
            device_id: "d".into(),
            device_key_id: "k".into(),
            device_private_key: "priv".into(),
            device_public_key: "pub".into(),
            trusted_signing_keys: Default::default(),
        }
    }

    #[test]
    fn logout_preserves_the_other_session_and_device_key_after_reopen() {
        for (logout, index) in [("sign_out_skwad", 0), ("clear_authenticated_session", 1)] {
            let dir = tempfile::tempdir().unwrap();
            let path = dir.path();
            let ttl = Duration::from_secs(3600);
            let sessions = SessionStore::open(path, ttl).unwrap();
            let identity = test_identity();
            let email = Some(identity.email.as_str());
            store_for_request(path, "sign_in_skwad", None, email).save(&identity).unwrap();
            let issue = || {
                let mut account = user(&identity.email);
                account.account_id = identity.account_id.clone();
                sessions.create(account).unwrap()
            };
            let tokens = [issue(), issue()];
            let leaving = sessions.resolve(&tokens[index]).unwrap();
            store_for_request(path, logout, Some(&leaving), email).clear().unwrap();
            sessions.revoke(&leaving.token_hash).unwrap();
            let check = |store: &SessionStore| {
                assert!(store.resolve(&tokens[index]).is_none());
                let active = store.resolve(&tokens[1 - index]).unwrap();
                let status = "catalogue_session_status";
                let saved = store_for_request(path, status, Some(&active), None).load().unwrap();
                assert_eq!(saved.device_key_id, identity.device_key_id);
                assert!(store_for_request(path, status, None, email).load().is_err());
            };
            check(&sessions);
            check(&SessionStore::open(path, ttl).unwrap());
        }
    }

    #[test]
    fn identities_are_kept_per_account_and_never_named_by_email() {
        let dir = tempfile::tempdir().unwrap();
        let store = FileIdentityStore::for_email(dir.path(), "Person@Example.com");
        assert!(store.load().is_err(), "nothing yet");
        let identity = test_identity();
        store.save(&identity).unwrap();
        let same_person = FileIdentityStore::for_email(dir.path(), "  person@example.com ");
        assert_eq!(same_person.load().unwrap().device_key_id, "k");
        for entry in std::fs::read_dir(dir.path().join("identities")).unwrap() {
            let name = entry.unwrap().file_name().to_string_lossy().to_string();
            assert!(!name.contains('@'), "{name}");
        }
        store.clear().unwrap();
        assert!(same_person.load().is_err());
    }
}
