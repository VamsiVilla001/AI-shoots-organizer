//! Logging in to a network share (a NAS) from the machine that reads its files.
//!
//! The AI workers and the media routes open photos straight from the share.
//! Windows only lets them in when the account running the server has a login
//! for it, and that login is lost at every restart unless it was saved. When
//! a read fails for that reason the server says so ([`login_failure`]), the
//! app asks the person for the NAS user name and password, and
//! [`connect`] hands them to Windows: it signs in now and saves the login in
//! Windows Credential Manager, the same place `cmdkey` writes. The password
//! is never stored, logged or returned by this program.

use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};
use std::time::{Duration, Instant};

/// A share on a NAS: `\\host\share`.
#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct ShareRef {
    pub host: String,
    pub share: String,
}

/// Windows error codes that mean "this share wants a login": a refused
/// user name or password, and no login at all.
const LOGIN_CODES: [&str; 2] = ["(os error 1326)", "(os error 1244)"];

/// If a file error says Windows refused the login to a network share, which
/// share it was. `None` for every other error.
pub fn login_failure(error: &str) -> Option<ShareRef> {
    if !LOGIN_CODES.iter().any(|code| error.contains(code)) {
        return None;
    }
    let start = error.find(r"\\")?;
    parse_unc(&error[start..])
}

/// Reads `\\host\share` from the start of `text`, which may go on with more
/// of the path or with the rest of an error message.
fn parse_unc(text: &str) -> Option<ShareRef> {
    let rest = text.strip_prefix(r"\\")?;
    let rest = rest.strip_prefix(r"?\UNC\").unwrap_or(rest);
    let mut parts = rest.splitn(3, '\\');
    let host = parts.next()?.trim();
    // A colon cannot be part of a share name; one here starts the message.
    let share = parts.next()?.split(':').next()?.trim_end();
    if host.is_empty() || share.is_empty() || host.contains(char::is_whitespace) {
        return None;
    }
    Some(ShareRef { host: host.to_string(), share: share.to_string() })
}

/// Whether `host` and `share` are the share that one configured folder sits
/// on. Comparison ignores case and the direction of slashes.
pub fn share_holds_folder(host: &str, share: &str, folder: &str) -> bool {
    match parse_unc(&folder.replace('/', "\\")) {
        Some(found) => {
            !host.is_empty()
                && found.host.to_lowercase() == host.to_lowercase()
                && found.share.to_lowercase() == share.to_lowercase()
        }
        None => false,
    }
}

/// Refuses input that could not be a share name or a login, before any of it
/// reaches Windows.
pub fn check_input(host: &str, share: &str, username: &str, password: &str) -> Result<(), &'static str> {
    let bad_name = |s: &str| s.is_empty() || s.len() > 255 || s.chars().any(|c| c.is_control() || c == '\\' || c == '/');
    if bad_name(host) || host.contains(char::is_whitespace) {
        return Err("that is not a network address");
    }
    if bad_name(share) {
        return Err("that is not a share name");
    }
    if username.trim().is_empty() || username.len() > 256 || username.chars().any(char::is_control) {
        return Err("enter the NAS user name");
    }
    if password.len() > 256 || password.contains('\0') {
        return Err("that password is too long");
    }
    Ok(())
}

/// Why a login could not be made, in words for the person who typed it.
pub fn explain(code: u32, host: &str) -> String {
    match code {
        1326 | 86 => format!("The NAS at {host} did not accept that user name or password."),
        1219 => format!(
            "Windows on the server is already signed in to {host} as another user. \
             Sign that login out on the server (net use \\\\{host} /delete) and try again."
        ),
        1909 => format!("The account on {host} is locked. Unlock it on the NAS and try again."),
        53 => format!("The server cannot reach {host}. Check that the NAS is switched on and on the network."),
        67 => format!("{host} has no share with that name."),
        _ => format!("Windows could not sign in to {host} (error {code})."),
    }
}

/// Lets a failure be announced once per share per window, so a queue of
/// photos failing together asks once.
#[derive(Default)]
pub struct Announcer {
    last: HashMap<ShareRef, Instant>,
}

impl Announcer {
    pub fn admit(&mut self, share: &ShareRef, now: Instant, every: Duration) -> bool {
        match self.last.get(share) {
            Some(at) if now.duration_since(*at) < every => false,
            _ => {
                self.last.insert(share.clone(), now);
                true
            }
        }
    }
}

/// How long one share stays quiet after the app was asked to log in to it.
const ANNOUNCE_EVERY: Duration = Duration::from_secs(30);

/// Whether this process should tell the app about `share` now.
pub fn announce(share: &ShareRef) -> bool {
    static ANNOUNCER: OnceLock<Mutex<Announcer>> = OnceLock::new();
    ANNOUNCER
        .get_or_init(Default::default)
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .admit(share, Instant::now(), ANNOUNCE_EVERY)
}

/// Signs this machine's Windows account in to `share` and saves the login
/// for that NAS in Windows Credential Manager. `Ok(true)` when the login was
/// saved too, `Ok(false)` when it works only until Windows restarts.
#[cfg(windows)]
pub fn connect(share: &ShareRef, username: &str, password: &str) -> Result<bool, String> {
    use std::ptr::null_mut;
    use windows_sys::Win32::NetworkManagement::WNet::{WNetAddConnection2W, CONNECT_TEMPORARY, NETRESOURCEW, RESOURCETYPE_DISK};

    let mut remote = wide(&format!(r"\\{}\{}", share.host, share.share));
    let mut user = wide(username);
    let mut pass = wide(password);
    let resource = NETRESOURCEW {
        dwScope: 0,
        dwType: RESOURCETYPE_DISK,
        dwDisplayType: 0,
        dwUsage: 0,
        lpLocalName: null_mut(),
        lpRemoteName: remote.as_mut_ptr(),
        lpComment: null_mut(),
        lpProvider: null_mut(),
    };
    // SAFETY: every pointer is a NUL-terminated UTF-16 buffer that outlives
    // the call; Windows only reads them.
    let code = unsafe { WNetAddConnection2W(&resource, pass.as_ptr(), user.as_ptr(), CONNECT_TEMPORARY) };
    let outcome = if code == 0 {
        let saved = save(&share.host, &mut user, &pass);
        tracing::info!(host = %share.host, share = %share.share, saved, "signed in to a network share");
        Ok(saved)
    } else {
        tracing::warn!(host = %share.host, share = %share.share, code, "network share refused the login");
        Err(explain(code, &share.host))
    };
    for c in pass.iter_mut() {
        // SAFETY: a valid, aligned element of the buffer; volatile so the
        // wipe is not optimised away before the buffer is freed.
        unsafe { std::ptr::write_volatile(c, 0) };
    }
    outcome
}

/// Saves the login the way `cmdkey /add:<host>` does, so Windows uses it for
/// that NAS after a restart.
#[cfg(windows)]
fn save(host: &str, user: &mut [u16], pass: &[u16]) -> bool {
    use std::ptr::null_mut;
    use windows_sys::Win32::Foundation::FILETIME;
    use windows_sys::Win32::Security::Credentials::{CredWriteW, CREDENTIALW, CRED_PERSIST_LOCAL_MACHINE, CRED_TYPE_DOMAIN_PASSWORD};

    let mut target = wide(host);
    // The password without its terminating NUL, in bytes.
    let size = (pass.len().saturating_sub(1) * 2) as u32;
    let credential = CREDENTIALW {
        Flags: 0,
        Type: CRED_TYPE_DOMAIN_PASSWORD,
        TargetName: target.as_mut_ptr(),
        Comment: null_mut(),
        LastWritten: FILETIME { dwLowDateTime: 0, dwHighDateTime: 0 },
        CredentialBlobSize: size,
        CredentialBlob: pass.as_ptr() as *mut u8,
        Persist: CRED_PERSIST_LOCAL_MACHINE,
        AttributeCount: 0,
        Attributes: null_mut(),
        TargetAlias: null_mut(),
        UserName: user.as_mut_ptr(),
    };
    // SAFETY: the structure and the buffers it points into live for the
    // call; CredWriteW copies what it keeps.
    let ok = unsafe { CredWriteW(&credential, 0) } != 0;
    if !ok {
        tracing::warn!(host, error = %std::io::Error::last_os_error(), "could not save the network share login");
    }
    ok
}

#[cfg(windows)]
fn wide(text: &str) -> Vec<u16> {
    text.encode_utf16().chain(Some(0)).collect()
}

#[cfg(not(windows))]
pub fn connect(_share: &ShareRef, _username: &str, _password: &str) -> Result<bool, String> {
    Err("Signing in to a NAS from the app works when the server runs on Windows. \
         On this server, mount the share in the operating system instead."
        .to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn share(host: &str, name: &str) -> ShareRef {
        ShareRef { host: host.into(), share: name.into() }
    }

    #[test]
    fn the_error_from_the_screenshot_names_its_share() {
        let error = r"could not decode: \\192.168.50.20\Media\Public\SKWAD QA 20261217\DSCF5683.jpg: The user name or password is incorrect. (os error 1326)";
        assert_eq!(login_failure(error), Some(share("192.168.50.20", "Media")));
    }

    #[test]
    fn a_share_with_spaces_and_a_folder_only_path_is_named() {
        let error = r"could not open \\nas01\Team Photos: Logon failure (os error 1326)";
        assert_eq!(login_failure(error), Some(share("nas01", "Team Photos")));
    }

    #[test]
    fn the_extended_unc_form_is_understood() {
        let error = r"could not decode: \\?\UNC\nas01\shoots\a.jpg: x (os error 1326)";
        assert_eq!(login_failure(error), Some(share("nas01", "shoots")));
    }

    #[test]
    fn not_authenticated_also_asks_for_a_login() {
        let error = r"could not decode: \\nas01\shoots\a.jpg: x (os error 1244)";
        assert_eq!(login_failure(error), Some(share("nas01", "shoots")));
    }

    #[test]
    fn other_errors_do_not_ask() {
        // A missing file on a share we are logged in to.
        let missing = r"could not decode: \\nas01\shoots\a.jpg: The system cannot find the file specified. (os error 2)";
        assert_eq!(login_failure(missing), None);
        // The same code on a local drive is not a share login.
        let local = r"could not decode: D:\shoots\a.jpg: The user name or password is incorrect. (os error 1326)";
        assert_eq!(login_failure(local), None);
        assert_eq!(login_failure(""), None);
    }

    #[test]
    fn a_share_matches_only_a_folder_on_it() {
        let folder = r"\\192.168.50.20\Media\Public\SKWAD QA 20261217";
        assert!(share_holds_folder("192.168.50.20", "Media", folder));
        assert!(share_holds_folder("192.168.50.20", "MEDIA", &folder.replace('\\', "/")));
        assert!(share_holds_folder("192.168.50.20", "Media", r"\\192.168.50.20\Media"));
        assert!(share_holds_folder("192.168.50.20", "Media", r"\\?\UNC\192.168.50.20\Media\x"));
        // A different share, a different host, and a share whose name merely
        // starts the same way.
        assert!(!share_holds_folder("192.168.50.20", "Other", folder));
        assert!(!share_holds_folder("192.168.50.21", "Media", folder));
        assert!(!share_holds_folder("192.168.50.20", "Med", folder));
        assert!(!share_holds_folder("192.168.50.20", "Media", r"D:\Media"));
        assert!(!share_holds_folder("", "", ""));
    }

    #[test]
    fn the_common_failures_are_explained_and_none_shows_a_password() {
        assert!(explain(1326, "nas01").contains("user name or password"));
        assert!(explain(1219, "nas01").contains("another"));
        assert!(explain(53, "nas01").contains("reach"));
        assert!(explain(67, "nas01").contains("share"));
        assert!(explain(99999, "nas01").contains("99999"));
    }

    #[test]
    fn input_that_could_not_be_a_share_or_login_is_refused() {
        assert!(check_input("192.168.50.20", "Media", "skwad", "secret").is_ok());
        assert!(check_input("", "Media", "skwad", "x").is_err());
        assert!(check_input(r"nas\other", "Media", "skwad", "x").is_err());
        assert!(check_input("nas01", "a/b", "skwad", "x").is_err());
        assert!(check_input("nas01", "Media", " ", "x").is_err());
        assert!(check_input("nas01", "Media", "skwad", &"x".repeat(300)).is_err());
    }

    #[test]
    fn a_failing_share_is_announced_once_per_window() {
        let mut announcer = Announcer::default();
        let a = share("nas01", "shoots");
        let b = share("nas02", "shoots");
        let start = Instant::now();
        let window = Duration::from_secs(30);
        assert!(announcer.admit(&a, start, window));
        assert!(!announcer.admit(&a, start + Duration::from_secs(5), window));
        assert!(announcer.admit(&b, start + Duration::from_secs(5), window));
        assert!(announcer.admit(&a, start + Duration::from_secs(31), window));
    }

    /// Calls Windows for real, against this PC's own administrative share
    /// with an account that does not exist, so nothing is signed in or saved.
    /// Needs the Windows file sharing service: `cargo test -- --ignored`.
    #[cfg(windows)]
    #[test]
    #[ignore]
    fn windows_refuses_a_made_up_login_in_words() {
        let here = share("127.0.0.1", "C$");
        let refused = connect(&here, "skwad-no-such-user", "not-a-password").unwrap_err();
        assert!(refused.contains("127.0.0.1"), "{refused}");
        assert!(!refused.contains("not-a-password"), "{refused}");
    }
}
