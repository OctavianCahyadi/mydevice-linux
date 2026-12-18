//! HTTP API (`/api/...`) and router assembly.

use crate::auth::{self, AuthUser};
use crate::cleaner::{self, CleanResult, CleanerScan};
use crate::error::ApiError;
use crate::i18n::Lang;
use crate::jobs::{JobView, StartError};
use crate::models::{HistoryPoint, ListeningPort, ProcessEntry, SystemSnapshot};
use crate::monitor::{self, KillError};
use crate::packages::{
    self, ActionKind, InstalledOverview, PackageError, PackagePlan, PackageRequest, UpdatesOverview,
};
use crate::storage::{self, ScanView, StorageError};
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
        .route("/packages/installed", get(packages_installed))
        .route("/packages/updates", get(packages_updates))
        .route("/packages/plan", post(packages_plan))
        .route("/packages/run", post(packages_run))
        .route("/jobs/latest", get(job_latest))
        .route("/jobs/{id}", get(job_view))
        .route("/cleaner/scan", get(cleaner_scan))
        .route("/cleaner/run", post(cleaner_run))
        .route("/storage/scan", post(storage_scan_start))
        .route("/storage/scan/{id}", get(storage_scan_view))
        .route("/storage/scan/{id}/cancel", post(storage_scan_cancel))
        .route("/storage/delete-file", post(storage_delete_file))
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

// ---------------------------------------------------------------------------------------------
// Packages (APT)
// ---------------------------------------------------------------------------------------------

fn package_error(error: PackageError, lang: Lang) -> ApiError {
    match error {
        PackageError::Unsupported => ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            lang.tr(
                "APT tidak tersedia di sistem ini.",
                "APT is not available on this system.",
            ),
        ),
        PackageError::Invalid(message) => ApiError::bad_request(message),
        PackageError::Protected(names) => ApiError::forbidden(format!(
            "{} {}",
            lang.tr(
                "Paket yang dilindungi tidak dapat dihapus:",
                "Protected packages cannot be removed:"
            ),
            names.join(", ")
        )),
        PackageError::NotInstalled(name) => ApiError::not_found(format!(
            "{} {name}",
            lang.tr("Paket tidak terpasang:", "Package is not installed:")
        )),
        PackageError::Tool(message) => ApiError::internal(message),
    }
}

async fn packages_installed(
    State(state): State<AppState>,
    lang: Lang,
) -> Result<Json<InstalledOverview>, ApiError> {
    packages::list_installed(state.is_root)
        .await
        .map(Json)
        .map_err(|e| package_error(e, lang))
}

async fn packages_updates(
    State(state): State<AppState>,
    lang: Lang,
) -> Result<Json<UpdatesOverview>, ApiError> {
    let mut overview = packages::list_updates(state.is_root)
        .await
        .map_err(|e| package_error(e, lang))?;
    // APT leaves no trace on disk when every index was already current, so a refresh run
    // from here counts too.
    overview.last_refresh = overview
        .last_refresh
        .max(state.jobs.last_success(ActionKind::Refresh.job_kind()));
    Ok(Json(overview))
}

/// Simulates a package operation so the administrator can review it. Changes nothing.
async fn packages_plan(
    lang: Lang,
    Json(body): Json<PackageRequest>,
) -> Result<Json<PackagePlan>, ApiError> {
    packages::plan(&body)
        .await
        .map(|(plan, _)| Json(plan))
        .map_err(|e| package_error(e, lang))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct PackageRunRequest {
    #[serde(flatten)]
    request: PackageRequest,
    /// Removals the administrator saw and confirmed in the plan.
    #[serde(default)]
    confirmed_removals: Vec<String>,
}

async fn packages_run(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
    Json(body): Json<PackageRunRequest>,
) -> Result<Json<JobView>, ApiError> {
    let action = body.request.action;
    if !state.is_root {
        return Err(ApiError::forbidden(lang.tr(
            "Server tidak berjalan sebagai root, sehingga tidak dapat mengubah paket.",
            "The server does not run as root, so it cannot change packages.",
        )));
    }

    // The plan is computed again right before the run: what was confirmed in the browser may
    // be minutes old.
    let (plan, package_names) = packages::plan(&body.request)
        .await
        .map_err(|e| package_error(e, lang))?;

    let refuse = |status: StatusCode, message: String| {
        tracing::warn!(
            user = %user.username,
            ?action,
            packages = ?package_names,
            reason = %message,
            "package operation refused"
        );
        ApiError::new(status, message)
    };

    if !plan.blocked.is_empty() {
        return Err(refuse(
            StatusCode::FORBIDDEN,
            format!(
                "{} {}",
                lang.tr(
                    "Operasi ini akan menghapus paket yang dilindungi:",
                    "This operation would remove protected packages:"
                ),
                plan.blocked.join(", ")
            ),
        ));
    }
    if let Some(error) = &plan.error {
        return Err(refuse(
            StatusCode::CONFLICT,
            format!(
                "{} {error}",
                lang.tr("APT tidak dapat melakukannya:", "APT cannot do this:")
            ),
        ));
    }
    if action != ActionKind::Refresh && plan.is_empty() {
        return Err(refuse(
            StatusCode::CONFLICT,
            lang.tr("Tidak ada yang perlu dilakukan.", "There is nothing to do.")
                .to_string(),
        ));
    }
    if plan
        .removals
        .iter()
        .any(|r| !body.confirmed_removals.contains(&r.name))
    {
        return Err(refuse(
            StatusCode::CONFLICT,
            lang.tr(
                "Daftar paket yang akan dihapus berubah. Periksa kembali rencananya.",
                "The list of packages to remove has changed. Review the plan again.",
            )
            .to_string(),
        ));
    }

    match state
        .jobs
        .start(packages::job_spec(action, &package_names), &user.username)
    {
        Ok(job) => {
            tracing::info!(
                user = %user.username,
                ?action,
                packages = ?package_names,
                removals = plan.removals.len(),
                job = %job.id,
                "package operation started"
            );
            Ok(Json(job.view(0)))
        }
        Err(StartError::Busy(active)) => Err(refuse(
            StatusCode::CONFLICT,
            format!(
                "{} {}",
                lang.tr(
                    "Operasi paket lain masih berjalan:",
                    "Another package operation is still running:"
                ),
                active.title
            ),
        )),
        Err(StartError::Internal(message)) => Err(ApiError::internal(message)),
    }
}

// ---------------------------------------------------------------------------------------------
// Background jobs
// ---------------------------------------------------------------------------------------------

async fn job_latest(State(state): State<AppState>) -> Json<Option<JobView>> {
    Json(state.jobs.latest().map(|job| job.view(0)))
}

#[derive(Deserialize)]
struct JobQuery {
    since: Option<u64>,
}

async fn job_view(
    State(state): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
    Query(query): Query<JobQuery>,
) -> Result<Json<JobView>, ApiError> {
    state
        .jobs
        .get(&id)
        .map(|job| Json(job.view(query.since.unwrap_or(0))))
        .ok_or_else(|| {
            ApiError::not_found(lang.tr(
                "Operasi tidak ditemukan (server mungkin baru dimulai ulang).",
                "Operation not found (the server may have been restarted).",
            ))
        })
}

// ---------------------------------------------------------------------------------------------
// Cleaner
// ---------------------------------------------------------------------------------------------

async fn cleaner_scan(State(state): State<AppState>) -> Result<Json<CleanerScan>, ApiError> {
    cleaner::scan(state.is_root)
        .await
        .map(Json)
        .map_err(ApiError::internal)
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase")]
struct CleanerRunRequest {
    category_ids: Vec<String>,
}

async fn cleaner_run(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
    Json(body): Json<CleanerRunRequest>,
) -> Result<Json<CleanResult>, ApiError> {
    if !cleaner::are_valid_categories(&body.category_ids) {
        return Err(ApiError::bad_request(lang.tr(
            "Kategori pembersihan tidak valid.",
            "Invalid cleaner category.",
        )));
    }
    let Ok(_running) = state.cleaner_lock.try_lock() else {
        return Err(ApiError::new(
            StatusCode::CONFLICT,
            lang.tr(
                "Pembersihan lain masih berjalan.",
                "Another cleaning run is still in progress.",
            ),
        ));
    };

    let result = cleaner::run(&body.category_ids, state.is_root).await;
    tracing::info!(
        user = %user.username,
        categories = ?body.category_ids,
        freed_bytes = result.freed_bytes,
        removed_items = result.removed_items,
        failed_items = result.failed_items,
        "cleaner finished"
    );
    Ok(Json(result))
}

// ---------------------------------------------------------------------------------------------
// Storage analyzer
// ---------------------------------------------------------------------------------------------

fn storage_error(error: StorageError, lang: Lang) -> ApiError {
    match error {
        StorageError::Invalid(message) => ApiError::bad_request(message),
        StorageError::NotFound => {
            ApiError::not_found(lang.tr("Path tidak ditemukan.", "The path does not exist."))
        }
        StorageError::Protected => ApiError::forbidden(lang.tr(
            "Lokasi ini dilindungi: berkas sistem tidak dapat dihapus dari sini.",
            "This location is protected: system files cannot be deleted from here.",
        )),
        StorageError::Changed => ApiError::new(
            StatusCode::CONFLICT,
            lang.tr(
                "Berkas berubah sejak pemindaian. Pindai ulang lalu coba lagi.",
                "The file changed since the scan. Scan again and retry.",
            ),
        ),
        StorageError::InUse(holder) => ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "{} {holder}. {}",
                lang.tr("Berkas sedang dipakai oleh", "The file is in use by"),
                lang.tr(
                    "Menghapusnya tidak membebaskan ruang sampai proses itu berhenti.",
                    "Deleting it would not free the space until that process stops."
                )
            ),
        ),
        StorageError::Denied => ApiError::forbidden(lang.tr(
            "Izin ditolak untuk akun layanan server.",
            "Permission denied for the server's service account.",
        )),
        StorageError::Failed(message) => ApiError::internal(message),
    }
}

#[derive(Deserialize)]
struct ScanRequest {
    path: String,
}

async fn storage_scan_start(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
    Json(body): Json<ScanRequest>,
) -> Result<Json<ScanView>, ApiError> {
    let scan = state
        .scans
        .start(&body.path, &state.delete_guard)
        .map_err(|e| storage_error(e, lang))?;
    tracing::info!(user = %user.username, path = %scan.path, "storage scan started");
    Ok(Json(scan.view()))
}

fn scan_not_found(lang: Lang) -> ApiError {
    ApiError::not_found(lang.tr(
        "Pemindaian tidak ditemukan atau sudah digantikan.",
        "Scan not found or already replaced by a newer one.",
    ))
}

async fn storage_scan_view(
    State(state): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
) -> Result<Json<ScanView>, ApiError> {
    state
        .scans
        .get(&id)
        .map(|scan| Json(scan.view()))
        .ok_or_else(|| scan_not_found(lang))
}

async fn storage_scan_cancel(
    State(state): State<AppState>,
    lang: Lang,
    Path(id): Path<String>,
) -> Result<Json<ScanView>, ApiError> {
    let scan = state.scans.get(&id).ok_or_else(|| scan_not_found(lang))?;
    scan.cancel();
    Ok(Json(scan.view()))
}

#[derive(Deserialize)]
struct DeleteFileRequest {
    path: String,
    /// Size and modification time from the scan; the file is only removed when both still match.
    size: u64,
    modified: i64,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct DeleteFileResponse {
    message: String,
    freed_bytes: u64,
}

async fn storage_delete_file(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
    Json(body): Json<DeleteFileRequest>,
) -> Result<Json<DeleteFileResponse>, ApiError> {
    let guard = state.delete_guard.clone();
    let path = body.path.clone();
    let result =
        blocking(move || storage::delete_file(&body.path, body.size, body.modified, &guard))
            .await?;
    match result {
        Ok(deleted) => {
            tracing::info!(
                user = %user.username,
                path = ?path,
                freed_bytes = deleted.bytes,
                "file deleted"
            );
            Ok(Json(DeleteFileResponse {
                message: lang.tr("Berkas dihapus.", "File deleted.").to_string(),
                freed_bytes: deleted.bytes,
            }))
        }
        Err(error) => {
            tracing::warn!(user = %user.username, path = ?path, ?error, "file delete refused or failed");
            Err(storage_error(error, lang))
        }
    }
}
