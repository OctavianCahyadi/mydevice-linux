//! Long-running system commands (package operations) run as background jobs.
//!
//! The web client starts a job, then polls its output. Only one job runs at a time because
//! apt and dpkg hold a system-wide lock anyway. Finished jobs stay in memory for a while so the
//! page can show the last result after a reload.
//!
//! A job must outlive the server: if `mydevice-server` is restarted or crashes in the middle of
//! an upgrade, dpkg has to finish its work. So the command does not write into a pipe owned by
//! the server (a closed pipe would kill it with SIGPIPE). It writes into a private file that the
//! server only reads, and it runs in its own process group, away from a Ctrl+C in the terminal
//! the server was started from. A systemd unit for the server needs `KillMode=process` for the
//! same reason: the default would stop every process of the service, the running job included.

use serde::Serialize;
use std::collections::VecDeque;
use std::fs::File;
use std::os::unix::fs::FileExt;
use std::process::Stdio;
use std::sync::{Arc, Mutex};
use std::time::Duration;
use tokio::process::Command;

/// Finished jobs kept for the "last operation" panel.
const MAX_KEPT_JOBS: usize = 10;
/// Output lines kept per job; older lines are dropped first.
const MAX_OUTPUT_LINES: usize = 4000;
const MAX_LINE_CHARS: usize = 1000;
/// A package operation that takes longer than this is assumed to hang and is stopped.
const JOB_TIMEOUT: Duration = Duration::from_secs(60 * 60);
/// How often new output is copied from the command's log into the job.
const OUTPUT_POLL: Duration = Duration::from_millis(150);
/// A line without a newline is cut here, so a command that never ends its line cannot grow
/// the buffer without limit.
const MAX_PENDING_BYTES: usize = 64 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum JobStatus {
    Running,
    Succeeded,
    Failed,
}

#[derive(Debug)]
struct JobProgress {
    status: JobStatus,
    exit_code: Option<i32>,
    finished_at: Option<i64>,
    lines: VecDeque<String>,
    /// Number of lines dropped from the front of `lines`.
    dropped: u64,
}

#[derive(Debug)]
pub struct Job {
    pub id: String,
    /// Machine-readable kind, for example `apt-upgrade`.
    pub kind: String,
    /// Command line as shown to the administrator.
    pub title: String,
    pub started_by: String,
    pub started_at: i64,
    progress: Mutex<JobProgress>,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct JobView {
    pub id: String,
    pub kind: String,
    pub title: String,
    pub status: JobStatus,
    pub exit_code: Option<i32>,
    pub started_by: String,
    pub started_at: i64,
    pub finished_at: Option<i64>,
    /// Output lines starting at the requested position.
    pub lines: Vec<String>,
    /// Pass this as `since` on the next poll to receive only new lines.
    pub next_line: u64,
    /// True when lines before `since` were already dropped from memory.
    pub truncated: bool,
}

impl Job {
    fn lock(&self) -> std::sync::MutexGuard<'_, JobProgress> {
        self.progress.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn is_running(&self) -> bool {
        self.lock().status == JobStatus::Running
    }

    /// Unix time the job ended, if it ended with exit code 0.
    fn succeeded_at(&self) -> Option<i64> {
        let progress = self.lock();
        match progress.status {
            JobStatus::Succeeded => progress.finished_at,
            _ => None,
        }
    }

    fn push_line(&self, line: String) {
        let mut progress = self.lock();
        if progress.lines.len() >= MAX_OUTPUT_LINES {
            progress.lines.pop_front();
            progress.dropped += 1;
        }
        progress.lines.push_back(line);
    }

    fn finish(&self, status: JobStatus, exit_code: Option<i32>) {
        let mut progress = self.lock();
        progress.status = status;
        progress.exit_code = exit_code;
        progress.finished_at = Some(chrono::Utc::now().timestamp());
    }

    /// Snapshot of the job with the output lines from position `since` on.
    pub fn view(&self, since: u64) -> JobView {
        let progress = self.lock();
        let truncated = since < progress.dropped;
        let skip = since.saturating_sub(progress.dropped) as usize;
        let lines: Vec<String> = progress.lines.iter().skip(skip).cloned().collect();
        JobView {
            id: self.id.clone(),
            kind: self.kind.clone(),
            title: self.title.clone(),
            status: progress.status,
            exit_code: progress.exit_code,
            started_by: self.started_by.clone(),
            started_at: self.started_at,
            finished_at: progress.finished_at,
            lines,
            next_line: progress.dropped + progress.lines.len() as u64,
            truncated,
        }
    }
}

/// What to run. Arguments are passed as a list and never go through a shell.
#[derive(Debug, Clone)]
pub struct JobSpec {
    pub kind: String,
    pub title: String,
    pub program: String,
    pub args: Vec<String>,
    /// Complete environment of the child process (the server's own environment is not inherited).
    pub env: Vec<(String, String)>,
}

#[derive(Debug)]
pub enum StartError {
    /// Another job is still running.
    Busy(Arc<Job>),
    Internal(String),
}

#[derive(Default)]
pub struct JobStore {
    jobs: Mutex<VecDeque<Arc<Job>>>,
}

impl JobStore {
    fn lock(&self) -> std::sync::MutexGuard<'_, VecDeque<Arc<Job>>> {
        self.jobs.lock().unwrap_or_else(|e| e.into_inner())
    }

    pub fn get(&self, id: &str) -> Option<Arc<Job>> {
        self.lock().iter().find(|job| job.id == id).cloned()
    }

    /// Most recent job, running or finished.
    pub fn latest(&self) -> Option<Arc<Job>> {
        self.lock().back().cloned()
    }

    pub fn running(&self) -> Option<Arc<Job>> {
        self.lock().iter().find(|job| job.is_running()).cloned()
    }

    /// When the newest successful job of this kind ended (only jobs since the server started).
    pub fn last_success(&self, kind: &str) -> Option<i64> {
        self.lock()
            .iter()
            .filter(|job| job.kind == kind)
            .filter_map(|job| job.succeeded_at())
            .max()
    }

    /// Registers the job and runs it in the background. Must be called inside the tokio runtime.
    pub fn start(&self, spec: JobSpec, started_by: &str) -> Result<Arc<Job>, StartError> {
        let job = {
            let mut jobs = self.lock();
            if let Some(active) = jobs.iter().find(|job| job.is_running()) {
                return Err(StartError::Busy(active.clone()));
            }
            let job = Arc::new(Job {
                id: new_job_id().map_err(StartError::Internal)?,
                kind: spec.kind.clone(),
                title: spec.title.clone(),
                started_by: started_by.to_string(),
                started_at: chrono::Utc::now().timestamp(),
                progress: Mutex::new(JobProgress {
                    status: JobStatus::Running,
                    exit_code: None,
                    finished_at: None,
                    lines: VecDeque::new(),
                    dropped: 0,
                }),
            });
            while jobs.len() >= MAX_KEPT_JOBS {
                jobs.pop_front();
            }
            jobs.push_back(job.clone());
            job
        };

        tokio::spawn(run_job(job.clone(), spec));
        Ok(job)
    }
}

fn new_job_id() -> Result<String, String> {
    let mut bytes = [0u8; 12];
    getrandom::fill(&mut bytes).map_err(|e| format!("random source unavailable: {e}"))?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}

/// A file for the command's output that has no name on disk: an in-memory file, or where the
/// kernel refuses that, a temporary file that is unlinked right after it is created.
fn output_file(job_id: &str) -> std::io::Result<File> {
    if let Ok(fd) = rustix::fs::memfd_create("mydevice-job", rustix::fs::MemfdFlags::CLOEXEC) {
        return Ok(File::from(fd));
    }
    use std::os::unix::fs::OpenOptionsExt;
    let path = std::env::temp_dir().join(format!(".mydevice-job-{job_id}"));
    // `create_new` refuses an existing name, so a planted symbolic link is never followed.
    let file = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create_new(true)
        .mode(0o600)
        .open(&path)?;
    std::fs::remove_file(&path)?;
    Ok(file)
}

/// Copies what the command wrote since the last call into the job, in whole lines.
struct OutputFollower {
    file: File,
    offset: u64,
    pending: Vec<u8>,
}

impl OutputFollower {
    fn new(file: File) -> Self {
        Self {
            file,
            offset: 0,
            pending: Vec::new(),
        }
    }

    fn drain(&mut self, job: &Job) {
        let mut chunk = [0u8; 16 * 1024];
        loop {
            // Positioned reads: the command's own write position is not touched.
            let read = match self.file.read_at(&mut chunk, self.offset) {
                Ok(0) | Err(_) => break,
                Ok(read) => read,
            };
            self.offset += read as u64;
            self.pending.extend_from_slice(&chunk[..read]);
            self.push_complete_lines(job);
        }
    }

    fn push_complete_lines(&mut self, job: &Job) {
        let end = match self.pending.iter().rposition(|b| *b == b'\n') {
            Some(newline) => newline + 1,
            None if self.pending.len() >= MAX_PENDING_BYTES => self.pending.len(),
            None => return,
        };
        for line in clean_output(&self.pending[..end]) {
            job.push_line(line);
        }
        self.pending.drain(..end);
    }

    /// Last read after the command ended; a final line without a newline is kept too.
    fn finish(mut self, job: &Job) {
        self.drain(job);
        for line in clean_output(&self.pending) {
            job.push_line(line);
        }
    }
}

async fn run_job(job: Arc<Job>, spec: JobSpec) {
    job.push_line(format!("$ {}", spec.title));

    let fail_to_start = |error: std::io::Error| {
        job.push_line(format!("Cannot start {}: {error}", spec.program));
        job.finish(JobStatus::Failed, None);
        tracing::warn!(job = %job.id, kind = %job.kind, %error, "job could not start");
    };

    let output = match output_file(&job.id) {
        Ok(file) => file,
        Err(error) => return fail_to_start(error),
    };
    let (stdout, stderr) = match (output.try_clone(), output.try_clone()) {
        (Ok(stdout), Ok(stderr)) => (stdout, stderr),
        (Err(error), _) | (_, Err(error)) => return fail_to_start(error),
    };

    let mut command = Command::new(&spec.program);
    command
        .args(&spec.args)
        .env_clear()
        .envs(spec.env.iter().map(|(k, v)| (k.as_str(), v.as_str())))
        .current_dir("/")
        .process_group(0)
        .stdin(Stdio::null())
        .stdout(Stdio::from(stdout))
        .stderr(Stdio::from(stderr));

    let mut child = match command.spawn() {
        Ok(child) => child,
        Err(error) => return fail_to_start(error),
    };
    // The command holds its own copies of the output file now.
    drop(command);

    let mut follower = OutputFollower::new(output);
    let waited = {
        let wait = tokio::time::timeout(JOB_TIMEOUT, child.wait());
        tokio::pin!(wait);
        loop {
            tokio::select! {
                result = &mut wait => break result,
                _ = tokio::time::sleep(OUTPUT_POLL) => follower.drain(&job),
            }
        }
    };

    let (status, exit_code) = match waited {
        Ok(Ok(exit)) => {
            let status = if exit.success() {
                JobStatus::Succeeded
            } else {
                JobStatus::Failed
            };
            (status, exit.code())
        }
        Ok(Err(error)) => {
            follower.drain(&job);
            job.push_line(format!("Waiting for the command failed: {error}"));
            (JobStatus::Failed, None)
        }
        Err(_) => {
            let _ = child.start_kill();
            let _ = child.wait().await;
            follower.drain(&job);
            job.push_line("Stopped: the command ran longer than 60 minutes.".to_string());
            (JobStatus::Failed, None)
        }
    };

    follower.finish(&job);
    job.finish(status, exit_code);
    tracing::info!(
        job = %job.id,
        kind = %job.kind,
        user = %job.started_by,
        ?status,
        ?exit_code,
        "job finished"
    );
}

/// Turns raw command output into display lines. A progress display that redraws one line with
/// carriage returns (`10%\r20%\r...done\n`) is reduced to its final state; control characters
/// are removed and very long lines are cut.
fn clean_output(raw: &[u8]) -> Vec<String> {
    String::from_utf8_lossy(raw)
        .split('\n')
        .filter_map(|line| {
            line.split('\r')
                .map(|part| {
                    part.chars()
                        .filter(|c| !c.is_control() || *c == '\t')
                        .take(MAX_LINE_CHARS)
                        .collect::<String>()
                })
                .rfind(|part| !part.trim().is_empty())
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn spec(program: &str, args: &[&str]) -> JobSpec {
        JobSpec {
            kind: "test".into(),
            title: format!("{program} {}", args.join(" ")),
            program: program.into(),
            args: args.iter().map(|a| a.to_string()).collect(),
            env: vec![("PATH".into(), "/usr/bin:/bin".into())],
        }
    }

    async fn wait_finished(job: &Job) -> JobView {
        for _ in 0..200 {
            if !job.is_running() {
                return job.view(0);
            }
            tokio::time::sleep(Duration::from_millis(25)).await;
        }
        panic!("job did not finish in time");
    }

    #[test]
    fn output_is_split_and_sanitized() {
        // Redraws of one progress line collapse to the last state.
        assert_eq!(clean_output(b"10%\r50%\r100%\n"), vec!["100%"]);
        assert_eq!(
            clean_output(b"(Reading database ... \r(Reading database ... 50%\r(Reading database ... 100 files.)\n"),
            vec!["(Reading database ... 100 files.)"]
        );
        assert_eq!(clean_output(b"one\r\ntwo\n"), vec!["one", "two"]);
        assert_eq!(clean_output(b"a\x1b[31mb\x07\n"), vec!["a[31mb"]);
        assert!(clean_output(b"\n").is_empty());
        let long = vec![b'x'; MAX_LINE_CHARS * 2];
        assert_eq!(clean_output(&long)[0].len(), MAX_LINE_CHARS);
    }

    #[tokio::test]
    async fn job_collects_output_and_exit_code() {
        let store = JobStore::default();
        let job = store
            .start(
                spec("/bin/sh", &["-c", "echo one; echo two >&2; exit 3"]),
                "tester",
            )
            .unwrap();
        let view = wait_finished(&job).await;
        assert_eq!(view.status, JobStatus::Failed);
        assert_eq!(view.exit_code, Some(3));
        assert!(view.lines[0].starts_with("$ /bin/sh"));
        assert!(view.lines.contains(&"one".to_string()));
        assert!(view.lines.contains(&"two".to_string()));
        assert_eq!(view.next_line, view.lines.len() as u64);
        assert_eq!(view.started_by, "tester");

        // Polling from the end returns nothing new.
        assert!(job.view(view.next_line).lines.is_empty());
        assert_eq!(job.view(1).lines.len(), view.lines.len() - 1);
        assert_eq!(store.latest().unwrap().id, job.id);
        assert!(store.get(&job.id).is_some());
        assert!(store.get("missing").is_none());
    }

    #[tokio::test]
    async fn only_one_job_runs_at_a_time() {
        let store = JobStore::default();
        let first = store.start(spec("/bin/sleep", &["0.4"]), "a").unwrap();
        match store.start(spec("/bin/true", &[]), "b") {
            Err(StartError::Busy(active)) => assert_eq!(active.id, first.id),
            other => panic!("expected Busy, got {other:?}"),
        }
        assert_eq!(store.running().unwrap().id, first.id);
        let view = wait_finished(&first).await;
        assert_eq!(view.status, JobStatus::Succeeded);
        assert!(store.running().is_none());
        assert!(store.start(spec("/bin/true", &[]), "b").is_ok());
    }

    #[tokio::test]
    async fn last_success_ignores_failed_jobs_and_other_kinds() {
        let store = JobStore::default();
        assert_eq!(store.last_success("test"), None);
        let failed = store.start(spec("/bin/false", &[]), "a").unwrap();
        wait_finished(&failed).await;
        assert_eq!(store.last_success("test"), None);
        let good = store.start(spec("/bin/true", &[]), "a").unwrap();
        let view = wait_finished(&good).await;
        assert_eq!(store.last_success("test"), view.finished_at);
        assert!(view.finished_at.is_some());
        assert_eq!(store.last_success("other"), None);
    }

    #[tokio::test]
    async fn output_without_final_newline_and_long_lines_are_kept() {
        let store = JobStore::default();
        let job = store
            .start(
                spec(
                    "/bin/sh",
                    &[
                        "-c",
                        "printf 'first\\nlast without newline'; printf 'err' >&2",
                    ],
                ),
                "tester",
            )
            .unwrap();
        let view = wait_finished(&job).await;
        assert_eq!(view.status, JobStatus::Succeeded);
        assert!(view.lines.contains(&"first".to_string()));
        assert!(view
            .lines
            .iter()
            .any(|l| l.starts_with("last without newline")));

        // A line far longer than the buffer limit arrives in pieces instead of being held back.
        let long = store
            .start(
                spec(
                    "/bin/sh",
                    &["-c", "head -c 200000 /dev/zero | tr '\\0' 'x'"],
                ),
                "tester",
            )
            .unwrap();
        let view = wait_finished(&long).await;
        assert_eq!(view.status, JobStatus::Succeeded);
        let total: usize = view.lines.iter().skip(1).map(String::len).sum();
        assert!(total >= MAX_LINE_CHARS && view.lines.len() >= 3, "{total}");
    }

    #[tokio::test]
    async fn job_runs_in_its_own_process_group() {
        // /proc/<pid>/stat: "pid (comm) state ppid pgrp ...". The shell is the group leader.
        let store = JobStore::default();
        let job = store
            .start(
                spec(
                    "/bin/sh",
                    &["-c", "read -r pid comm state ppid pgrp rest < /proc/$$/stat; echo \"$pid $pgrp\""],
                ),
                "tester",
            )
            .unwrap();
        let view = wait_finished(&job).await;
        let line = view.lines.last().unwrap();
        let (pid, pgrp) = line.split_once(' ').unwrap();
        assert_eq!(pid, pgrp, "{line}");
        assert_ne!(pgrp, std::process::id().to_string());
    }

    #[tokio::test]
    async fn missing_program_fails_cleanly() {
        let store = JobStore::default();
        let job = store
            .start(spec("/nonexistent/program", &[]), "tester")
            .unwrap();
        let view = wait_finished(&job).await;
        assert_eq!(view.status, JobStatus::Failed);
        assert_eq!(view.exit_code, None);
        assert!(view.lines.iter().any(|l| l.starts_with("Cannot start")));
    }

    #[tokio::test]
    async fn environment_is_not_inherited() {
        // HOME is set for the test runner but is not part of the job's environment.
        let store = JobStore::default();
        let job = store
            .start(
                spec("/bin/sh", &["-c", "echo \"home=[${HOME}]\""]),
                "tester",
            )
            .unwrap();
        let view = wait_finished(&job).await;
        assert!(view.lines.contains(&"home=[]".to_string()));
    }

    #[test]
    fn old_lines_are_dropped_but_positions_stay_stable() {
        let job = Job {
            id: "x".into(),
            kind: "test".into(),
            title: "t".into(),
            started_by: "u".into(),
            started_at: 0,
            progress: Mutex::new(JobProgress {
                status: JobStatus::Running,
                exit_code: None,
                finished_at: None,
                lines: VecDeque::new(),
                dropped: 0,
            }),
        };
        for i in 0..(MAX_OUTPUT_LINES + 10) {
            job.push_line(format!("line {i}"));
        }
        let view = job.view(0);
        assert!(view.truncated);
        assert_eq!(view.lines.len(), MAX_OUTPUT_LINES);
        assert_eq!(view.lines[0], "line 10");
        assert_eq!(view.next_line, (MAX_OUTPUT_LINES + 10) as u64);
        let tail = job.view(view.next_line - 2);
        assert!(!tail.truncated);
        assert_eq!(tail.lines.len(), 2);
    }
}
