//! Listening TCP sockets and bound UDP sockets, read from `/proc/net/*` (no external tools).

use std::collections::{HashMap, HashSet};
use std::fs;
use std::net::{IpAddr, Ipv4Addr, Ipv6Addr};

const TCP_LISTEN_STATE: &str = "0A";

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct SocketEntry {
    pub protocol: &'static str,
    pub address: IpAddr,
    pub port: u16,
    pub inode: u64,
}

impl SocketEntry {
    /// True when the socket accepts traffic from other machines (firewall permitting).
    pub fn is_exposed(&self) -> bool {
        let addr = match self.address {
            IpAddr::V6(v6) => v6.to_ipv4_mapped().map(IpAddr::V4).unwrap_or(self.address),
            v4 => v4,
        };
        !addr.is_loopback()
    }

    pub fn display_address(&self) -> String {
        match self.address {
            IpAddr::V4(v4) => v4.to_string(),
            IpAddr::V6(v6) => format!("[{v6}]"),
        }
    }
}

/// `/proc/net` prints addresses as native-endian 32-bit words in hex.
fn parse_hex_address(hex: &str) -> Option<IpAddr> {
    fn word(chunk: &str) -> Option<[u8; 4]> {
        u32::from_str_radix(chunk, 16).ok().map(u32::to_ne_bytes)
    }
    match hex.len() {
        8 => word(hex).map(|b| IpAddr::V4(Ipv4Addr::from(b))),
        32 => {
            let mut bytes = [0u8; 16];
            for i in 0..4 {
                bytes[i * 4..i * 4 + 4].copy_from_slice(&word(&hex[i * 8..i * 8 + 8])?);
            }
            Some(IpAddr::V6(Ipv6Addr::from(bytes)))
        }
        _ => None,
    }
}

fn parse_endpoint(field: &str) -> Option<(IpAddr, u16)> {
    let (addr, port) = field.rsplit_once(':')?;
    Some((
        parse_hex_address(addr)?,
        u16::from_str_radix(port, 16).ok()?,
    ))
}

/// Parses one `/proc/net/{tcp,tcp6,udp,udp6}` table, keeping only sockets that wait for peers.
fn parse_socket_table(content: &str, protocol: &'static str) -> Vec<SocketEntry> {
    content
        .lines()
        .skip(1)
        .filter_map(|line| {
            let fields: Vec<&str> = line.split_whitespace().collect();
            if fields.len() < 10 {
                return None;
            }
            let (address, port) = parse_endpoint(fields[1])?;
            let (_, remote_port) = parse_endpoint(fields[2])?;
            let waiting = if protocol == "TCP" {
                fields[3] == TCP_LISTEN_STATE
            } else {
                // A UDP socket without a connected peer is a server socket.
                remote_port == 0
            };
            if !waiting || port == 0 {
                return None;
            }
            Some(SocketEntry {
                protocol,
                address,
                port,
                inode: fields[9].parse().ok()?,
            })
        })
        .collect()
}

pub fn listening_sockets() -> Vec<SocketEntry> {
    const TABLES: &[(&str, &str)] = &[
        ("/proc/net/tcp", "TCP"),
        ("/proc/net/tcp6", "TCP"),
        ("/proc/net/udp", "UDP"),
        ("/proc/net/udp6", "UDP"),
    ];
    let mut sockets: Vec<SocketEntry> = TABLES
        .iter()
        .filter_map(|(path, protocol)| {
            // tcp6/udp6 are missing when IPv6 is disabled.
            fs::read_to_string(path)
                .ok()
                .map(|content| parse_socket_table(&content, protocol))
        })
        .flatten()
        .collect();
    sockets.sort_by(|a, b| (a.port, a.protocol).cmp(&(b.port, b.protocol)));
    sockets
}

fn socket_inode_of_link(target: &str) -> Option<u64> {
    target
        .strip_prefix("socket:[")?
        .strip_suffix(']')?
        .parse()
        .ok()
}

/// Maps socket inodes to the PIDs holding them by walking `/proc/<pid>/fd`.
/// Processes of other users are only visible when the server runs as root.
pub fn socket_owners(inodes: &HashSet<u64>) -> HashMap<u64, Vec<u32>> {
    let mut owners: HashMap<u64, Vec<u32>> = HashMap::new();
    if inodes.is_empty() {
        return owners;
    }
    let Ok(proc_dir) = fs::read_dir("/proc") else {
        return owners;
    };
    for entry in proc_dir.flatten() {
        let Some(pid) = entry
            .file_name()
            .to_str()
            .and_then(|n| n.parse::<u32>().ok())
        else {
            continue;
        };
        let Ok(fds) = fs::read_dir(entry.path().join("fd")) else {
            continue;
        };
        for fd in fds.flatten() {
            let Ok(target) = fs::read_link(fd.path()) else {
                continue;
            };
            if let Some(inode) = target.to_str().and_then(socket_inode_of_link) {
                if inodes.contains(&inode) {
                    let pids = owners.entry(inode).or_default();
                    if !pids.contains(&pid) {
                        pids.push(pid);
                    }
                }
            }
        }
    }
    owners
}

/// Picks the process to show for a socket shared by several (forked workers, socket activation).
pub fn primary_owner(pids: &[u32]) -> Option<u32> {
    // PID 1 only holds sockets on behalf of socket-activated services; prefer the service itself.
    pids.iter()
        .copied()
        .filter(|&pid| pid != 1)
        .min()
        .or_else(|| pids.first().copied())
}

#[cfg(test)]
mod tests {
    use super::*;

    const TCP_SAMPLE: &str = "\
  sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 0100007F:0CEA 00000000:0000 0A 00000000:00000000 00:00000000 00000000   113        0 23456 1 0000000000000000 100 0 0 10 0
   1: 00000000:0016 00000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 1028 1 0000000000000000 100 0 0 10 0
   2: 020200C0:A57A 0A684FA0:01BB 01 00000000:00000000 02:000003F5 00000000     0        0 3288 2 0000000000000000 20 4 30 92 -1
broken line";

    #[test]
    fn parses_listening_tcp_sockets_only() {
        let sockets = parse_socket_table(TCP_SAMPLE, "TCP");
        assert_eq!(sockets.len(), 2);
        assert_eq!(sockets[0].address, IpAddr::V4(Ipv4Addr::LOCALHOST));
        assert_eq!(sockets[0].port, 3306);
        assert_eq!(sockets[0].inode, 23456);
        assert!(!sockets[0].is_exposed());
        assert_eq!(sockets[1].display_address(), "0.0.0.0");
        assert_eq!(sockets[1].port, 22);
        assert!(sockets[1].is_exposed());
    }

    #[test]
    fn parses_ipv6_and_udp_tables() {
        let tcp6 = "\
  sl  local_address                         remote_address                        st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode
   0: 00000000000000000000000000000000:0050 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 777 1 0000000000000000 100 0 0 10 0
   1: 00000000000000000000000001000000:1F90 00000000000000000000000000000000:0000 0A 00000000:00000000 00:00000000 00000000     0        0 778 1 0000000000000000 100 0 0 10 0";
        let sockets = parse_socket_table(tcp6, "TCP");
        assert_eq!(sockets[0].display_address(), "[::]");
        assert_eq!(sockets[0].port, 80);
        assert!(sockets[0].is_exposed());
        assert_eq!(sockets[1].address, IpAddr::V6(Ipv6Addr::LOCALHOST));
        assert_eq!(sockets[1].port, 8080);
        assert!(!sockets[1].is_exposed());

        let udp = "\
   sl  local_address rem_address   st tx_queue rx_queue tr tm->when retrnsmt   uid  timeout inode ref pointer drops
  100: 3500007F:0035 00000000:0000 07 00000000:00000000 00:00000000 00000000   101        0 900 2 0000000000000000 0
  101: 0A00000A:C350 08080808:0035 01 00000000:00000000 00:00000000 00000000   101        0 901 2 0000000000000000 0";
        let sockets = parse_socket_table(udp, "UDP");
        assert_eq!(
            sockets.len(),
            1,
            "connected UDP sockets are clients, not servers"
        );
        assert_eq!(sockets[0].display_address(), "127.0.0.53");
        assert_eq!(sockets[0].port, 53);
    }

    #[test]
    fn ipv4_mapped_loopback_is_not_exposed() {
        let entry = SocketEntry {
            protocol: "TCP",
            address: IpAddr::V6(Ipv4Addr::LOCALHOST.to_ipv6_mapped()),
            port: 1,
            inode: 1,
        };
        assert!(!entry.is_exposed());
    }

    #[test]
    fn recognizes_socket_fd_links() {
        assert_eq!(socket_inode_of_link("socket:[12345]"), Some(12345));
        assert_eq!(socket_inode_of_link("/dev/null"), None);
        assert_eq!(socket_inode_of_link("pipe:[99]"), None);
    }

    #[test]
    fn prefers_the_service_over_pid_one() {
        assert_eq!(primary_owner(&[1, 812, 640]), Some(640));
        assert_eq!(primary_owner(&[1]), Some(1));
        assert_eq!(primary_owner(&[]), None);
    }

    #[test]
    fn finds_the_owner_of_a_real_listener() {
        let listener = std::net::TcpListener::bind("127.0.0.1:0").expect("bind");
        let port = listener.local_addr().unwrap().port();
        let socket = listening_sockets()
            .into_iter()
            .find(|s| s.protocol == "TCP" && s.port == port)
            .expect("listener is visible in /proc/net/tcp");
        let owners = socket_owners(&HashSet::from([socket.inode]));
        assert_eq!(owners.get(&socket.inode), Some(&vec![std::process::id()]));
    }
}
