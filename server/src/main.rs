//! MyDevice for Linux — web-based server monitor with login.

mod auth;
mod cleaner;
mod config;
mod error;
mod firewall;
mod history;
mod i18n;
mod jobs;
mod logs;
mod models;
mod monitor;
mod packages;
mod ports;
mod routes;
mod security;
mod services;
mod static_files;
mod storage;

use auth::{CredentialStore, Credentials, LoginLimiter, SessionStore};
use clap::{Parser, Subcommand};
use monitor::MonitorState;
use std::future::IntoFuture;
use std::io::{self, BufRead, IsTerminal};
use std::net::SocketAddr;
use std::path::{Path, PathBuf};
use std::process::ExitCode;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::sync::Semaphore;

const HISTORY_FILE: &str = "telemetry_24h.json";
/// Keeps the 24-hour history recording and housekeeping running while no browser is open.
const BACKGROUND_TICK: Duration = Duration::from_secs(20);
const MAX_PARALLEL_PASSWORD_CHECKS: usize = 2;
/// After a stop signal, requests that are being answered get this long to finish. Without a
/// limit one client that never completes its request would hold the server open until systemd
/// kills it.
const REQUEST_GRACE: Duration = Duration::from_secs(5);
/// Background work (a disk scan, a cleaner run) gets this long on top before the process ends.
const BACKGROUND_GRACE: Duration = Duration::from_secs(5);

#[derive(Parser)]
#[command(name = "mydevice-server", version, about)]
struct Cli {
    /// Address and port to listen on. Keep it on localhost and put an HTTPS reverse proxy
    /// (Caddy, Nginx) in front for access from the internet.
    #[arg(
        long,
        env = "MYDEVICE_BIND",
        default_value = "127.0.0.1:8787",
        global = true
    )]
    bind: SocketAddr,

    /// Directory for the login credentials and telemetry history.
    #[arg(long, env = "MYDEVICE_DATA_DIR", global = true)]
    data_dir: Option<PathBuf>,

    #[command(subcommand)]
    command: Option<Command>,
}

#[derive(Subcommand)]
enum Command {
    /// Start the web server (default).
    Serve,
    /// Create the login account or change its password.
    SetPassword {
        /// Login name. Defaults to the existing account, or "admin" for a new one.
        #[arg(long)]
        username: Option<String>,
        /// Read the password from standard input instead of prompting (for scripts).
        #[arg(long)]
        password_stdin: bool,
    },
}

#[derive(Clone)]
pub struct AppState {
    pub monitor: Arc<Mutex<MonitorState>>,
    pub credentials: Arc<CredentialStore>,
    pub sessions: Arc<SessionStore>,
    pub limiter: Arc<LoginLimiter>,
    pub verify_permits: Arc<Semaphore>,
    /// Background package operations (one at a time).
    pub jobs: Arc<jobs::JobStore>,
    /// The current disk usage scan.
    pub scans: Arc<storage::ScanStore>,
    /// Locations the file removal never touches (system directories, the server's own files).
    pub delete_guard: Arc<storage::DeleteGuard>,
    /// Held while the cleaner removes files, so two runs cannot overlap.
    pub cleaner_lock: Arc<tokio::sync::Mutex<()>>,
    /// Short-lived copy of the ufw state; also serializes firewall changes.
    pub firewall: Arc<firewall::FirewallCache>,
    /// The address the web UI listens on.
    pub bind: SocketAddr,
    /// True when the server runs as root and may change packages and system files.
    pub is_root: bool,
}

fn main() -> ExitCode {
    let cli = Cli::parse();
    let data_dir = config::resolve_data_dir(cli.data_dir.clone());

    let result = match cli.command.unwrap_or(Command::Serve) {
        Command::Serve => serve(cli.bind, &data_dir),
        Command::SetPassword {
            username,
            password_stdin,
        } => set_password(&data_dir, username, password_stdin),
    };

    match result {
        Ok(()) => ExitCode::SUCCESS,
        Err(message) => {
            eprintln!("error: {message}");
            ExitCode::FAILURE
        }
    }
}

fn read_new_password(from_stdin: bool) -> Result<String, String> {
    if from_stdin {
        let mut line = String::new();
        io::stdin()
            .lock()
            .read_line(&mut line)
            .map_err(|e| format!("cannot read password from stdin: {e}"))?;
        return Ok(line.trim_end_matches(['\r', '\n']).to_string());
    }
    if !io::stdin().is_terminal() {
        return Err(
            "no terminal available for the password prompt; use --password-stdin".to_string(),
        );
    }
    let first = rpassword::prompt_password("New password: ")
        .map_err(|e| format!("cannot read password: {e}"))?;
    let second = rpassword::prompt_password("Repeat password: ")
        .map_err(|e| format!("cannot read password: {e}"))?;
    if first != second {
        return Err("the two passwords do not match".to_string());
    }
    Ok(first)
}

fn set_password(
    data_dir: &Path,
    username: Option<String>,
    password_stdin: bool,
) -> Result<(), String> {
    let existing = auth::load_credentials(data_dir).map_err(|e| {
        format!(
            "cannot read {}: {e}",
            auth::credentials_path(data_dir).display()
        )
    })?;
    let username = username
        .or_else(|| existing.map(|c| c.username))
        .unwrap_or_else(|| "admin".to_string());
    auth::validate_username(&username)?;

    let password = read_new_password(password_stdin)?;
    auth::validate_new_password(&password, &username)?;

    let credentials = Credentials {
        password_hash: auth::hash_password(&password)?,
        username,
    };
    auth::save_credentials(data_dir, &credentials).map_err(|e| {
        format!(
            "cannot write {}: {e}",
            auth::credentials_path(data_dir).display()
        )
    })?;

    println!(
        "Login saved for user '{}' in {}",
        credentials.username,
        auth::credentials_path(data_dir).display()
    );
    println!("A running server picks up the change within a minute and signs out old sessions.");
    Ok(())
}

fn init_logging() {
    let level = std::env::var("MYDEVICE_LOG_LEVEL")
        .ok()
        .and_then(|v| v.parse::<tracing::Level>().ok())
        .unwrap_or(tracing::Level::INFO);
    // Colour codes only for a terminal: in the journal or a log file they are just noise.
    tracing_subscriber::fmt()
        .with_max_level(level)
        .with_ansi(io::stderr().is_terminal())
        .with_writer(io::stderr)
        .init();
}

fn serve(bind: SocketAddr, data_dir: &Path) -> Result<(), String> {
    init_logging();

    config::ensure_private_dir(data_dir)
        .map_err(|e| format!("cannot prepare data directory {}: {e}", data_dir.display()))?;

    let credentials = auth::load_credentials(data_dir)
        .map_err(|e| {
            format!(
                "cannot read {}: {e}",
                auth::credentials_path(data_dir).display()
            )
        })?
        .ok_or_else(|| {
            format!(
                "no login is configured yet.\n\
                 Create one first:  mydevice-server --data-dir {} set-password",
                data_dir.display()
            )
        })?;

    let monitor = MonitorState::new(data_dir.join(HISTORY_FILE))?;
    let state = AppState {
        monitor: Arc::new(Mutex::new(monitor)),
        credentials: Arc::new(CredentialStore::new(data_dir.to_path_buf(), credentials)),
        sessions: Arc::new(SessionStore::default()),
        limiter: Arc::new(LoginLimiter::default()),
        verify_permits: Arc::new(Semaphore::new(MAX_PARALLEL_PASSWORD_CHECKS)),
        jobs: Arc::new(jobs::JobStore::default()),
        scans: Arc::new(storage::ScanStore::default()),
        delete_guard: Arc::new(storage::DeleteGuard::new(data_dir)),
        cleaner_lock: Arc::new(tokio::sync::Mutex::new(())),
        firewall: Arc::new(firewall::FirewallCache::default()),
        bind,
        is_root: config::effective_uid() == Some(0),
    };

    if !static_files::is_frontend_available() {
        tracing::warn!("frontend is not built: run `npm ci && npm run build`, then rebuild");
    }
    if !bind.ip().is_loopback() {
        tracing::warn!(
            %bind,
            "listening on a non-local address over plain HTTP; passwords travel unencrypted \
             unless an HTTPS reverse proxy sits in front"
        );
    }

    let runtime = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| format!("cannot start async runtime: {e}"))?;
    let result = runtime.block_on(run(bind, data_dir.to_path_buf(), state));
    // Dropping the runtime would wait for unfinished background work without any limit.
    runtime.shutdown_timeout(BACKGROUND_GRACE);
    result
}

async fn run(bind: SocketAddr, data_dir: PathBuf, state: AppState) -> Result<(), String> {
    let listener = tokio::net::TcpListener::bind(bind)
        .await
        .map_err(|e| format!("cannot listen on {bind}: {e}"))?;

    tokio::spawn(background_tasks(state.clone()));

    tracing::info!(
        version = env!("CARGO_PKG_VERSION"),
        data_dir = %data_dir.display(),
        "MyDevice server listening on http://{bind}"
    );

    let app = routes::build_router(state);
    let (stopping_tx, stopping_rx) = tokio::sync::oneshot::channel::<()>();
    let server = axum::serve(
        listener,
        app.into_make_service_with_connect_info::<SocketAddr>(),
    )
    .with_graceful_shutdown(async move {
        shutdown_signal().await;
        let _ = stopping_tx.send(());
    })
    .into_future();

    tokio::select! {
        result = server => result.map_err(|e| format!("server error: {e}")),
        _ = async {
            let _ = stopping_rx.await;
            tokio::time::sleep(REQUEST_GRACE).await;
        } => {
            tracing::warn!(
                "open requests did not finish within {} s; closing them",
                REQUEST_GRACE.as_secs()
            );
            Ok(())
        }
    }
}

async fn background_tasks(state: AppState) {
    let mut ticker = tokio::time::interval(BACKGROUND_TICK);
    ticker.set_missed_tick_behavior(tokio::time::MissedTickBehavior::Skip);
    loop {
        ticker.tick().await;
        let monitor = state.monitor.clone();
        let _ = tokio::task::spawn_blocking(move || monitor::sample_background(&monitor)).await;

        if state.credentials.reload_if_changed() {
            state.sessions.clear();
            tracing::info!("login credentials changed on disk: all sessions signed out");
        }
        state.sessions.prune();
        state.limiter.prune();
    }
}

async fn shutdown_signal() {
    use tokio::signal::unix::{signal, SignalKind};
    let mut terminate = match signal(SignalKind::terminate()) {
        Ok(stream) => stream,
        Err(_) => {
            let _ = tokio::signal::ctrl_c().await;
            return;
        }
    };
    tokio::select! {
        _ = tokio::signal::ctrl_c() => {}
        _ = terminate.recv() => {}
    }
    tracing::info!("shutting down");
}
