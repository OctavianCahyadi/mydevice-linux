//! Disk usage analyzer ("what fills this disk?") and guarded removal of a single large file.
//!
//! A scan walks one directory tree in the background and reports the size of each direct child
//! plus the largest files below it. It stays on one file system (like `du -x`), counts disk
//! blocks instead of apparent sizes, and counts hard-linked files once.

use crate::cleaner::{as_i64, as_u64};
use rustix::fs::{AtFlags, FileType, Mode, OFlags};
use serde::Serialize;
use std::cmp::Reverse;
use std::collections::{BinaryHeap, HashMap, HashSet};
use std::os::unix::fs::MetadataExt;
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Instant;

const MAX_PATH_BYTES: usize = 4096;
const MAX_DEPTH: usize = 256;
/// Children listed individually; the rest is summed up in one "other" line.
const MAX_ENTRIES: usize = 200;
const MAX_LARGEST_FILES: usize = 50;
/// Kernel interfaces, not storage. Scanning them is pointless and deleting there is refused.
const PSEUDO_ROOTS: &[&str] = &["/proc", "/sys", "/dev"];

/// Directories where the server never deletes a file: the operating system itself and the
/// state that services manage on their own under `/var/lib` (databases, container images,
/// package records). Deleting one file out of those breaks the service. Data, logs and
/// applications (`/home`, `/srv`, `/opt`, `/var/log`, `/var/backups`, `/tmp`, mounted volumes)
/// are not listed.
const DELETE_PROTECTED_DIRS: &[&str] = &[
    "/proc", "/sys", "/dev", "/run", "/boot", "/etc", "/bin", "/sbin", "/lib", "/lib32", "/lib64",
    "/libx32", "/usr", "/snap", "/nix", "/var/lib",
];

// ---------------------------------------------------------------------------------------------
// Result model
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum EntryKind {
    Dir,
    File,
    Symlink,
    /// Socket, pipe or device node.
    Other,
    /// Directory on another file system; not counted and not entered.
    Mount,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageEntry {
    pub name: String,
    pub path: String,
    pub kind: EntryKind,
    /// Disk space used, including everything below a directory.
    pub bytes: u64,
    /// Files below a directory (1 for a file).
    pub file_count: u64,
    /// True when (part of) the directory could not be read.
    pub unreadable: bool,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LargeFile {
    pub path: String,
    /// Disk space used.
    pub bytes: u64,
    /// Apparent size and modification time; sent back when deleting so the server can tell
    /// that it is still the same file.
    pub size: u64,
    pub modified: i64,
    /// False when the server would refuse to delete this file.
    pub deletable: bool,
    /// Running process that has the file open, for example `postgres (PID 812)`.
    pub in_use_by: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StorageAnalysis {
    pub path: String,
    pub parent: Option<String>,
    pub total_bytes: u64,
    pub file_count: u64,
    pub dir_count: u64,
    /// Directories that could not be read (permissions).
    pub unreadable_dirs: u64,
    pub entries: Vec<StorageEntry>,
    /// Children beyond the listed ones.
    pub other_entries: u64,
    pub other_bytes: u64,
    pub largest_files: Vec<LargeFile>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ScanStatus {
    Running,
    Done,
    Cancelled,
    Failed,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ScanView {
    pub id: String,
    pub path: String,
    pub status: ScanStatus,
    pub files_scanned: u64,
    pub bytes_scanned: u64,
    pub elapsed_ms: u64,
    pub result: Option<Arc<StorageAnalysis>>,
    pub error: Option<String>,
}

// ---------------------------------------------------------------------------------------------
// Scan state
// ---------------------------------------------------------------------------------------------

enum Outcome {
    Running,
    Done(Arc<StorageAnalysis>),
    Cancelled,
    Failed(String),
}

pub struct Scan {
    pub id: String,
    pub path: String,
    started: Instant,
    cancel: AtomicBool,
    files: AtomicU64,
    bytes: AtomicU64,
    /// Outcome and the elapsed time at which it was reached.
    outcome: Mutex<(Outcome, Option<u64>)>,
}

impl Scan {
    fn lock(&self) -> std::sync::MutexGuard<'_, (Outcome, Option<u64>)> {
        self.outcome.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn cancel(&self) {
        self.cancel.store(true, Ordering::Relaxed);
    }

    fn finish(&self, outcome: Outcome) {
        let elapsed = self.started.elapsed().as_millis() as u64;
        *self.lock() = (outcome, Some(elapsed));
    }

    pub fn view(&self) -> ScanView {
        let guard = self.lock();
        let (status, result, error) = match &guard.0 {
            Outcome::Running => (ScanStatus::Running, None, None),
            Outcome::Done(result) => (ScanStatus::Done, Some(result.clone()), None),
            Outcome::Cancelled => (ScanStatus::Cancelled, None, None),
            Outcome::Failed(message) => (ScanStatus::Failed, None, Some(message.clone())),
        };
        ScanView {
            id: self.id.clone(),
            path: self.path.clone(),
            status,
            files_scanned: self.files.load(Ordering::Relaxed),
            bytes_scanned: self.bytes.load(Ordering::Relaxed),
            elapsed_ms: guard
                .1
                .unwrap_or_else(|| self.started.elapsed().as_millis() as u64),
            result,
            error,
        }
    }
}

/// Holds the current scan. Starting a new one cancels the previous one: there is a single
/// administrator and a second full-disk walk would only slow both down.
#[derive(Default)]
pub struct ScanStore {
    current: Mutex<Option<Arc<Scan>>>,
    counter: AtomicU64,
}

impl ScanStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, Option<Arc<Scan>>> {
        self.current.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, id: &str) -> Option<Arc<Scan>> {
        self.lock().as_ref().filter(|scan| scan.id == id).cloned()
    }

    /// Validates the path and starts walking it on a blocking thread of the tokio runtime.
    pub fn start(&self, requested: &str, protect: &DeleteGuard) -> Result<Arc<Scan>, StorageError> {
        let root = resolve_scan_root(requested)?;
        let scan = Arc::new(Scan {
            id: format!("scan-{}", self.counter.fetch_add(1, Ordering::Relaxed) + 1),
            path: root.display().to_string(),
            started: Instant::now(),
            cancel: AtomicBool::new(false),
            files: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            outcome: Mutex::new((Outcome::Running, None)),
        });
        if let Some(previous) = self.lock().replace(scan.clone()) {
            previous.cancel();
        }

        let worker = scan.clone();
        let protect = protect.clone();
        tokio::task::spawn_blocking(move || {
            let outcome = match analyze(&root, &worker, &protect) {
                Ok(analysis) => Outcome::Done(Arc::new(analysis)),
                Err(AnalyzeError::Cancelled) => Outcome::Cancelled,
                Err(AnalyzeError::Failed(message)) => Outcome::Failed(message),
            };
            worker.finish(outcome);
        });
        Ok(scan)
    }
}

#[derive(Debug, PartialEq, Eq)]
pub enum StorageError {
    /// Malformed or unsupported path.
    Invalid(&'static str),
    NotFound,
    /// The server refuses to touch this location.
    Protected,
    /// The file is not the one the client saw (replaced, grown, rewritten).
    Changed,
    /// A running process has the file open (the text names it).
    InUse(String),
    Denied,
    Failed(String),
}

fn is_inside(path: &Path, dir: &Path) -> bool {
    path == dir || path.starts_with(dir)
}

fn is_pseudo(path: &Path) -> bool {
    PSEUDO_ROOTS.iter().any(|p| is_inside(path, Path::new(p)))
}

/// Accepts an absolute path without `..`, resolves symbolic links and requires a directory.
fn resolve_scan_root(requested: &str) -> Result<PathBuf, StorageError> {
    let path = parse_absolute(requested)?;
    let resolved = std::fs::canonicalize(&path).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => StorageError::Denied,
        _ => StorageError::NotFound,
    })?;
    if is_pseudo(&resolved) {
        return Err(StorageError::Invalid(
            "This is a kernel interface, not disk storage.",
        ));
    }
    if !resolved.is_dir() {
        return Err(StorageError::Invalid("The path is not a directory."));
    }
    Ok(resolved)
}

fn parse_absolute(requested: &str) -> Result<PathBuf, StorageError> {
    if requested.is_empty() || requested.len() > MAX_PATH_BYTES || requested.contains('\0') {
        return Err(StorageError::Invalid("Invalid path."));
    }
    let path = Path::new(requested);
    if !path.is_absolute() {
        return Err(StorageError::Invalid("The path must be absolute."));
    }
    if path.components().any(|c| matches!(c, Component::ParentDir)) {
        return Err(StorageError::Invalid("The path must not contain '..'."));
    }
    Ok(path.to_path_buf())
}

// ---------------------------------------------------------------------------------------------
// Walk
// ---------------------------------------------------------------------------------------------

enum AnalyzeError {
    Cancelled,
    Failed(String),
}

#[derive(Default, Clone, Copy)]
struct Totals {
    bytes: u64,
    files: u64,
    dirs: u64,
    unreadable: u64,
}

impl Totals {
    fn add(&mut self, other: Totals) {
        self.bytes += other.bytes;
        self.files += other.files;
        self.dirs += other.dirs;
        self.unreadable += other.unreadable;
    }
}

struct Walker<'a> {
    scan: &'a Scan,
    root_dev: u64,
    /// (device, inode) of hard-linked files already counted.
    seen_links: HashSet<(u64, u64)>,
    /// Smallest of the largest files on top, so it is cheap to replace.
    largest: BinaryHeap<Reverse<(u64, PathBuf, u64, i64)>>,
}

impl Walker<'_> {
    fn disk_bytes(&mut self, metadata: &std::fs::Metadata) -> u64 {
        if metadata.nlink() > 1 && !self.seen_links.insert((metadata.dev(), metadata.ino())) {
            return 0;
        }
        metadata.blocks().saturating_mul(512)
    }

    fn note_file(&mut self, path: PathBuf, bytes: u64, metadata: &std::fs::Metadata) {
        self.scan.files.fetch_add(1, Ordering::Relaxed);
        self.scan.bytes.fetch_add(bytes, Ordering::Relaxed);
        if self.largest.len() < MAX_LARGEST_FILES {
            self.largest
                .push(Reverse((bytes, path, metadata.len(), metadata.mtime())));
        } else if self
            .largest
            .peek()
            .is_some_and(|smallest| bytes > smallest.0 .0)
        {
            self.largest.pop();
            self.largest
                .push(Reverse((bytes, path, metadata.len(), metadata.mtime())));
        }
    }

    /// Size of everything below `dir`, which is on the scanned file system.
    fn dir_totals(&mut self, dir: &Path, depth: usize) -> Result<Totals, AnalyzeError> {
        if self.scan.cancel.load(Ordering::Relaxed) {
            return Err(AnalyzeError::Cancelled);
        }
        let mut totals = Totals {
            dirs: 1,
            ..Totals::default()
        };
        let entries = match std::fs::read_dir(dir) {
            Ok(entries) => entries,
            Err(_) => {
                totals.unreadable = 1;
                return Ok(totals);
            }
        };
        for entry in entries.flatten() {
            // Does not follow symbolic links.
            let Ok(metadata) = entry.metadata() else {
                continue;
            };
            if metadata.is_dir() {
                if metadata.dev() != self.root_dev {
                    continue;
                }
                totals.bytes += metadata.blocks().saturating_mul(512);
                if depth + 1 >= MAX_DEPTH {
                    totals.unreadable += 1;
                    continue;
                }
                totals.add(self.dir_totals(&entry.path(), depth + 1)?);
            } else {
                let bytes = self.disk_bytes(&metadata);
                totals.bytes += bytes;
                if metadata.is_file() {
                    totals.files += 1;
                    self.note_file(entry.path(), bytes, &metadata);
                }
            }
        }
        Ok(totals)
    }
}

fn analyze(
    root: &Path,
    scan: &Scan,
    protect: &DeleteGuard,
) -> Result<StorageAnalysis, AnalyzeError> {
    let root_metadata = std::fs::metadata(root)
        .map_err(|e| AnalyzeError::Failed(format!("cannot read {}: {e}", root.display())))?;
    let children = std::fs::read_dir(root)
        .map_err(|e| AnalyzeError::Failed(format!("cannot read {}: {e}", root.display())))?;

    let mut walker = Walker {
        scan,
        root_dev: root_metadata.dev(),
        seen_links: HashSet::new(),
        largest: BinaryHeap::new(),
    };
    let mut total = Totals {
        bytes: root_metadata.blocks().saturating_mul(512),
        dirs: 1,
        ..Totals::default()
    };
    let mut entries: Vec<StorageEntry> = Vec::new();

    for child in children.flatten() {
        let Ok(metadata) = child.metadata() else {
            continue;
        };
        let path = child.path();
        let name = child.file_name().to_string_lossy().into_owned();
        let file_type = metadata.file_type();

        let (kind, bytes, file_count, unreadable) = if file_type.is_dir() {
            if metadata.dev() != walker.root_dev {
                (EntryKind::Mount, 0, 0, false)
            } else {
                let mut sub = walker.dir_totals(&path, 1)?;
                sub.bytes += metadata.blocks().saturating_mul(512);
                total.add(sub);
                (EntryKind::Dir, sub.bytes, sub.files, sub.unreadable > 0)
            }
        } else {
            let bytes = walker.disk_bytes(&metadata);
            total.bytes += bytes;
            if file_type.is_file() {
                total.files += 1;
                walker.note_file(path.clone(), bytes, &metadata);
                (EntryKind::File, bytes, 1, false)
            } else if file_type.is_symlink() {
                (EntryKind::Symlink, bytes, 0, false)
            } else {
                (EntryKind::Other, bytes, 0, false)
            }
        };
        entries.push(StorageEntry {
            name,
            path: path.display().to_string(),
            kind,
            bytes,
            file_count,
            unreadable,
        });
    }
    if scan.cancel.load(Ordering::Relaxed) {
        return Err(AnalyzeError::Cancelled);
    }

    entries.sort_by(|a, b| b.bytes.cmp(&a.bytes).then_with(|| a.name.cmp(&b.name)));
    let rest = entries.split_off(entries.len().min(MAX_ENTRIES));

    let mut largest: Vec<(u64, PathBuf, u64, i64)> = walker
        .largest
        .into_iter()
        .map(|Reverse(file)| file)
        .collect();
    largest.sort_by(|a, b| b.0.cmp(&a.0).then_with(|| a.1.cmp(&b.1)));

    Ok(StorageAnalysis {
        path: root.display().to_string(),
        parent: root.parent().map(|p| p.display().to_string()),
        total_bytes: total.bytes,
        file_count: total.files,
        // The root itself is not a "subdirectory".
        dir_count: total.dirs.saturating_sub(1),
        unreadable_dirs: total.unreadable,
        entries,
        other_entries: rest.len() as u64,
        other_bytes: rest.iter().map(|e| e.bytes).sum(),
        largest_files: {
            let open_files = OpenFiles::collect();
            largest
                .into_iter()
                .map(|(bytes, path, size, modified)| {
                    let in_use_by = open_files.holder_of(&path).map(|h| h.to_string());
                    LargeFile {
                        deletable: in_use_by.is_none() && !protect.is_protected(&path),
                        in_use_by,
                        path: path.display().to_string(),
                        bytes,
                        size,
                        modified,
                    }
                })
                .collect()
        },
    })
}

// ---------------------------------------------------------------------------------------------
// Files held open by running processes
// ---------------------------------------------------------------------------------------------

/// A process that has a file open.
#[derive(Debug, Clone, PartialEq, Eq)]
struct Holder {
    pid: u32,
    name: String,
}

impl std::fmt::Display for Holder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{} (PID {})", self.name, self.pid)
    }
}

/// Regular files that running processes have open, from `/proc/<pid>/fd`.
///
/// Deleting such a file does not free its space until the process closes it, and it usually
/// breaks the process (database files, logs being written). Without root only the server
/// account's own processes are visible.
#[derive(Default)]
struct OpenFiles {
    by_id: HashMap<(u64, u64), Holder>,
}

impl OpenFiles {
    fn collect() -> Self {
        let mut open = Self::default();
        let Ok(processes) = std::fs::read_dir("/proc") else {
            return open;
        };
        for process in processes.flatten() {
            let Some(pid) = process
                .file_name()
                .to_str()
                .and_then(|name| name.parse::<u32>().ok())
            else {
                continue;
            };
            let Ok(descriptors) = std::fs::read_dir(process.path().join("fd")) else {
                continue;
            };
            let mut name: Option<String> = None;
            for descriptor in descriptors.flatten() {
                // Following the link gives the file the descriptor points to.
                let Ok(metadata) = std::fs::metadata(descriptor.path()) else {
                    continue;
                };
                if !metadata.is_file() {
                    continue;
                }
                let name = name.get_or_insert_with(|| {
                    std::fs::read_to_string(process.path().join("comm"))
                        .map(|comm| comm.trim().to_string())
                        .unwrap_or_else(|_| "process".to_string())
                });
                open.by_id
                    .entry((metadata.dev(), metadata.ino()))
                    .or_insert_with(|| Holder {
                        pid,
                        name: name.clone(),
                    });
            }
        }
        open
    }

    fn holder_by_id(&self, dev: u64, ino: u64) -> Option<&Holder> {
        self.by_id.get(&(dev, ino))
    }

    fn holder_of(&self, path: &Path) -> Option<&Holder> {
        let metadata = std::fs::symlink_metadata(path).ok()?;
        metadata
            .is_file()
            .then(|| self.holder_by_id(metadata.dev(), metadata.ino()))
            .flatten()
    }
}

// ---------------------------------------------------------------------------------------------
// Deleting one file
// ---------------------------------------------------------------------------------------------

/// Locations the server refuses to delete from, on top of [`DELETE_PROTECTED_DIRS`].
#[derive(Debug, Clone, Default)]
pub struct DeleteGuard {
    /// The server's own data directory and executable.
    own_paths: Vec<PathBuf>,
}

impl DeleteGuard {
    pub fn new(data_dir: &Path) -> Self {
        let mut own_paths =
            vec![std::fs::canonicalize(data_dir).unwrap_or_else(|_| data_dir.to_path_buf())];
        if let Ok(exe) = std::env::current_exe() {
            own_paths.push(exe);
        }
        Self { own_paths }
    }

    /// `path` must be absolute and free of symbolic links.
    fn is_protected(&self, path: &Path) -> bool {
        DELETE_PROTECTED_DIRS
            .iter()
            .any(|dir| is_inside(path, Path::new(dir)))
            || self.own_paths.iter().any(|own| is_inside(path, own))
            || active_swap_files().iter().any(|swap| swap == path)
    }
}

/// Swap files in use; removing one would break the running system.
fn active_swap_files() -> Vec<PathBuf> {
    std::fs::read_to_string("/proc/swaps")
        .map(|text| parse_swap_files(&text))
        .unwrap_or_default()
}

fn parse_swap_files(swaps: &str) -> Vec<PathBuf> {
    swaps
        .lines()
        .skip(1)
        .filter_map(|line| {
            let mut fields = line.split_whitespace();
            let path = fields.next()?;
            (fields.next()? == "file").then(|| PathBuf::from(path))
        })
        .collect()
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DeletedFile {
    /// Disk space the file used.
    pub bytes: u64,
}

/// Permanently removes one regular file.
///
/// The parent directory is resolved first (symbolic links included) and checked against the
/// protected locations; the file itself is then removed relative to the opened parent, so a
/// path swapped in the meantime cannot redirect the removal. `expected_size` and
/// `expected_modified` must match what the scan reported, and no running process may have the
/// file open.
pub fn delete_file(
    requested: &str,
    expected_size: u64,
    expected_modified: i64,
    guard: &DeleteGuard,
) -> Result<DeletedFile, StorageError> {
    let path = parse_absolute(requested)?;
    let (Some(parent), Some(name)) = (path.parent(), path.file_name()) else {
        return Err(StorageError::Invalid("Invalid path."));
    };
    let parent = std::fs::canonicalize(parent).map_err(|e| match e.kind() {
        std::io::ErrorKind::PermissionDenied => StorageError::Denied,
        _ => StorageError::NotFound,
    })?;
    let resolved = parent.join(name);
    if guard.is_protected(&resolved) {
        return Err(StorageError::Protected);
    }

    let dir = rustix::fs::open(
        &parent,
        OFlags::RDONLY | OFlags::DIRECTORY | OFlags::CLOEXEC,
        Mode::empty(),
    )
    .map_err(io_error)?;
    let stat = rustix::fs::statat(&dir, name, AtFlags::SYMLINK_NOFOLLOW).map_err(io_error)?;
    if FileType::from_raw_mode(stat.st_mode) != FileType::RegularFile {
        return Err(StorageError::Invalid("Only regular files can be deleted."));
    }
    if as_u64(stat.st_size) != expected_size || as_i64(stat.st_mtime) != expected_modified {
        return Err(StorageError::Changed);
    }
    if let Some(holder) =
        OpenFiles::collect().holder_by_id(as_u64(stat.st_dev), as_u64(stat.st_ino))
    {
        return Err(StorageError::InUse(holder.to_string()));
    }
    let blocks = as_u64(stat.st_blocks);
    let links = as_u64(stat.st_nlink);

    rustix::fs::unlinkat(&dir, name, AtFlags::empty()).map_err(io_error)?;
    Ok(DeletedFile {
        bytes: if links <= 1 {
            blocks.saturating_mul(512)
        } else {
            0
        },
    })
}

fn io_error(error: rustix::io::Errno) -> StorageError {
    match error {
        rustix::io::Errno::NOENT | rustix::io::Errno::NOTDIR => StorageError::NotFound,
        rustix::io::Errno::ACCESS | rustix::io::Errno::PERM | rustix::io::Errno::ROFS => {
            StorageError::Denied
        }
        other => StorageError::Failed(other.to_string()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;
    use std::sync::atomic::AtomicU32;

    static COUNTER: AtomicU32 = AtomicU32::new(0);

    struct Scratch(PathBuf);

    impl Scratch {
        fn new(label: &str) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "mydevice-storage-{label}-{}-{}",
                std::process::id(),
                COUNTER.fetch_add(1, Ordering::Relaxed)
            ));
            let _ = fs::remove_dir_all(&dir);
            fs::create_dir_all(&dir).unwrap();
            // Tests compare against resolved paths (the temp dir may itself be a link).
            Self(fs::canonicalize(&dir).unwrap())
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
    }

    impl Drop for Scratch {
        fn drop(&mut self) {
            let _ = fs::remove_dir_all(&self.0);
        }
    }

    fn new_scan(path: &Path) -> Scan {
        Scan {
            id: "scan-test".into(),
            path: path.display().to_string(),
            started: Instant::now(),
            cancel: AtomicBool::new(false),
            files: AtomicU64::new(0),
            bytes: AtomicU64::new(0),
            outcome: Mutex::new((Outcome::Running, None)),
        }
    }

    fn analyze_ok(path: &Path) -> StorageAnalysis {
        match analyze(path, &new_scan(path), &DeleteGuard::default()) {
            Ok(analysis) => analysis,
            Err(_) => panic!("analysis failed"),
        }
    }

    fn stat_of(path: &Path) -> (u64, i64) {
        let metadata = fs::symlink_metadata(path).unwrap();
        (metadata.len(), metadata.mtime())
    }

    #[test]
    fn children_are_sized_and_sorted() {
        let scratch = Scratch::new("sizes");
        scratch.file("big/a.bin", 300_000);
        scratch.file("big/deep/b.bin", 100_000);
        scratch.file("small/c.txt", 10_000);
        scratch.file("top.log", 50_000);
        fs::create_dir_all(scratch.path("empty")).unwrap();
        symlink(scratch.path("big"), scratch.path("link")).unwrap();

        let analysis = analyze_ok(&scratch.0);
        let names: Vec<&str> = analysis.entries.iter().map(|e| e.name.as_str()).collect();
        assert_eq!(&names[..3], ["big", "top.log", "small"]);
        let big = &analysis.entries[0];
        assert_eq!(big.kind, EntryKind::Dir);
        assert_eq!(big.file_count, 2);
        assert!(big.bytes >= 400_000 && big.bytes < 500_000, "{}", big.bytes);
        // The link is listed but what it points to is not counted twice.
        let link = analysis.entries.iter().find(|e| e.name == "link").unwrap();
        assert_eq!(link.kind, EntryKind::Symlink);
        assert!(link.bytes < 4096 * 2);
        assert_eq!(analysis.file_count, 4);
        assert_eq!(analysis.dir_count, 4);
        assert!(analysis.total_bytes >= 460_000 && analysis.total_bytes < 560_000);
        assert_eq!(analysis.other_entries, 0);
        assert_eq!(
            analysis.parent.as_deref(),
            scratch.0.parent().and_then(Path::to_str)
        );

        let largest: Vec<&str> = analysis
            .largest_files
            .iter()
            .map(|f| f.path.rsplit('/').next().unwrap())
            .collect();
        assert_eq!(largest, ["a.bin", "b.bin", "top.log", "c.txt"]);
        assert_eq!(analysis.largest_files[0].size, 300_000);
        assert!(analysis.largest_files[0].deletable);
    }

    #[test]
    fn hard_links_are_counted_once() {
        let scratch = Scratch::new("links");
        let original = scratch.file("a/data.bin", 200_000);
        fs::create_dir_all(scratch.path("b")).unwrap();
        fs::hard_link(&original, scratch.path("b/copy.bin")).unwrap();
        let analysis = analyze_ok(&scratch.0);
        assert!(analysis.total_bytes < 300_000, "{}", analysis.total_bytes);
        assert_eq!(analysis.file_count, 2);
    }

    #[test]
    fn many_children_are_summarized() {
        let scratch = Scratch::new("many");
        for i in 0..(MAX_ENTRIES + 25) {
            scratch.file(&format!("f{i:04}"), 10);
        }
        let analysis = analyze_ok(&scratch.0);
        assert_eq!(analysis.entries.len(), MAX_ENTRIES);
        assert_eq!(analysis.other_entries, 25);
        assert_eq!(analysis.largest_files.len(), MAX_LARGEST_FILES);
    }

    #[test]
    fn cancelled_scan_stops() {
        let scratch = Scratch::new("cancel");
        scratch.file("a/b/c.txt", 10);
        let scan = new_scan(&scratch.0);
        scan.cancel();
        assert!(matches!(
            analyze(&scratch.0, &scan, &DeleteGuard::default()),
            Err(AnalyzeError::Cancelled)
        ));
    }

    #[test]
    fn scan_roots_are_validated() {
        let scratch = Scratch::new("roots");
        let file = scratch.file("file.txt", 1);
        assert_eq!(
            resolve_scan_root(scratch.0.to_str().unwrap()),
            Ok(scratch.0.clone())
        );
        assert!(matches!(
            resolve_scan_root("relative/path"),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            resolve_scan_root(""),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            resolve_scan_root("/var/../etc"),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            resolve_scan_root("/proc"),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            resolve_scan_root("/sys/kernel"),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            resolve_scan_root("/bad\0path"),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            resolve_scan_root(file.to_str().unwrap()),
            Err(StorageError::Invalid(_))
        ));
        assert_eq!(
            resolve_scan_root("/definitely/not/here"),
            Err(StorageError::NotFound)
        );
        // A link that leads into a kernel interface is caught after resolving it.
        symlink("/proc", scratch.path("to-proc")).unwrap();
        assert!(matches!(
            resolve_scan_root(scratch.path("to-proc").to_str().unwrap()),
            Err(StorageError::Invalid(_))
        ));
    }

    #[test]
    fn delete_removes_only_the_expected_regular_file() {
        let scratch = Scratch::new("delete");
        let guard = DeleteGuard::default();
        let file = scratch.file("data/dump.sql", 20_000);
        let (size, modified) = stat_of(&file);
        let request = file.to_str().unwrap();

        // Wrong fingerprint: the file changed since the scan.
        assert_eq!(
            delete_file(request, size + 1, modified, &guard),
            Err(StorageError::Changed)
        );
        assert_eq!(
            delete_file(request, size, modified - 5, &guard),
            Err(StorageError::Changed)
        );
        assert!(file.exists());

        let deleted = delete_file(request, size, modified, &guard).unwrap();
        assert!(deleted.bytes >= 20_000);
        assert!(!file.exists());
        assert_eq!(
            delete_file(request, size, modified, &guard),
            Err(StorageError::NotFound)
        );

        // Directories and symbolic links are not files.
        let dir = scratch.path("data");
        let (dsize, dmodified) = stat_of(&dir);
        assert!(matches!(
            delete_file(dir.to_str().unwrap(), dsize, dmodified, &guard),
            Err(StorageError::Invalid(_))
        ));
        let target = scratch.file("target.txt", 10);
        let link = scratch.path("link.txt");
        symlink(&target, &link).unwrap();
        let (tsize, tmodified) = stat_of(&target);
        assert!(matches!(
            delete_file(link.to_str().unwrap(), tsize, tmodified, &guard),
            Err(StorageError::Invalid(_))
        ));
        assert!(target.exists());

        assert!(matches!(
            delete_file("relative.txt", 0, 0, &guard),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            delete_file("/a/../b", 0, 0, &guard),
            Err(StorageError::Invalid(_))
        ));
        assert!(matches!(
            delete_file("/", 0, 0, &guard),
            Err(StorageError::Invalid(_))
        ));
    }

    #[test]
    fn system_locations_and_own_files_are_protected() {
        let scratch = Scratch::new("protect");
        let guard = DeleteGuard {
            own_paths: vec![scratch.path("mydevice-data")],
        };
        let auth = scratch.file("mydevice-data/auth.json", 100);
        let (size, modified) = stat_of(&auth);
        assert_eq!(
            delete_file(auth.to_str().unwrap(), size, modified, &guard),
            Err(StorageError::Protected)
        );
        assert!(auth.exists());

        for path in [
            "/etc/passwd",
            "/usr/bin/env",
            "/boot/vmlinuz",
            "/var/lib/dpkg/status",
            "/var/lib/postgresql/16/main/pg_wal/000000010000000000000001",
            "/var/lib/docker/overlay2/abc/diff/big.bin",
            "/bin/sh",
        ] {
            assert!(guard.is_protected(Path::new(path)), "{path}");
        }
        for path in [
            "/var/log/syslog.1",
            "/var/backups/db.sql.gz",
            "/var/libexec-data/file",
            "/home/alice/big.iso",
            "/srv/data.tar",
            "/usrdata/file",
            "/etcetera/x",
        ] {
            assert!(!guard.is_protected(Path::new(path)), "{path}");
        }

        // A link whose parent resolves into a protected directory is refused as well.
        symlink("/etc", scratch.path("to-etc")).unwrap();
        let through_link = scratch.path("to-etc/hostname");
        assert_eq!(
            delete_file(through_link.to_str().unwrap(), 0, 0, &guard),
            Err(StorageError::Protected)
        );
    }

    #[test]
    fn files_open_in_a_running_process_are_not_deleted() {
        let scratch = Scratch::new("inuse");
        let guard = DeleteGuard::default();
        let path = scratch.file("app.log", 30_000);
        let (size, modified) = stat_of(&path);
        let request = path.to_str().unwrap();

        // This test process itself keeps the file open, like a service writing its log.
        let handle = fs::File::open(&path).unwrap();
        let me = std::process::id();
        match delete_file(request, size, modified, &guard) {
            Err(StorageError::InUse(holder)) => {
                assert!(holder.contains(&format!("PID {me}")), "{holder}")
            }
            other => panic!("expected InUse, got {other:?}"),
        }
        assert!(path.exists());
        let analysis = analyze_ok(&scratch.0);
        assert!(!analysis.largest_files[0].deletable);
        assert!(analysis.largest_files[0].in_use_by.is_some());

        drop(handle);
        assert!(analyze_ok(&scratch.0).largest_files[0].deletable);
        assert!(delete_file(request, size, modified, &guard).is_ok());
        assert!(!path.exists());
    }

    #[test]
    fn swap_files_are_read_from_proc_swaps() {
        let swaps = "Filename\t\t\t\tType\t\tSize\t\tUsed\t\tPriority\n\
/swapfile                               file\t\t2097148\t\t0\t\t-2\n\
/dev/sda2                               partition\t1048572\t\t0\t\t-3\n";
        assert_eq!(parse_swap_files(swaps), vec![PathBuf::from("/swapfile")]);
        assert!(parse_swap_files("").is_empty());
    }

    #[tokio::test]
    async fn store_runs_a_scan_and_replaces_the_previous_one() {
        let scratch = Scratch::new("store");
        scratch.file("a/one.bin", 5000);
        let store = ScanStore::default();
        let guard = DeleteGuard::default();
        let first = store.start(scratch.0.to_str().unwrap(), &guard).unwrap();
        let second = store.start(scratch.0.to_str().unwrap(), &guard).unwrap();
        assert_ne!(first.id, second.id);
        assert!(
            store.get(&first.id).is_none(),
            "only the newest scan is kept"
        );

        let mut view = second.view();
        for _ in 0..200 {
            if view.status != ScanStatus::Running {
                break;
            }
            tokio::time::sleep(std::time::Duration::from_millis(10)).await;
            view = store.get(&second.id).unwrap().view();
        }
        assert_eq!(view.status, ScanStatus::Done);
        assert_eq!(view.files_scanned, 1);
        assert_eq!(view.result.unwrap().file_count, 1);
        assert!(matches!(
            store.start("/proc", &guard),
            Err(StorageError::Invalid(_))
        ));
    }
}
