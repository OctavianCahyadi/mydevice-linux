<div align="center">
  <img src="public/logo.png" alt="MyDevice Logo" width="96" height="96" />
  <h1>MyDevice for Linux</h1>
  <p><strong>Self-hosted server monitor for Ubuntu VPS with a web UI protected by login — one small Rust binary, no agent, no cloud, no telemetry.</strong></p>

  <p>
    <img src="https://img.shields.io/badge/Platform-Ubuntu%20%2F%20Linux-E95420?logo=ubuntu&logoColor=white" alt="Linux" />
    <img src="https://img.shields.io/badge/Rust-1.95+-orange?logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/UI-React%2018%20%2B%20Tailwind%20v4-38bdf8" alt="React" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-green.svg" alt="MIT License" /></a>
  </p>

  <img src="docs/screenshots/dashboard.png" alt="MyDevice system overview" width="100%" />
</div>

---

This project is a Linux rework of [MyDevice](https://github.com/mosyahi/mydevice), the Windows
desktop monitor by Mosyahi. The desktop shell (Tauri) is replaced by a web server, and the
Windows-only backend is being rewritten for Linux step by step.

## Status

| Phase | Scope | State |
| :---: | :--- | :--- |
| 1 | Web server, login, live dashboard, processes, listening ports, 24 h history | **Done** |
| 2 | Storage tools, Linux cleaner, apt packages | Planned |
| 3 | Security page: SSH, ufw, journal, systemd units, cron | Planned |
| 4 | Deployment: systemd unit, reverse-proxy config, install script, release builds | Planned |

## Screenshots

Screenshots show demo data.

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/processes.png" alt="Process manager" /><br />
      <sub><strong>Processes</strong> — grouped by application, with owner and command line</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/ports.png" alt="Listening ports" /><br />
      <sub><strong>Listening ports</strong> — which process owns a port and whether it is public</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/login.png" alt="Login page" /><br />
      <sub><strong>Login</strong> — single admin account, rate-limited</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/dashboard-light.png" alt="Light theme" /><br />
      <sub><strong>Light theme</strong> — English and Indonesian UI, four accent colors</sub>
    </td>
  </tr>
</table>

## Features

- **Live overview** — CPU (total and per thread), memory with cache/buffers split, swap, load
  average, network and disk I/O, storage partitions, network interfaces, temperatures and
  NVIDIA GPU when present.
- **24-hour history** — the server records one sample per minute on its own, also while no
  browser is open, and keeps the last 24 hours on disk.
- **Process manager** — every user-space process with owner, command line, CPU and memory.
  Multi-process services (nginx, php-fpm, postgres) are grouped. Stopping sends `SIGTERM`
  first and `SIGKILL` after 2 seconds.
- **Listening ports** — TCP and UDP sockets read from `/proc`, the owning process, and a
  Public / Local badge (wildcard or public bind address vs. loopback).
- **Safety rails** — PID 1, kernel threads, the server itself, core systemd services, D-Bus
  and the main SSH daemon cannot be stopped from the UI. A PID-reuse check prevents killing
  the wrong process from a stale list.
- **On-screen alerts** — sustained high CPU or RAM and almost-full partitions.
- **English / Indonesian UI**, dark and light theme, command palette (`Ctrl+K`), responsive
  layout for phones.

## Security model

| Area | Behavior |
| :--- | :--- |
| Account | One admin account. The password is stored as an Argon2id hash in `auth.json` (mode `0600`). The server refuses to start until a password is set. |
| Password rules | At least 10 characters, not equal to the username. Set and changed only from the server's command line. |
| Sessions | Random 256-bit token in an `HttpOnly`, `SameSite=Strict` cookie (`Secure` behind HTTPS). Ends after 12 h without activity, after 7 days at most, on password change and on server restart. |
| Brute force | 5 login attempts per client address in 15 minutes, then a 15-minute lockout. |
| CSRF | Every non-GET API request must carry a custom header that other sites cannot send. |
| Headers | Strict Content-Security-Policy, `X-Frame-Options: DENY`, `nosniff`, `no-referrer`; API responses are never cached. |
| Network | Listens on `127.0.0.1:8787` by default. Nothing is reachable from outside until you add a reverse proxy or change the bind address. |
| Audit | Logins, failed logins and every stop request are logged with the signed-in user. |

> [!WARNING]
> Do not expose the server over plain HTTP. The login password and the session cookie would
> travel unencrypted. Use an SSH tunnel or an HTTPS reverse proxy (see below).

## Getting started

### Requirements

- Ubuntu 22.04 / 24.04 or another modern Linux distribution
- Rust 1.95 or newer — install with [rustup](https://rustup.rs) (the `rustc` package from apt is too old)
- Node.js 20 or newer and `npm`
- `build-essential`

### Build

```bash
git clone https://github.com/OctavianCahyadi/mydevice-linux.git
cd mydevice-linux

# 1. Build the web UI (output: dist/)
npm ci
npm run build

# 2. Build the server. The web UI is embedded into the binary.
cd server
cargo build --release
```

The result is a single file: `server/target/release/mydevice-server`.

### Set the login and start

```bash
# Create the account (asks for the password twice). Default username: admin
sudo ./target/release/mydevice-server set-password

# Start the server on 127.0.0.1:8787
sudo ./target/release/mydevice-server
```

Running as root lets the server stop any process and see the owner of every port. It also
works as a normal user, with these limits: it can only stop that user's own processes, and
the owner of some ports is hidden.

### Open the UI

**Option A — SSH tunnel (quick, nothing exposed).** Run this on your own computer, then open
<http://localhost:8787>:

```bash
ssh -L 8787:127.0.0.1:8787 user@your-server
```

**Option B — HTTPS reverse proxy.** With [Caddy](https://caddyserver.com) and a domain that
points to the server, the certificate is automatic:

```caddyfile
monitor.example.com {
    reverse_proxy 127.0.0.1:8787
}
```

With Nginx, forward the client address and the protocol so that rate limiting and the
`Secure` cookie flag work:

```nginx
location / {
    proxy_pass http://127.0.0.1:8787;
    proxy_set_header Host $host;
    proxy_set_header X-Forwarded-For $proxy_add_x_forwarded_for;
    proxy_set_header X-Forwarded-Proto $scheme;
}
```

A systemd unit, ready-made proxy configs and an install script arrive in phase 4.

## Configuration

| Flag | Environment variable | Default | Purpose |
| :--- | :--- | :--- | :--- |
| `--bind` | `MYDEVICE_BIND` | `127.0.0.1:8787` | Address and port to listen on |
| `--data-dir` | `MYDEVICE_DATA_DIR` | see below | Where `auth.json` and the history file live |
| — | `MYDEVICE_LOG_LEVEL` | `info` | Log verbosity (`error`, `warn`, `info`, `debug`, `trace`) |

Data directory, first match wins: `--data-dir` / `MYDEVICE_DATA_DIR`, systemd's
`STATE_DIRECTORY`, `/var/lib/mydevice` when running as root, `$XDG_DATA_HOME/mydevice`,
`~/.local/share/mydevice`.

Commands:

```bash
mydevice-server                      # start the web server (same as "serve")
mydevice-server set-password         # create the account or change its password
mydevice-server set-password --username alice
echo 'a-long-password' | mydevice-server set-password --password-stdin   # for scripts
```

Changing the password signs out every open session within a minute; no restart is needed.

## Development

```bash
# Terminal 1: API server (needs a password in its data dir first)
cd server
cargo run -- --data-dir ./dev-data set-password
cargo run -- --data-dir ./dev-data

# Terminal 2: web UI with hot reload on http://localhost:1420 (proxies /api to :8787)
npm run dev
```

Checks to run before a commit:

```bash
npm run build
cd server && cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
```

## Architecture

```mermaid
flowchart LR
    Browser["Browser<br/>React 18 + TypeScript + Tailwind v4"] <-->|"HTTPS · JSON /api · session cookie"| Proxy["Reverse proxy<br/>(Caddy / Nginx, optional)"]
    Proxy <--> Server["mydevice-server (Rust, axum)"]
    Server --> Auth["auth.rs<br/>Argon2id · sessions · rate limit · CSRF"]
    Server --> Mon["monitor.rs<br/>sysinfo · /proc · signals"]
    Server --> Ports["ports.rs<br/>/proc/net · socket owners"]
    Server --> Hist["history.rs<br/>24 h ring buffer on disk"]
    Server --> Static["static_files.rs<br/>embedded web UI"]
```

| Path | Content |
| :--- | :--- |
| `server/` | Rust server: API, authentication, Linux monitoring, embedded web UI |
| `src/` | React web UI |
| `legacy/` | Original Windows code that is not ported yet (reference only, not built) |

### API

All routes are under `/api` and return JSON. Errors look like `{ "error": "message" }`.

| Method | Route | Purpose |
| :--- | :--- | :--- |
| `GET` | `/health` | Liveness probe (no login needed) |
| `POST` | `/auth/login`, `/auth/logout` | Start and end a session |
| `GET` | `/auth/me` | Current user and server version |
| `GET` | `/system/snapshot` | Live system metrics |
| `GET` | `/system/history?hours=24` | Recorded one-minute samples |
| `GET` | `/processes` | Process list |
| `POST` | `/processes/{pid}/kill` | Stop one process (optionally with its children) |
| `POST` | `/processes/kill-by-name` | Stop every process of one application |
| `GET` | `/network/listening` | Listening TCP and UDP sockets |

## Known limits (phase 1)

- One account; the password can only be changed from the command line.
- Sessions live in memory, so a server restart signs everyone out.
- The Public / Local port badge looks at the bind address only. Firewall rules are checked in phase 3.
- Alerts appear only while the page is open; there are no e-mail or chat notifications yet.

## Credits & license

Based on [MyDevice](https://github.com/mosyahi/mydevice) by Mosyahi. Released under the
[MIT License](LICENSE).
