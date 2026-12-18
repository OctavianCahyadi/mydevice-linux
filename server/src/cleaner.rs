//! Disk cleaner for a Linux server: package cache, old journal entries, stale temporary files,
//! old rotated logs, crash dumps and developer package caches.
//!
//! The server usually runs as root while `/tmp`, home directories and some log directories are
//! writable by other accounts. Deleting by path there is a classic way to be tricked into
//! removing files elsewhere (a directory is swapped for a symbolic link between "look" and
//! "delete"). Every walk in this module therefore works on directory handles and never follows
//! a symbolic link.

use crate::packages;
use rustix::fd::{AsFd, BorrowedFd, OwnedFd};
use rustix::fs::{AtFlags, Dir, FileType, Mode, OFlags};
use serde::Serialize;
use std::collections::HashSet;
use std::ffi::CString;
use std::path::{Path, PathBuf};

/// Files must be untouched for this long before the "old files" categories pick them up.
pub const MIN_AGE_DAYS: i64 = 7;
const MIN_AGE_SECS: i64 = MIN_AGE_DAYS * 24 * 60 * 60;
const MAX_WALK_DEPTH: usize = 64;
/// Upper bound of entries looked at per category, so a huge tree cannot stall the request.
const MAX_WALK_ENTRIES: u64 = 2_000_000;

const JOURNALCTL: &str = "/usr/bin/journalctl";
const APT_ARCHIVES: &str = "/var/cache/apt/archives";
const JOURNAL_DIRS: &[&str] = &["/var/log/journal", "/run/log/journal"];
const TMP_DIRS: &[&str] = &["/tmp", "/var/tmp"];
const LOG_DIR: &str = "/var/log";
const CRASH_DIRS: &[&str] = &["/var/crash", "/var/lib/systemd/coredump"];

/// Entries directly inside `/tmp` that belong to running services and must stay.
const TMP_KEEP_PREFIXES: &[&str] = &[
    "systemd-private-",
    "snap-private-tmp",
    "snap.",
    ".X11-unix",
    ".ICE-unix",
    ".XIM-unix",
    ".font-unix",
    ".Test-unix",
    "tmux-",
    "ssh-",
];

/// Download and build caches of common package managers, relative to a home directory.
/// All of them are rebuilt on demand; nothing here holds settings or credentials.
const DEV_CACHE_DIRS: &[&str] = &[
    ".cache/pip",
    ".cache/uv",
    ".cache/pypoetry/cache",
    ".npm/_cacache",
    ".cache/yarn",
    ".cache/pnpm",
    ".cache/node-gyp",
    ".cache/go-build",
    ".cache/composer",
    ".composer/cache",
];

pub const CATEGORY_IDS: &[&str] = &[
    "apt-cache",
    "journal",
    "tmp",
    "rotated-logs",
    "crash",
    "dev-caches",
];

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanerCategory {
    pub id: &'static str,
    /// Bytes that cleaning would free right now.
    pub size_bytes: u64,
    pub item_count: u64,
    /// False when the category does not exist on this system (for example no APT).
    pub available: bool,
    /// False when the server account lacks the permission to clean it.
    pub can_clean: bool,
    /// Pre-selected in the UI: safe on any server.
    pub recommended: bool,
    pub locations: Vec<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct CleanerScan {
    pub categories: Vec<CleanerCategory>,
    pub is_root: bool,
    pub min_age_days: i64,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanOutcome {
    pub id: String,
    pub freed_bytes: u64,
    pub removed_items: u64,
    /// Entries that matched but could not be removed (permissions, in use, ...).
    pub failed_items: u64,
    pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct CleanResult {
    pub freed_bytes: u64,
    pub removed_items: u64,
    pub failed_items: u64,
    pub categories: Vec<CleanOutcome>,
}

// ---------------------------------------------------------------------------------------------
// Symlink-safe directory walk
// ---------------------------------------------------------------------------------------------

/// `stat` field types differ between CPU architectures; these keep the callers portable.
pub(crate) fn as_u64<T: TryInto<u64>>(value: T) -> u64 {
    value.try_into().unwrap_or(0)
}

pub(crate) fn as_i64<T: TryInto<i64>>(value: T) -> i64 {
    value.try_into().unwrap_or(0)
}

const DIR_FLAGS: OFlags = OFlags::RDONLY
    .union(OFlags::DIRECTORY)
    .union(OFlags::CLOEXEC);

/// What the walk knows about one file or symbolic link.
struct Candidate<'a> {
    name: &'a str,
    /// Last modification of the content.
    modified: i64,
    /// Newest of access, modification and status change. A freshly unpacked archive keeps old
    /// modification times but has a new status change time, so it does not look stale.
    newest: i64,
    is_regular: bool,
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq)]
struct WalkStats {
    bytes: u64,
    items: u64,
    failed: u64,
}

impl WalkStats {
    fn add(&mut self, other: WalkStats) {
        self.bytes += other.bytes;
        self.items += other.items;
        self.failed += other.failed;
    }
}

struct Walk<'a> {
    /// False only measures; true removes what matches.
    delete: bool,
    /// Which files and symbolic links to remove.
    matches: &'a dyn Fn(&Candidate) -> bool,
    /// Names directly inside the root that are left alone (with everything below them).
    keep_top_level: &'a dyn Fn(&str) -> bool,
    /// Remove directories that end up empty and whose own timestamps are at most this
    /// (Unix seconds). `None` keeps every directory.
    prune_dirs_older_than: Option<i64>,
    root_dev: u64,
    visited: u64,
    stats: WalkStats,
}

impl Walk<'_> {
    /// Returns true when the directory is (or would be) empty afterwards.
    fn walk(&mut self, dir: BorrowedFd<'_>, depth: usize) -> bool {
        let names: Vec<CString> = match Dir::read_from(dir) {
            Ok(entries) => entries
                .filter_map(Result::ok)
                .map(|entry| entry.file_name().to_owned())
                .filter(|name| !matches!(name.to_bytes(), b"." | b".."))
                .collect(),
            Err(_) => {
                self.stats.failed += 1;
                return false;
            }
        };

        let mut remaining = 0u64;
        for name in names {
            self.visited += 1;
            if self.visited > MAX_WALK_ENTRIES {
                return false;
            }
            let Ok(stat) = rustix::fs::statat(dir, name.as_c_str(), AtFlags::SYMLINK_NOFOLLOW)
            else {
                remaining += 1;
                continue;
            };
            let display = name.to_string_lossy();
            if depth == 0 && (self.keep_top_level)(&display) {
                remaining += 1;
                continue;
            }

            let newest = as_i64(stat.st_atime)
                .max(as_i64(stat.st_mtime))
                .max(as_i64(stat.st_ctime));
            match FileType::from_raw_mode(stat.st_mode) {
                FileType::Directory => {
                    // Other file systems mounted below (and absurd nesting) are not ours to clean.
                    if as_u64(stat.st_dev) != self.root_dev || depth + 1 >= MAX_WALK_DEPTH {
                        remaining += 1;
                        continue;
                    }
                    let Ok(sub) = rustix::fs::openat(
                        dir,
                        name.as_c_str(),
                        DIR_FLAGS | OFlags::NOFOLLOW,
                        Mode::empty(),
                    ) else {
                        remaining += 1;
                        continue;
                    };
                    let empty = self.walk(sub.as_fd(), depth + 1);
                    drop(sub);
                    let prune = empty
                        && self
                            .prune_dirs_older_than
                            .is_some_and(|limit| newest <= limit);
                    // When only measuring, a directory that would be removed counts as gone.
                    let gone = prune
                        && (!self.delete
                            || rustix::fs::unlinkat(dir, name.as_c_str(), AtFlags::REMOVEDIR)
                                .is_ok());
                    if !gone {
                        remaining += 1;
                    }
                }
                file_type @ (FileType::RegularFile | FileType::Symlink) => {
                    let is_regular = file_type == FileType::RegularFile;
                    let candidate = Candidate {
                        name: &display,
                        modified: as_i64(stat.st_mtime),
                        newest,
                        is_regular,
                    };
                    if !(self.matches)(&candidate) {
                        remaining += 1;
                        continue;
                    }
                    // A file with more hard links keeps its blocks when one name goes away.
                    let bytes = if is_regular && as_u64(stat.st_nlink) <= 1 {
                        as_u64(stat.st_blocks).saturating_mul(512)
                    } else {
                        0
                    };
                    if self.delete
                        && rustix::fs::unlinkat(dir, name.as_c_str(), AtFlags::empty()).is_err()
                    {
                        self.stats.failed += 1;
                        remaining += 1;
                    } else {
                        self.stats.bytes += bytes;
                        self.stats.items += 1;
                    }
                }
                // Sockets, pipes and device nodes are never touched.
                _ => remaining += 1,
            }
        }
        remaining == 0
    }
}

struct WalkRules<'a> {
    matches: &'a dyn Fn(&Candidate) -> bool,
    keep_top_level: &'a dyn Fn(&str) -> bool,
    prune_dirs_older_than: Option<i64>,
}

/// Walks one already opened root directory.
fn walk_root(root: &OwnedFd, rules: &WalkRules<'_>, delete: bool) -> WalkStats {
    let Ok(stat) = rustix::fs::fstat(root) else {
        return WalkStats {
            failed: 1,
            ..WalkStats::default()
        };
    };
    let mut walk = Walk {
        delete,
        matches: rules.matches,
        keep_top_level: rules.keep_top_level,
        prune_dirs_older_than: rules.prune_dirs_older_than,
        root_dev: as_u64(stat.st_dev),
        visited: 0,
        stats: WalkStats::default(),
    };
    walk.walk(root.as_fd(), 0);
    walk.stats
}

/// Opens a root-owned system directory. Symbolic links in the path itself are fine here
/// (`/var/tmp` may point to `/tmp`); the walk below it follows none.
fn open_system_dir(path: &Path) -> Option<OwnedFd> {
    rustix::fs::open(path, DIR_FLAGS, Mode::empty()).ok()
}

/// Opens `relative` below `base` one component at a time, refusing symbolic links.
fn open_below(base: &OwnedFd, relative: &str) -> Option<OwnedFd> {
    let mut current: Option<OwnedFd> = None;
    for component in relative.split('/').filter(|c| !c.is_empty()) {
        if component == "." || component == ".." {
            return None;
        }
        let parent = current.as_ref().unwrap_or(base);
        let next = rustix::fs::openat(
            parent,
            component,
            DIR_FLAGS | OFlags::NOFOLLOW,
            Mode::empty(),
        )
        .ok()?;
        current = Some(next);
    }
    current
}

/// Opens each existing directory once, even when two paths lead to the same place.
fn open_distinct(paths: &[PathBuf]) -> Vec<(PathBuf, OwnedFd)> {
    let mut seen = HashSet::new();
    paths
        .iter()
        .filter_map(|path| {
            let fd = open_system_dir(path)?;
            let stat = rustix::fs::fstat(&fd).ok()?;
            seen.insert((as_u64(stat.st_dev), as_u64(stat.st_ino)))
                .then(|| (path.clone(), fd))
        })
        .collect()
}

// ---------------------------------------------------------------------------------------------
// Category rules
// ---------------------------------------------------------------------------------------------

/// Compressed or numbered copies written by logrotate: `syslog.1`, `auth.log.2.gz`,
/// `access.log-20260101`, `old.log.old`.
fn is_rotated_log_name(name: &str) -> bool {
    const ARCHIVE_SUFFIXES: &[&str] = &[".gz", ".xz", ".bz2", ".zst", ".lz4", ".old"];
    if ARCHIVE_SUFFIXES.iter().any(|s| name.ends_with(s)) && name.len() > 4 {
        return true;
    }
    if let Some((stem, last)) = name.rsplit_once('.') {
        if !stem.is_empty() && !last.is_empty() && last.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
    }
    if let Some((stem, date)) = name.rsplit_once('-') {
        if !stem.is_empty() && date.len() == 8 && date.bytes().all(|b| b.is_ascii_digit()) {
            return true;
        }
    }
    false
}

fn keep_in_tmp(name: &str) -> bool {
    TMP_KEEP_PREFIXES.iter().any(|p| name.starts_with(p))
}

fn keep_nothing(_: &str) -> bool {
    false
}

/// Where the file categories look. Tests point these at scratch directories.
#[derive(Debug, Clone)]
struct Locations {
    tmp_dirs: Vec<PathBuf>,
    log_dir: PathBuf,
    crash_dirs: Vec<PathBuf>,
    homes: Vec<PathBuf>,
}

impl Locations {
    fn system(is_root: bool) -> Self {
        Self {
            tmp_dirs: TMP_DIRS.iter().map(PathBuf::from).collect(),
            log_dir: PathBuf::from(LOG_DIR),
            crash_dirs: CRASH_DIRS.iter().map(PathBuf::from).collect(),
            homes: home_directories(is_root),
        }
    }
}

/// Home directories whose package caches are cleaned: root and regular accounts when the
/// server is root, otherwise only the account the server runs as.
fn home_directories(is_root: bool) -> Vec<PathBuf> {
    if !is_root {
        return std::env::var_os("HOME")
            .map(PathBuf::from)
            .filter(|home| home.is_absolute() && home != Path::new("/"))
            .into_iter()
            .collect();
    }
    let passwd = std::fs::read_to_string("/etc/passwd").unwrap_or_default();
    parse_home_directories(&passwd)
}

fn parse_home_directories(passwd: &str) -> Vec<PathBuf> {
    let mut seen = HashSet::new();
    passwd
        .lines()
        .filter_map(|line| {
            let fields: Vec<&str> = line.split(':').collect();
            let uid: u32 = fields.get(2)?.parse().ok()?;
            let home = *fields.get(5)?;
            // Root and human accounts; service accounts keep their state under /var.
            let wanted = uid == 0 || (1000..65534).contains(&uid);
            (wanted && home.starts_with('/') && home != "/" && home != "/nonexistent")
                .then(|| PathBuf::from(home))
        })
        .filter(|home| seen.insert(home.clone()))
        .collect()
}

fn walk_tmp(locations: &Locations, now: i64, delete: bool) -> WalkStats {
    let limit = now - MIN_AGE_SECS;
    let matches = |c: &Candidate| c.newest <= limit;
    let rules = WalkRules {
        matches: &matches,
        keep_top_level: &keep_in_tmp,
        prune_dirs_older_than: Some(limit),
    };
    let mut total = WalkStats::default();
    for (_, root) in open_distinct(&locations.tmp_dirs) {
        total.add(walk_root(&root, &rules, delete));
    }
    total
}

fn walk_rotated_logs(locations: &Locations, now: i64, delete: bool) -> WalkStats {
    let limit = now - MIN_AGE_SECS;
    let matches =
        |c: &Candidate| c.is_regular && c.modified <= limit && is_rotated_log_name(c.name);
    // The journal has its own category and its own tool.
    let keep = |name: &str| name == "journal";
    let rules = WalkRules {
        matches: &matches,
        keep_top_level: &keep,
        prune_dirs_older_than: None,
    };
    match open_system_dir(&locations.log_dir) {
        Some(root) => walk_root(&root, &rules, delete),
        None => WalkStats::default(),
    }
}

fn walk_crash(locations: &Locations, delete: bool) -> WalkStats {
    let matches = |c: &Candidate| c.is_regular;
    let rules = WalkRules {
        matches: &matches,
        keep_top_level: &keep_nothing,
        prune_dirs_older_than: None,
    };
    let mut total = WalkStats::default();
    for (_, root) in open_distinct(&locations.crash_dirs) {
        total.add(walk_root(&root, &rules, delete));
    }
    total
}

fn walk_dev_caches(locations: &Locations, delete: bool) -> WalkStats {
    let matches = |_: &Candidate| true;
    let rules = WalkRules {
        matches: &matches,
        keep_top_level: &keep_nothing,
        // Everything below a cache directory goes; the cache directory itself stays.
        prune_dirs_older_than: Some(i64::MAX),
    };
    let mut total = WalkStats::default();
    for (_, home) in open_distinct(&locations.homes) {
        for relative in DEV_CACHE_DIRS {
            if let Some(cache) = open_below(&home, relative) {
                total.add(walk_root(&cache, &rules, delete));
            }
        }
    }
    total
}

// ---------------------------------------------------------------------------------------------
// Categories handled by system tools (measured read-only here)
// ---------------------------------------------------------------------------------------------

/// Size and count of the regular files directly inside `dir` that `select` accepts.
fn measure_files(dir: &Path, select: &dyn Fn(&str, &std::fs::Metadata) -> bool) -> WalkStats {
    use std::os::unix::fs::MetadataExt;
    let mut stats = WalkStats::default();
    let Ok(entries) = std::fs::read_dir(dir) else {
        return stats;
    };
    for entry in entries.flatten() {
        // `DirEntry::metadata` does not follow symbolic links.
        let Ok(metadata) = entry.metadata() else {
            continue;
        };
        if metadata.is_file() && select(&entry.file_name().to_string_lossy(), &metadata) {
            stats.bytes += metadata.blocks().saturating_mul(512);
            stats.items += 1;
        }
    }
    stats
}

fn measure_apt_archives(archives: &Path) -> WalkStats {
    let is_package = |name: &str, _: &std::fs::Metadata| name.ends_with(".deb");
    let mut stats = measure_files(archives, &is_package);
    stats.add(measure_files(&archives.join("partial"), &|_, _| true));
    stats
}

/// Journal files that are closed (`system@...journal`); the active ones are never removed.
fn is_archived_journal(name: &str) -> bool {
    name.contains('@') && (name.ends_with(".journal") || name.ends_with(".journal~"))
}

/// (space `journalctl --vacuum-time` is expected to free, total journal size).
fn measure_journal(journal_dirs: &[PathBuf], now: i64) -> (WalkStats, u64) {
    use std::os::unix::fs::MetadataExt;
    let limit = now - MIN_AGE_SECS;
    let mut old = WalkStats::default();
    let mut total = 0u64;
    for dir in journal_dirs {
        let Ok(machines) = std::fs::read_dir(dir) else {
            continue;
        };
        for machine in machines.flatten() {
            if !machine.metadata().is_ok_and(|m| m.is_dir()) {
                continue;
            }
            let path = machine.path();
            total += measure_files(&path, &|_, _| true).bytes;
            old.add(measure_files(&path, &|name, metadata| {
                is_archived_journal(name) && metadata.mtime() <= limit
            }));
        }
    }
    (old, total)
}

fn existing(paths: &[&str]) -> Vec<PathBuf> {
    paths
        .iter()
        .map(PathBuf::from)
        .filter(|p| p.is_dir())
        .collect()
}

fn display_paths(paths: &[PathBuf]) -> Vec<String> {
    paths.iter().map(|p| p.display().to_string()).collect()
}

// ---------------------------------------------------------------------------------------------
// Public API
// ---------------------------------------------------------------------------------------------

fn now_secs() -> i64 {
    chrono::Utc::now().timestamp()
}

fn scan_blocking(is_root: bool) -> CleanerScan {
    let now = now_secs();
    let locations = Locations::system(is_root);
    let category = |id: &'static str,
                    stats: WalkStats,
                    available: bool,
                    can_clean: bool,
                    recommended: bool,
                    locations: Vec<String>| {
        CleanerCategory {
            id,
            size_bytes: stats.bytes,
            item_count: stats.items,
            available,
            can_clean: available && can_clean,
            recommended,
            locations,
        }
    };

    let apt_available = packages::is_supported() && Path::new(APT_ARCHIVES).is_dir();
    let apt = if apt_available {
        measure_apt_archives(Path::new(APT_ARCHIVES))
    } else {
        WalkStats::default()
    };

    let journal_dirs = existing(JOURNAL_DIRS);
    let journal_available = Path::new(JOURNALCTL).is_file() && !journal_dirs.is_empty();
    let journal = if journal_available {
        measure_journal(&journal_dirs, now).0
    } else {
        WalkStats::default()
    };

    let home_caches: Vec<String> = locations
        .homes
        .iter()
        .flat_map(|home| DEV_CACHE_DIRS.iter().map(move |rel| home.join(rel)))
        .filter(|p| p.is_dir())
        .map(|p| p.display().to_string())
        .collect();

    CleanerScan {
        categories: vec![
            category(
                "apt-cache",
                apt,
                apt_available,
                is_root,
                true,
                vec![APT_ARCHIVES.to_string()],
            ),
            category(
                "journal",
                journal,
                journal_available,
                is_root,
                true,
                display_paths(&journal_dirs),
            ),
            category(
                "tmp",
                walk_tmp(&locations, now, false),
                true,
                is_root,
                true,
                display_paths(&locations.tmp_dirs),
            ),
            category(
                "rotated-logs",
                walk_rotated_logs(&locations, now, false),
                locations.log_dir.is_dir(),
                is_root,
                false,
                vec![locations.log_dir.display().to_string()],
            ),
            category(
                "crash",
                walk_crash(&locations, false),
                locations.crash_dirs.iter().any(|d| d.is_dir()),
                is_root,
                false,
                display_paths(&locations.crash_dirs),
            ),
            category(
                "dev-caches",
                walk_dev_caches(&locations, false),
                !home_caches.is_empty(),
                // Without root the server still owns the caches of its own account.
                true,
                false,
                home_caches,
            ),
        ],
        is_root,
        min_age_days: MIN_AGE_DAYS,
    }
}

pub async fn scan(is_root: bool) -> Result<CleanerScan, String> {
    tokio::task::spawn_blocking(move || scan_blocking(is_root))
        .await
        .map_err(|_| "cleaner scan failed".to_string())
}

fn outcome(id: &str, stats: WalkStats) -> CleanOutcome {
    CleanOutcome {
        id: id.to_string(),
        freed_bytes: stats.bytes,
        removed_items: stats.items,
        failed_items: stats.failed,
        error: None,
    }
}

fn failed(id: &str, error: String) -> CleanOutcome {
    CleanOutcome {
        id: id.to_string(),
        error: Some(error),
        ..CleanOutcome::default()
    }
}

async fn clean_files(
    id: &'static str,
    is_root: bool,
    walk: fn(&Locations, i64, bool) -> WalkStats,
) -> CleanOutcome {
    let stats =
        tokio::task::spawn_blocking(move || walk(&Locations::system(is_root), now_secs(), true))
            .await;
    match stats {
        Ok(stats) => outcome(id, stats),
        Err(_) => failed(id, "the cleaning task failed".to_string()),
    }
}

async fn clean_apt_cache() -> CleanOutcome {
    let archives = Path::new(APT_ARCHIVES);
    let before = measure_apt_archives(archives);
    match packages::clean_archives().await {
        Ok(()) => {
            let after = measure_apt_archives(archives);
            outcome(
                "apt-cache",
                WalkStats {
                    bytes: before.bytes.saturating_sub(after.bytes),
                    items: before.items.saturating_sub(after.items),
                    failed: 0,
                },
            )
        }
        Err(error) => failed("apt-cache", error),
    }
}

async fn clean_journal() -> CleanOutcome {
    let dirs = existing(JOURNAL_DIRS);
    let (old, before_total) = measure_journal(&dirs, now_secs());
    let args = packages::strings(&[&format!("--vacuum-time={MIN_AGE_DAYS}d")]);
    match packages::capture(JOURNALCTL, &args).await {
        Ok(output) if output.success => {
            let (still_old, after_total) = measure_journal(&dirs, now_secs());
            outcome(
                "journal",
                WalkStats {
                    bytes: before_total.saturating_sub(after_total),
                    items: old.items.saturating_sub(still_old.items),
                    failed: 0,
                },
            )
        }
        Ok(output) => failed("journal", packages::first_line(&output.stderr)),
        Err(error) => failed("journal", error),
    }
}

/// True when every id names a known category.
pub fn are_valid_categories(ids: &[String]) -> bool {
    !ids.is_empty()
        && ids.len() <= CATEGORY_IDS.len()
        && ids.iter().all(|id| CATEGORY_IDS.contains(&id.as_str()))
}

/// Cleans the given categories one after another. Ids must pass [`are_valid_categories`].
pub async fn run(ids: &[String], is_root: bool) -> CleanResult {
    let mut result = CleanResult::default();
    // Fixed order, each category at most once, whatever the request looked like.
    for id in CATEGORY_IDS
        .iter()
        .filter(|id| ids.iter().any(|i| i == *id))
    {
        let needs_root = *id != "dev-caches";
        let outcome = if needs_root && !is_root {
            failed(id, "root is required for this category".to_string())
        } else {
            match *id {
                "apt-cache" => clean_apt_cache().await,
                "journal" => clean_journal().await,
                "tmp" => clean_files("tmp", is_root, walk_tmp).await,
                "rotated-logs" => clean_files("rotated-logs", is_root, walk_rotated_logs).await,
                "crash" => clean_files("crash", is_root, |l, _, d| walk_crash(l, d)).await,
                _ => clean_files("dev-caches", is_root, |l, _, d| walk_dev_caches(l, d)).await,
            }
        };
        result.freed_bytes += outcome.freed_bytes;
        result.removed_items += outcome.removed_items;
        result.failed_items += outcome.failed_items;
        result.categories.push(outcome);
    }
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::{AtomicU32, Ordering};

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    /// Scratch directory that is removed again when the test ends.
    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "mydevice-cleaner-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            Self(dir)
        }

        fn path(&self, relative: &str) -> PathBuf {
            self.0.join(relative)
        }

        fn file(&self, relative: &str, bytes: usize) -> PathBuf {
            let path = self.path(relative);
            fs::create_dir_all(path.parent().unwrap()).unwrap();
            fs::write(&path, vec![b'x'; bytes]).unwrap();
            path
        }

        fn locations(&self) -> Locations {
            Locations {
                tmp_dirs: vec![self.path("tmp")],
                log_dir: self.path("log"),
                crash_dirs: vec![self.path("crash")],
                homes: vec![self.path("home")],
            }
        }
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    /// The files were created just now, so "now + N days" makes them N days old.
    fn days_from_now(days: i64) -> i64 {
        now_secs() + days * 24 * 60 * 60
    }

    #[test]
    fn rotated_log_names_are_recognized() {
        for name in [
            "syslog.1",
            "auth.log.2.gz",
            "kern.log.10",
            "access.log-20260101",
            "error.log.old",
            "dpkg.log.3.xz",
            "app.log.zst",
        ] {
            assert!(is_rotated_log_name(name), "{name}");
        }
        for name in [
            "syslog",
            "auth.log",
            "wtmp",
            "btmp",
            "lastlog",
            "Xorg.0.log",
            "app-server.log",
            "access.log-2026",
            ".gz",
            ".1",
            "nginx",
        ] {
            assert!(!is_rotated_log_name(name), "{name}");
        }
    }

    #[test]
    fn journal_archives_are_told_apart_from_active_files() {
        assert!(is_archived_journal(
            "system@0005f1b2c3d4e5f6-0000000000000001.journal"
        ));
        assert!(is_archived_journal("user-1000@abc.journal~"));
        assert!(!is_archived_journal("system.journal"));
        assert!(!is_archived_journal("user-1000.journal"));
    }

    #[test]
    fn home_directories_come_from_real_accounts_only() {
        let passwd = "root:x:0:0:root:/root:/bin/bash\n\
daemon:x:1:1:daemon:/usr/sbin:/usr/sbin/nologin\n\
www-data:x:33:33:www-data:/var/www:/usr/sbin/nologin\n\
alice:x:1000:1000:Alice:/home/alice:/bin/bash\n\
bob:x:1001:1001::/home/bob:/bin/bash\n\
twin:x:1002:1002::/home/bob:/bin/bash\n\
nobody:x:65534:65534:nobody:/nonexistent:/usr/sbin/nologin\n\
broken:x:notanumber:1:x:/home/broken:/bin/sh\n\
rootfs:x:1003:1003::/:/bin/sh\n";
        assert_eq!(
            parse_home_directories(passwd),
            vec![
                PathBuf::from("/root"),
                PathBuf::from("/home/alice"),
                PathBuf::from("/home/bob")
            ]
        );
    }

    #[test]
    fn tmp_keeps_fresh_files_and_service_directories() {
        let scratch = Scratch::new("tmp");
        scratch.file("tmp/old.txt", 5000);
        scratch.file("tmp/build/cache/a.o", 3000);
        scratch.file("tmp/systemd-private-abc/tmp/keep.txt", 100);
        scratch.file("tmp/.X11-unix/X0", 1);
        let locations = scratch.locations();

        // Nothing is a week old yet.
        assert_eq!(walk_tmp(&locations, now_secs(), true), WalkStats::default());
        assert!(scratch.path("tmp/old.txt").exists());

        // Eight days later: the scan reports the same as the clean removes.
        let later = days_from_now(8);
        let scan = walk_tmp(&locations, later, false);
        assert_eq!(scan.items, 2);
        assert!(scan.bytes >= 8000);
        assert!(scratch.path("tmp/old.txt").exists(), "scan must not delete");

        let cleaned = walk_tmp(&locations, later, true);
        assert_eq!(cleaned, scan);
        assert!(!scratch.path("tmp/old.txt").exists());
        assert!(
            !scratch.path("tmp/build").exists(),
            "emptied directories are removed"
        );
        assert!(scratch
            .path("tmp/systemd-private-abc/tmp/keep.txt")
            .exists());
        assert!(scratch.path("tmp/.X11-unix/X0").exists());
        assert!(scratch.path("tmp").exists(), "the root itself stays");
    }

    #[test]
    fn walk_never_follows_symbolic_links() {
        let scratch = Scratch::new("symlink");
        let outside = scratch.file("outside/precious.txt", 100);
        scratch.file("tmp/real/a.txt", 100);
        // A link to a directory and a link to a file, as an attacker in /tmp would plant them.
        symlink(scratch.path("outside"), scratch.path("tmp/link-to-dir")).unwrap();
        symlink(&outside, scratch.path("tmp/link-to-file")).unwrap();

        let cleaned = walk_tmp(&scratch.locations(), days_from_now(8), true);
        // a.txt and the two links themselves; nothing behind the links.
        assert_eq!(cleaned.items, 3);
        assert!(outside.exists(), "target of a symlink must survive");
        assert!(scratch.path("outside").is_dir());
        assert!(!scratch.path("tmp/link-to-dir").exists());
        assert!(fs::symlink_metadata(scratch.path("tmp/link-to-file")).is_err());
    }

    #[test]
    fn cache_root_that_is_a_symlink_is_refused() {
        let scratch = Scratch::new("cachelink");
        let precious = scratch.file("etc/passwd", 100);
        fs::create_dir_all(scratch.path("home/.cache")).unwrap();
        // The account owner replaces its pip cache with a link to a system directory.
        symlink(scratch.path("etc"), scratch.path("home/.cache/pip")).unwrap();
        scratch.file("home/.npm/_cacache/index/a", 2000);

        let cleaned = walk_dev_caches(&scratch.locations(), true);
        assert_eq!(cleaned.items, 1);
        assert!(precious.exists());
        assert!(!scratch.path("home/.npm/_cacache/index").exists());
        assert!(scratch.path("home/.npm/_cacache").exists());
    }

    #[test]
    fn open_below_rejects_traversal_and_links() {
        let scratch = Scratch::new("below");
        fs::create_dir_all(scratch.path("home/.cache/pip")).unwrap();
        symlink(scratch.path("home/.cache"), scratch.path("home/link")).unwrap();
        let home = open_system_dir(&scratch.path("home")).unwrap();
        assert!(open_below(&home, ".cache/pip").is_some());
        assert!(open_below(&home, ".cache/../.cache/pip").is_none());
        assert!(open_below(&home, "link/pip").is_none());
        assert!(open_below(&home, ".cache/missing").is_none());
        assert!(open_below(&home, "").is_none());
    }

    #[test]
    fn rotated_logs_need_the_pattern_and_the_age() {
        let scratch = Scratch::new("logs");
        scratch.file("log/syslog", 1000);
        scratch.file("log/syslog.1", 4000);
        scratch.file("log/nginx/access.log.2.gz", 4000);
        scratch.file("log/nginx/access.log", 1000);
        scratch.file("log/journal/abc/system@1.journal.gz", 4000);
        let locations = scratch.locations();

        assert_eq!(walk_rotated_logs(&locations, now_secs(), true).items, 0);

        let cleaned = walk_rotated_logs(&locations, days_from_now(8), true);
        assert_eq!(cleaned.items, 2);
        assert!(scratch.path("log/syslog").exists());
        assert!(scratch.path("log/nginx/access.log").exists());
        assert!(
            scratch.path("log/nginx").exists(),
            "log directories are kept"
        );
        assert!(!scratch.path("log/syslog.1").exists());
        assert!(!scratch.path("log/nginx/access.log.2.gz").exists());
        assert!(scratch.path("log/journal/abc/system@1.journal.gz").exists());
    }

    #[test]
    fn crash_and_dev_caches_are_emptied_but_kept() {
        let scratch = Scratch::new("crash");
        scratch.file("crash/_usr_bin_app.1000.crash", 9000);
        scratch.file("home/.cache/pip/http/a/b/c", 5000);
        scratch.file("home/.cache/other-app/data", 100);
        scratch.file("home/.ssh/id_ed25519", 100);
        let locations = scratch.locations();

        assert_eq!(walk_crash(&locations, false).items, 1);
        assert_eq!(walk_crash(&locations, true).items, 1);
        assert!(scratch.path("crash").exists());
        assert_eq!(walk_crash(&locations, false).items, 0);

        let cleaned = walk_dev_caches(&locations, true);
        assert_eq!(cleaned.items, 1);
        assert!(scratch.path("home/.cache/pip").exists());
        assert!(!scratch.path("home/.cache/pip/http").exists());
        assert!(scratch.path("home/.cache/other-app/data").exists());
        assert!(scratch.path("home/.ssh/id_ed25519").exists());
    }

    #[test]
    fn hard_linked_files_do_not_count_as_freed_space() {
        let scratch = Scratch::new("hardlink");
        let original = scratch.file("keep/original", 8000);
        fs::create_dir_all(scratch.path("crash")).unwrap();
        fs::hard_link(&original, scratch.path("crash/copy")).unwrap();
        let stats = walk_crash(&scratch.locations(), true);
        assert_eq!(stats.items, 1);
        assert_eq!(stats.bytes, 0);
        assert!(original.exists());
    }

    #[test]
    fn apt_archive_and_journal_sizes_are_measured() {
        let scratch = Scratch::new("measure");
        scratch.file("archives/a.deb", 5000);
        scratch.file("archives/lock", 0);
        scratch.file("archives/partial/b.deb.part", 5000);
        let apt = measure_apt_archives(&scratch.path("archives"));
        assert_eq!(apt.items, 2);
        assert!(apt.bytes >= 10_000);

        scratch.file("journal/machine/system.journal", 9000);
        scratch.file("journal/machine/system@1.journal", 5000);
        let dirs = vec![scratch.path("journal")];
        let (old_now, total) = measure_journal(&dirs, now_secs());
        assert_eq!(old_now.items, 0);
        assert!(total >= 14_000);
        let (old_later, _) = measure_journal(&dirs, days_from_now(8));
        assert_eq!(old_later.items, 1, "only the archived file is reclaimable");
    }

    #[test]
    fn category_ids_are_validated() {
        let ids = |list: &[&str]| list.iter().map(|s| s.to_string()).collect::<Vec<_>>();
        assert!(are_valid_categories(&ids(&["tmp", "apt-cache"])));
        assert!(!are_valid_categories(&ids(&[])));
        assert!(!are_valid_categories(&ids(&["tmp", "/etc"])));
        assert!(!are_valid_categories(&ids(&["tmp"; 7])));
    }

    #[tokio::test]
    async fn categories_that_need_root_are_refused_without_it() {
        let result = run(&["tmp".to_string(), "journal".to_string()], false).await;
        assert_eq!(result.categories.len(), 2);
        assert!(result.categories.iter().all(|c| c.error.is_some()));
        assert_eq!(result.freed_bytes, 0);
    }
}
