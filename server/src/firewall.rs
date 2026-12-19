//! The ufw firewall: status, rules, and what each listening port looks like from outside.
//!
//! Every change runs `ufw` with an argument list built from validated values. Three rules keep
//! the administrator from locking themselves out:
//!
//! * a deny or reject rule is refused when it covers an SSH port, the port this web UI is
//!   reached on, or a source range that contains the administrator's own address;
//! * a rule is not deleted when SSH (or the web UI port) would be blocked without it;
//! * after the firewall is switched on the real rule set is checked, and the firewall is
//!   switched off again at once if SSH or the web UI port ended up blocked.

use crate::models::ListeningPort;
use crate::packages::{capture, first_line, strings};
use serde::{Deserialize, Serialize};
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};
use std::path::Path;
use std::sync::Arc;
use std::time::{Duration, Instant};

const UFW: &str = "/usr/sbin/ufw";
/// World-readable; tells a non-root server whether the firewall is switched on.
const UFW_CONF: &str = "/etc/ufw/ufw.conf";
/// The ports page polls every few seconds; `ufw status` starts a Python program each time.
const CACHE_TTL: Duration = Duration::from_secs(10);
const MAX_COMMENT_CHARS: usize = 60;
const MAX_ALLOW_ON_ENABLE: usize = 30;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum RuleAction {
    Allow,
    Deny,
    Reject,
    Limit,
}

impl RuleAction {
    fn verb(self) -> &'static str {
        match self {
            RuleAction::Allow => "allow",
            RuleAction::Deny => "deny",
            RuleAction::Reject => "reject",
            RuleAction::Limit => "limit",
        }
    }

    fn lets_traffic_in(self) -> bool {
        matches!(self, RuleAction::Allow | RuleAction::Limit)
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum Direction {
    In,
    Out,
    Fwd,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum Protocol {
    Tcp,
    Udp,
}

impl Protocol {
    fn name(self) -> &'static str {
        match self {
            Protocol::Tcp => "tcp",
            Protocol::Udp => "udp",
        }
    }

    fn parse(text: &str) -> Option<Self> {
        match text {
            "tcp" => Some(Protocol::Tcp),
            "udp" => Some(Protocol::Udp),
            _ => None,
        }
    }
}

/// Inclusive port ranges; a single port is a range of one.
type PortRanges = Vec<(u16, u16)>;

/// The ports a rule applies to.
#[derive(Debug, Clone, PartialEq, Eq)]
enum PortMatch {
    Any,
    Ranges(PortRanges),
    /// An application profile whose ports are not known.
    Unknown,
}

#[derive(Debug, Clone, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub struct FirewallRule {
    /// The number `ufw delete` takes. It changes whenever a rule is added or removed.
    pub index: u32,
    pub to: String,
    pub action: RuleAction,
    pub direction: Direction,
    pub from: String,
    pub comment: String,
    pub v6: bool,
    /// The row as ufw printed it; sent back on delete so a changed rule list is noticed.
    pub signature: String,
    #[serde(skip)]
    ports: PortMatch,
    #[serde(skip)]
    protocol: Option<Protocol>,
    #[serde(skip)]
    from_anywhere: bool,
    #[serde(skip)]
    to_any_address: bool,
    #[serde(skip)]
    interface: Option<String>,
}

impl FirewallRule {
    fn covers(&self, port: u16, protocol: Protocol) -> bool {
        if self.protocol.is_some_and(|p| p != protocol) {
            return false;
        }
        match &self.ports {
            PortMatch::Any => true,
            PortMatch::Ranges(ranges) => ranges.iter().any(|(lo, hi)| (*lo..=*hi).contains(&port)),
            PortMatch::Unknown => false,
        }
    }
}

#[derive(Debug, Clone, Serialize, Default)]
#[serde(rename_all = "camelCase")]
pub struct FirewallStatus {
    pub installed: bool,
    /// False when the rules cannot be read (the server does not run as root).
    pub readable: bool,
    pub can_manage: bool,
    /// `null` when not even the on/off state could be read.
    pub active: Option<bool>,
    /// `allow`, `deny` or `reject`.
    pub default_incoming: String,
    pub default_outgoing: String,
    pub default_routed: String,
    pub logging: String,
    pub rules: Vec<FirewallRule>,
    pub error: Option<String>,
}

/// How a listening port looks from other machines.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Exposure {
    Open,
    /// Open, with a connection rate limit.
    Limited,
    /// Open for some source addresses only.
    Restricted,
    Blocked,
}

impl Exposure {
    fn id(self) -> &'static str {
        match self {
            Exposure::Open => "open",
            Exposure::Limited => "limited",
            Exposure::Restricted => "restricted",
            Exposure::Blocked => "blocked",
        }
    }
}

/// Why a change was refused.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lockout {
    Ssh(u16),
    WebUi(u16),
    OwnAddress(IpAddr),
}

#[derive(Debug)]
pub enum FirewallError {
    NotInstalled,
    NotRoot,
    Invalid(&'static str),
    /// The change would cut off SSH or this web UI.
    Lockout(Lockout),
    /// Enabling blocked SSH or the web UI; the firewall was switched off again.
    RolledBack(Lockout),
    /// The rule list changed since the page loaded it.
    Changed,
    Failed(String),
    Tool(String),
}

/// What must stay reachable, from the point of view of the request being handled.
#[derive(Debug, Clone, Default)]
pub struct Guard {
    pub ssh_ports: Vec<u16>,
    /// The port the browser reaches the web UI on: the server port for a direct connection,
    /// the port of a reverse proxy on this machine otherwise. `None` through an SSH tunnel.
    pub web_ui_port: Option<u16>,
    /// The browser's address and the peers of open SSH sessions.
    pub own_addresses: Vec<IpAddr>,
}

impl Guard {
    fn needs_v6(&self) -> bool {
        self.own_addresses.iter().any(|ip| canonical(*ip).is_ipv6())
    }
}

fn canonical(ip: IpAddr) -> IpAddr {
    match ip {
        IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(ip),
        v4 => v4,
    }
}

// ---------------------------------------------------------------------------------------------
// Addresses
// ---------------------------------------------------------------------------------------------

/// A single address or a CIDR range.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Network {
    address: IpAddr,
    prefix: u8,
}

impl Network {
    pub fn parse(text: &str) -> Option<Self> {
        let (address, prefix) = match text.split_once('/') {
            Some((address, prefix)) => {
                // "08", "+8" and the like are not prefix lengths.
                if prefix.is_empty()
                    || prefix.len() > 3
                    || !prefix.bytes().all(|b| b.is_ascii_digit())
                {
                    return None;
                }
                (address, Some(prefix.parse::<u8>().ok()?))
            }
            None => (text, None),
        };
        let address: IpAddr = address.parse().ok()?;
        let max = if address.is_ipv4() { 32 } else { 128 };
        let prefix = prefix.unwrap_or(max);
        if prefix > max {
            return None;
        }
        // Clear the host bits: "10.1.2.3/8" means "10.0.0.0/8".
        let address = match address {
            IpAddr::V4(v4) => {
                let mask = u32::MAX.checked_shl(32 - u32::from(prefix)).unwrap_or(0);
                IpAddr::V4(Ipv4Addr::from(u32::from(v4) & mask))
            }
            IpAddr::V6(v6) => {
                let mask = u128::MAX.checked_shl(128 - u32::from(prefix)).unwrap_or(0);
                IpAddr::V6(Ipv6Addr::from(u128::from(v6) & mask))
            }
        };
        Some(Self { address, prefix })
    }

    pub fn contains(&self, ip: IpAddr) -> bool {
        match (self.address, canonical(ip)) {
            (IpAddr::V4(net), IpAddr::V4(ip)) => {
                let mask = u32::MAX
                    .checked_shl(32 - u32::from(self.prefix))
                    .unwrap_or(0);
                u32::from(ip) & mask == u32::from(net)
            }
            (IpAddr::V6(net), IpAddr::V6(ip)) => {
                let mask = u128::MAX
                    .checked_shl(128 - u32::from(self.prefix))
                    .unwrap_or(0);
                u128::from(ip) & mask == u128::from(net)
            }
            _ => false,
        }
    }

    fn is_host(&self) -> bool {
        self.prefix == if self.address.is_ipv4() { 32 } else { 128 }
    }

    /// The form handed to ufw.
    fn to_arg(self) -> String {
        if self.is_host() {
            self.address.to_string()
        } else {
            format!("{}/{}", self.address, self.prefix)
        }
    }
}

// ---------------------------------------------------------------------------------------------
// Reading `ufw status`
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, PartialEq, Eq)]
struct Row {
    to: String,
    action: RuleAction,
    direction: Direction,
    from: String,
    comment: String,
}

/// One rule line: `80,443/tcp   ALLOW IN   Anywhere   # web server`.
fn parse_row(line: &str) -> Option<Row> {
    let (body, comment) = match line.split_once(" # ") {
        Some((body, comment)) => (body, comment.trim()),
        None => (line, ""),
    };
    let tokens: Vec<&str> = body.split_whitespace().collect();
    let action_at = tokens
        .iter()
        .position(|t| matches!(*t, "ALLOW" | "DENY" | "REJECT" | "LIMIT"))?;
    if action_at == 0 {
        return None;
    }
    let action = match tokens[action_at] {
        "ALLOW" => RuleAction::Allow,
        "DENY" => RuleAction::Deny,
        "REJECT" => RuleAction::Reject,
        _ => RuleAction::Limit,
    };
    let (direction, from_at) = match tokens.get(action_at + 1).copied() {
        Some("IN") => (Direction::In, action_at + 2),
        Some("OUT") => (Direction::Out, action_at + 2),
        Some("FWD") => (Direction::Fwd, action_at + 2),
        // Plain `ufw status` leaves the direction of incoming rules out.
        _ => (Direction::In, action_at + 1),
    };
    let mut from = tokens.get(from_at..)?.join(" ");
    // Attributes after the source: "(log)", "(log-all)", "(out)", "(log, out)".
    while let Some(open) = from.rfind(" (") {
        let inner = from[open + 2..].strip_suffix(')');
        let is_attribute = inner.is_some_and(|inner| {
            inner
                .split(", ")
                .all(|a| matches!(a, "log" | "log-all" | "out"))
        });
        if !is_attribute {
            break;
        }
        from.truncate(open);
    }
    if from.is_empty() {
        return None;
    }
    Some(Row {
        to: tokens[..action_at].join(" "),
        action,
        direction,
        from,
        comment: comment.to_string(),
    })
}

/// `22`, `6000:6007/udp`, `80,443/tcp`.
fn parse_port_spec(text: &str) -> Option<(PortRanges, Option<Protocol>)> {
    let (ports, protocol) = match text.split_once('/') {
        Some((ports, protocol)) => (ports, Some(Protocol::parse(protocol)?)),
        None => (text, None),
    };
    let mut ranges = Vec::new();
    for part in ports.split(',') {
        let (lo, hi) = part.split_once(':').unwrap_or((part, part));
        let lo = parse_port(lo)?;
        let hi = parse_port(hi)?;
        if lo > hi {
            return None;
        }
        ranges.push((lo, hi));
    }
    Some((ranges, protocol))
}

fn parse_port(text: &str) -> Option<u16> {
    if text.is_empty() || text.len() > 5 || !text.bytes().all(|b| b.is_ascii_digit()) {
        return None;
    }
    text.parse::<u16>().ok().filter(|port| *port != 0)
}

/// An address column entry: `10.0.0.5`, `10.0.0.0/8`, `10.0.0.5/tcp`, `2001:db8::/32`.
fn parse_address(text: &str) -> Option<(Network, Option<Protocol>)> {
    if let Some(network) = Network::parse(text) {
        return Some((network, None));
    }
    let (address, protocol) = text.rsplit_once('/')?;
    Some((Network::parse(address)?, Some(Protocol::parse(protocol)?)))
}

struct Target {
    ports: PortMatch,
    protocol: Option<Protocol>,
    any_address: bool,
    interface: Option<String>,
    v6: bool,
}

/// The "To" column: `22/tcp`, `Anywhere`, `9000 on lo`, `22/tcp (OpenSSH)`, `10.0.0.5 22/tcp`.
fn parse_target(to: &str) -> Target {
    let mut v6 = to.contains("(v6)");
    let (text, interface) = match to.rsplit_once(" on ") {
        Some((text, interface)) => (text, Some(interface.trim().to_string())),
        None => (to, None),
    };
    // Drop "(v6)" and the application name in brackets.
    let text = text.split(" (").next().unwrap_or_default().trim();
    let tokens: Vec<&str> = text.split_whitespace().collect();
    let mut target = Target {
        ports: PortMatch::Unknown,
        protocol: None,
        any_address: true,
        interface,
        v6: false,
    };
    match tokens.as_slice() {
        [single] => {
            if let Some(rest) = single.strip_prefix("Anywhere") {
                target.ports = PortMatch::Any;
                target.protocol = rest.strip_prefix('/').and_then(Protocol::parse);
            } else if let Some((ranges, protocol)) = parse_port_spec(single) {
                target.ports = PortMatch::Ranges(ranges);
                target.protocol = protocol;
            } else if let Some((network, protocol)) = parse_address(single) {
                target.ports = PortMatch::Any;
                target.protocol = protocol;
                target.any_address = false;
                v6 |= network.address.is_ipv6();
            }
        }
        [address, spec] => {
            if let Some((network, _)) = parse_address(address) {
                target.any_address = false;
                v6 |= network.address.is_ipv6();
                if let Some((ranges, protocol)) = parse_port_spec(spec) {
                    target.ports = PortMatch::Ranges(ranges);
                    target.protocol = protocol;
                }
            }
        }
        _ => {}
    }
    target.v6 = v6;
    target
}

fn build_rule(index: u32, row: Row, signature: String, structure_from: &str) -> FirewallRule {
    let target = parse_target(structure_from);
    let from_first = row.from.split_whitespace().next().unwrap_or_default();
    let from_anywhere = row.from == "Anywhere" || row.from == "Anywhere (v6)";
    let from_v6 = row.from.contains("(v6)")
        || parse_address(from_first).is_some_and(|(network, _)| network.address.is_ipv6());
    FirewallRule {
        index,
        to: row.to,
        action: row.action,
        direction: row.direction,
        from: row.from,
        comment: row.comment,
        v6: target.v6 || from_v6,
        signature,
        ports: target.ports,
        protocol: target.protocol,
        from_anywhere,
        to_any_address: target.any_address,
        interface: target.interface,
    }
}

#[derive(Debug, Default, PartialEq, Eq)]
struct VerboseStatus {
    active: Option<bool>,
    logging: String,
    default_incoming: String,
    default_outgoing: String,
    default_routed: String,
    rows: Vec<Row>,
}

/// `ufw status verbose`: state, defaults, and rules with application ports spelled out.
fn parse_verbose(stdout: &str) -> VerboseStatus {
    let mut status = VerboseStatus::default();
    let mut in_rules = false;
    for line in stdout.lines() {
        let line = line.trim();
        if let Some(state) = line.strip_prefix("Status:") {
            status.active = match state.trim() {
                "active" => Some(true),
                "inactive" => Some(false),
                _ => None,
            };
        } else if let Some(logging) = line.strip_prefix("Logging:") {
            status.logging = logging.trim().to_string();
        } else if let Some(defaults) = line.strip_prefix("Default:") {
            for part in defaults.split(',') {
                // "deny (incoming)"
                let mut words = part.split_whitespace();
                let (Some(policy), Some(chain)) = (words.next(), words.next()) else {
                    continue;
                };
                let slot = match chain {
                    "(incoming)" => &mut status.default_incoming,
                    "(outgoing)" => &mut status.default_outgoing,
                    "(routed)" => &mut status.default_routed,
                    _ => continue,
                };
                *slot = policy.to_string();
            }
        } else if line.starts_with("--") {
            in_rules = true;
        } else if in_rules && !line.is_empty() {
            if let Some(row) = parse_row(line) {
                status.rows.push(row);
            }
        }
    }
    status
}

/// `ufw status numbered`: `[ 3] 5432/tcp   ALLOW IN   10.0.0.0/8`.
fn parse_numbered(stdout: &str) -> Vec<(u32, Row, String)> {
    stdout
        .lines()
        .filter_map(|line| {
            let rest = line.trim().strip_prefix('[')?;
            let (number, row) = rest.split_once(']')?;
            let index = number.trim().parse::<u32>().ok()?;
            let signature = row.split_whitespace().collect::<Vec<_>>().join(" ");
            Some((index, parse_row(row)?, signature))
        })
        .collect()
}

fn combine(verbose: VerboseStatus, numbered: Vec<(u32, Row, String)>) -> Vec<FirewallRule> {
    // Both commands list the rules in the same order. The verbose one names the ports behind
    // an application profile, the numbered one has the number `ufw delete` needs.
    let aligned = verbose.rows.len() == numbered.len()
        && verbose.rows.iter().zip(&numbered).all(|(v, (_, n, _))| {
            v.action == n.action && v.direction == n.direction && v.from == n.from
        });
    if aligned {
        verbose
            .rows
            .into_iter()
            .zip(numbered)
            .map(|(detail, (index, _, signature))| {
                let structure = detail.to.clone();
                build_rule(index, detail, signature, &structure)
            })
            .collect()
    } else {
        numbered
            .into_iter()
            .map(|(index, row, signature)| {
                let structure = row.to.clone();
                build_rule(index, row, signature, &structure)
            })
            .collect()
    }
}

fn enabled_in_config(text: &str) -> Option<bool> {
    text.lines()
        .filter_map(|line| line.trim().strip_prefix("ENABLED="))
        .next_back()
        .map(|value| value.trim().trim_matches('"').eq_ignore_ascii_case("yes"))
}

pub fn is_installed() -> bool {
    Path::new(UFW).exists()
}

async fn numbered_rows() -> Result<Vec<(u32, Row, String)>, FirewallError> {
    let output = capture(UFW, &strings(&["status", "numbered"]))
        .await
        .map_err(FirewallError::Tool)?;
    if !output.success {
        return Err(FirewallError::Tool(first_line(&format!(
            "{}\n{}",
            output.stderr, output.stdout
        ))));
    }
    Ok(parse_numbered(&output.stdout))
}

/// Reads the firewall state. Never fails: problems end up in `error`.
pub async fn read_status(is_root: bool) -> FirewallStatus {
    if !is_installed() {
        return FirewallStatus::default();
    }
    let mut status = FirewallStatus {
        installed: true,
        can_manage: is_root,
        ..FirewallStatus::default()
    };
    if !is_root {
        // ufw itself refuses to run without root; the on/off switch is in a readable file.
        status.active = std::fs::read_to_string(UFW_CONF)
            .ok()
            .and_then(|text| enabled_in_config(&text));
        return status;
    }
    let verbose = match capture(UFW, &strings(&["status", "verbose"])).await {
        Ok(output) if output.success => parse_verbose(&output.stdout),
        Ok(output) => {
            status.error = Some(first_line(&format!("{}\n{}", output.stderr, output.stdout)));
            return status;
        }
        Err(message) => {
            status.error = Some(message);
            return status;
        }
    };
    status.readable = verbose.active.is_some();
    status.active = verbose.active;
    status.logging = verbose.logging.clone();
    status.default_incoming = verbose.default_incoming.clone();
    status.default_outgoing = verbose.default_outgoing.clone();
    status.default_routed = verbose.default_routed.clone();
    if verbose.active == Some(true) {
        match numbered_rows().await {
            Ok(numbered) => status.rules = combine(verbose, numbered),
            Err(FirewallError::Tool(message)) => status.error = Some(message),
            Err(_) => {}
        }
    }
    status
}

/// Short-lived copy of the firewall state, shared by the pages that show it.
#[derive(Default)]
pub struct FirewallCache {
    current: tokio::sync::Mutex<Option<(Instant, Arc<FirewallStatus>)>>,
    /// Held while a change runs, so two changes cannot interleave.
    changes: tokio::sync::Mutex<()>,
}

impl FirewallCache {
    pub async fn get(&self, is_root: bool) -> Arc<FirewallStatus> {
        let mut current = self.current.lock().await;
        if let Some((read_at, status)) = current.as_ref() {
            if read_at.elapsed() < CACHE_TTL {
                return status.clone();
            }
        }
        let status = Arc::new(read_status(is_root).await);
        *current = Some((Instant::now(), status.clone()));
        status
    }

    pub async fn fresh(&self, is_root: bool) -> Arc<FirewallStatus> {
        self.invalidate().await;
        self.get(is_root).await
    }

    pub async fn invalidate(&self) {
        *self.current.lock().await = None;
    }
}

// ---------------------------------------------------------------------------------------------
// Exposure
// ---------------------------------------------------------------------------------------------

fn exposure_of(
    rules: &[FirewallRule],
    default_incoming: &str,
    port: u16,
    protocol: Protocol,
    v6: bool,
) -> Exposure {
    // ufw takes the first rule that matches a packet. A rule for one source or one interface
    // only settles the answer for that source, so the search goes on for everybody else.
    let mut partly_allowed = false;
    for rule in rules {
        if rule.direction != Direction::In || rule.v6 != v6 || !rule.covers(port, protocol) {
            continue;
        }
        if rule.interface.as_deref() == Some("lo") {
            continue;
        }
        let everyone = rule.from_anywhere && rule.to_any_address && rule.interface.is_none();
        match (rule.action, everyone) {
            (RuleAction::Allow, true) => return Exposure::Open,
            (RuleAction::Limit, true) => return Exposure::Limited,
            (RuleAction::Deny | RuleAction::Reject, true) => {
                return if partly_allowed {
                    Exposure::Restricted
                } else {
                    Exposure::Blocked
                };
            }
            (RuleAction::Allow | RuleAction::Limit, false) => partly_allowed = true,
            (RuleAction::Deny | RuleAction::Reject, false) => {}
        }
    }
    if default_incoming == "allow" {
        Exposure::Open
    } else if partly_allowed {
        Exposure::Restricted
    } else {
        Exposure::Blocked
    }
}

/// The firewall's view of one listening port: `open`, `limited`, `restricted`, `blocked`,
/// `inactive` (firewall off), `bypass` (published by Docker, which ufw does not filter),
/// or `None` when the port is local-only or the firewall state is unknown.
pub fn listener_state(status: &FirewallStatus, port: &ListeningPort) -> Option<&'static str> {
    if !port.is_exposed || !status.installed {
        return None;
    }
    match status.active {
        Some(false) => return Some("inactive"),
        None => return None,
        Some(true) => {}
    }
    if !status.readable {
        return None;
    }
    // Docker publishes ports with its own NAT rules, which packets reach before ufw's.
    if port.process_name == "docker-proxy" {
        return Some("bypass");
    }
    let protocol = if port.protocol.eq_ignore_ascii_case("udp") {
        Protocol::Udp
    } else {
        Protocol::Tcp
    };
    // A socket on "::" serves IPv4 too; ufw mirrors its rules for both families.
    let v6 = port.local_address.starts_with('[') && port.local_address != "[::]";
    Some(
        exposure_of(
            &status.rules,
            &status.default_incoming,
            port.local_port,
            protocol,
            v6,
        )
        .id(),
    )
}

/// The first thing the rule set would cut off, if any.
fn blocked_access(
    rules: &[FirewallRule],
    default_incoming: &str,
    guard: &Guard,
) -> Option<Lockout> {
    let families: &[bool] = if guard.needs_v6() {
        &[false, true]
    } else {
        &[false]
    };
    for &v6 in families {
        let blocked = |port: u16| {
            exposure_of(rules, default_incoming, port, Protocol::Tcp, v6) == Exposure::Blocked
        };
        if let Some(port) = guard.ssh_ports.iter().copied().find(|p| blocked(*p)) {
            return Some(Lockout::Ssh(port));
        }
        if let Some(port) = guard.web_ui_port.filter(|p| blocked(*p)) {
            return Some(Lockout::WebUi(port));
        }
    }
    None
}

// ---------------------------------------------------------------------------------------------
// Changes
// ---------------------------------------------------------------------------------------------

#[derive(Debug, Clone, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct RuleRequest {
    pub action: RuleAction,
    /// One port or a range `first:last`. May be left out when `from` is given.
    #[serde(default)]
    pub port: Option<String>,
    /// `tcp`, `udp` or `any`.
    #[serde(default)]
    pub protocol: Option<String>,
    /// Source address or CIDR range; empty for "anywhere".
    #[serde(default)]
    pub from: Option<String>,
    #[serde(default)]
    pub comment: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
struct ValidRule {
    action: RuleAction,
    port: Option<(u16, u16)>,
    protocol: Option<Protocol>,
    from: Option<Network>,
    comment: Option<String>,
}

fn non_empty(value: &Option<String>) -> Option<&str> {
    value.as_deref().map(str::trim).filter(|v| !v.is_empty())
}

fn validate_rule(request: &RuleRequest) -> Result<ValidRule, FirewallError> {
    let port = match non_empty(&request.port) {
        Some(text) => {
            let (lo, hi) = text.split_once(':').unwrap_or((text, text));
            let lo = parse_port(lo).ok_or(FirewallError::Invalid("port"))?;
            let hi = parse_port(hi).ok_or(FirewallError::Invalid("port"))?;
            if lo > hi {
                return Err(FirewallError::Invalid("port"));
            }
            Some((lo, hi))
        }
        None => None,
    };
    let protocol = match non_empty(&request.protocol) {
        None | Some("any") => None,
        Some(text) => Some(Protocol::parse(text).ok_or(FirewallError::Invalid("protocol"))?),
    };
    let from = match non_empty(&request.from) {
        Some(text) => Some(Network::parse(text).ok_or(FirewallError::Invalid("from"))?),
        None => None,
    };
    if port.is_none() && from.is_none() {
        return Err(FirewallError::Invalid("port"));
    }
    // ufw wants a protocol for a port range, and none for a rule without a port.
    if port.is_some_and(|(lo, hi)| lo != hi) && protocol.is_none() {
        return Err(FirewallError::Invalid("range-protocol"));
    }
    if port.is_none() && protocol.is_some() {
        return Err(FirewallError::Invalid("protocol"));
    }
    let comment = match non_empty(&request.comment) {
        Some(text) => {
            let allowed = |c: char| c.is_ascii_alphanumeric() || " -_.,:/@+()".contains(c);
            if text.chars().count() > MAX_COMMENT_CHARS || !text.chars().all(allowed) {
                return Err(FirewallError::Invalid("comment"));
            }
            Some(text.to_string())
        }
        None => None,
    };
    Ok(ValidRule {
        action: request.action,
        port,
        protocol,
        from,
        comment,
    })
}

fn port_arg(port: (u16, u16)) -> String {
    if port.0 == port.1 {
        port.0.to_string()
    } else {
        format!("{}:{}", port.0, port.1)
    }
}

/// The `ufw` arguments for a new rule. Every value comes from [`validate_rule`].
fn rule_args(rule: &ValidRule) -> Vec<String> {
    let mut args = Vec::new();
    // ufw uses the first matching rule. A block that is added after the allow rules would
    // never match, so it goes to the top.
    if !rule.action.lets_traffic_in() {
        args.push("prepend".to_string());
    }
    args.push(rule.action.verb().to_string());
    match (rule.from, rule.port) {
        (None, Some(port)) => args.push(match rule.protocol {
            Some(protocol) => format!("{}/{}", port_arg(port), protocol.name()),
            None => port_arg(port),
        }),
        (Some(from), port) => {
            args.push("from".to_string());
            args.push(from.to_arg());
            if let Some(port) = port {
                args.extend(strings(&["to", "any", "port"]));
                args.push(port_arg(port));
                if let Some(protocol) = rule.protocol {
                    args.push("proto".to_string());
                    args.push(protocol.name().to_string());
                }
            }
        }
        (None, None) => {}
    }
    if let Some(comment) = &rule.comment {
        args.push("comment".to_string());
        args.push(comment.clone());
    }
    args
}

fn check_new_rule(rule: &ValidRule, guard: &Guard) -> Result<(), Lockout> {
    if rule.action.lets_traffic_in() {
        return Ok(());
    }
    match rule.from {
        Some(network) => {
            // Blocking a range that holds the administrator's own address ends the session,
            // whatever the port.
            match guard.own_addresses.iter().find(|ip| network.contains(**ip)) {
                Some(ip) => Err(Lockout::OwnAddress(*ip)),
                None => Ok(()),
            }
        }
        None => {
            let covers = |port: u16| {
                rule.protocol != Some(Protocol::Udp)
                    && rule.port.is_some_and(|(lo, hi)| (lo..=hi).contains(&port))
            };
            if let Some(port) = guard.ssh_ports.iter().copied().find(|p| covers(*p)) {
                return Err(Lockout::Ssh(port));
            }
            match guard.web_ui_port.filter(|p| covers(*p)) {
                Some(port) => Err(Lockout::WebUi(port)),
                None => Ok(()),
            }
        }
    }
}

fn check_delete(status: &FirewallStatus, index: u32, guard: &Guard) -> Result<(), Lockout> {
    if status.active != Some(true) {
        return Ok(());
    }
    // Already cut off before the change: nothing this delete makes worse.
    if blocked_access(&status.rules, &status.default_incoming, guard).is_some() {
        return Ok(());
    }
    let remaining: Vec<FirewallRule> = status
        .rules
        .iter()
        .filter(|rule| rule.index != index)
        .cloned()
        .collect();
    match blocked_access(&remaining, &status.default_incoming, guard) {
        Some(lockout) => Err(lockout),
        None => Ok(()),
    }
}

async fn run_ufw(args: &[String]) -> Result<String, FirewallError> {
    let output = capture(UFW, args).await.map_err(FirewallError::Tool)?;
    if !output.success {
        return Err(FirewallError::Failed(first_line(&format!(
            "{}\n{}",
            output.stderr, output.stdout
        ))));
    }
    Ok(output.stdout)
}

fn require_manage(is_root: bool) -> Result<(), FirewallError> {
    if !is_installed() {
        return Err(FirewallError::NotInstalled);
    }
    if !is_root {
        return Err(FirewallError::NotRoot);
    }
    Ok(())
}

impl FirewallCache {
    /// Adds a rule and returns the command that ran, for the audit log.
    pub async fn add_rule(
        &self,
        request: &RuleRequest,
        guard: &Guard,
        is_root: bool,
    ) -> Result<String, FirewallError> {
        let rule = validate_rule(request)?;
        require_manage(is_root)?;
        check_new_rule(&rule, guard).map_err(FirewallError::Lockout)?;
        let _changing = self.changes.lock().await;
        let args = rule_args(&rule);
        let result = run_ufw(&args).await;
        self.invalidate().await;
        result.map(|_| format!("ufw {}", args.join(" ")))
    }

    /// Deletes rule `index` if it still is the rule the page showed. Returns the rule's text.
    pub async fn delete_rule(
        &self,
        index: u32,
        signature: &str,
        guard: &Guard,
        is_root: bool,
    ) -> Result<String, FirewallError> {
        require_manage(is_root)?;
        let _changing = self.changes.lock().await;
        // Rule numbers shift with every change, so the list is read again right before.
        let status = read_status(is_root).await;
        let rule = status
            .rules
            .iter()
            .find(|rule| rule.index == index)
            .filter(|rule| rule.signature == signature)
            .ok_or(FirewallError::Changed)?;
        check_delete(&status, index, guard).map_err(FirewallError::Lockout)?;
        let mut args = strings(&["--force", "delete"]);
        args.push(index.to_string());
        let result = run_ufw(&args).await;
        self.invalidate().await;
        result.map(|_| rule.signature.clone())
    }

    /// Switches the firewall on. `allow` ports get an allow rule first.
    pub async fn enable(
        &self,
        allow: &[(u16, Protocol)],
        guard: &Guard,
        is_root: bool,
    ) -> Result<(), FirewallError> {
        require_manage(is_root)?;
        if allow.len() > MAX_ALLOW_ON_ENABLE || allow.iter().any(|(port, _)| *port == 0) {
            return Err(FirewallError::Invalid("allow"));
        }
        let _changing = self.changes.lock().await;
        let result = async {
            for (port, protocol) in allow {
                run_ufw(&["allow".to_string(), format!("{port}/{}", protocol.name())]).await?;
            }
            run_ufw(&strings(&["--force", "enable"])).await?;
            // Rules that were added in the past only show once the firewall is on, so the
            // real result is checked now. Open connections survive the short moment.
            let status = read_status(is_root).await;
            if status.active == Some(true) {
                if let Some(lockout) =
                    blocked_access(&status.rules, &status.default_incoming, guard)
                {
                    run_ufw(&strings(&["disable"])).await?;
                    return Err(FirewallError::RolledBack(lockout));
                }
            }
            Ok(())
        }
        .await;
        self.invalidate().await;
        result
    }

    pub async fn disable(&self, is_root: bool) -> Result<(), FirewallError> {
        require_manage(is_root)?;
        let _changing = self.changes.lock().await;
        let result = run_ufw(&strings(&["disable"])).await;
        self.invalidate().await;
        result.map(|_| ())
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const VERBOSE: &str = "\
Status: active
Logging: on (low)
Default: deny (incoming), allow (outgoing), deny (routed)
New profiles: skip

To                         Action      From
--                         ------      ----
22/tcp                     LIMIT IN    Anywhere
80,443/tcp                 ALLOW IN    Anywhere                   # web server
5432/tcp                   ALLOW IN    10.0.0.0/8
8080                       DENY IN     Anywhere
6000:6007/udp              ALLOW IN    Anywhere
9000 on lo                 ALLOW IN    Anywhere
Anywhere                   DENY IN     203.0.113.9
22/tcp (OpenSSH)           ALLOW IN    Anywhere
22/tcp (v6)                LIMIT IN    Anywhere (v6)
80,443/tcp (v6)            ALLOW IN    Anywhere (v6)              # web server
22/tcp (OpenSSH (v6))      ALLOW IN    Anywhere (v6)

";

    const NUMBERED: &str = "\
Status: active

     To                         Action      From
     --                         ------      ----
[ 1] 22/tcp                     LIMIT IN    Anywhere
[ 2] 80,443/tcp                 ALLOW IN    Anywhere                   # web server
[ 3] 5432/tcp                   ALLOW IN    10.0.0.0/8
[ 4] 8080                       DENY IN     Anywhere
[ 5] 6000:6007/udp              ALLOW IN    Anywhere
[ 6] 9000 on lo                 ALLOW IN    Anywhere
[ 7] Anywhere                   DENY IN     203.0.113.9
[ 8] OpenSSH                    ALLOW IN    Anywhere
[ 9] 22/tcp (v6)                LIMIT IN    Anywhere (v6)
[10] 80,443/tcp (v6)            ALLOW IN    Anywhere (v6)              # web server
[11] OpenSSH (v6)               ALLOW IN    Anywhere (v6)

";

    fn sample() -> FirewallStatus {
        let verbose = parse_verbose(VERBOSE);
        FirewallStatus {
            installed: true,
            readable: true,
            can_manage: true,
            active: verbose.active,
            default_incoming: verbose.default_incoming.clone(),
            default_outgoing: verbose.default_outgoing.clone(),
            default_routed: verbose.default_routed.clone(),
            logging: verbose.logging.clone(),
            rules: combine(verbose, parse_numbered(NUMBERED)),
            error: None,
        }
    }

    fn guard(ssh: &[u16], ui: Option<u16>, own: &[&str]) -> Guard {
        Guard {
            ssh_ports: ssh.to_vec(),
            web_ui_port: ui,
            own_addresses: own.iter().map(|ip| ip.parse().unwrap()).collect(),
        }
    }

    fn request(action: RuleAction, port: &str, protocol: &str, from: &str) -> RuleRequest {
        RuleRequest {
            action,
            port: Some(port.to_string()),
            protocol: Some(protocol.to_string()),
            from: Some(from.to_string()),
            comment: None,
        }
    }

    #[test]
    fn status_header_is_parsed() {
        let verbose = parse_verbose(VERBOSE);
        assert_eq!(verbose.active, Some(true));
        assert_eq!(verbose.logging, "on (low)");
        assert_eq!(verbose.default_incoming, "deny");
        assert_eq!(verbose.default_outgoing, "allow");
        assert_eq!(verbose.default_routed, "deny");
        assert_eq!(verbose.rows.len(), 11);

        let inactive = parse_verbose("Status: inactive\n");
        assert_eq!(inactive.active, Some(false));
        assert!(inactive.rows.is_empty());
        assert_eq!(
            parse_verbose("ERROR: problem running iptables\n").active,
            None
        );
    }

    #[test]
    fn rules_are_parsed_and_numbered() {
        let status = sample();
        assert_eq!(status.rules.len(), 11);

        let ssh = &status.rules[0];
        assert_eq!(
            (ssh.index, ssh.action, ssh.direction),
            (1, RuleAction::Limit, Direction::In)
        );
        assert_eq!(ssh.to, "22/tcp");
        assert_eq!(ssh.from, "Anywhere");
        assert!(ssh.covers(22, Protocol::Tcp) && !ssh.covers(22, Protocol::Udp));

        let web = &status.rules[1];
        assert_eq!(web.comment, "web server");
        assert_eq!(web.signature, "80,443/tcp ALLOW IN Anywhere # web server");
        assert!(web.covers(443, Protocol::Tcp) && !web.covers(8443, Protocol::Tcp));

        let database = &status.rules[2];
        assert!(!database.from_anywhere);
        assert_eq!(database.from, "10.0.0.0/8");

        assert!(
            status.rules[3].covers(8080, Protocol::Udp),
            "no protocol means both"
        );
        assert!(status.rules[4].covers(6003, Protocol::Udp));
        assert!(!status.rules[4].covers(6008, Protocol::Udp));
        assert_eq!(status.rules[5].interface.as_deref(), Some("lo"));
        assert_eq!(status.rules[6].ports, PortMatch::Any);

        // The verbose listing names the port behind the application profile.
        let profile = &status.rules[7];
        assert_eq!(profile.to, "22/tcp (OpenSSH)");
        assert_eq!(profile.signature, "OpenSSH ALLOW IN Anywhere");
        assert!(profile.covers(22, Protocol::Tcp));

        assert!(status.rules[8].v6 && status.rules[10].v6);
        assert!(!status.rules[0].v6);
        assert!(status.rules[10].covers(22, Protocol::Tcp));
    }

    #[test]
    fn rows_with_attributes_and_other_shapes_are_parsed() {
        let row =
            parse_row("22/tcp                     ALLOW IN    Anywhere                   (log)")
                .unwrap();
        assert_eq!(row.from, "Anywhere");
        let row = parse_row(
            "Anywhere                   ALLOW OUT   53                         (log-all, out)",
        )
        .unwrap();
        assert_eq!((row.direction, row.from.as_str()), (Direction::Out, "53"));
        let row = parse_row("22/tcp                     ALLOW       Anywhere (v6)").unwrap();
        assert_eq!(
            (row.direction, row.from.as_str()),
            (Direction::In, "Anywhere (v6)")
        );
        let row = parse_row("Nginx Full                 ALLOW IN    Anywhere").unwrap();
        assert_eq!(row.to, "Nginx Full");
        assert_eq!(parse_target("Nginx Full").ports, PortMatch::Unknown);
        let row = parse_row("192.168.1.10 3306/tcp      ALLOW IN    192.168.1.0/24").unwrap();
        let target = parse_target(&row.to);
        assert!(!target.any_address);
        assert_eq!(target.ports, PortMatch::Ranges(vec![(3306, 3306)]));
        let target = parse_target("Anywhere/tcp");
        assert_eq!(
            (target.ports, target.protocol),
            (PortMatch::Any, Some(Protocol::Tcp))
        );
        assert!(parse_target("2001:db8::5 22/tcp").v6);
        assert!(parse_row("To   Action   From").is_none());
        assert!(parse_row("ALLOW IN Anywhere").is_none());
    }

    #[test]
    fn misaligned_listings_fall_back_to_the_numbered_one() {
        let verbose = parse_verbose("Status: active\n\n--\n22/tcp  ALLOW IN  Anywhere\n");
        let rules = combine(verbose, parse_numbered(NUMBERED));
        assert_eq!(rules.len(), 11);
        assert_eq!(rules[7].to, "OpenSSH");
        assert_eq!(rules[7].ports, PortMatch::Unknown);
    }

    #[test]
    fn exposure_follows_rule_order_and_defaults() {
        let status = sample();
        let of = |port, protocol| exposure_of(&status.rules, "deny", port, protocol, false);
        assert_eq!(of(22, Protocol::Tcp), Exposure::Limited);
        assert_eq!(of(443, Protocol::Tcp), Exposure::Open);
        assert_eq!(of(5432, Protocol::Tcp), Exposure::Restricted);
        assert_eq!(of(8080, Protocol::Tcp), Exposure::Blocked);
        assert_eq!(of(6001, Protocol::Udp), Exposure::Open);
        assert_eq!(of(6001, Protocol::Tcp), Exposure::Blocked);
        assert_eq!(
            of(9000, Protocol::Tcp),
            Exposure::Blocked,
            "allowed on loopback only"
        );
        assert_eq!(of(3306, Protocol::Tcp), Exposure::Blocked, "default policy");
        assert_eq!(
            exposure_of(&status.rules, "allow", 3306, Protocol::Tcp, false),
            Exposure::Open
        );
        // IPv6 has its own rules.
        assert_eq!(
            exposure_of(&status.rules, "deny", 443, Protocol::Tcp, true),
            Exposure::Open
        );
        assert_eq!(
            exposure_of(&status.rules, "deny", 5432, Protocol::Tcp, true),
            Exposure::Blocked
        );
    }

    fn listener(address: &str, port: u16, protocol: &str, process: &str) -> ListeningPort {
        ListeningPort {
            protocol: protocol.to_string(),
            local_address: address.to_string(),
            local_port: port,
            state: "LISTEN".to_string(),
            pid: 1,
            process_name: process.to_string(),
            is_exposed: !address.starts_with("127.") && address != "[::1]",
            is_protected: false,
            firewall: None,
        }
    }

    #[test]
    fn listeners_get_a_firewall_state() {
        let status = sample();
        let state = |l: &ListeningPort| listener_state(&status, l);
        assert_eq!(
            state(&listener("0.0.0.0", 443, "TCP", "nginx")),
            Some("open")
        );
        assert_eq!(state(&listener("[::]", 22, "TCP", "sshd")), Some("limited"));
        assert_eq!(
            state(&listener("0.0.0.0", 5432, "TCP", "postgres")),
            Some("restricted")
        );
        assert_eq!(
            state(&listener("0.0.0.0", 3306, "TCP", "mysqld")),
            Some("blocked")
        );
        assert_eq!(
            state(&listener("0.0.0.0", 3306, "TCP", "docker-proxy")),
            Some("bypass")
        );
        assert_eq!(state(&listener("127.0.0.1", 5432, "TCP", "postgres")), None);
        assert_eq!(
            state(&listener("0.0.0.0", 6002, "UDP", "app")),
            Some("open")
        );

        let off = FirewallStatus {
            installed: true,
            active: Some(false),
            ..FirewallStatus::default()
        };
        assert_eq!(
            listener_state(&off, &listener("0.0.0.0", 3306, "TCP", "mysqld")),
            Some("inactive")
        );
        let missing = FirewallStatus::default();
        assert_eq!(
            listener_state(&missing, &listener("0.0.0.0", 22, "TCP", "sshd")),
            None
        );
        let unreadable = FirewallStatus {
            installed: true,
            active: Some(true),
            ..FirewallStatus::default()
        };
        assert_eq!(
            listener_state(&unreadable, &listener("0.0.0.0", 22, "TCP", "sshd")),
            None
        );
    }

    #[test]
    fn networks_are_parsed_and_matched() {
        let net = Network::parse("10.1.2.3/8").unwrap();
        assert_eq!(net.to_arg(), "10.0.0.0/8");
        assert!(net.contains("10.200.3.4".parse().unwrap()));
        assert!(!net.contains("11.0.0.1".parse().unwrap()));
        assert!(
            net.contains("::ffff:10.0.0.9".parse().unwrap()),
            "IPv4-mapped"
        );

        let host = Network::parse("203.0.113.9").unwrap();
        assert_eq!(host.to_arg(), "203.0.113.9");
        assert!(host.contains("203.0.113.9".parse().unwrap()));
        assert!(!host.contains("203.0.113.10".parse().unwrap()));

        let all = Network::parse("0.0.0.0/0").unwrap();
        assert!(all.contains("198.51.100.7".parse().unwrap()));
        assert!(!all.contains("2001:db8::1".parse().unwrap()));

        let v6 = Network::parse("2001:db8::/32").unwrap();
        assert!(v6.contains("2001:db8:1::5".parse().unwrap()));
        assert!(!v6.contains("2001:db9::5".parse().unwrap()));

        for bad in [
            "",
            "10.0.0.0/33",
            "10.0.0/8",
            "example.com",
            "10.0.0.1/",
            "10.0.0.1/+8",
            "1.2.3.4; reboot",
            "2001:db8::/129",
            "10.0.0.1/8/tcp",
            "--help",
        ] {
            assert!(Network::parse(bad).is_none(), "{bad}");
        }
    }

    #[test]
    fn rule_requests_are_validated() {
        let ok = validate_rule(&request(RuleAction::Allow, "8443", "tcp", "")).unwrap();
        assert_eq!(rule_args(&ok), vec!["allow", "8443/tcp"]);

        let ok = validate_rule(&request(RuleAction::Allow, "3000:3010", "udp", "")).unwrap();
        assert_eq!(rule_args(&ok), vec!["allow", "3000:3010/udp"]);

        let ok = validate_rule(&request(RuleAction::Allow, "5432", "tcp", "10.9.8.7/24")).unwrap();
        assert_eq!(
            rule_args(&ok),
            vec![
                "allow",
                "from",
                "10.9.8.0/24",
                "to",
                "any",
                "port",
                "5432",
                "proto",
                "tcp"
            ]
        );

        let ok = validate_rule(&request(RuleAction::Deny, "", "any", "203.0.113.50")).unwrap();
        assert_eq!(
            rule_args(&ok),
            vec!["prepend", "deny", "from", "203.0.113.50"]
        );

        let mut with_comment = request(RuleAction::Limit, "2222", "", "");
        with_comment.comment = Some("  SSH (new port)  ".to_string());
        let ok = validate_rule(&with_comment).unwrap();
        assert_eq!(
            rule_args(&ok),
            vec!["limit", "2222", "comment", "SSH (new port)"]
        );

        for (port, protocol, from) in [
            ("", "", ""),
            ("0", "tcp", ""),
            ("65536", "tcp", ""),
            ("80;id", "tcp", ""),
            ("80,443", "tcp", ""),
            ("90:80", "tcp", ""),
            ("3000:3010", "any", ""),
            ("80", "icmp", ""),
            ("80", "tcp", "not-an-address"),
            ("80", "tcp", "10.0.0.1 --dry-run"),
            ("", "tcp", "10.0.0.1"),
            ("-1", "tcp", ""),
        ] {
            let result = validate_rule(&request(RuleAction::Allow, port, protocol, from));
            assert!(
                matches!(result, Err(FirewallError::Invalid(_))),
                "{port:?} {protocol:?} {from:?}"
            );
        }
        for comment in ["x'; reboot", "a # b", "line\nbreak", &"x".repeat(61)] {
            let mut bad = request(RuleAction::Allow, "80", "tcp", "");
            bad.comment = Some(comment.to_string());
            assert!(matches!(
                validate_rule(&bad),
                Err(FirewallError::Invalid("comment"))
            ));
        }
    }

    #[test]
    fn rules_that_lock_the_administrator_out_are_refused() {
        let guard = guard(&[22, 2222], Some(8787), &["198.51.100.7", "2001:db8::7"]);
        let check = |action, port: &str, protocol: &str, from: &str| {
            check_new_rule(
                &validate_rule(&request(action, port, protocol, from)).unwrap(),
                &guard,
            )
        };
        assert_eq!(
            check(RuleAction::Deny, "22", "tcp", ""),
            Err(Lockout::Ssh(22))
        );
        assert_eq!(
            check(RuleAction::Reject, "22", "any", ""),
            Err(Lockout::Ssh(22))
        );
        assert_eq!(
            check(RuleAction::Deny, "2000:3000", "tcp", ""),
            Err(Lockout::Ssh(2222))
        );
        assert_eq!(
            check(RuleAction::Deny, "8787", "tcp", ""),
            Err(Lockout::WebUi(8787))
        );
        assert_eq!(
            check(RuleAction::Deny, "22", "udp", ""),
            Ok(()),
            "SSH is TCP"
        );
        assert_eq!(check(RuleAction::Deny, "3306", "tcp", ""), Ok(()));
        assert_eq!(
            check(RuleAction::Deny, "", "", "198.51.100.0/24"),
            Err(Lockout::OwnAddress("198.51.100.7".parse().unwrap()))
        );
        assert_eq!(
            check(RuleAction::Deny, "3306", "tcp", "0.0.0.0/0"),
            Err(Lockout::OwnAddress("198.51.100.7".parse().unwrap()))
        );
        assert_eq!(
            check(RuleAction::Reject, "", "", "2001:db8::/64"),
            Err(Lockout::OwnAddress("2001:db8::7".parse().unwrap()))
        );
        assert_eq!(check(RuleAction::Deny, "", "", "203.0.113.50"), Ok(()));
        assert_eq!(check(RuleAction::Deny, "22", "tcp", "203.0.113.50"), Ok(()));
        // Opening things up is never a lockout.
        assert_eq!(check(RuleAction::Allow, "22", "tcp", ""), Ok(()));
        assert_eq!(check(RuleAction::Limit, "22", "tcp", ""), Ok(()));

        // Behind a reverse proxy the server port does not have to be reachable.
        let proxied = super::Guard {
            web_ui_port: None,
            ..guard.clone()
        };
        let rule = validate_rule(&request(RuleAction::Deny, "8787", "tcp", "")).unwrap();
        assert_eq!(check_new_rule(&rule, &proxied), Ok(()));
    }

    #[test]
    fn the_last_rule_that_keeps_ssh_open_cannot_be_deleted() {
        let mut status = sample();
        let guard = guard(&[22], None, &["198.51.100.7"]);
        // Two rules open port 22: either one may go, but not both.
        assert_eq!(check_delete(&status, 1, &guard), Ok(()));
        assert_eq!(check_delete(&status, 8, &guard), Ok(()));
        status.rules.retain(|rule| rule.index != 8);
        assert_eq!(check_delete(&status, 1, &guard), Err(Lockout::Ssh(22)));
        assert_eq!(check_delete(&status, 2, &guard), Ok(()), "unrelated rule");

        // With an "allow incoming" default the rule is not what keeps SSH open.
        let open_default = FirewallStatus {
            default_incoming: "allow".to_string(),
            ..status.clone()
        };
        assert_eq!(check_delete(&open_default, 1, &guard), Ok(()));

        // A firewall that is off filters nothing.
        let off = FirewallStatus {
            active: Some(false),
            ..status.clone()
        };
        assert_eq!(check_delete(&off, 1, &guard), Ok(()));

        // The port the browser uses directly is protected the same way.
        let direct = super::Guard {
            web_ui_port: Some(443),
            ..guard.clone()
        };
        assert_eq!(check_delete(&status, 2, &direct), Err(Lockout::WebUi(443)));

        // An administrator on IPv6 needs the IPv6 rule.
        let v6_admin = super::Guard {
            own_addresses: vec!["2001:db8::7".parse().unwrap()],
            ..guard.clone()
        };
        let mut v6_status = sample();
        v6_status.rules.retain(|rule| rule.index != 11);
        assert_eq!(
            check_delete(&v6_status, 9, &v6_admin),
            Err(Lockout::Ssh(22))
        );
        assert_eq!(check_delete(&v6_status, 9, &guard), Ok(()));
    }

    #[test]
    fn enabling_is_checked_against_the_real_rules() {
        let status = sample();
        let ok = guard(&[22], Some(443), &[]);
        assert_eq!(blocked_access(&status.rules, "deny", &ok), None);
        let other_port = guard(&[2222], None, &[]);
        assert_eq!(
            blocked_access(&status.rules, "deny", &other_port),
            Some(Lockout::Ssh(2222))
        );
        let ui = guard(&[22], Some(8787), &[]);
        assert_eq!(
            blocked_access(&status.rules, "deny", &ui),
            Some(Lockout::WebUi(8787))
        );
        assert_eq!(
            blocked_access(&[], "deny", &guard(&[22], None, &[])),
            Some(Lockout::Ssh(22))
        );
        assert_eq!(blocked_access(&[], "allow", &guard(&[22], None, &[])), None);
        assert_eq!(
            blocked_access(&[], "deny", &Guard::default()),
            None,
            "no SSH server"
        );
    }

    #[test]
    fn config_file_tells_whether_the_firewall_is_on() {
        assert_eq!(
            enabled_in_config("# comment\nENABLED=yes\nLOGLEVEL=low\n"),
            Some(true)
        );
        assert_eq!(enabled_in_config("ENABLED=no\n"), Some(false));
        assert_eq!(enabled_in_config("ENABLED=\"yes\"\n"), Some(true));
        assert_eq!(enabled_in_config("LOGLEVEL=low\n"), None);
    }
}
