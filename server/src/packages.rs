//! APT / dpkg package information and operations (Debian, Ubuntu).
//!
//! Reads go through `dpkg-query` and `apt-get -s` (simulation, no root needed). Changes are run
//! as background jobs. Every change is simulated first: the request is refused when the
//! simulation would remove a package the server depends on to stay reachable.

use crate::jobs::JobSpec;
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::path::Path;
use std::process::Stdio;
use std::time::{Duration, UNIX_EPOCH};
use tokio::process::Command;

const APT_GET: &str = "/usr/bin/apt-get";
const APT_MARK: &str = "/usr/bin/apt-mark";
const DPKG_QUERY: &str = "/usr/bin/dpkg-query";
const APT_LISTS_DIR: &str = "/var/lib/apt/lists";
const APT_UPDATE_STAMP: &str = "/var/lib/apt/periodic/update-success-stamp";
const REBOOT_REQUIRED: &str = "/run/reboot-required";
const REBOOT_REQUIRED_PKGS: &str = "/run/reboot-required.pkgs";

const QUERY_TIMEOUT: Duration = Duration::from_secs(90);
pub const MAX_PACKAGES_PER_REQUEST: usize = 100;
const MAX_PACKAGE_NAME_BYTES: usize = 128;

/// Packages the server never removes: without them the machine cannot boot, cannot be reached
/// over the network, or cannot install packages any more. Essential and `required` packages are
/// protected as well (see [`DpkgPackage::is_protected`]).
const PROTECTED_PACKAGES: &[&str] = &[
    "apt",
    "dpkg",
    "libc6",
    "init",
    "systemd",
    "systemd-sysv",
    "systemd-resolved",
    "udev",
    "dbus",
    "sudo",
    "openssh-server",
    "netplan.io",
    "ifupdown",
    "grub-common",
    "grub2-common",
    "grub-pc",
    "grub-efi-amd64",
    "grub-efi-amd64-signed",
    "grub-efi-arm64",
    "grub-efi-arm64-signed",
    "shim-signed",
    "initramfs-tools",
];

pub fn is_supported() -> bool {
    Path::new(APT_GET).is_file() && Path::new(DPKG_QUERY).is_file()
}

// ---------------------------------------------------------------------------------------------
// Requests
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ActionKind {
    /// `apt-get update`: download the package lists.
    Refresh,
    /// Upgrade everything that can be upgraded without removing a package.
    UpgradeAll,
    /// Upgrade the listed packages only.
    Upgrade,
    /// Remove the listed packages (configuration files stay on disk).
    Remove,
    /// Remove packages that were installed as dependencies and are no longer needed.
    Autoremove,
}

impl ActionKind {
    pub fn job_kind(self) -> &'static str {
        match self {
            ActionKind::Refresh => "apt-refresh",
            ActionKind::UpgradeAll => "apt-upgrade-all",
            ActionKind::Upgrade => "apt-upgrade",
            ActionKind::Remove => "apt-remove",
            ActionKind::Autoremove => "apt-autoremove",
        }
    }

    fn takes_packages(self) -> bool {
        matches!(self, ActionKind::Upgrade | ActionKind::Remove)
    }
}

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct PackageRequest {
    pub action: ActionKind,
    #[serde(default)]
    pub packages: Vec<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum PackageError {
    /// APT is not available on this system.
    Unsupported,
    /// The request itself is malformed (bad name, empty list, ...).
    Invalid(String),
    /// The request names or would remove a protected package.
    Protected(Vec<String>),
    /// A named package is not installed.
    NotInstalled(String),
    /// `dpkg-query` or `apt-get` could not be run.
    Tool(String),
}

/// Debian package names: lowercase letters, digits, `+`, `-`, `.`, at least two characters,
/// optionally followed by `:architecture`. Anything else never reaches the command line.
pub fn is_valid_package_name(name: &str) -> bool {
    if name.is_empty() || name.len() > MAX_PACKAGE_NAME_BYTES {
        return false;
    }
    let (base, arch) = match name.split_once(':') {
        Some((base, arch)) => (base, Some(arch)),
        None => (name, None),
    };
    let base_ok = base.len() >= 2
        && base
            .bytes()
            .next()
            .is_some_and(|b| b.is_ascii_lowercase() || b.is_ascii_digit())
        && base.bytes().all(|b| {
            b.is_ascii_lowercase() || b.is_ascii_digit() || matches!(b, b'+' | b'-' | b'.')
        });
    let arch_ok = arch.is_none_or(|a| {
        !a.is_empty()
            && a.bytes()
                .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
    });
    base_ok && arch_ok
}

fn base_name(name: &str) -> &str {
    name.split_once(':').map_or(name, |(base, _)| base)
}

// ---------------------------------------------------------------------------------------------
// Running the tools
// ---------------------------------------------------------------------------------------------

/// Environment for apt and dpkg: fixed locale so the output can be parsed, never interactive,
/// and nothing inherited from the server except proxy settings.
pub fn tool_env() -> Vec<(String, String)> {
    let mut env = vec![
        (
            "PATH".to_string(),
            "/usr/local/sbin:/usr/local/bin:/usr/sbin:/usr/bin:/sbin:/bin".to_string(),
        ),
        ("LC_ALL".to_string(), "C.UTF-8".to_string()),
        ("LANG".to_string(), "C.UTF-8".to_string()),
        ("DEBIAN_FRONTEND".to_string(), "noninteractive".to_string()),
        ("APT_LISTCHANGES_FRONTEND".to_string(), "none".to_string()),
    ];
    for key in [
        "http_proxy",
        "https_proxy",
        "ftp_proxy",
        "no_proxy",
        "HTTP_PROXY",
        "HTTPS_PROXY",
        "NO_PROXY",
    ] {
        if let Ok(value) = std::env::var(key) {
            if !value.is_empty() {
                env.push((key.to_string(), value));
            }
        }
    }
    env
}

pub(crate) struct Captured {
    pub(crate) success: bool,
    pub(crate) stdout: String,
    pub(crate) stderr: String,
}

/// Runs a system tool with a clean environment and a time limit, collecting its output.
pub(crate) async fn capture(program: &str, args: &[String]) -> Result<Captured, String> {
    let mut command = Command::new(program);
    command
        .args(args)
        .env_clear()
        .envs(tool_env())
        .current_dir("/")
        .stdin(Stdio::null())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true);
    let child = command
        .spawn()
        .map_err(|e| format!("cannot start {program}: {e}"))?;
    let output = tokio::time::timeout(QUERY_TIMEOUT, child.wait_with_output())
        .await
        .map_err(|_| format!("{program} did not answer in time"))?
        .map_err(|e| format!("{program} failed: {e}"))?;
    Ok(Captured {
        success: output.status.success(),
        stdout: String::from_utf8_lossy(&output.stdout).into_owned(),
        stderr: String::from_utf8_lossy(&output.stderr).into_owned(),
    })
}

pub(crate) fn strings(args: &[&str]) -> Vec<String> {
    args.iter().map(|a| a.to_string()).collect()
}

// ---------------------------------------------------------------------------------------------
// Installed packages (dpkg)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct DpkgPackage {
    name: String,
    version: String,
    size_bytes: u64,
    essential: bool,
    priority: String,
    section: String,
    summary: String,
}

impl DpkgPackage {
    fn is_protected(&self, kernel_release: &str) -> bool {
        let base = base_name(&self.name);
        self.essential
            || self.priority == "required"
            || PROTECTED_PACKAGES.contains(&base)
            // The kernel that is running right now, and its modules.
            || (!kernel_release.is_empty()
                && (base == format!("linux-image-{kernel_release}")
                    || base == format!("linux-modules-{kernel_release}")))
    }
}

const DPKG_FORMAT: &str = "${binary:Package}\\t${Version}\\t${Installed-Size}\\t${db:Status-Abbrev}\\t${Essential}\\t${Priority}\\t${Section}\\t${binary:Summary}\\n";

fn parse_dpkg_list(text: &str) -> Vec<DpkgPackage> {
    text.lines()
        .filter_map(|line| {
            let mut fields = line.splitn(8, '\t');
            let name = fields.next()?.trim();
            let version = fields.next()?.trim();
            let size_kib = fields.next()?.trim();
            let status = fields.next()?;
            let essential = fields.next()?.trim();
            let priority = fields.next()?.trim();
            let section = fields.next()?.trim();
            let summary = fields.next().unwrap_or("").trim();
            // "ii" = wanted and fully installed. Half-removed entries ("rc") are not listed.
            if !status.starts_with("ii") || !is_valid_package_name(name) {
                return None;
            }
            Some(DpkgPackage {
                name: name.to_string(),
                version: version.to_string(),
                size_bytes: size_kib.parse::<u64>().unwrap_or(0).saturating_mul(1024),
                essential: essential == "yes",
                priority: priority.to_string(),
                section: section.to_string(),
                summary: summary.to_string(),
            })
        })
        .collect()
}

struct DpkgDb {
    packages: Vec<DpkgPackage>,
    kernel_release: String,
}

impl DpkgDb {
    async fn load() -> Result<Self, PackageError> {
        if !is_supported() {
            return Err(PackageError::Unsupported);
        }
        let output = capture(DPKG_QUERY, &strings(&["-W", "-f", DPKG_FORMAT]))
            .await
            .map_err(PackageError::Tool)?;
        if !output.success {
            return Err(PackageError::Tool(format!(
                "dpkg-query failed: {}",
                first_line(&output.stderr)
            )));
        }
        Ok(Self {
            packages: parse_dpkg_list(&output.stdout),
            kernel_release: std::fs::read_to_string("/proc/sys/kernel/osrelease")
                .map(|s| s.trim().to_string())
                .unwrap_or_default(),
        })
    }

    /// The name dpkg uses for an installed package. dpkg lists a multi-arch library as
    /// `libfoo:amd64`, while apt names it `libfoo` in its upgrade list, so a name without an
    /// architecture also matches that entry: the one for this machine's architecture when
    /// the library is installed for several.
    fn installed_name(&self, name: &str) -> Option<&str> {
        if let Some(exact) = self.packages.iter().find(|p| p.name == name) {
            return Some(&exact.name);
        }
        if name.contains(':') {
            return None;
        }
        let mut variants = self
            .packages
            .iter()
            .filter(|p| p.name.split_once(':').is_some_and(|(base, _)| base == name));
        let first = variants.next()?;
        let Some(second) = variants.next() else {
            return Some(&first.name);
        };
        let native = format!("{name}:{}", native_architecture());
        [first, second]
            .into_iter()
            .chain(variants)
            .find(|p| p.name == native)
            .map(|p| p.name.as_str())
    }

    /// Exact name first, then the same package under another architecture suffix.
    fn find(&self, name: &str) -> Option<&DpkgPackage> {
        self.packages.iter().find(|p| p.name == name).or_else(|| {
            let base = base_name(name);
            self.packages.iter().find(|p| base_name(&p.name) == base)
        })
    }

    fn is_protected(&self, name: &str) -> bool {
        match self.find(name) {
            Some(package) => package.is_protected(&self.kernel_release),
            None => PROTECTED_PACKAGES.contains(&base_name(name)),
        }
    }
}

/// Debian's name for the architecture this binary was built for.
fn native_architecture() -> &'static str {
    match std::env::consts::ARCH {
        "x86_64" => "amd64",
        "aarch64" => "arm64",
        "x86" => "i386",
        "arm" => "armhf",
        "powerpc64" => "ppc64el",
        other => other,
    }
}

pub(crate) fn first_line(text: &str) -> String {
    text.lines()
        .map(str::trim)
        .find(|l| !l.is_empty())
        .unwrap_or("unknown error")
        .to_string()
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstalledPackage {
    pub name: String,
    pub version: String,
    pub size_bytes: u64,
    pub section: String,
    pub summary: String,
    /// Installed on request (not pulled in as a dependency).
    pub is_manual: bool,
    /// True when the server refuses to remove this package.
    pub is_protected: bool,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct InstalledOverview {
    /// False on systems without APT; every other field is empty then.
    pub supported: bool,
    /// True when the server runs as root and may change packages.
    pub can_manage: bool,
    pub packages: Vec<InstalledPackage>,
    pub total_bytes: u64,
}

pub async fn list_installed(is_root: bool) -> Result<InstalledOverview, PackageError> {
    let db = match DpkgDb::load().await {
        Ok(db) => db,
        Err(PackageError::Unsupported) => return Ok(InstalledOverview::default()),
        Err(error) => return Err(error),
    };

    // Without apt-mark the list still works; the manual/automatic column is just unknown.
    let manual: HashSet<String> = match capture(APT_MARK, &strings(&["showmanual"])).await {
        Ok(output) if output.success => output
            .stdout
            .lines()
            .map(|l| l.trim().to_string())
            .filter(|l| !l.is_empty())
            .collect(),
        _ => HashSet::new(),
    };

    let packages: Vec<InstalledPackage> = db
        .packages
        .iter()
        .map(|p| InstalledPackage {
            is_manual: manual.contains(&p.name) || manual.contains(base_name(&p.name)),
            is_protected: p.is_protected(&db.kernel_release),
            name: p.name.clone(),
            version: p.version.clone(),
            size_bytes: p.size_bytes,
            section: p.section.clone(),
            summary: p.summary.clone(),
        })
        .collect();

    Ok(InstalledOverview {
        supported: true,
        can_manage: is_root,
        total_bytes: packages.iter().map(|p| p.size_bytes).sum(),
        packages,
    })
}

// ---------------------------------------------------------------------------------------------
// Simulation (`apt-get -s`)
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct SimInstall {
    name: String,
    /// `None` for a package that is not installed yet.
    old_version: Option<String>,
    new_version: String,
    origin: String,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct SimRemoval {
    name: String,
    version: String,
}

#[derive(Debug, Default, PartialEq, Eq)]
struct Simulation {
    installs: Vec<SimInstall>,
    removals: Vec<SimRemoval>,
    errors: Vec<String>,
}

fn bracketed(text: &str, open: char, close: char) -> Option<(&str, &str)> {
    let start = text.find(open)?;
    let rest = &text[start + open.len_utf8()..];
    let end = rest.find(close)?;
    Some((&rest[..end], &rest[end + close.len_utf8()..]))
}

/// Parses the stable, machine-oriented part of `apt-get -s` output:
/// `Inst name [old] (new origin [arch])`, `Remv name [version]` and `E: message`.
fn parse_simulation(output: &str) -> Simulation {
    let mut simulation = Simulation::default();
    for line in output.lines() {
        if let Some(rest) = line.strip_prefix("Inst ") {
            let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            let rest = rest.trim_start();
            let (old_version, rest) = if rest.starts_with('[') {
                match bracketed(rest, '[', ']') {
                    Some((old, after)) => (Some(old.to_string()), after),
                    None => (None, rest),
                }
            } else {
                (None, rest)
            };
            let Some((candidate, _)) = bracketed(rest, '(', ')') else {
                continue;
            };
            let (new_version, origin) = candidate.split_once(' ').unwrap_or((candidate, ""));
            // The origin list ends with the architecture in brackets: "... [amd64]".
            let origin = origin.rsplit_once(" [").map_or(origin, |(o, _)| o).trim();
            if is_valid_package_name(name) && !new_version.is_empty() {
                simulation.installs.push(SimInstall {
                    name: name.to_string(),
                    old_version,
                    new_version: new_version.to_string(),
                    origin: origin.to_string(),
                });
            }
        } else if let Some(rest) = line
            .strip_prefix("Remv ")
            .or_else(|| line.strip_prefix("Purg "))
        {
            let (name, rest) = rest.split_once(' ').unwrap_or((rest, ""));
            let version = bracketed(rest, '[', ']').map_or("", |(v, _)| v);
            if is_valid_package_name(name) {
                simulation.removals.push(SimRemoval {
                    name: name.to_string(),
                    version: version.to_string(),
                });
            }
        } else if let Some(message) = line.strip_prefix("E: ") {
            simulation.errors.push(message.trim().to_string());
        }
    }
    simulation
}

fn is_security_origin(origin: &str) -> bool {
    origin.to_ascii_lowercase().contains("security")
}

const CONFFILE_OPTIONS: &[&str] = &[
    "-o",
    "Dpkg::Options::=--force-confdef",
    "-o",
    "Dpkg::Options::=--force-confold",
];

/// Builds the `apt-get` argument list. `simulate` swaps "do it" (`-y`) for "show it" (`-s`).
/// Package names must already be validated.
fn apt_args(action: ActionKind, packages: &[String], simulate: bool) -> Vec<String> {
    let mut args: Vec<String> = Vec::new();
    if action == ActionKind::Refresh {
        args.push("update".to_string());
        return args;
    }
    if simulate {
        args.push("-s".to_string());
    } else {
        args.push("-y".to_string());
        // Wait a little for unattended-upgrades instead of failing on the dpkg lock.
        args.extend(strings(&["-o", "DPkg::Lock::Timeout=120"]));
    }
    match action {
        ActionKind::Refresh => {}
        ActionKind::UpgradeAll => {
            args.push("--with-new-pkgs".to_string());
            args.extend(strings(CONFFILE_OPTIONS));
            args.push("upgrade".to_string());
        }
        ActionKind::Upgrade => {
            args.push("--only-upgrade".to_string());
            args.extend(strings(CONFFILE_OPTIONS));
            args.push("install".to_string());
            args.push("--".to_string());
            args.extend(packages.iter().cloned());
        }
        ActionKind::Remove => {
            args.push("remove".to_string());
            args.push("--".to_string());
            args.extend(packages.iter().cloned());
        }
        ActionKind::Autoremove => args.push("autoremove".to_string()),
    }
    args
}

fn display_command(action: ActionKind, packages: &[String]) -> String {
    let shown: Vec<String> = apt_args(action, packages, false)
        .into_iter()
        // Keep the line readable: the option values are fixed and documented.
        .filter(|a| a != "-o" && !a.contains("::"))
        .collect();
    format!("apt-get {}", shown.join(" "))
}

async fn simulate(action: ActionKind, packages: &[String]) -> Result<Simulation, PackageError> {
    let output = capture(APT_GET, &apt_args(action, packages, true))
        .await
        .map_err(PackageError::Tool)?;
    let mut simulation = parse_simulation(&output.stdout);
    // apt-get writes errors to stderr.
    simulation
        .errors
        .extend(parse_simulation(&output.stderr).errors);
    if !output.success && simulation.errors.is_empty() {
        simulation.errors.push(first_line(&output.stderr));
    }
    Ok(simulation)
}

// ---------------------------------------------------------------------------------------------
// Plans
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanChange {
    pub name: String,
    /// `None` for a new installation.
    pub from_version: Option<String>,
    pub to_version: String,
    pub is_security: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct PlanRemoval {
    pub name: String,
    pub version: String,
    pub size_bytes: u64,
    pub is_protected: bool,
}

/// What a package operation would do, from a simulation. Shown to the administrator for
/// confirmation and checked again by the server right before the real run.
#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PackagePlan {
    pub action: ActionKind,
    pub command: String,
    pub upgrades: Vec<PlanChange>,
    pub installs: Vec<PlanChange>,
    pub removals: Vec<PlanRemoval>,
    pub freed_bytes: u64,
    /// Protected packages the operation would remove. Not empty means the server refuses.
    pub blocked: Vec<String>,
    /// Message from APT when it cannot solve the request.
    pub error: Option<String>,
}

impl PackagePlan {
    pub fn is_empty(&self) -> bool {
        self.upgrades.is_empty() && self.installs.is_empty() && self.removals.is_empty()
    }
}

fn build_plan(
    action: ActionKind,
    packages: &[String],
    simulation: Simulation,
    db: &DpkgDb,
) -> PackagePlan {
    let (upgrades, installs): (Vec<SimInstall>, Vec<SimInstall>) = simulation
        .installs
        .into_iter()
        .partition(|i| i.old_version.is_some());
    let change = |i: SimInstall| PlanChange {
        is_security: is_security_origin(&i.origin),
        name: i.name,
        from_version: i.old_version,
        to_version: i.new_version,
    };
    let removals: Vec<PlanRemoval> = simulation
        .removals
        .into_iter()
        .map(|r| PlanRemoval {
            size_bytes: db.find(&r.name).map_or(0, |p| p.size_bytes),
            is_protected: db.is_protected(&r.name),
            name: r.name,
            version: r.version,
        })
        .collect();

    PackagePlan {
        action,
        command: display_command(action, packages),
        upgrades: upgrades.into_iter().map(change).collect(),
        installs: installs.into_iter().map(change).collect(),
        freed_bytes: removals.iter().map(|r| r.size_bytes).sum(),
        blocked: removals
            .iter()
            .filter(|r| r.is_protected)
            .map(|r| r.name.clone())
            .collect(),
        removals,
        error: (!simulation.errors.is_empty()).then(|| simulation.errors.join(" ")),
    }
}

/// Checks the request against the installed packages. Returns the de-duplicated package list.
fn validate_request(request: &PackageRequest, db: &DpkgDb) -> Result<Vec<String>, PackageError> {
    if !request.action.takes_packages() {
        if !request.packages.is_empty() {
            return Err(PackageError::Invalid(
                "This action does not take a package list.".to_string(),
            ));
        }
        return Ok(Vec::new());
    }
    if request.packages.is_empty() {
        return Err(PackageError::Invalid("No package selected.".to_string()));
    }
    if request.packages.len() > MAX_PACKAGES_PER_REQUEST {
        return Err(PackageError::Invalid(format!(
            "At most {MAX_PACKAGES_PER_REQUEST} packages per request."
        )));
    }

    let mut seen = HashSet::new();
    let mut packages = Vec::new();
    for name in &request.packages {
        if !is_valid_package_name(name) {
            return Err(PackageError::Invalid(
                "Invalid package name in the request.".to_string(),
            ));
        }
        // Only names dpkg itself reported reach the command line: apt-get can then never read
        // a trailing "+" or "-" as an install/remove modifier or treat the name as a pattern.
        let Some(installed) = db.installed_name(name) else {
            return Err(PackageError::NotInstalled(name.clone()));
        };
        if seen.insert(installed.to_string()) {
            packages.push(installed.to_string());
        }
    }

    if request.action == ActionKind::Remove {
        let protected: Vec<String> = packages
            .iter()
            .filter(|name| db.is_protected(name))
            .cloned()
            .collect();
        if !protected.is_empty() {
            return Err(PackageError::Protected(protected));
        }
    }
    Ok(packages)
}

/// Validates the request and simulates it.
pub async fn plan(request: &PackageRequest) -> Result<(PackagePlan, Vec<String>), PackageError> {
    let db = DpkgDb::load().await?;
    let packages = validate_request(request, &db)?;
    if request.action == ActionKind::Refresh {
        let plan = build_plan(request.action, &packages, Simulation::default(), &db);
        return Ok((plan, packages));
    }
    let simulation = simulate(request.action, &packages).await?;
    Ok((
        build_plan(request.action, &packages, simulation, &db),
        packages,
    ))
}

/// The real command for a request that already passed [`plan`].
pub fn job_spec(action: ActionKind, packages: &[String]) -> JobSpec {
    JobSpec {
        kind: action.job_kind().to_string(),
        title: display_command(action, packages),
        program: APT_GET.to_string(),
        args: apt_args(action, packages, false),
        env: tool_env(),
    }
}

/// `apt-get clean`, used by the cleaner. Returns the error text on failure.
pub async fn clean_archives() -> Result<(), String> {
    let output = capture(APT_GET, &strings(&["clean"])).await?;
    if output.success {
        Ok(())
    } else {
        let errors = parse_simulation(&output.stderr).errors;
        Err(if errors.is_empty() {
            first_line(&output.stderr)
        } else {
            errors.join(" ")
        })
    }
}

// ---------------------------------------------------------------------------------------------
// Updates overview
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct UpdatesOverview {
    pub supported: bool,
    pub can_manage: bool,
    pub upgrades: Vec<PlanChange>,
    pub security_count: usize,
    /// Packages `apt-get autoremove` would remove.
    pub autoremovable: Vec<PlanRemoval>,
    pub autoremovable_bytes: u64,
    /// When the package lists were last downloaded (Unix seconds); `None` if never.
    pub last_refresh: Option<i64>,
    pub reboot_required: bool,
    pub reboot_packages: Vec<String>,
    /// Set when APT itself reports a problem (broken packages, interrupted dpkg run, ...).
    pub error: Option<String>,
}

fn modified_secs(path: &Path) -> Option<i64> {
    let modified = std::fs::metadata(path).ok()?.modified().ok()?;
    let secs = modified.duration_since(UNIX_EPOCH).ok()?.as_secs();
    i64::try_from(secs).ok()
}

/// Newest sign that `apt-get update` ran: the success stamp, or the lists directory once it
/// holds at least one downloaded index.
fn last_refresh(lists_dir: &Path, stamp: &Path) -> Option<i64> {
    let has_lists = std::fs::read_dir(lists_dir)
        .map(|entries| {
            entries.flatten().any(|e| {
                let name = e.file_name();
                let name = name.to_string_lossy();
                name.ends_with("Release") || name.contains("_Packages")
            })
        })
        .unwrap_or(false);
    let from_lists = if has_lists {
        modified_secs(lists_dir)
    } else {
        None
    };
    from_lists.max(modified_secs(stamp))
}

fn reboot_packages(text: &str) -> Vec<String> {
    let mut seen = HashSet::new();
    text.lines()
        .map(str::trim)
        .filter(|l| !l.is_empty() && is_valid_package_name(l))
        .filter(|l| seen.insert(l.to_string()))
        .take(50)
        .map(str::to_string)
        .collect()
}

pub async fn list_updates(is_root: bool) -> Result<UpdatesOverview, PackageError> {
    let db = match DpkgDb::load().await {
        Ok(db) => db,
        Err(PackageError::Unsupported) => return Ok(UpdatesOverview::default()),
        Err(error) => return Err(error),
    };

    let (upgrade, autoremove) = tokio::join!(
        simulate(ActionKind::UpgradeAll, &[]),
        simulate(ActionKind::Autoremove, &[])
    );
    let upgrade = build_plan(ActionKind::UpgradeAll, &[], upgrade?, &db);
    let autoremove = build_plan(ActionKind::Autoremove, &[], autoremove?, &db);

    let mut upgrades = upgrade.upgrades;
    upgrades.extend(upgrade.installs);
    // Security fixes first, then by name.
    upgrades.sort_by(|a, b| {
        b.is_security
            .cmp(&a.is_security)
            .then_with(|| a.name.cmp(&b.name))
    });

    let reboot_required = Path::new(REBOOT_REQUIRED).exists();
    Ok(UpdatesOverview {
        supported: true,
        can_manage: is_root,
        security_count: upgrades.iter().filter(|u| u.is_security).count(),
        upgrades,
        autoremovable_bytes: autoremove.freed_bytes,
        autoremovable: autoremove.removals,
        last_refresh: last_refresh(Path::new(APT_LISTS_DIR), Path::new(APT_UPDATE_STAMP)),
        reboot_required,
        reboot_packages: if reboot_required {
            std::fs::read_to_string(REBOOT_REQUIRED_PKGS)
                .map(|t| reboot_packages(&t))
                .unwrap_or_default()
        } else {
            Vec::new()
        },
        error: upgrade.error.or(autoremove.error),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    const DPKG_SAMPLE: &str = "adduser\t3.137ubuntu1\t452\tii \tno\timportant\tadmin\tadd and remove users and groups\n\
apt\t2.8.4ubuntu0.1\t4108\tii \tno\trequired\tadmin\tcommandline package manager\n\
bash\t5.2.21-2ubuntu4\t1794\tii \tyes\trequired\tshells\tGNU Bourne Again SHell\n\
libc6:amd64\t2.39-0ubuntu8.6\t13186\tii \tno\toptional\tlibs\tGNU C Library: Shared libraries\n\
tmux\t3.4-1ubuntu0.2\t1090\tii \tno\toptional\tadmin\tterminal multiplexer\n\
openssh-server\t1:9.6p1-3ubuntu13\t1500\tii \tno\toptional\tnet\tsecure shell (SSH) server\n\
linux-image-6.8.0-49-generic\t6.8.0-49.49\t14000\tii \tno\toptional\tkernel\tSigned kernel image generic\n\
linux-image-6.8.0-31-generic\t6.8.0-31.31\t14000\tii \tno\toptional\tkernel\tSigned kernel image generic\n\
oldpkg\t1.0\t10\trc \tno\toptional\tmisc\tremoved, config left\n\
Bad Name\t1.0\t10\tii \tno\toptional\tmisc\tinvalid\n";

    fn sample_db() -> DpkgDb {
        DpkgDb {
            packages: parse_dpkg_list(DPKG_SAMPLE),
            kernel_release: "6.8.0-49-generic".to_string(),
        }
    }

    fn request(action: ActionKind, packages: &[&str]) -> PackageRequest {
        PackageRequest {
            action,
            packages: packages.iter().map(|p| p.to_string()).collect(),
        }
    }

    #[test]
    fn package_names_are_validated_strictly() {
        for good in [
            "tmux",
            "g++",
            "libc6:amd64",
            "libstdc++6",
            "python3.12",
            "0ad",
            "gcc-13-base",
        ] {
            assert!(is_valid_package_name(good), "{good}");
        }
        for bad in [
            "",
            "a",
            "-rf",
            "--purge",
            "Tmux",
            "tmux;reboot",
            "tmux reboot",
            "tmux\n",
            "../etc",
            "tmux=1.0",
            "tmux/noble",
            "tmux*",
            "tmux:",
            ":amd64",
            "tmux:AMD64",
            "$(id)",
            "+tmux",
            ".tmux",
        ] {
            assert!(!is_valid_package_name(bad), "{bad:?}");
        }
        assert!(!is_valid_package_name(
            &"a".repeat(MAX_PACKAGE_NAME_BYTES + 1)
        ));
    }

    #[test]
    fn dpkg_list_keeps_only_installed_valid_packages() {
        let packages = parse_dpkg_list(DPKG_SAMPLE);
        let names: Vec<&str> = packages.iter().map(|p| p.name.as_str()).collect();
        assert_eq!(
            names,
            [
                "adduser",
                "apt",
                "bash",
                "libc6:amd64",
                "tmux",
                "openssh-server",
                "linux-image-6.8.0-49-generic",
                "linux-image-6.8.0-31-generic"
            ]
        );
        let tmux = packages.iter().find(|p| p.name == "tmux").unwrap();
        assert_eq!(tmux.version, "3.4-1ubuntu0.2");
        assert_eq!(tmux.size_bytes, 1090 * 1024);
        assert_eq!(tmux.section, "admin");
        assert_eq!(tmux.summary, "terminal multiplexer");
        assert!(
            packages
                .iter()
                .find(|p| p.name == "bash")
                .unwrap()
                .essential
        );
    }

    #[test]
    fn protected_packages_cover_boot_network_and_package_system() {
        let db = sample_db();
        for name in [
            "apt",                          // priority required + list
            "bash",                         // essential
            "libc6:amd64",                  // list, with architecture suffix
            "libc6",                        // same package without suffix
            "openssh-server",               // remote access
            "linux-image-6.8.0-49-generic", // running kernel
            "systemd",                      // not in the sample, still protected by name
        ] {
            assert!(db.is_protected(name), "{name}");
        }
        for name in [
            "tmux",
            "adduser",
            "linux-image-6.8.0-31-generic",
            "unknown-pkg",
        ] {
            assert!(!db.is_protected(name), "{name}");
        }
    }

    #[test]
    fn simulation_lines_are_parsed() {
        let output = "Reading package lists...\n\
Building dependency tree...\n\
The following packages will be upgraded:\n  bsdutils tar\n\
Inst bsdutils [1:2.39.3-9ubuntu6.6] (1:2.39.3-9ubuntu6.7 Ubuntu:24.04/noble-updates, Ubuntu:24.04/noble-security [amd64])\n\
Inst libperl5.38t64 [5.38.2-3.2ubuntu0.7] (5.38.2-3.2ubuntu0.9 Ubuntu:24.04/noble-updates [amd64]) [perl:amd64 ]\n\
Inst tzdata [2026e-0ubuntu0.24.04.1] (2026f-0ubuntu0.24.04.1 Ubuntu:24.04/noble-updates [all])\n\
Inst linux-image-6.8.0-50-generic (6.8.0-50.51 Ubuntu:24.04/noble-security [amd64])\n\
Conf bsdutils (1:2.39.3-9ubuntu6.7 Ubuntu:24.04/noble-updates [amd64])\n\
Remv yq [3.1.0-3]\n\
Remv libfoo:i386 [1.2-3] [bar:i386 ]\n\
Purg oldthing [0.1]\n\
E: Unable to locate package nope\n\
W: some warning\n";
        let sim = parse_simulation(output);
        assert_eq!(sim.installs.len(), 4);
        assert_eq!(
            sim.installs[0],
            SimInstall {
                name: "bsdutils".into(),
                old_version: Some("1:2.39.3-9ubuntu6.6".into()),
                new_version: "1:2.39.3-9ubuntu6.7".into(),
                origin: "Ubuntu:24.04/noble-updates, Ubuntu:24.04/noble-security".into(),
            }
        );
        assert_eq!(sim.installs[1].name, "libperl5.38t64");
        assert_eq!(sim.installs[1].new_version, "5.38.2-3.2ubuntu0.9");
        assert_eq!(sim.installs[2].origin, "Ubuntu:24.04/noble-updates");
        assert_eq!(sim.installs[3].old_version, None);
        assert_eq!(
            sim.removals,
            vec![
                SimRemoval {
                    name: "yq".into(),
                    version: "3.1.0-3".into()
                },
                SimRemoval {
                    name: "libfoo:i386".into(),
                    version: "1.2-3".into()
                },
                SimRemoval {
                    name: "oldthing".into(),
                    version: "0.1".into()
                },
            ]
        );
        assert_eq!(sim.errors, vec!["Unable to locate package nope"]);
        assert!(is_security_origin(&sim.installs[0].origin));
        assert!(!is_security_origin(&sim.installs[2].origin));
        assert!(is_security_origin("Debian-Security:12/stable-security"));
    }

    #[test]
    fn malformed_simulation_lines_are_ignored() {
        let sim = parse_simulation("Inst \nInst name-only\nInst x [1 (2\nRemv \nRemv UPPER [1]\n");
        assert_eq!(sim, Simulation::default());
    }

    #[test]
    fn plan_separates_changes_and_flags_protected_removals() {
        let db = sample_db();
        let simulation = parse_simulation(
            "Inst tmux [3.4-1ubuntu0.2] (3.4-1ubuntu0.3 Ubuntu:24.04/noble-security [amd64])\n\
Inst newdep (1.0 Ubuntu:24.04/noble [amd64])\n\
Remv tmux [3.4-1ubuntu0.2]\n\
Remv openssh-server [1:9.6p1-3ubuntu13]\n\
Remv libc6 [2.39-0ubuntu8.6]\n",
        );
        let plan = build_plan(ActionKind::Remove, &["tmux".to_string()], simulation, &db);
        assert_eq!(plan.upgrades.len(), 1);
        assert!(plan.upgrades[0].is_security);
        assert_eq!(plan.installs.len(), 1);
        assert_eq!(plan.installs[0].from_version, None);
        assert_eq!(plan.removals.len(), 3);
        assert_eq!(plan.blocked, vec!["openssh-server", "libc6"]);
        // libc6 is found through its architecture-qualified dpkg name.
        assert_eq!(plan.freed_bytes, (1090 + 1500 + 13186) * 1024);
        assert_eq!(plan.command, "apt-get -y remove -- tmux");
        assert!(plan.error.is_none());
        assert!(!plan.is_empty());
    }

    #[test]
    fn a_name_without_architecture_picks_this_machines_variant() {
        let native = native_architecture();
        let foreign = if native == "i386" { "amd64" } else { "i386" };
        let mut db = sample_db();
        let template = db
            .packages
            .iter()
            .find(|p| p.name == "tmux")
            .unwrap()
            .clone();
        for arch in [foreign, native] {
            let mut package = template.clone();
            package.name = format!("libdemo:{arch}");
            db.packages.push(package);
        }
        assert_eq!(
            db.installed_name("libdemo"),
            Some(format!("libdemo:{native}").as_str())
        );
        assert_eq!(
            db.installed_name(&format!("libdemo:{foreign}")),
            Some(format!("libdemo:{foreign}").as_str())
        );
        // Only foreign variants installed: no guess is made.
        db.packages
            .retain(|p| p.name != format!("libdemo:{native}"));
        let mut second = template.clone();
        let other = if native == "s390x" {
            "riscv64"
        } else {
            "s390x"
        };
        second.name = format!("libdemo:{other}");
        db.packages.push(second);
        assert_eq!(db.installed_name("libdemo"), None);
        assert_eq!(db.installed_name("tmux"), Some("tmux"));
    }

    #[test]
    fn requests_are_validated_against_installed_packages() {
        let db = sample_db();
        assert_eq!(
            validate_request(&request(ActionKind::Remove, &["tmux", "tmux"]), &db),
            Ok(vec!["tmux".to_string()])
        );
        assert_eq!(
            validate_request(&request(ActionKind::Remove, &["not-installed"]), &db),
            Err(PackageError::NotInstalled("not-installed".into()))
        );
        // apt names a multi-arch library without its architecture; dpkg's own name is used.
        assert_eq!(
            validate_request(
                &request(ActionKind::Upgrade, &["libc6", "libc6:amd64"]),
                &db
            ),
            Ok(vec!["libc6:amd64".to_string()])
        );
        assert_eq!(
            validate_request(&request(ActionKind::Upgrade, &["libc6:i386"]), &db),
            Err(PackageError::NotInstalled("libc6:i386".into()))
        );
        // A removal modifier glued to a real name is not an installed package name.
        assert_eq!(
            validate_request(&request(ActionKind::Upgrade, &["tmux-"]), &db),
            Err(PackageError::NotInstalled("tmux-".into()))
        );
        assert!(matches!(
            validate_request(&request(ActionKind::Remove, &["tmux", "--purge"]), &db),
            Err(PackageError::Invalid(_))
        ));
        assert!(matches!(
            validate_request(&request(ActionKind::Remove, &[]), &db),
            Err(PackageError::Invalid(_))
        ));
        assert_eq!(
            validate_request(&request(ActionKind::Remove, &["tmux", "apt", "bash"]), &db),
            Err(PackageError::Protected(vec!["apt".into(), "bash".into()]))
        );
        // Upgrading a protected package is fine.
        assert!(validate_request(&request(ActionKind::Upgrade, &["apt"]), &db).is_ok());
        assert!(matches!(
            validate_request(&request(ActionKind::UpgradeAll, &["tmux"]), &db),
            Err(PackageError::Invalid(_))
        ));
        assert_eq!(
            validate_request(&request(ActionKind::Autoremove, &[]), &db),
            Ok(vec![])
        );
        let many: Vec<String> = (0..=MAX_PACKAGES_PER_REQUEST)
            .map(|_| "tmux".to_string())
            .collect();
        let many_refs: Vec<&str> = many.iter().map(String::as_str).collect();
        assert!(matches!(
            validate_request(&request(ActionKind::Remove, &many_refs), &db),
            Err(PackageError::Invalid(_))
        ));
    }

    #[test]
    fn apt_arguments_never_contain_a_shell_and_end_options_before_names() {
        let packages = vec!["tmux".to_string(), "libc6:amd64".to_string()];
        assert_eq!(apt_args(ActionKind::Refresh, &[], false), ["update"]);
        assert_eq!(apt_args(ActionKind::Refresh, &[], true), ["update"]);
        assert_eq!(
            apt_args(ActionKind::Remove, &packages, true),
            ["-s", "remove", "--", "tmux", "libc6:amd64"]
        );
        let real = apt_args(ActionKind::Upgrade, &packages, false);
        assert_eq!(real[0], "-y");
        assert!(real.contains(&"--only-upgrade".to_string()));
        assert!(real.contains(&"Dpkg::Options::=--force-confold".to_string()));
        let separator = real.iter().position(|a| a == "--").unwrap();
        assert_eq!(&real[separator + 1..], ["tmux", "libc6:amd64"]);
        assert_eq!(
            apt_args(ActionKind::UpgradeAll, &[], true).last().unwrap(),
            "upgrade"
        );
        assert_eq!(
            apt_args(ActionKind::Autoremove, &[], true),
            ["-s", "autoremove"]
        );
        // Nothing that removes configuration or forces dangerous changes.
        for action in [
            ActionKind::UpgradeAll,
            ActionKind::Upgrade,
            ActionKind::Remove,
            ActionKind::Autoremove,
        ] {
            let args = apt_args(action, &packages, false);
            for forbidden in [
                "--purge",
                "purge",
                "--allow-remove-essential",
                "--force-yes",
                "dist-upgrade",
            ] {
                assert!(
                    !args.iter().any(|a| a == forbidden),
                    "{action:?} {forbidden}"
                );
            }
        }
        assert_eq!(
            display_command(ActionKind::UpgradeAll, &[]),
            "apt-get -y --with-new-pkgs upgrade"
        );
        let spec = job_spec(ActionKind::Autoremove, &[]);
        assert_eq!(spec.program, APT_GET);
        assert_eq!(spec.kind, "apt-autoremove");
        assert!(spec
            .env
            .iter()
            .any(|(k, v)| k == "DEBIAN_FRONTEND" && v == "noninteractive"));
    }

    #[test]
    fn reboot_package_list_is_deduplicated_and_filtered() {
        assert_eq!(
            reboot_packages("linux-image-6.8.0-50-generic\nlinux-base\nlinux-base\n\n<script>\n"),
            vec!["linux-image-6.8.0-50-generic", "linux-base"]
        );
    }

    #[test]
    fn last_refresh_needs_downloaded_lists() {
        let dir = std::env::temp_dir().join(format!("mydevice-lists-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(dir.join("partial")).unwrap();
        let stamp = dir.join("no-stamp");
        assert_eq!(last_refresh(&dir, &stamp), None);
        std::fs::write(
            dir.join("archive.ubuntu.com_ubuntu_dists_noble_InRelease"),
            "x",
        )
        .unwrap();
        assert!(last_refresh(&dir, &stamp).is_some());
        let _ = std::fs::remove_dir_all(&dir);
    }
}
