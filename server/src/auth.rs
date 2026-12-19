//! Single-administrator authentication: Argon2id password hash on disk, in-memory sessions,
//! per-client login throttling and CSRF protection for the JSON API.

use crate::config::ensure_private_dir;
use crate::error::ApiError;
use crate::AppState;
use argon2::password_hash::phc::PasswordHash;
use argon2::password_hash::{PasswordHasher, PasswordVerifier};
use argon2::Argon2;
use axum::extract::{Request, State};
use axum::http::{header, HeaderMap, Method};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use std::collections::HashMap;
use std::fs;
use std::io::{self, Write};
use std::net::{IpAddr, Ipv6Addr, SocketAddr};
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};
use std::path::{Path, PathBuf};
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime};
use subtle::ConstantTimeEq;

pub const SESSION_COOKIE: &str = "mydevice_session";
/// Browsers never attach custom headers to cross-site form posts or simple requests,
/// so requiring this header on every state-changing call blocks CSRF.
pub const CSRF_HEADER: &str = "x-requested-with";
pub const CSRF_HEADER_VALUE: &str = "mydevice-web";

pub const MIN_PASSWORD_CHARS: usize = 10;
pub const MAX_PASSWORD_BYTES: usize = 256;
pub const MAX_USERNAME_CHARS: usize = 32;

const CREDENTIALS_FILE: &str = "auth.json";
const SESSION_TOKEN_BYTES: usize = 32;
const SESSION_IDLE_TIMEOUT: Duration = Duration::from_secs(12 * 60 * 60);
const SESSION_MAX_LIFETIME: Duration = Duration::from_secs(7 * 24 * 60 * 60);
const MAX_SESSIONS: usize = 32;

const MAX_LOGIN_ATTEMPTS: u32 = 5;
const ATTEMPT_WINDOW: Duration = Duration::from_secs(15 * 60);
const LOCKOUT: Duration = Duration::from_secs(15 * 60);
const MAX_TRACKED_CLIENTS: usize = 10_000;

// ---------------------------------------------------------------------------------------------
// Credentials on disk
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Credentials {
    pub username: String,
    /// Argon2id PHC string (`$argon2id$v=19$...`); the plain password is never stored.
    pub password_hash: String,
}

pub fn credentials_path(data_dir: &Path) -> PathBuf {
    data_dir.join(CREDENTIALS_FILE)
}

pub fn load_credentials(data_dir: &Path) -> io::Result<Option<Credentials>> {
    match fs::read_to_string(credentials_path(data_dir)) {
        Ok(content) => serde_json::from_str(&content)
            .map(Some)
            .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e)),
        Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(None),
        Err(e) => Err(e),
    }
}

pub fn save_credentials(data_dir: &Path, credentials: &Credentials) -> io::Result<()> {
    ensure_private_dir(data_dir)?;
    let path = credentials_path(data_dir);
    let tmp = path.with_extension("json.tmp");
    let json = serde_json::to_vec_pretty(credentials)
        .map_err(|e| io::Error::new(io::ErrorKind::InvalidData, e))?;
    {
        let mut file = fs::OpenOptions::new()
            .write(true)
            .create(true)
            .truncate(true)
            .mode(0o600)
            .open(&tmp)?;
        // `mode` only applies when the file is created; tighten a leftover temp file too.
        file.set_permissions(fs::Permissions::from_mode(0o600))?;
        file.write_all(&json)?;
        file.sync_all()?;
    }
    fs::rename(&tmp, &path)
}

fn credentials_mtime(data_dir: &Path) -> Option<SystemTime> {
    fs::metadata(credentials_path(data_dir))
        .and_then(|m| m.modified())
        .ok()
}

/// Credentials cached in memory and reloaded when `set-password` rewrites the file.
pub struct CredentialStore {
    data_dir: PathBuf,
    current: Mutex<(Credentials, Option<SystemTime>)>,
}

impl CredentialStore {
    pub fn new(data_dir: PathBuf, credentials: Credentials) -> Self {
        let mtime = credentials_mtime(&data_dir);
        Self {
            data_dir,
            current: Mutex::new((credentials, mtime)),
        }
    }

    pub fn get(&self) -> Credentials {
        self.current
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .0
            .clone()
    }

    /// Returns true when the stored login changed; callers must then drop all sessions.
    pub fn reload_if_changed(&self) -> bool {
        let mtime = credentials_mtime(&self.data_dir);
        let mut current = self.current.lock().unwrap_or_else(|p| p.into_inner());
        if mtime == current.1 {
            return false;
        }
        current.1 = mtime;
        match load_credentials(&self.data_dir) {
            Ok(Some(fresh)) if fresh != current.0 => {
                current.0 = fresh;
                true
            }
            // A missing or unreadable file keeps the last known-good login.
            _ => false,
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Password rules and hashing
// ---------------------------------------------------------------------------------------------

pub fn validate_username(username: &str) -> Result<(), String> {
    let len = username.chars().count();
    if len == 0 || len > MAX_USERNAME_CHARS {
        return Err(format!(
            "Username must be 1 to {MAX_USERNAME_CHARS} characters long."
        ));
    }
    if !username
        .chars()
        .all(|c| c.is_ascii_alphanumeric() || matches!(c, '.' | '_' | '-'))
    {
        return Err("Username may only contain letters, digits, '.', '_' and '-'.".to_string());
    }
    Ok(())
}

pub fn validate_new_password(password: &str, username: &str) -> Result<(), String> {
    if password.chars().count() < MIN_PASSWORD_CHARS {
        return Err(format!(
            "Password must be at least {MIN_PASSWORD_CHARS} characters long."
        ));
    }
    if password.len() > MAX_PASSWORD_BYTES {
        return Err(format!(
            "Password must be at most {MAX_PASSWORD_BYTES} bytes long."
        ));
    }
    if password.eq_ignore_ascii_case(username) {
        return Err("Password must not be the same as the username.".to_string());
    }
    Ok(())
}

pub fn hash_password(password: &str) -> Result<String, String> {
    Argon2::default()
        .hash_password(password.as_bytes())
        .map(|hash| hash.to_string())
        .map_err(|e| format!("failed to hash password: {e}"))
}

pub fn verify_password(password: &str, password_hash: &str) -> bool {
    PasswordHash::new(password_hash)
        .map(|parsed| {
            Argon2::default()
                .verify_password(password.as_bytes(), &parsed)
                .is_ok()
        })
        .unwrap_or(false)
}

/// Checks a login attempt. The expensive hash check always runs, so the response time does
/// not reveal whether the username exists.
pub fn verify_login(credentials: &Credentials, username: &str, password: &str) -> bool {
    let password_ok = verify_password(password, &credentials.password_hash);
    let username_ok: bool = username
        .as_bytes()
        .ct_eq(credentials.username.as_bytes())
        .into();
    username_ok && password_ok
}

// ---------------------------------------------------------------------------------------------
// Sessions
// ---------------------------------------------------------------------------------------------

struct Session {
    username: String,
    created: Instant,
    last_seen: Instant,
}

impl Session {
    fn is_expired(&self, now: Instant) -> bool {
        now.saturating_duration_since(self.last_seen) > SESSION_IDLE_TIMEOUT
            || now.saturating_duration_since(self.created) > SESSION_MAX_LIFETIME
    }
}

/// Sessions live in memory only: a server restart signs everyone out.
#[derive(Default)]
pub struct SessionStore {
    sessions: Mutex<HashMap<String, Session>>,
}

fn new_session_token() -> Result<String, String> {
    let mut bytes = [0u8; SESSION_TOKEN_BYTES];
    getrandom::fill(&mut bytes).map_err(|e| format!("no secure randomness available: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

fn is_well_formed_token(token: &str) -> bool {
    token.len() == SESSION_TOKEN_BYTES * 2 && token.bytes().all(|b| b.is_ascii_hexdigit())
}

impl SessionStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<String, Session>> {
        self.sessions.lock().unwrap_or_else(|p| p.into_inner())
    }

    pub fn create(&self, username: &str) -> Result<String, String> {
        self.create_at(username, Instant::now())
    }

    fn create_at(&self, username: &str, now: Instant) -> Result<String, String> {
        let token = new_session_token()?;
        let mut sessions = self.lock();
        sessions.retain(|_, s| !s.is_expired(now));
        // Bound memory: a new login pushes out the least recently used session.
        while sessions.len() >= MAX_SESSIONS {
            let Some(oldest) = sessions
                .iter()
                .min_by_key(|(_, s)| s.last_seen)
                .map(|(token, _)| token.clone())
            else {
                break;
            };
            sessions.remove(&oldest);
        }
        sessions.insert(
            token.clone(),
            Session {
                username: username.to_string(),
                created: now,
                last_seen: now,
            },
        );
        Ok(token)
    }

    /// Returns the session's username and extends its idle timeout.
    pub fn touch(&self, token: &str) -> Option<String> {
        self.touch_at(token, Instant::now())
    }

    fn touch_at(&self, token: &str, now: Instant) -> Option<String> {
        if !is_well_formed_token(token) {
            return None;
        }
        let mut sessions = self.lock();
        match sessions.get_mut(token) {
            Some(session) if !session.is_expired(now) => {
                session.last_seen = now;
                Some(session.username.clone())
            }
            Some(_) => {
                sessions.remove(token);
                None
            }
            None => None,
        }
    }

    pub fn remove(&self, token: &str) {
        self.lock().remove(token);
    }

    pub fn clear(&self) {
        self.lock().clear();
    }

    pub fn prune(&self) {
        let now = Instant::now();
        self.lock().retain(|_, s| !s.is_expired(now));
    }
}

pub fn session_token_from_headers(headers: &HeaderMap) -> Option<String> {
    headers
        .get_all(header::COOKIE)
        .iter()
        .filter_map(|value| value.to_str().ok())
        .flat_map(|value| value.split(';'))
        .filter_map(|pair| pair.trim().split_once('='))
        .find(|(name, _)| *name == SESSION_COOKIE)
        .map(|(_, value)| value.to_string())
}

pub fn session_cookie(token: &str, secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}={token}; Path=/; HttpOnly; SameSite=Strict; Max-Age={}{}",
        SESSION_MAX_LIFETIME.as_secs(),
        if secure { "; Secure" } else { "" }
    )
}

pub fn clear_session_cookie(secure: bool) -> String {
    format!(
        "{SESSION_COOKIE}=; Path=/; HttpOnly; SameSite=Strict; Max-Age=0{}",
        if secure { "; Secure" } else { "" }
    )
}

/// True when the browser reached us over HTTPS through the reverse proxy.
pub fn is_https_request(headers: &HeaderMap) -> bool {
    headers
        .get("x-forwarded-proto")
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v.trim().eq_ignore_ascii_case("https"))
}

// ---------------------------------------------------------------------------------------------
// Login throttling
// ---------------------------------------------------------------------------------------------

struct Attempts {
    count: u32,
    window_start: Instant,
    locked_until: Option<Instant>,
}

/// Allows a handful of login attempts per client address, then locks that address out.
#[derive(Default)]
pub struct LoginLimiter {
    clients: Mutex<HashMap<IpAddr, Attempts>>,
}

/// One IPv6 customer usually owns a whole /64, so throttle the prefix instead of the address.
fn limiter_key(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V4(_) => ip,
        IpAddr::V6(v6) => match v6.to_ipv4_mapped() {
            Some(v4) => IpAddr::V4(v4),
            None => {
                let s = v6.segments();
                IpAddr::V6(Ipv6Addr::new(s[0], s[1], s[2], s[3], 0, 0, 0, 0))
            }
        },
    }
}

impl LoginLimiter {
    fn lock(&self) -> std::sync::MutexGuard<'_, HashMap<IpAddr, Attempts>> {
        self.clients.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Counts a login attempt before the password is checked, so parallel requests cannot
    /// slip past the limit. Returns the seconds to wait when the client is locked out.
    pub fn register_attempt(&self, ip: IpAddr, now: Instant) -> Result<(), u64> {
        let key = limiter_key(ip);
        let mut clients = self.lock();

        if !clients.contains_key(&key) && clients.len() >= MAX_TRACKED_CLIENTS {
            clients.retain(|_, a| !Self::is_stale(a, now));
            if clients.len() >= MAX_TRACKED_CLIENTS {
                if let Some(oldest) = clients
                    .iter()
                    .min_by_key(|(_, a)| a.window_start)
                    .map(|(ip, _)| *ip)
                {
                    clients.remove(&oldest);
                }
            }
        }

        let attempts = clients.entry(key).or_insert(Attempts {
            count: 0,
            window_start: now,
            locked_until: None,
        });

        if let Some(until) = attempts.locked_until {
            if now < until {
                return Err(until.saturating_duration_since(now).as_secs().max(1));
            }
            attempts.locked_until = None;
            attempts.count = 0;
            attempts.window_start = now;
        }
        if now.saturating_duration_since(attempts.window_start) > ATTEMPT_WINDOW {
            attempts.count = 0;
            attempts.window_start = now;
        }

        attempts.count += 1;
        if attempts.count > MAX_LOGIN_ATTEMPTS {
            attempts.locked_until = Some(now + LOCKOUT);
            return Err(LOCKOUT.as_secs());
        }
        Ok(())
    }

    pub fn record_success(&self, ip: IpAddr) {
        self.lock().remove(&limiter_key(ip));
    }

    fn is_stale(attempts: &Attempts, now: Instant) -> bool {
        match attempts.locked_until {
            Some(until) => now >= until,
            None => now.saturating_duration_since(attempts.window_start) > ATTEMPT_WINDOW,
        }
    }

    pub fn prune(&self) {
        let now = Instant::now();
        self.lock().retain(|_, a| !Self::is_stale(a, now));
    }
}

/// The address to throttle. `X-Forwarded-For` is only believed when the TCP peer is a reverse
/// proxy on this machine, and only its last entry (the one that proxy appended itself).
pub fn client_ip(peer: SocketAddr, headers: &HeaderMap) -> IpAddr {
    if peer.ip().is_loopback() {
        let forwarded = headers
            .get("x-forwarded-for")
            .and_then(|v| v.to_str().ok())
            .and_then(|v| v.rsplit(',').next())
            .and_then(|last| last.trim().parse::<IpAddr>().ok());
        if let Some(ip) = forwarded {
            return ip;
        }
    }
    peer.ip()
}

/// The port the browser connected to when a reverse proxy on this machine forwarded the request.
///
/// `None` for a direct connection and for an SSH tunnel, which sends no `X-Forwarded-For`. The
/// proxy's own statement (`X-Forwarded-Port`) wins over the port in the host name; without
/// either, the scheme decides.
pub fn proxy_port(peer: SocketAddr, headers: &HeaderMap) -> Option<u16> {
    if !peer.ip().is_loopback() || !headers.contains_key("x-forwarded-for") {
        return None;
    }
    let text = |name: &str| headers.get(name).and_then(|v| v.to_str().ok());
    let stated = text("x-forwarded-port")
        .and_then(|v| v.rsplit(',').next())
        .and_then(|last| last.trim().parse::<u16>().ok());
    let named = || {
        text("x-forwarded-host")
            .and_then(port_of_host)
            .or_else(|| text("host").and_then(port_of_host))
    };
    let by_scheme = if is_https_request(headers) { 443 } else { 80 };
    Some(
        stated
            .or_else(named)
            .filter(|port| *port != 0)
            .unwrap_or(by_scheme),
    )
}

/// The port of `name:port` or `[v6]:port`, if one is given.
fn port_of_host(host: &str) -> Option<u16> {
    let (name, port) = host.trim().rsplit_once(':')?;
    // A bare IPv6 address has colons too, but no port after its closing bracket.
    if name.contains(':') && !name.ends_with(']') {
        return None;
    }
    port.parse().ok()
}

// ---------------------------------------------------------------------------------------------
// Middleware
// ---------------------------------------------------------------------------------------------

/// The signed-in administrator, available to handlers behind [`require_session`].
#[derive(Debug, Clone)]
pub struct AuthUser {
    pub username: String,
}

pub async fn require_session(
    State(state): State<AppState>,
    mut request: Request,
    next: Next,
) -> Response {
    let username = session_token_from_headers(request.headers())
        .and_then(|token| state.sessions.touch(&token));
    match username {
        Some(username) => {
            request.extensions_mut().insert(AuthUser { username });
            next.run(request).await
        }
        None => ApiError::unauthorized("Authentication required.").into_response(),
    }
}

pub async fn require_csrf_header(request: Request, next: Next) -> Response {
    let is_safe = matches!(
        *request.method(),
        Method::GET | Method::HEAD | Method::OPTIONS
    );
    let has_header = request
        .headers()
        .get(CSRF_HEADER)
        .and_then(|v| v.to_str().ok())
        .is_some_and(|v| v == CSRF_HEADER_VALUE);
    if is_safe || has_header {
        next.run(request).await
    } else {
        ApiError::forbidden("Missing X-Requested-With header.").into_response()
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;
    use std::net::Ipv4Addr;

    fn ip(last: u8) -> IpAddr {
        IpAddr::V4(Ipv4Addr::new(203, 0, 113, last))
    }

    #[test]
    fn password_hash_roundtrip() {
        let hash = hash_password("correct horse battery").unwrap();
        assert!(hash.starts_with("$argon2id$"));
        assert!(verify_password("correct horse battery", &hash));
        assert!(!verify_password("wrong password", &hash));
        assert!(!verify_password("anything", "not-a-phc-string"));
    }

    #[test]
    fn login_requires_both_username_and_password() {
        let creds = Credentials {
            username: "admin".into(),
            password_hash: hash_password("s3cret-passphrase").unwrap(),
        };
        assert!(verify_login(&creds, "admin", "s3cret-passphrase"));
        assert!(!verify_login(&creds, "Admin", "s3cret-passphrase"));
        assert!(!verify_login(&creds, "admin", "s3cret"));
        assert!(!verify_login(&creds, "", ""));
    }

    #[test]
    fn password_and_username_rules() {
        assert!(validate_new_password("short", "admin").is_err());
        assert!(validate_new_password("adminadmin1", "adminadmin1").is_err());
        assert!(validate_new_password(&"x".repeat(MAX_PASSWORD_BYTES + 1), "admin").is_err());
        assert!(validate_new_password("long-enough-pass", "admin").is_ok());
        assert!(validate_username("ops.admin-1").is_ok());
        assert!(validate_username("").is_err());
        assert!(validate_username("has space").is_err());
        assert!(validate_username(&"a".repeat(MAX_USERNAME_CHARS + 1)).is_err());
    }

    #[test]
    fn credentials_are_saved_owner_only_and_reloaded() {
        let dir = std::env::temp_dir().join(format!("mydevice-auth-{}", std::process::id()));
        let _ = fs::remove_dir_all(&dir);
        assert_eq!(load_credentials(&dir).unwrap(), None);

        let creds = Credentials {
            username: "admin".into(),
            password_hash: "$argon2id$dummy".into(),
        };
        save_credentials(&dir, &creds).unwrap();
        assert_eq!(load_credentials(&dir).unwrap(), Some(creds.clone()));
        let mode = fs::metadata(credentials_path(&dir))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o777, 0o600);

        let store = CredentialStore::new(dir.clone(), creds.clone());
        assert!(!store.reload_if_changed());
        let changed = Credentials {
            username: "root2".into(),
            ..creds
        };
        save_credentials(&dir, &changed).unwrap();
        // Force a different mtime even on coarse-grained file systems.
        let later = SystemTime::now() + Duration::from_secs(5);
        fs::File::open(credentials_path(&dir))
            .unwrap()
            .set_modified(later)
            .unwrap();
        assert!(store.reload_if_changed());
        assert_eq!(store.get().username, "root2");
        assert!(!store.reload_if_changed());

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn sessions_expire_when_idle_or_too_old() {
        let store = SessionStore::default();
        let start = Instant::now();
        let token = store.create_at("admin", start).unwrap();
        assert_eq!(token.len(), 64);
        assert_eq!(store.touch_at(&token, start).as_deref(), Some("admin"));

        // Activity keeps the session alive past the idle timeout...
        let mut now = start;
        for _ in 0..3 {
            now += SESSION_IDLE_TIMEOUT - Duration::from_secs(60);
            assert!(store.touch_at(&token, now).is_some());
        }
        // ...but a quiet period ends it.
        assert!(store
            .touch_at(&token, now + SESSION_IDLE_TIMEOUT + Duration::from_secs(1))
            .is_none());
        assert!(
            store.touch_at(&token, now).is_none(),
            "expired sessions are removed"
        );

        // Even a busy session ends at the absolute lifetime.
        let token = store.create_at("admin", start).unwrap();
        let mut now = start;
        while now.saturating_duration_since(start) <= SESSION_MAX_LIFETIME {
            assert!(store.touch_at(&token, now).is_some());
            now += Duration::from_secs(6 * 60 * 60);
        }
        assert!(store.touch_at(&token, now).is_none());
    }

    #[test]
    fn session_store_rejects_garbage_and_is_bounded() {
        let store = SessionStore::default();
        assert!(store.touch("").is_none());
        assert!(store.touch("zz").is_none());
        assert!(store.touch(&"g".repeat(64)).is_none());

        let start = Instant::now();
        let first = store.create_at("admin", start).unwrap();
        for i in 1..=MAX_SESSIONS {
            store
                .create_at("admin", start + Duration::from_secs(i as u64))
                .unwrap();
        }
        assert_eq!(store.lock().len(), MAX_SESSIONS);
        assert!(store
            .touch_at(&first, start + Duration::from_secs(100))
            .is_none());

        let token = store.create("admin").unwrap();
        store.remove(&token);
        assert!(store.touch(&token).is_none());
    }

    #[test]
    fn cookie_parsing_and_format() {
        let mut headers = HeaderMap::new();
        headers.append(
            header::COOKIE,
            HeaderValue::from_static("theme=dark; other=1"),
        );
        assert_eq!(session_token_from_headers(&headers), None);
        headers.append(
            header::COOKIE,
            HeaderValue::from_static("a=b; mydevice_session=abc123; c=d"),
        );
        assert_eq!(
            session_token_from_headers(&headers).as_deref(),
            Some("abc123")
        );

        let cookie = session_cookie("tok", true);
        assert!(cookie.contains("HttpOnly") && cookie.contains("SameSite=Strict"));
        assert!(cookie.ends_with("; Secure"));
        assert!(!session_cookie("tok", false).contains("Secure"));
        assert!(clear_session_cookie(false).contains("Max-Age=0"));
    }

    #[test]
    fn limiter_locks_out_after_too_many_attempts() {
        let limiter = LoginLimiter::default();
        let start = Instant::now();
        for _ in 0..MAX_LOGIN_ATTEMPTS {
            assert!(limiter.register_attempt(ip(1), start).is_ok());
        }
        assert_eq!(
            limiter.register_attempt(ip(1), start),
            Err(LOCKOUT.as_secs())
        );
        // Still locked just before the lockout ends, other clients are unaffected.
        let almost = start + LOCKOUT - Duration::from_secs(10);
        assert_eq!(limiter.register_attempt(ip(1), almost), Err(10));
        assert!(limiter.register_attempt(ip(2), almost).is_ok());
        // Free again afterwards.
        assert!(limiter
            .register_attempt(ip(1), start + LOCKOUT + Duration::from_secs(1))
            .is_ok());
    }

    #[test]
    fn limiter_resets_on_success_and_after_the_window() {
        let limiter = LoginLimiter::default();
        let start = Instant::now();
        for _ in 0..MAX_LOGIN_ATTEMPTS {
            limiter.register_attempt(ip(3), start).unwrap();
        }
        limiter.record_success(ip(3));
        assert!(limiter.register_attempt(ip(3), start).is_ok());

        for _ in 0..MAX_LOGIN_ATTEMPTS - 1 {
            limiter.register_attempt(ip(4), start).unwrap();
        }
        let later = start + ATTEMPT_WINDOW + Duration::from_secs(1);
        for _ in 0..MAX_LOGIN_ATTEMPTS {
            assert!(limiter.register_attempt(ip(4), later).is_ok());
        }
    }

    #[test]
    fn ipv6_clients_are_throttled_per_prefix() {
        let a: IpAddr = "2001:db8:1:2::1".parse().unwrap();
        let b: IpAddr = "2001:db8:1:2:ffff::9".parse().unwrap();
        let other: IpAddr = "2001:db8:1:3::1".parse().unwrap();
        assert_eq!(limiter_key(a), limiter_key(b));
        assert_ne!(limiter_key(a), limiter_key(other));
        let mapped: IpAddr = "::ffff:203.0.113.7".parse().unwrap();
        assert_eq!(limiter_key(mapped), ip(7));
    }

    #[test]
    fn forwarded_header_is_only_trusted_from_a_local_proxy() {
        let mut headers = HeaderMap::new();
        headers.insert(
            "x-forwarded-for",
            HeaderValue::from_static("198.51.100.9, 203.0.113.5"),
        );
        let local: SocketAddr = "127.0.0.1:40000".parse().unwrap();
        let remote: SocketAddr = "192.0.2.44:40000".parse().unwrap();
        assert_eq!(client_ip(local, &headers), ip(5));
        assert_eq!(client_ip(remote, &headers), remote.ip());
        assert_eq!(client_ip(local, &HeaderMap::new()), local.ip());

        headers.insert("x-forwarded-proto", HeaderValue::from_static("https"));
        assert!(is_https_request(&headers));
        assert!(!is_https_request(&HeaderMap::new()));
    }

    #[test]
    fn the_proxy_port_is_only_taken_from_a_local_proxy() {
        let local: SocketAddr = "127.0.0.1:40000".parse().unwrap();
        let local_v6: SocketAddr = "[::1]:40000".parse().unwrap();
        let remote: SocketAddr = "192.0.2.44:40000".parse().unwrap();
        let with = |pairs: &[(&'static str, &'static str)]| {
            let mut headers = HeaderMap::new();
            for (name, value) in pairs {
                headers.insert(*name, HeaderValue::from_static(value));
            }
            headers
        };
        let forwarded = ("x-forwarded-for", "203.0.113.5");

        // An SSH tunnel and a direct connection name no proxy.
        assert_eq!(
            proxy_port(local, &with(&[("host", "localhost:8787")])),
            None
        );
        assert_eq!(
            proxy_port(remote, &with(&[forwarded, ("x-forwarded-port", "443")])),
            None
        );

        // Without a port anywhere, the scheme decides.
        assert_eq!(
            proxy_port(local, &with(&[forwarded, ("host", "monitor.example.com")])),
            Some(80)
        );
        let https = ("x-forwarded-proto", "https");
        assert_eq!(
            proxy_port(
                local,
                &with(&[forwarded, https, ("host", "monitor.example.com")])
            ),
            Some(443)
        );
        assert_eq!(
            proxy_port(
                local_v6,
                &with(&[forwarded, https, ("host", "[2001:db8::1]")])
            ),
            Some(443)
        );

        // A port in the host name, and the proxy's own statement before that.
        assert_eq!(
            proxy_port(
                local,
                &with(&[forwarded, https, ("host", "monitor.example.com:8443")])
            ),
            Some(8443)
        );
        assert_eq!(
            proxy_port(
                local,
                &with(&[
                    forwarded,
                    https,
                    ("x-forwarded-host", "[2001:db8::1]:9443"),
                    ("host", "127.0.0.1:8787")
                ])
            ),
            Some(9443)
        );
        assert_eq!(
            proxy_port(
                local,
                &with(&[
                    forwarded,
                    https,
                    ("x-forwarded-port", "8443, 2053"),
                    ("host", "monitor.example.com:8443")
                ])
            ),
            Some(2053)
        );
        // Nonsense falls back instead of naming port 0.
        assert_eq!(
            proxy_port(local, &with(&[forwarded, https, ("x-forwarded-port", "0")])),
            Some(443)
        );
        assert_eq!(
            proxy_port(
                local,
                &with(&[
                    forwarded,
                    ("x-forwarded-port", "http"),
                    ("host", "example.com:99999")
                ])
            ),
            Some(80)
        );
    }
}
