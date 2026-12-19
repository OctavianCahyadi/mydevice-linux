//! HTTP API (`/api/...`) and router assembly.

use crate::auth::{self, AuthUser};
use crate::cleaner::{self, CleanResult, CleanerScan};
use crate::error::ApiError;
use crate::firewall::{self, FirewallError, FirewallStatus, Lockout, RuleRequest};
use crate::i18n::Lang;
use crate::jobs::{JobView, StartError};
use crate::logs::{self, LogError, LogQuery, LogsResult};
use crate::models::{HistoryPoint, ListeningPort, ProcessEntry, SystemSnapshot};
use crate::monitor::{self, KillError};
use crate::packages::{
    self, ActionKind, InstalledOverview, PackageError, PackagePlan, PackageRequest, UpdatesOverview,
};
use crate::security::{self, Check, SshOverview};
use crate::services::{
    self, ScheduledOverview, ServiceError, ServiceUnit, ServicesOverview, UnitAction, UnitDetail,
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
        .route("/logs", get(logs_query))
        .route("/services", get(services_list))
        .route("/services/detail", get(services_detail))
        .route("/services/action", post(services_action))
        .route("/scheduled", get(scheduled_list))
        .route("/firewall", get(firewall_view))
        .route("/firewall/enable", post(firewall_enable))
        .route("/firewall/disable", post(firewall_disable))
        .route("/firewall/rules", post(firewall_add_rule))
        .route("/firewall/rules/delete", post(firewall_delete_rule))
        .route("/security/overview", get(security_overview))
        .route("/security/ssh", get(security_ssh))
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

/// Listening ports with their owning process and what the firewall does with each.
async fn collect_listeners(state: &AppState) -> Result<Vec<ListeningPort>, ApiError> {
    let monitor = state.monitor.clone();
    let mut listeners = blocking(move || {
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
                        firewall: None,
                    })
            })
            .collect::<Vec<_>>()
    })
    .await?;

    let status = state.firewall.get(state.is_root).await;
    for listener in &mut listeners {
        listener.firewall = firewall::listener_state(&status, listener).map(str::to_string);
    }
    Ok(listeners)
}

async fn listening_ports(
    State(state): State<AppState>,
) -> Result<Json<Vec<ListeningPort>>, ApiError> {
    collect_listeners(&state).await.map(Json)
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

// ---------------------------------------------------------------------------------------------
// Journal
// ---------------------------------------------------------------------------------------------

async fn logs_query(
    State(state): State<AppState>,
    lang: Lang,
    Query(query): Query<LogQuery>,
) -> Result<Json<LogsResult>, ApiError> {
    logs::query(&query, state.is_root)
        .await
        .map(Json)
        .map_err(|LogError::Invalid(field)| {
            ApiError::bad_request(format!(
                "{} {field}",
                lang.tr("Filter log tidak valid:", "Invalid log filter:")
            ))
        })
}

// ---------------------------------------------------------------------------------------------
// Services and scheduled tasks
// ---------------------------------------------------------------------------------------------

fn service_error(error: ServiceError, lang: Lang) -> ApiError {
    match error {
        ServiceError::Unsupported => ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            lang.tr(
                "systemd tidak tersedia di sistem ini.",
                "systemd is not available on this system.",
            ),
        ),
        ServiceError::InvalidName => {
            ApiError::bad_request(lang.tr("Nama unit tidak valid.", "Invalid unit name."))
        }
        ServiceError::NotFound => {
            ApiError::not_found(lang.tr("Unit tidak ditemukan.", "Unit not found."))
        }
        ServiceError::Protected => ApiError::forbidden(lang.tr(
            "Unit ini dilindungi: menghentikannya dapat memutus akses ke server.",
            "This unit is protected: stopping it could cut off access to the server.",
        )),
        ServiceError::NotRoot => ApiError::forbidden(lang.tr(
            "Server tidak berjalan sebagai root, sehingga tidak dapat mengubah layanan.",
            "The server does not run as root, so it cannot change services.",
        )),
        ServiceError::Failed(message) => ApiError::new(StatusCode::CONFLICT, message),
        ServiceError::Tool(message) => ApiError::internal(message),
    }
}

async fn services_list(State(state): State<AppState>) -> Json<ServicesOverview> {
    Json(services::list_services(state.is_root).await)
}

#[derive(Deserialize)]
struct UnitQuery {
    unit: String,
}

async fn services_detail(
    State(state): State<AppState>,
    lang: Lang,
    Query(query): Query<UnitQuery>,
) -> Result<Json<UnitDetail>, ApiError> {
    services::unit_detail(&query.unit, state.is_root)
        .await
        .map(Json)
        .map_err(|e| service_error(e, lang))
}

#[derive(Deserialize)]
struct UnitActionRequest {
    unit: String,
    action: UnitAction,
}

async fn services_action(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
    Json(body): Json<UnitActionRequest>,
) -> Result<Json<ServiceUnit>, ApiError> {
    let result = services::run_action(&body.unit, body.action, state.is_root).await;
    match &result {
        Ok(unit) => tracing::info!(
            user = %user.username,
            unit = %unit.name,
            action = ?body.action,
            active = %unit.active_state,
            enabled = %unit.file_state,
            "service action done"
        ),
        Err(error) => tracing::warn!(
            user = %user.username,
            unit = ?body.unit,
            action = ?body.action,
            ?error,
            "service action refused or failed"
        ),
    }
    result.map(Json).map_err(|e| service_error(e, lang))
}

async fn scheduled_list() -> Json<ScheduledOverview> {
    Json(services::list_scheduled().await)
}

// ---------------------------------------------------------------------------------------------
// Firewall (ufw)
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct FirewallView {
    #[serde(flatten)]
    status: FirewallStatus,
    /// Ports the SSH server listens on; rules for them cannot be turned into a lockout.
    ssh_ports: Vec<u16>,
    /// The port this browser reaches the web UI on (the server port, or the port of a reverse
    /// proxy on this machine); it is protected like SSH. `null` through an SSH tunnel.
    web_ui_port: Option<u16>,
    /// Ports that listen on a non-local address, with what the firewall does with each.
    listeners: Vec<ListeningPort>,
}

/// What has to stay reachable for the person who sent this request.
async fn firewall_guard(
    state: &AppState,
    peer: SocketAddr,
    headers: &HeaderMap,
    listeners: &[ListeningPort],
) -> firewall::Guard {
    let (settings, sessions) =
        tokio::join!(security::ssh_settings(state.is_root), security::sessions());
    let mut ssh_ports = security::ssh_ports(&settings);
    // A daemon that runs with another config file still shows up as a listener.
    for listener in listeners {
        let is_ssh = matches!(listener.process_name.as_str(), "sshd" | "dropbear");
        if is_ssh && listener.is_exposed && listener.protocol == "TCP" {
            ssh_ports.push(listener.local_port);
        }
    }
    ssh_ports.sort_unstable();
    ssh_ports.dedup();

    let mut own_addresses = security::session_addresses(&sessions);
    let client = auth::client_ip(peer, headers);
    if !client.is_loopback() {
        own_addresses.push(client);
    }
    firewall::Guard {
        ssh_ports,
        web_ui_port: web_ui_port(state.bind.port(), peer, headers, listeners),
        own_addresses,
    }
}

/// The port that has to stay open for this browser to keep reaching the web UI.
fn web_ui_port(
    server_port: u16,
    peer: SocketAddr,
    headers: &HeaderMap,
    listeners: &[ListeningPort],
) -> Option<u16> {
    if !peer.ip().is_loopback() {
        return Some(server_port);
    }
    // Through a reverse proxy on this machine the server port can stay closed to the outside;
    // the proxy's port is what must stay open. Only a port that really listens here counts:
    // with an outbound tunnel the browser's port is on somebody else's machine. Through an SSH
    // tunnel nothing but SSH is needed.
    auth::proxy_port(peer, headers).filter(|port| {
        listeners.iter().any(|listener| {
            listener.is_exposed && listener.protocol == "TCP" && listener.local_port == *port
        })
    })
}

fn lockout_message(lockout: &Lockout, lang: Lang) -> String {
    match lockout {
        Lockout::Ssh(port) => format!(
            "{} {port}.",
            lang.tr(
                "Ditolak: perubahan ini akan memblokir SSH di port",
                "Refused: this change would block SSH on port"
            )
        ),
        Lockout::WebUi(port) => format!(
            "{} {port}.",
            lang.tr(
                "Ditolak: perubahan ini akan memblokir halaman web ini di port",
                "Refused: this change would block this web page on port"
            )
        ),
        Lockout::OwnAddress(address) => format!(
            "{} ({address}).",
            lang.tr(
                "Ditolak: rentang alamat ini mencakup alamat Anda sendiri",
                "Refused: this address range includes your own address"
            )
        ),
    }
}

fn firewall_error(error: FirewallError, lang: Lang) -> ApiError {
    match error {
        FirewallError::NotInstalled => ApiError::new(
            StatusCode::NOT_IMPLEMENTED,
            lang.tr(
                "ufw tidak terpasang di sistem ini.",
                "ufw is not installed on this system.",
            ),
        ),
        FirewallError::NotRoot => ApiError::forbidden(lang.tr(
            "Server tidak berjalan sebagai root, sehingga tidak dapat mengubah firewall.",
            "The server does not run as root, so it cannot change the firewall.",
        )),
        FirewallError::Invalid(field) => ApiError::bad_request(match field {
            "port" => lang.tr(
                "Port tidak valid. Gunakan satu port (1-65535) atau rentang awal:akhir.",
                "Invalid port. Use one port (1-65535) or a range first:last.",
            ),
            "range-protocol" => lang.tr(
                "Rentang port memerlukan protokol TCP atau UDP.",
                "A port range needs the protocol TCP or UDP.",
            ),
            "protocol" => lang.tr(
                "Protokol tidak valid untuk aturan ini.",
                "Invalid protocol for this rule.",
            ),
            "from" => lang.tr(
                "Alamat asal tidak valid. Gunakan alamat IP atau rentang CIDR.",
                "Invalid source address. Use an IP address or a CIDR range.",
            ),
            "comment" => lang.tr(
                "Catatan hanya boleh berisi huruf, angka, spasi dan -_.,:/@+() (maks. 60).",
                "The note may only hold letters, digits, spaces and -_.,:/@+() (60 at most).",
            ),
            _ => lang.tr("Permintaan tidak valid.", "Invalid request."),
        }),
        FirewallError::Lockout(lockout) => ApiError::forbidden(lockout_message(&lockout, lang)),
        FirewallError::RolledBack(lockout) => ApiError::new(
            StatusCode::CONFLICT,
            format!(
                "{} {}",
                lockout_message(&lockout, lang),
                lang.tr(
                    "Firewall sudah dimatikan kembali. Izinkan port itu terlebih dahulu.",
                    "The firewall was switched off again. Allow that port first.",
                )
            ),
        ),
        FirewallError::Changed => ApiError::new(
            StatusCode::CONFLICT,
            lang.tr(
                "Daftar aturan sudah berubah. Daftar dimuat ulang, silakan coba lagi.",
                "The rule list has changed. It was reloaded, please try again.",
            ),
        ),
        FirewallError::Failed(message) => ApiError::new(StatusCode::CONFLICT, message),
        FirewallError::Tool(message) => ApiError::internal(message),
    }
}

async fn firewall_view(
    State(state): State<AppState>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
) -> Result<Json<FirewallView>, ApiError> {
    // This page is where rules are changed: always show the current state.
    let status = state.firewall.fresh(state.is_root).await;
    let listeners = collect_listeners(&state).await?;
    let guard = firewall_guard(&state, peer, &headers, &listeners).await;
    Ok(Json(FirewallView {
        status: (*status).clone(),
        ssh_ports: guard.ssh_ports,
        web_ui_port: guard.web_ui_port,
        listeners: listeners.into_iter().filter(|l| l.is_exposed).collect(),
    }))
}

#[derive(Deserialize)]
struct AllowPort {
    port: u16,
    protocol: firewall::Protocol,
}

#[derive(Deserialize, Default)]
struct FirewallEnableRequest {
    /// Ports that get an allow rule before the firewall is switched on.
    #[serde(default)]
    allow: Vec<AllowPort>,
}

async fn firewall_enable(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    lang: Lang,
    Json(body): Json<FirewallEnableRequest>,
) -> Result<Json<ActionMessage>, ApiError> {
    let listeners = collect_listeners(&state).await?;
    let guard = firewall_guard(&state, peer, &headers, &listeners).await;
    let allow: Vec<(u16, firewall::Protocol)> =
        body.allow.iter().map(|a| (a.port, a.protocol)).collect();
    let result = state.firewall.enable(&allow, &guard, state.is_root).await;
    match &result {
        Ok(()) => tracing::info!(user = %user.username, ?allow, "firewall enabled"),
        Err(error) => {
            tracing::warn!(user = %user.username, ?allow, ?error, "firewall enable refused or failed")
        }
    }
    result.map_err(|e| firewall_error(e, lang))?;
    Ok(Json(ActionMessage {
        message: lang
            .tr("Firewall diaktifkan.", "Firewall enabled.")
            .to_string(),
    }))
}

async fn firewall_disable(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    lang: Lang,
) -> Result<Json<ActionMessage>, ApiError> {
    let result = state.firewall.disable(state.is_root).await;
    match &result {
        Ok(()) => tracing::info!(user = %user.username, "firewall disabled"),
        Err(error) => {
            tracing::warn!(user = %user.username, ?error, "firewall disable refused or failed")
        }
    }
    result.map_err(|e| firewall_error(e, lang))?;
    Ok(Json(ActionMessage {
        message: lang
            .tr("Firewall dimatikan.", "Firewall disabled.")
            .to_string(),
    }))
}

async fn firewall_add_rule(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    lang: Lang,
    Json(body): Json<RuleRequest>,
) -> Result<Json<ActionMessage>, ApiError> {
    let listeners = collect_listeners(&state).await?;
    let guard = firewall_guard(&state, peer, &headers, &listeners).await;
    let result = state.firewall.add_rule(&body, &guard, state.is_root).await;
    match &result {
        Ok(command) => tracing::info!(user = %user.username, %command, "firewall rule added"),
        Err(error) => tracing::warn!(
            user = %user.username,
            rule = ?body,
            ?error,
            "firewall rule refused or failed"
        ),
    }
    result.map_err(|e| firewall_error(e, lang))?;
    Ok(Json(ActionMessage {
        message: lang.tr("Aturan ditambahkan.", "Rule added.").to_string(),
    }))
}

#[derive(Deserialize)]
struct RuleDeleteRequest {
    index: u32,
    /// The rule as the page showed it; the delete is refused when it no longer matches.
    signature: String,
}

async fn firewall_delete_rule(
    State(state): State<AppState>,
    Extension(user): Extension<AuthUser>,
    ConnectInfo(peer): ConnectInfo<SocketAddr>,
    headers: HeaderMap,
    lang: Lang,
    Json(body): Json<RuleDeleteRequest>,
) -> Result<Json<ActionMessage>, ApiError> {
    let listeners = collect_listeners(&state).await?;
    let guard = firewall_guard(&state, peer, &headers, &listeners).await;
    let result = state
        .firewall
        .delete_rule(body.index, &body.signature, &guard, state.is_root)
        .await;
    match &result {
        Ok(rule) => {
            tracing::info!(user = %user.username, index = body.index, %rule, "firewall rule deleted")
        }
        Err(error) => tracing::warn!(
            user = %user.username,
            index = body.index,
            rule = ?body.signature,
            ?error,
            "firewall rule delete refused or failed"
        ),
    }
    result.map_err(|e| firewall_error(e, lang))?;
    Ok(Json(ActionMessage {
        message: lang.tr("Aturan dihapus.", "Rule deleted.").to_string(),
    }))
}

// ---------------------------------------------------------------------------------------------
// Security review
// ---------------------------------------------------------------------------------------------

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct SecurityOverview {
    checks: Vec<Check>,
    is_root: bool,
    /// Unix seconds.
    checked_at: i64,
}

async fn security_overview(
    State(state): State<AppState>,
) -> Result<Json<SecurityOverview>, ApiError> {
    let firewall_status = state.firewall.fresh(state.is_root).await;
    let listeners = collect_listeners(&state).await?;
    let (ssh, auto_updates, scheduled, units, updates) = tokio::join!(
        security::ssh_overview(state.is_root),
        security::auto_updates(),
        services::list_scheduled(),
        services::list_services(state.is_root),
        packages::list_updates(state.is_root)
    );
    let updates = updates.ok();
    let checks = security::build_checks(&security::CheckInputs {
        firewall: &firewall_status,
        ssh: &ssh,
        auto_updates,
        listeners: &listeners,
        cron: &scheduled.cron,
        user_crontabs_readable: scheduled.user_crontabs_readable,
        services: &units,
        updates: updates.as_ref(),
        bind_is_public: !state.bind.ip().is_loopback(),
    });
    Ok(Json(SecurityOverview {
        checks,
        is_root: state.is_root,
        checked_at: chrono::Utc::now().timestamp(),
    }))
}

async fn security_ssh(State(state): State<AppState>) -> Json<SshOverview> {
    Json(security::ssh_overview(state.is_root).await)
}

#[cfg(test)]
mod tests {
    use super::*;
    use axum::http::HeaderValue;

    fn listener(address: &str, port: u16, protocol: &str, exposed: bool) -> ListeningPort {
        ListeningPort {
            protocol: protocol.to_string(),
            local_address: address.to_string(),
            local_port: port,
            state: "LISTEN".to_string(),
            pid: 1,
            process_name: "nginx".to_string(),
            is_exposed: exposed,
            is_protected: false,
            firewall: None,
        }
    }

    #[test]
    fn the_web_ui_port_follows_the_way_the_browser_came_in() {
        let direct: SocketAddr = "198.51.100.7:50000".parse().unwrap();
        let local: SocketAddr = "127.0.0.1:50000".parse().unwrap();
        let listeners = [
            listener("0.0.0.0", 443, "TCP", true),
            listener("127.0.0.1", 8443, "TCP", false),
            listener("0.0.0.0", 2053, "UDP", true),
        ];
        let mut proxied = HeaderMap::new();
        proxied.insert("x-forwarded-for", HeaderValue::from_static("198.51.100.7"));
        proxied.insert("x-forwarded-proto", HeaderValue::from_static("https"));

        // Straight to the server port: that port, whatever the headers claim.
        assert_eq!(web_ui_port(8787, direct, &proxied, &listeners), Some(8787));
        // SSH tunnel: nothing besides SSH has to stay open.
        assert_eq!(
            web_ui_port(8787, local, &HeaderMap::new(), &listeners),
            None
        );
        // Reverse proxy on this machine: the port the proxy listens on.
        assert_eq!(web_ui_port(8787, local, &proxied, &listeners), Some(443));

        // A port that is not open to the outside here is not ours to protect: local only,
        // UDP only, or on another machine (outbound tunnel).
        for port in ["8443", "2053", "9443"] {
            let mut headers = proxied.clone();
            headers.insert("x-forwarded-port", HeaderValue::from_str(port).unwrap());
            assert_eq!(web_ui_port(8787, local, &headers, &listeners), None);
        }
    }
}
