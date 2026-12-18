//! System journal viewer (`journalctl`), read-only.
//!
//! The query is built from a fixed set of filters. Free text is searched literally: it is
//! escaped before it reaches journalctl's regular-expression option, and every value is passed
//! as its own argument in `--name=value` form, so nothing typed in the browser can become an
//! option or a command.

use crate::packages::{capture, first_line};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::path::Path;

const JOURNALCTL: &str = "/usr/bin/journalctl";
const DEFAULT_LIMIT: u32 = 200;
const MAX_LIMIT: u32 = 1000;
const MAX_SEARCH_CHARS: usize = 120;
const MAX_MESSAGE_CHARS: usize = 2000;

/// Time window of a query.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Default)]
pub enum Since {
    #[serde(rename = "15m")]
    Minutes15,
    #[serde(rename = "1h")]
    #[default]
    Hour1,
    #[serde(rename = "6h")]
    Hours6,
    #[serde(rename = "24h")]
    Hours24,
    #[serde(rename = "7d")]
    Days7,
    /// Since the machine was started.
    #[serde(rename = "boot")]
    Boot,
}

impl Since {
    fn args(self) -> Vec<String> {
        let relative = match self {
            Since::Minutes15 => "-15min",
            Since::Hour1 => "-1h",
            Since::Hours6 => "-6h",
            Since::Hours24 => "-24h",
            Since::Days7 => "-7d",
            Since::Boot => return vec!["--boot".to_string()],
        };
        vec![format!("--since={relative}")]
    }
}

#[derive(Debug, Clone, Deserialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LogQuery {
    /// systemd unit, for example `nginx.service`.
    pub unit: Option<String>,
    /// Highest syslog level to include: 3 shows errors and worse, 7 everything.
    pub priority: Option<u8>,
    #[serde(default)]
    pub since: Since,
    /// Text the message must contain (not case sensitive).
    pub search: Option<String>,
    pub limit: Option<u32>,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct LogEntry {
    /// Unix time in milliseconds.
    pub timestamp: i64,
    /// Syslog level, 0 (emergency) to 7 (debug).
    pub priority: u8,
    /// Program or unit that wrote the line.
    pub source: String,
    pub unit: Option<String>,
    pub pid: Option<u32>,
    pub message: String,
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct LogsResult {
    /// False on systems without the systemd journal.
    pub supported: bool,
    /// Newest first.
    pub entries: Vec<LogEntry>,
    /// True when more lines matched than `limit`.
    pub truncated: bool,
    /// True when the server account may only read its own messages.
    pub limited: bool,
    pub error: Option<String>,
}

#[derive(Debug, PartialEq, Eq)]
pub enum LogError {
    /// A filter value is not acceptable; the text names the field.
    Invalid(&'static str),
}

pub fn journal_available() -> bool {
    Path::new(JOURNALCTL).exists()
}

/// systemd unit names: letters, digits and `:_.\-@`, then a known type suffix.
pub fn is_valid_unit_name(name: &str) -> bool {
    const SUFFIXES: &[&str] = &[
        "service",
        "timer",
        "socket",
        "target",
        "mount",
        "automount",
        "path",
        "slice",
        "scope",
        "swap",
        "device",
    ];
    let Some((stem, suffix)) = name.rsplit_once('.') else {
        return false;
    };
    name.len() <= 255
        && !stem.is_empty()
        && SUFFIXES.contains(&suffix)
        && stem
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || matches!(c, ':' | '_' | '.' | '\\' | '-' | '@'))
}

/// Makes text match literally in journalctl's PCRE2 `--grep`.
fn escape_pattern(text: &str) -> String {
    let mut escaped = String::with_capacity(text.len() + 8);
    for c in text.chars() {
        if !c.is_alphanumeric() && c != ' ' && c != '_' {
            escaped.push('\\');
        }
        escaped.push(c);
    }
    escaped
}

fn build_args(query: &LogQuery) -> Result<(Vec<String>, u32), LogError> {
    let limit = query.limit.unwrap_or(DEFAULT_LIMIT).clamp(10, MAX_LIMIT);
    let mut args = vec![
        "--no-pager".to_string(),
        "--quiet".to_string(),
        "--output=json".to_string(),
        "--output-fields=MESSAGE,PRIORITY,SYSLOG_IDENTIFIER,_SYSTEMD_UNIT,_PID,_COMM".to_string(),
        "--reverse".to_string(),
        // One more than asked for tells whether older lines were cut off.
        format!("--lines={}", limit + 1),
    ];
    args.extend(query.since.args());

    if let Some(unit) = query
        .unit
        .as_deref()
        .map(str::trim)
        .filter(|u| !u.is_empty())
    {
        if !is_valid_unit_name(unit) {
            return Err(LogError::Invalid("unit"));
        }
        args.push(format!("--unit={unit}"));
    }
    if let Some(priority) = query.priority {
        if priority > 7 {
            return Err(LogError::Invalid("priority"));
        }
        args.push(format!("--priority={priority}"));
    }
    if let Some(search) = query
        .search
        .as_deref()
        .map(str::trim)
        .filter(|s| !s.is_empty())
    {
        if search.chars().count() > MAX_SEARCH_CHARS || search.chars().any(char::is_control) {
            return Err(LogError::Invalid("search"));
        }
        args.push(format!("--grep={}", escape_pattern(search)));
        args.push("--case-sensitive=false".to_string());
    }
    Ok((args, limit))
}

fn text_field(value: Option<&Value>) -> Option<String> {
    match value? {
        Value::String(text) => Some(text.clone()),
        // journald prints a field with non-UTF-8 bytes as an array of numbers.
        Value::Array(bytes) => {
            let raw: Vec<u8> = bytes
                .iter()
                .filter_map(|b| b.as_u64().and_then(|n| u8::try_from(n).ok()))
                .collect();
            Some(String::from_utf8_lossy(&raw).into_owned())
        }
        _ => None,
    }
}

fn clean_message(text: &str) -> String {
    text.chars()
        .filter(|c| !c.is_control() || *c == '\n' || *c == '\t')
        .take(MAX_MESSAGE_CHARS)
        .collect::<String>()
        .trim_end()
        .to_string()
}

/// One line of `journalctl --output=json`.
fn parse_entry(line: &str) -> Option<LogEntry> {
    let value: Value = serde_json::from_str(line).ok()?;
    let micros: i64 = value.get("__REALTIME_TIMESTAMP")?.as_str()?.parse().ok()?;
    let unit = text_field(value.get("_SYSTEMD_UNIT"));
    let source = text_field(value.get("SYSLOG_IDENTIFIER"))
        .or_else(|| text_field(value.get("_COMM")))
        .or_else(|| unit.clone())
        .unwrap_or_else(|| "-".to_string());
    Some(LogEntry {
        timestamp: micros / 1000,
        priority: text_field(value.get("PRIORITY"))
            .and_then(|p| p.parse::<u8>().ok())
            .filter(|p| *p <= 7)
            .unwrap_or(6),
        source: source.chars().take(64).collect(),
        unit,
        pid: text_field(value.get("_PID")).and_then(|p| p.parse().ok()),
        message: clean_message(&text_field(value.get("MESSAGE")).unwrap_or_default()),
    })
}

fn parse_output(stdout: &str, limit: u32) -> (Vec<LogEntry>, bool) {
    let mut entries: Vec<LogEntry> = stdout.lines().filter_map(parse_entry).collect();
    // `--grep` together with `--lines` already implies newest first; sort to be independent
    // of that.
    entries.sort_by_key(|entry| std::cmp::Reverse(entry.timestamp));
    let truncated = entries.len() > limit as usize;
    entries.truncate(limit as usize);
    (entries, truncated)
}

/// True when a system journal exists but this account may not read it. journalctl then
/// answers with the account's own messages only, and `--quiet` hides its hint about that.
fn system_journal_hidden_in(roots: &[&Path]) -> bool {
    let mut denied = false;
    for root in roots {
        let Ok(machines) = std::fs::read_dir(root) else {
            continue;
        };
        for machine in machines.flatten() {
            match std::fs::File::open(machine.path().join("system.journal")) {
                Ok(_) => return false,
                Err(error) if error.kind() == std::io::ErrorKind::PermissionDenied => denied = true,
                Err(_) => {}
            }
        }
    }
    denied
}

async fn system_journal_hidden() -> bool {
    tokio::task::spawn_blocking(|| {
        system_journal_hidden_in(&[Path::new("/var/log/journal"), Path::new("/run/log/journal")])
    })
    .await
    .unwrap_or(false)
}

pub async fn query(query: &LogQuery, is_root: bool) -> Result<LogsResult, LogError> {
    let (args, limit) = build_args(query)?;
    if !journal_available() {
        return Ok(LogsResult::default());
    }
    let output = match capture(JOURNALCTL, &args).await {
        Ok(output) => output,
        Err(error) => {
            return Ok(LogsResult {
                supported: true,
                error: Some(error),
                ..LogsResult::default()
            })
        }
    };
    let (entries, truncated) = parse_output(&output.stdout, limit);
    let no_journal = output.stderr.contains("No journal files were found");
    // With `--grep`, "nothing matched" is reported as exit status 1 without a message.
    let error = (!output.success && entries.is_empty() && !no_journal)
        .then(|| first_line(&output.stderr))
        .filter(|message| message != "unknown error");
    Ok(LogsResult {
        supported: true,
        entries,
        truncated,
        limited: !is_root && system_journal_hidden().await,
        error,
    })
}

/// The newest lines of one unit, for the service detail dialog.
pub async fn unit_tail(unit: &str, lines: u32, is_root: bool) -> Vec<LogEntry> {
    let request = LogQuery {
        unit: Some(unit.to_string()),
        since: Since::Days7,
        limit: Some(lines),
        ..LogQuery::default()
    };
    match query(&request, is_root).await {
        Ok(result) => result.entries,
        Err(_) => Vec::new(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_locked_system_journal_is_noticed() {
        use std::os::unix::fs::PermissionsExt;

        let root = std::env::temp_dir().join(format!("mydevice-journal-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        let machine = root.join("0123456789abcdef");
        std::fs::create_dir_all(&machine).unwrap();
        let missing = root.join("absent");

        // No journal at all: nothing is hidden.
        assert!(!system_journal_hidden_in(&[&missing, &root]));

        let file = machine.join("system.journal");
        std::fs::write(&file, b"x").unwrap();
        assert!(!system_journal_hidden_in(&[&root]));

        // Root opens any file, so the locked case can only be seen as another account.
        std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o000)).unwrap();
        let locked = std::fs::File::open(&file).is_err();
        assert_eq!(system_journal_hidden_in(&[&missing, &root]), locked);

        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn unit_names_are_validated() {
        for good in [
            "nginx.service",
            "getty@tty1.service",
            "apt-daily.timer",
            "systemd-fsck@dev-disk-by\\x2duuid-1234.service",
            "-.mount",
            "dbus-org.freedesktop.resolve1.service",
        ] {
            assert!(is_valid_unit_name(good), "{good}");
        }
        for bad in [
            "",
            "nginx",
            ".service",
            "nginx.exe",
            "nginx.service; reboot",
            "a b.service",
            "../etc/passwd.service",
            "nginx.service\n",
            "$(id).service",
        ] {
            assert!(!is_valid_unit_name(bad), "{bad}");
        }
        assert!(!is_valid_unit_name(&format!("{}.service", "a".repeat(260))));
    }

    #[test]
    fn search_text_is_matched_literally() {
        assert_eq!(escape_pattern("Failed password"), "Failed password");
        assert_eq!(escape_pattern("a.b*c"), "a\\.b\\*c");
        assert_eq!(escape_pattern("(x|y)[z]$"), "\\(x\\|y\\)\\[z\\]\\$");
        assert_eq!(escape_pattern("--help"), "\\-\\-help");
    }

    #[test]
    fn arguments_come_only_from_validated_filters() {
        let (args, limit) = build_args(&LogQuery::default()).unwrap();
        assert_eq!(limit, 200);
        assert!(args.contains(&"--lines=201".to_string()));
        assert!(args.contains(&"--since=-1h".to_string()));
        assert!(args.iter().all(|a| a.starts_with("--")));

        let query = LogQuery {
            unit: Some(" ssh.service ".into()),
            priority: Some(3),
            since: Since::Boot,
            search: Some("--output=cat".into()),
            limit: Some(999_999),
        };
        let (args, limit) = build_args(&query).unwrap();
        assert_eq!(limit, 1000);
        assert!(args.contains(&"--unit=ssh.service".to_string()));
        assert!(args.contains(&"--priority=3".to_string()));
        assert!(args.contains(&"--boot".to_string()));
        assert!(args.contains(&"--grep=\\-\\-output\\=cat".to_string()));
        // Still nothing that journalctl could read as a separate option.
        assert!(args.iter().all(|a| a.starts_with("--")));

        let bad_unit = LogQuery {
            unit: Some("--file=/etc/shadow".into()),
            ..LogQuery::default()
        };
        assert_eq!(
            build_args(&bad_unit).unwrap_err(),
            LogError::Invalid("unit")
        );
        let bad_priority = LogQuery {
            priority: Some(9),
            ..LogQuery::default()
        };
        assert_eq!(
            build_args(&bad_priority).unwrap_err(),
            LogError::Invalid("priority")
        );
        let bad_search = LogQuery {
            search: Some("x".repeat(500)),
            ..LogQuery::default()
        };
        assert_eq!(
            build_args(&bad_search).unwrap_err(),
            LogError::Invalid("search")
        );
        let control = LogQuery {
            search: Some("a\nb".into()),
            ..LogQuery::default()
        };
        assert_eq!(
            build_args(&control).unwrap_err(),
            LogError::Invalid("search")
        );
    }

    #[test]
    fn since_values_parse_from_the_query_string() {
        let query: LogQuery = serde_json::from_str(r#"{"since":"7d","limit":50}"#).unwrap();
        assert_eq!(query.since, Since::Days7);
        assert!(serde_json::from_str::<LogQuery>(r#"{"since":"-1h; reboot"}"#).is_err());
    }

    #[test]
    fn journal_lines_are_parsed() {
        let out = concat!(
            r#"{"__REALTIME_TIMESTAMP":"1797600000123456","PRIORITY":"3","SYSLOG_IDENTIFIER":"sshd","_SYSTEMD_UNIT":"ssh.service","_PID":"812","MESSAGE":"error: kex_exchange_identification: Connection closed"}"#,
            "\n",
            r#"{"__REALTIME_TIMESTAMP":"1797600005000000","_COMM":"cron","MESSAGE":[104,105,255],"_PID":"9"}"#,
            "\n",
            "not json\n",
            r#"{"MESSAGE":"no timestamp"}"#,
            "\n",
        );
        let (entries, truncated) = parse_output(out, 10);
        assert!(!truncated);
        assert_eq!(entries.len(), 2);
        // Newest first.
        assert_eq!(entries[0].source, "cron");
        assert_eq!(entries[0].priority, 6);
        assert_eq!(entries[0].message, "hi\u{fffd}");
        assert_eq!(entries[0].unit, None);
        assert_eq!(
            entries[1],
            LogEntry {
                timestamp: 1_797_600_000_123,
                priority: 3,
                source: "sshd".into(),
                unit: Some("ssh.service".into()),
                pid: Some(812),
                message: "error: kex_exchange_identification: Connection closed".into(),
            }
        );
    }

    #[test]
    fn extra_line_marks_the_result_as_truncated() {
        let line = |n: u64| {
            format!(
                r#"{{"__REALTIME_TIMESTAMP":"{}","MESSAGE":"m{n}"}}"#,
                1_000_000 * n
            )
        };
        let out: String = (1..=4).map(|n| line(n) + "\n").collect();
        let (entries, truncated) = parse_output(&out, 3);
        assert!(truncated);
        assert_eq!(entries.len(), 3);
        assert_eq!(entries[0].message, "m4");
    }

    #[test]
    fn control_characters_are_removed_from_messages() {
        assert_eq!(clean_message("a\u{1b}[31mred\u{7}\n"), "a[31mred");
        assert_eq!(clean_message(&"x".repeat(5000)).len(), MAX_MESSAGE_CHARS);
    }
}
