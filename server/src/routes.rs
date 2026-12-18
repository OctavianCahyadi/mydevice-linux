//! HTTP API (`/api/...`) and router assembly.

use crate::auth::{self, AuthUser};
use crate::error::ApiError;
use crate::i18n::Lang;
use crate::models::{HistoryPoint, ListeningPort, ProcessEntry, SystemSnapshot};
use crate::monitor::{self, KillError};
use crate::{ports, static_files, AppState};
use axum::extract::{ConnectInfo, DefaultBodyLimit, Path, Query, Request, State};
use axum::http::{header, HeaderMap, HeaderValue, StatusCode};
use axum::middleware::{self, Next};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::net::SocketAddr;
use std::time::Instant;
use tower_http::compression::CompressionLayer;
use tower_http::trace::TraceLayer;

const MAX_API_BODY_BYTES: usize = 16 * 1024;
const MAX_LOGIN_USERNAME_BYTES: usize = 128;

const CONTENT_SECURITY_POLICY: &str = "default-src 'self'; script-src 'self'; \
style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self'; object-src 'none'; \
base-uri 'none'; form-action 'self'; frame-ancestors 'none'";

pub fn build_router(state: AppState) -> Router {
    let protected = Router::new()
        .route("/auth/me", get(me))
        .route("/system/snapshot", get(snapshot))
        .route("/system/history", get(history))
        .route("/processes", get(processes))
        .route("/processes/kill-by-name", post(kill_by_name))
        .route("/processes/{pid}/kill", post(kill_pid))
        .route("/network/listening", get(listening_ports))
        .route_layer(middleware::from_fn_with_state(
            state.clone(),
            auth::require_session,
        ));

    let api = Router::new()
        .route("/health", get(health))
        .route("/auth/login", post(login))
        .route("/auth/logout", post(logout))
        .merge(protected)
        .fallback(api_not_found)
        .layer(middleware::from_fn(auth::require_csrf_header))
        .layer(DefaultBodyLimit::max(MAX_API_BODY_BYTES));

    Router::new()
        .nest("/api", api)
        .fallback(static_files::serve)
        .layer(middleware::from_fn(security_headers))
        .layer(CompressionLayer::new())
        .layer(TraceLayer::new_for_http())
        .with_state(state)
}

async fn security_headers(request: Request, next: Next) -> Response {
    let is_api = request.uri().path().starts_with("/api/");
    let mut response = next.run(request).await;
    let headers = response.headers_mut();
    headers.insert(
        header::CONTENT_SECURITY_POLICY,
        HeaderValue::from_static(CONTENT_SECURITY_POLICY),
    );
    headers.insert(
        header::X_CONTENT_TYPE_OPTIONS,
        HeaderValue::from_static("nosniff"),
    );
    headers.insert(header::X_FRAME_OPTIONS, HeaderValue::from_static("DENY"));
    headers.insert(
        header::REFERRER_POLICY,
        HeaderValue::from_static("no-referrer"),
    );
    if is_api {
        // Telemetry and session answers must never be stored by browsers or proxies.
        headers.insert(header::CACHE_CONTROL, HeaderValue::from_static("no-store"));
    }
    response
}

async fn api_not_found() -> ApiError {
    ApiError::not_found("Unknown API endpoint.")
}

async fn blocking<T, F>(task: F) -> Result<T, ApiError>
where
    F: FnOnce() -> T + Send + 'static,
    T: Send + 'static,
{
    tokio::task::spawn_blocking(task)
        .await
        .map_err(|_| ApiError::internal("Internal task failed."))
}

// ---------------------------------------------------------------------------------------------
// Authentication
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SessionInfo {
    username: String,
    server_version: &'static str,
}

impl SessionInfo {
    fn new(username: String) -> Self {
        Self {
            username,
            server_version: env!("CARGO_PKG_VERSION"),
        }
    }
}

#[derive(Deserialize)]
struct LoginRequest {
    username: String,
    password: String,
}

async fn health() -> Json<serde_json::Value> {
    Json(serde_json::json!({ "status": "ok" }))
}

async fn login(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    lang: Lang,
    headers: HeaderMap,
    Json(body): Json<LoginRequest>,
) -> Result<Response, ApiError> {
    let ip = auth::client_ip(peer, &headers);
    if let Err(retry_after) = state.limiter.register_attempt(ip, Instant::now()) {
        tracing::warn!(%ip, "login blocked: too many attempts");
        let minutes = retry_after.div_ceil(60);
        return Err(ApiError::too_many_requests(
            if lang.is_en() {
                format!("Too many login attempts. Try again in {minutes} minutes.")
            } else {
                format!("Terlalu banyak percobaan login. Coba lagi dalam {minutes} menit.")
            },
            retry_after,
        ));
    }

    let invalid = || {
        ApiError::unauthorized(lang.tr(
            "Username atau password salah.",
            "Invalid username or password.",
        ))
    };

    // Oversized input is rejected before it reaches the (deliberately slow) password hash.
    if body.username.len() > MAX_LOGIN_USERNAME_BYTES
        || body.password.is_empty()
        || body.password.len() > auth::MAX_PASSWORD_BYTES
    {
        tracing::warn!(%ip, "login failed: malformed credentials");
        return Err(invalid());
    }

    let credentials = state.credentials.get();
    let account = credentials.username.clone();
    let LoginRequest { username, password } = body;
    let attempted_user: String = username.chars().take(auth::MAX_USERNAME_CHARS).collect();

    // Argon2 needs ~19 MiB per check; a small permit pool keeps a login flood from eating RAM.
    let permit = state
        .verify_permits
        .acquire()
        .await
        .map_err(|_| ApiError::internal("Login is unavailable."))?;
    let verified = blocking(move || auth::verify_login(&credentials, &username, &password)).await?;
    drop(permit);

    if !verified {
        tracing::warn!(%ip, user = ?attempted_user, "login failed");
        return Err(invalid());
    }

    state.limiter.record_success(ip);
    let token = state
        .sessions
        .create(&account)
        .map_err(ApiError::internal)?;
    tracing::info!(%ip, user = %account, "login succeeded");

    let cookie = auth::session_cookie(&token, auth::is_https_request(&headers));
    Ok(with_cookie(cookie, Json(SessionInfo::new(account))))
}

async fn logout(State(state): State<AppState>, headers: HeaderMap) -> Response {
    if let Some(token) = auth::session_token_from_headers(&headers) {
        state.sessions.remove(&token);
    }
    let cookie = auth::clear_session_cookie(auth::is_https_request(&headers));
    with_cookie(cookie, StatusCode::NO_CONTENT)
}

fn with_cookie(cookie: String, body: impl IntoResponse) -> Response {
    let mut response = body.into_response();
    if let Ok(value) = HeaderValue::from_str(&cookie) {
        response.headers_mut().insert(header::SET_COOKIE, value);
    }
    response
}

async fn me(Extension(user): Extension<AuthUser>) -> Json<SessionInfo> {
    Json(SessionInfo::new(user.username))
}

// ---------------------------------------------------------------------------------------------
// Telemetry
// ---------------------------------------------------------------------------------------------

async fn snapshot(State(state): State<AppState>) -> Result<Json<SystemSnapshot>, ApiError> {
    let monitor = state.monitor.clone();
    blocking(move || monitor::capture_snapshot(&monitor))
        .await
        .map(Json)
}

#[derive(Deserialize)]
struct HistoryQuery {
    hours: Option<u32>,
}

async fn history(
    State(state): State<AppState>,
    Query(query): Query<HistoryQuery>,
) -> Result<Json<Vec<HistoryPoint>>, ApiError> {
    let monitor = state.monitor.clone();
    let hours = query.hours.unwrap_or(24);
    blocking(move || monitor::telemetry_history(&monitor, hours))
        .await
        .map(Json)
}

// ---------------------------------------------------------------------------------------------
// Processes
// ---------------------------------------------------------------------------------------------

async fn processes(State(state): State<AppState>) -> Result<Json<Vec<ProcessEntry>>, ApiError> {
    let monitor = state.monitor.clone();
    blocking(move || monitor::list_processes(&monitor))
        .await
        .map(Json)
}

#[derive(Serialize)]
struct ActionMessage {
    message: String,
}

impl From<KillError> for ApiError {
    fn from(error: KillError) -> Self {
        match error {
            KillError::Invalid(message) => ApiError::bad_request(message),
            KillError::NotFound(message) => ApiError::not_found(message),
            KillError::Protected(message) => ApiError::forbidden(message),
            KillError::Stale(message) => ApiError::new(StatusCode::CONFLICT, message),
            KillError::Failed(message) => ApiError::forbidden(message),
        }
    }
}

#[derive(Deserialize, Default)]
#[serde(rename_all = "camelCase")]
struct KillRequest {
    #[serde(default)]
    kill_tree: bool,
    /// Start time the client saw for this PID; guards against PID reuse.
    start_time: Option<u64>,
}

async fn kill_pid(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
    Path(pid): Path<String>,
    Json(body): Json<KillRequest>,
) -> Result<Json<ActionMessage>, ApiError> {
    let pid: u32 = pid
        .parse()
        .map_err(|_| ApiError::bad_request(lang.tr("PID tidak valid.", "Invalid PID.")))?;
    let monitor = state.monitor.clone();
    let result = blocking(move || {
        monitor::kill_process_by_pid(&monitor, pid, body.kill_tree, body.start_time, lang)
    })
    .await?;
    match &result {
        Ok(_) => {
            tracing::info!(user = %user.username, pid, tree = body.kill_tree, "process stopped")
        }
        Err(error) => {
            tracing::warn!(user = %user.username, pid, ?error, "process stop refused or failed")
        }
    }
    Ok(Json(ActionMessage { message: result? }))
}

#[derive(Deserialize)]
struct KillByNameRequest {
    name: String,
}

async fn kill_by_name(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
    Json(body): Json<KillByNameRequest>,
) -> Result<Json<ActionMessage>, ApiError> {
    let monitor = state.monitor.clone();
    let name = body.name.clone();
    let result =
        blocking(move || monitor::kill_processes_by_name(&monitor, &body.name, lang)).await?;
    match &result {
        Ok(_) => tracing::info!(user = %user.username, name = ?name, "application stopped"),
        Err(error) => {
            tracing::warn!(user = %user.username, name = ?name, ?error, "application stop refused or failed")
        }
    }
    Ok(Json(ActionMessage { message: result? }))
}

// ---------------------------------------------------------------------------------------------
// Network
// ---------------------------------------------------------------------------------------------

async fn listening_ports(
    State(state): State<AppState>,
) -> Result<Json<Vec<ListeningPort>>, ApiError> {
    let monitor = state.monitor.clone();
    blocking(move || {
        let sockets = ports::listening_sockets();
        let inodes: HashSet<u64> = sockets.iter().map(|s| s.inode).collect();
        let owners = ports::socket_owners(&inodes);
        let pids: Vec<u32> = owners
            .values()
            .filter_map(|pids| ports::primary_owner(pids))
            .collect();
        let described = monitor::describe_pids(&monitor, &pids);

        let mut seen = HashSet::new();
        sockets
            .into_iter()
            .filter_map(|socket| {
                let pid = owners
                    .get(&socket.inode)
                    .and_then(|pids| ports::primary_owner(pids))
                    .unwrap_or(0);
                let (process_name, is_protected) = described.get(&pid).cloned().unwrap_or_default();
                let local_address = socket.display_address();
                // SO_REUSEPORT workers bind the same endpoint several times: list it once.
                seen.insert((socket.protocol, local_address.clone(), socket.port, pid))
                    .then(|| ListeningPort {
                        protocol: socket.protocol.to_string(),
                        is_exposed: socket.is_exposed(),
                        local_address,
                        local_port: socket.port,
                        state: if socket.protocol == "TCP" {
                            "LISTEN"
                        } else {
                            "BOUND"
                        }
                        .to_string(),
                        pid,
                        process_name,
                        is_protected,
                    })
            })
            .collect()
    })
    .await
    .map(Json)
}
