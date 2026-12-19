# Changelog

All notable changes to **MyDevice for Linux** are documented here. Entries from 3.0.1 down
belong to the original Windows desktop app this project is based on.

## [Unreleased] — Linux web edition, phase 4

### Added
- **Install script (`deploy/install.sh`):** installs MyDevice as the systemd service `mydevice`, asks for the web UI password (or reads it with `--password-stdin`), starts the service and waits until it answers. Running it again upgrades and keeps the login, the settings and the history. It downloads nothing, refuses before any change when the binary does not run here or the port is taken, and shows the service's last log lines when the start fails.
- **Uninstall script (`deploy/uninstall.sh`):** removes the service and its program files; `--purge` also deletes the login, the history and the settings after a confirmation.
- **systemd unit (`deploy/mydevice.service`):** `KillMode=process` and `OOMPolicy=continue`, so a package job started from the web UI survives a restart or an upgrade of the server; state in `/var/lib/mydevice` (owner only), settings in `/etc/default/mydevice`, and no endless restart loop with a setting that cannot work (five starts within 30 seconds, then systemd gives up).
- **Reverse proxy configurations:** `deploy/Caddyfile` and `deploy/nginx.conf` for HTTPS with HSTS, the forwarded headers MyDevice needs, and an optional address allow list.
- **Release archives:** `deploy/package.sh` builds the web UI and the server and packs them with the install files into `mydevice-linux-<version>-<cpu>.tar.gz` plus a SHA-256 file. With the `musl` target the binary has no library dependencies. A `Release` workflow builds the archives for `x86_64` and `aarch64` and attaches them to a draft release. It starts when a version tag is pushed, or by hand with "Run workflow" on the Actions page (on `main` only); started by hand, the tag is created when the draft is published.
- **Deploy guide (`deploy/README.md`):** install, HTTPS, firewall, upgrade, removal and troubleshooting.

### Changed
- **Firewall lockout guard behind a reverse proxy:** when the request comes through a proxy on the same machine, the port to keep open is the proxy's port (taken from `X-Forwarded-Port`, the host name or the scheme, and only if that port really listens here). Before, nothing but SSH was protected in that setup, so switching the firewall on from the web UI could close port 443 and cut the page off.
- The "switch on" dialog of the firewall shows the real owner of the web UI port (for example `nginx`).
- **Stopping the server takes ten seconds at most.** Requests that are being answered get five seconds to finish, background work (a disk scan, a cleaner run) five more. Before, one client that never completed its request could hold a stop or restart until systemd killed the process.
- CI lints the deploy scripts with `shellcheck`.
- `AGENTS.md`: rules for the systemd unit, the install scripts and the forwarded headers.

## [Unreleased] — Linux web edition, phase 3

### Added
- **Services page:** systemd services with state and boot setting; start, stop, restart, enable and disable; details with main PID, memory, restarts and the last log lines. Stop, restart and disable ask for confirmation. A second tab lists systemd timers and cron jobs (view only) and flags cron lines that download and run code, run from a temporary folder, hide their command or open a reverse shell.
- **Protected services:** SSH, D-Bus, networking, ufw, the `systemd-*` core services, login consoles, user sessions and MyDevice's own unit cannot be stopped, restarted or disabled.
- **Logs page:** the system journal with filters for time range, level, unit and text, 200 to 1000 lines, and a live mode.
- **Security page, checks:** fifteen checks (firewall, SSH root and password sign-in, empty passwords, failed sign-ins, fail2ban, ports open to the internet, security updates, restart required, automatic updates, UID 0 accounts, suspicious cron jobs, failed services, web UI on plain HTTP), each with the reason and the fix. A check that cannot read its source reports "not checked".
- **Security page, SSH & sign-ins:** SSH server settings in effect (`sshd -T`, or the config files when not root), open sessions, failed sign-ins of the last 24 hours by source address and by name, successful sign-ins, fail2ban state, accounts that can sign in with their password state, sudo rights and authorized keys.
- **Security page, firewall:** ufw status and rules, add a rule (allow, limit, deny, reject; port or range; protocol; source address or network; note), delete a rule, switch the firewall on and off. Switching on offers the ports that listen publicly and always keeps SSH and the web UI open.
- **Firewall lockout guard:** a rule or a delete that would block SSH, the web UI or the administrator's own address is refused; an enable that would block SSH or the web UI is rolled back at once.
- **Listening ports:** the Reach column now includes the firewall's verdict: Local, Blocked, Restricted, Public, with notes for rate limit, Docker-published ports and a switched-off firewall.
- **API:** `/api/services*`, `/api/scheduled`, `/api/logs`, `/api/firewall*`, `/api/security/*`, all behind the session and CSRF checks, with audit log lines for every service action and firewall change.
- Command palette entries for the new pages; Help page describes them.

### Changed
- Sidebar has three more pages: **Services**, **Security** and **Logs**.
- Log lines have no colour codes when the output is not a terminal, so the journal stays readable.
- `AGENTS.md`: rules for protected units, firewall lockout guards, view-only data and "unknown" check results.

### Fixed
- Upgrading or removing a single multi-arch library (listed by dpkg as `name:amd64`) from the Packages page was refused as "not installed".

## [Unreleased] — Linux web edition, phase 2

### Added
- **Packages page:** installed APT packages with size, pending upgrades with security updates marked, unused dependencies, "restart required" notice. Upgrade one or all packages, remove a package, `autoremove`, refresh the package lists. Every operation is simulated with `apt-get -s` and shown for review before it runs; the server simulates again on confirmation and refuses when the list of removals changed.
- **Protected packages:** essential and required packages, `apt`, `dpkg`, `libc6`, `systemd`, `udev`, `dbus`, `sudo`, `openssh-server`, network setup, boot loader and the running kernel cannot be removed, also not as a side effect of another removal.
- **Background jobs:** package operations run one at a time as jobs with streamed output. A job is not tied to the server process: if the server stops or crashes, dpkg still finishes its work.
- **Disk usage analyzer (Storage page):** `du -x` style scan of one folder with progress and cancel, largest folders and the 50 largest files, drill-down, and a guarded delete for single files (refused for system and service locations, the server's own files, swap files, files that changed since the scan and files a running process has open).
- **Cleaner (Storage page):** APT cache, journal entries older than 7 days, stale files in `/tmp` and `/var/tmp`, old rotated logs, crash dumps and package-manager caches. Sizes are shown first; only ticked categories are cleaned. Directory walks never follow symbolic links and stay on one file system.
- **API:** `/api/packages/*`, `/api/jobs/*`, `/api/cleaner/*`, `/api/storage/*`, all behind the session and CSRF checks, with audit log lines for every change.
- Command palette entries and a dashboard shortcut for the new pages; Help page describes them.

### Changed
- Sidebar has two more pages: **Storage** and **Packages**.
- `AGENTS.md`: rule for operations that have no reversible form (file delete, package removal).

## [0.1.0] - 2026-12-18 — Linux web edition, phase 1

### Added
- **`mydevice-server` (Rust, axum):** a single binary that serves the web UI and a JSON API. Replaces the Tauri desktop shell.
- **Login:** one admin account with an Argon2id password hash, set from the command line (`mydevice-server set-password`). In-memory sessions in an `HttpOnly`, `SameSite=Strict` cookie (12 h idle, 7 days maximum), login rate limit with lockout, CSRF header check, strict security headers, audit log lines.
- **Linux monitoring:** CPU, per-thread load, memory with cache/buffers split, swap, load average, disk I/O from `/proc/diskstats`, network totals and per-interface rates, storage partitions without snap/container noise, temperatures, optional NVIDIA GPU.
- **24-hour history:** recorded by the server every minute, also with no browser open.
- **Process manager:** owner and command line per process, grouped view, `SIGTERM` then `SIGKILL` after 2 seconds, kill-tree, PID-reuse guard, protected system processes.
- **Listening ports:** TCP/UDP sockets read from `/proc/net`, owning process, Public / Local badge.
- **Web UI:** login page, session handling, connection-lost indicator, responsive layout with a mobile drawer, load average and memory breakdown cards, network interface list.

### Changed
- Frontend talks to the server with `fetch` instead of Tauri IPC; settings are stored per browser.
- Disk alert is now a "used %" threshold applied to every mounted partition (was free GB on drive C:).
- CI runs on Ubuntu: frontend build, `cargo fmt`, `cargo clippy`, `cargo test` for `server/`.
- `AGENTS.md`, issue and pull-request templates updated for the Linux server.

### Removed
- Windows-only features from the UI: tray icon, floating HUD, Focus mode, Auto-Booster, power plans, RAM trim, Quick Clean, Quick Diagnose, per-app bandwidth and firewall block, HTML report. Unported code is kept under `legacy/` as reference.
- Windows release workflow (a Linux release workflow comes with phase 4).

## [3.0.1] - 2026-12-13

### Added
- **Optional Support Link (Saweria):** Added a subtle *Support (Saweria)* button and info modal in the *Help & Guide* footer (alongside *Report Bug* and *Request Feature*) plus a badge in `README.md` to help fund Windows Code Signing and ongoing open-source maintenance.

## [3.0.0] - 2026-12-13

### Added
- **1-Click Quick Diagnose:** Instant (< 50 ms) local root-cause analysis for slow or overheating PCs correlating CPU, temperatures, RAM, Disk I/O, Drive C: free space, and high-impact startup entries, with safe 1-click actions.
- **Auto-Booster (Smart App Rules):** Automatically switches to High Performance, trims idle RAM, opens Mini HUD, and mutes non-critical alerts when user-selected apps/games launch, then restores everything on exit. Supports picking directly from currently running apps or any `.exe`.
- **File Lock Hunter:** Native Win32 Restart Manager (`rstrtmgr.dll`, < 5 ms) tool in *Storage & Clean* to find and safely unlock processes holding open file or folder handles.
- **1-Click Winget App Updater:** On-demand outdated app detection and single/batch silent upgrades directly inside *Installed Apps*.
- **DNS Speed Switcher & Hosts Shield:** Pure-Rust parallel UDP DNS latency benchmark (Cloudflare, Cloudflare Malware Shield, AdGuard Block Ads, Quad9, Google, Automatic DHCP) with 1-click switching + auto DNS flush, plus Windows `hosts` hijack detection with timestamped backup and neutralization.
- **Battery Drain Wattage & Insomnia Detective:** Live battery wattage (`W`/`mW`), voltage, remaining mWh, and efficiency indicator alongside `powercfg /requests` wake-lock detection.
- **Full EN / ID Localization:** Complete English and Indonesian translation across all frontend pages, System Tray menu, Mini HUD, Rust backend messages, and exported HTML Health Reports.
- **Zero-Telemetry Community Stats:** Read-only GitHub Releases download count and Stars badge in *Help & Guide* and `README.md`.
- **Upgraded System Tray Menu:** Organized with separators and a `Power Plan` submenu (with confirmation notifications), plus direct 1-click *Quick Diagnose*, *Safe RAM Trim*, and *Flush DNS Cache* actions.

### Improved & Hardened
- **Cleaner & Duplicate Finder Safety:**
  - Separated `GPU Shader Cache` (`D3DSCache`, `NVIDIA\DXCache`, `AMD\DxCache`) into an opt-in Moderate category (never auto-checked).
  - Added a 24-hour grace period for `%TEMP%` and `C:\Windows\Temp` so active installers and running apps stay safe.
  - Stopped auto-checking `Windows Recycle Bin` by default.
  - Protected game/app directories (`Steam`, `Epic Games`, `Riot Games`, etc.) and binary extensions (`.exe`, `.dll`, `.pak`, `.asar`, etc.) in Duplicate Finder.
- **Hardware Sensor Reliability:**
  - Added automatic `powercfg /batteryreport /xml` fallback so `Design Capacity` and `Battery Health` work accurately on Lenovo and modern ACPI laptops where WMI `BatteryStaticData` fails.
  - Added native Win32 NVMe S.M.A.R.T. Health Log Page (`0x02`) fallback via `IOCTL_STORAGE_QUERY_PROPERTY` for NVMe Power-On Hours.
- **Process & CPU Alert Stability:**
  - Protected `msedgewebview2.exe`, `mydevice.exe`, and MyDevice's own WebView2 child PIDs from termination so the UI can never blank out.
  - Added `>= 700 ms` CPU refresh throttling in `MonitorState` and 3-tick sustained CPU alert debouncing to eliminate false 100% CPU notifications.
  - Fixed Light Mode contrast for the Quick Diagnose button and confirmation banners.
- **Security, Watchdog & Non-English Windows Compatibility:**
  - Base64 UTF-8 stdin piping for PowerShell 5.1 (fixes OEM Unicode path corruption and 4 KB pipe deadlocks).
  - Locale-independent parsers for `powercfg /list`, `powercfg /requests`, `ping`, `arp -a`, and `netsh`, plus UTF-8 char-boundary safety.
  - Security Audit now recognizes third-party antivirus via `SecurityCenter2`, strict BitLocker protection, UAC `ConsentPromptBehaviorAdmin`, and SmartScreen policies.
  - Fixed Threat Radar RFC1918/ULA filtering, StartupApproved disabled filtering, Watchdog self-exclusion, and OneDrive-aware Desktop report export.

## [2.8.2] - 2026-12-06
- Added safe Windows Update service pause/resume (`wuauserv`/`BITS`) during Update Cache cleanup and Storage/Cleaner hardening.

## [2.8.1] - 2026-12-06
- Fixed close-to-tray reopen recovery and stability audit improvements.

## [2.8.0] - 2026-12-06
- Added live System Tray temperature icon (Core Temp mode) via native PDH thermal zones.
