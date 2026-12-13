<div align="center">
  <img src="public/logo.png" alt="MyDevice Logo" width="112" height="112" />
  <h1>MyDevice</h1>
  <p><strong>Lightweight, open-source Windows desktop app for system monitoring, safe storage cleaning, and local security auditing — built with Rust &amp; Tauri v2.</strong></p>

  <p>
    <a href="https://github.com/mosyahi/mydevice/releases/latest"><img src="https://img.shields.io/github/v/release/mosyahi/mydevice?label=Release&color=10b981" alt="Latest Release" /></a>
    <a href="https://github.com/mosyahi/mydevice/releases"><img src="https://img.shields.io/github/downloads/mosyahi/mydevice/total?label=Total%20Downloads&color=06b6d4" alt="Total Downloads" /></a>
    <a href="https://github.com/mosyahi/mydevice/actions/workflows/ci.yml"><img src="https://img.shields.io/github/actions/workflow/status/mosyahi/mydevice/ci.yml?label=CI" alt="CI Status" /></a>
    <a href="https://github.com/mosyahi/mydevice/stargazers"><img src="https://img.shields.io/github/stars/mosyahi/mydevice?style=flat&logo=github" alt="GitHub Stars" /></a>
    <a href="https://saweria.co/mosyahi"><img src="https://img.shields.io/badge/Support-Saweria-f59e0b?logo=buymeacoffee&logoColor=white" alt="Support on Saweria" /></a>
    <img src="https://img.shields.io/badge/Rust-1.80+-orange?logo=rust&logoColor=white" alt="Rust" />
    <img src="https://img.shields.io/badge/Tauri-v2-24C8DB?logo=tauri&logoColor=white" alt="Tauri v2" />
    <img src="https://img.shields.io/badge/Platform-Windows%2010%2F11%20x64-0078D6?logo=windows&logoColor=white" alt="Windows" />
    <a href="LICENSE"><img src="https://img.shields.io/badge/License-MIT-green.svg" alt="MIT License" /></a>
  </p>

  <p>
    <a href="#screenshots">Screenshots</a> &bull;
    <a href="#why-mydevice">Why MyDevice</a> &bull;
    <a href="#features">Features</a> &bull;
    <a href="#safety--privacy">Safety &amp; Privacy</a> &bull;
    <a href="#architecture">Architecture</a> &bull;
    <a href="#getting-started">Getting Started</a> &bull;
    <a href="CHANGELOG.md">Changelog</a>
  </p>

  <br />

  <img src="docs/screenshots/dashboard.png" alt="MyDevice System Overview Dashboard" width="100%" />
</div>

---

## Screenshots

<table>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/storage.png" alt="Storage & Dev Cleaner" /><br />
      <sub><strong>Safe &amp; Developer Cleaner</strong> — Temp (&gt;24h), browser cache, npm/Cargo/Pip &amp; Windows Update</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/tools.png" alt="System Tools & Privacy Tweaker" /><br />
      <sub><strong>System Tools</strong> — Power Plans, Auto-Booster, S.M.A.R.T., Battery Wattage &amp; Wake-Lock Detective</sub>
    </td>
  </tr>
  <tr>
    <td align="center" width="50%">
      <img src="docs/screenshots/command-palette.png" alt="Command Palette Ctrl+K" /><br />
      <sub><strong>Command Palette (<code>Ctrl+K</code>)</strong> — jump to any page or run quick actions from the keyboard</sub>
    </td>
    <td align="center" width="50%">
      <img src="docs/screenshots/help.png" alt="Help & Guide" /><br />
      <sub><strong>Built-in Guide &amp; Update Checker</strong> — full English &amp; Indonesian support</sub>
    </td>
  </tr>
</table>

---

## Why MyDevice?

Most Windows utilities either bundle ads and upsells, eat hundreds of megabytes of RAM, or make you install five different apps for basic maintenance.

MyDevice combines live hardware monitoring, fast Rust disk tools, safe cleanup, and local security checks in one small native Windows app — free, open-source, and completely local.

| Metric | MyDevice v3.0.1 | Commercial Cleaners | Electron Utilities |
| :--- | :---: | :---: | :---: |
| **Installer Size** | **~3.7 MB (NSIS, LTO)** | 40 – 90 MB | 80 – 150 MB |
| **Idle CPU (`mydevice.exe`)** | **~0.1 – 0.3% (Win32/PDH)** | 1 – 5% + services | 1 – 4% |
| **Background RAM (Tray)** | **~18 MB (Auto-Trim)** | 100 – 300 MB | 180 – 450 MB |
| **Telemetry / Tracking** | **None (100% Local)** | Often included | Varies |
| **Ads / Upsell Popups** | **None** | Frequent | Rare |
| **Disk & Duplicate Engine** | **Rust (`jwalk` + `BLAKE3` + `rayon`)** | Proprietary | Single-threaded JS |
| **Language & Themes** | **EN / ID + Dark/Light + 4 Accents** | Limited | Varies |
| **License** | **MIT Open Source** | Closed source | Varies |

---

## Features

### 1. System Overview & Quick Diagnose
- **1-Click Quick Diagnose ("Why Is My PC Slow / Hot?"):** Checks CPU spikes, thermal throttling, RAM pressure, Disk I/O, low Drive C: space, and heavy startup apps in under 50 ms — with direct fix buttons (*Safe RAM Trim*, *Quick Clean*, *Power Saver*, *Processes*).
- **Live Taskbar Temperature Icon:** Renders a color-coded temperature badge (`<55°C` Blue, `55–74°C` Amber, `>=75°C` Red) right in the Windows System Tray via native PDH thermal counters, with live hover tooltip (Temp, CPU, RAM, GPU, Battery).
- **24-Hour Local History:** Keeps a lightweight local ring buffer (`%LOCALAPPDATA%\MyDevice\telemetry_24h.json`, ~90 KB max) for `1H` / `6H` / `24H` CPU & RAM charts.
- **Hardware & Network Telemetry:** Per-core CPU matrix, RAM/Swap, 64-bit GPU VRAM (`nvidia-smi` + 64-bit Windows Registry for Intel Arc / AMD / iGPU), physical disk Read/Write speeds, Wi-Fi signal/link speed, and live ping.

### 2. Process Manager, Dev Port Killer & App Bandwidth
- **Grouped App View:** Merges multi-process apps (Chrome, Brave, Edge, VS Code, Electron) into a single expandable row showing total RAM, CPU, and PID count.
- **Dev Port Killer:** Lists listening TCP/UDP ports with `DEV` tags (`3000`, `5173`, `8000`, `8080`, `3306`, `5432`, etc.) so stuck dev servers can be closed in one click.
- **Per-App Bandwidth & Firewall Block:** Tracks live I/O throughput and remote hosts per app via Win32 `GetProcessIoCounters`, with 1-click **Block Internet**.
- **Self & System Protection:** Critical Windows processes (`System`, `csrss.exe`, `lsass.exe`, `svchost.exe`, `explorer.exe`) and MyDevice's own WebView2 UI cannot be accidentally killed.

### 3. Storage, File Lock Hunter & Winget App Updater
- **Safe System & Dev Cleaner:** Previews exact sizes before cleaning:
  - `%TEMP%` and `C:\Windows\Temp` with a **24-hour grace period** so active installers and running apps are never disrupted.
  - Browser cache (Chrome, Edge, Brave, Firefox) — **never touches logins, cookies, or bookmarks**.
  - Developer caches (`npm`, `pnpm`, `Yarn`, `Cargo`, `pip`, `uv`, `Gradle`) and Windows Update download cache (safely pauses/restarts `wuauserv` & `BITS` as Admin).
  - **GPU Shader Cache** (`D3DSCache`, `NVIDIA\DXCache`, `AMD\DxCache`) and **Recycle Bin** are strictly opt-in (never auto-checked).
- **File Lock Hunter (`rstrtmgr.dll`, < 5 ms):** Pick any stuck file or folder to immediately see which process is holding a lock, open its path, or close it safely.
- **1-Click Winget App Updater:** Scan outdated Windows apps on demand inside *Installed Apps* and update individually or in batch via official `winget`.
- **Visual Treemap, BLAKE3 Duplicates & Dev Project Junk:** Interactive folder treemap, 3-stage parallel BLAKE3 duplicate finder (protects game/app folders like `Steam`, `Epic`, `Riot` and `.exe`/`.dll`/`.pak` binaries), and scanner for heavy `node_modules`, Rust `target`, `.venv`, and `.next` folders — all deletions go to the Recycle Bin.

### 4. Security Center, DNS Speed Switcher & Hosts Shield
- **Windows Security Audit (0–100):** Checks Defender & third-party antivirus (`SecurityCenter2`), Firewall profiles, UAC (`EnableLUA` & `ConsentPromptBehaviorAdmin`), BitLocker, Windows Update recency, SmartScreen, RDP exposure, and Controlled Folder Access.
- **DNS Speed Switcher & Parallel UDP Benchmark:** Measures live DNS response latency in parallel (pure Rust UDP queries) across Cloudflare (`1.1.1.1`), Cloudflare Malware Shield (`1.1.1.2`), AdGuard Block Ads (`94.140.14.14`), Quad9 (`9.9.9.9`), Google (`8.8.8.8`), and Automatic (DHCP) — switches in 1 click and flushes DNS automatically.
- **Windows Hosts File Shield:** Inspects `System32\drivers\etc\hosts`, separates `local`, `adblock`, and `suspicious` entries (external IP redirects or malware blocking AV/Windows Update), and creates a timestamped backup before neutralizing suspicious lines.
- **Watchdog, Firewall Blocker, LAN & File Scanner:** Real-time alerts on Camera/Mic access or new Startup entries, 1-click Firewall app blocker, local ARP LAN scanner, Threat Radar, Crash/Event Log viewer, and multi-hash File Scanner (MD5, SHA-1, SHA-256, BLAKE3 + Authenticode + optional VirusTotal v3).

### 5. System Tools, Auto-Booster & Battery Pro
- **Auto-Booster (Smart App Rules):** Pick games or heavy apps from your currently running apps (or any `.exe`) to automatically switch to *High Performance*, trim idle RAM, open the Mini HUD, and mute non-critical alerts — then restore everything when closed.
- **Battery Health, Live Wattage & Insomnia Detective:** Displays Design vs. Full Charge capacity (with automatic fallback for modern ACPI/Lenovo laptops), cycle count, real-time discharge/charge wattage (`W`/`mW`) & voltage, plus `powercfg /requests` wake-lock detection to spot what is keeping your laptop awake.
- **SSD S.M.A.R.T. (with Native NVMe Fallback):** Reads drive health, temperature, wear level, and Power-On Hours (including native Win32 NVMe Health Log Page `0x02` fallback when WMI omits Power-On Hours).
- **Privacy Tweaker, Power Plans & HTML Report:** Reversible Windows HKCU privacy toggles, 1-click Power Plan switcher (locale-independent GUID parser), and standalone styled HTML Health Report export.

---

## Safety & Privacy

- **100% Local, Zero Telemetry:** No analytics, no tracking, no accounts. Network requests only happen when you ask for them (ping, DNS benchmark, optional VirusTotal lookup with your own key, Winget update, or GitHub update/release info on the Help page).
- **Hardened Execution:**
  - Strict Content Security Policy (CSP) and isolated Tauri v2 window capabilities.
  - Zero `cmd.exe` calls — file opening and UAC elevation use native Win32 `ShellExecuteW`, and untrusted paths passed to PowerShell are Base64-encoded over `stdin` (`Stdio::piped`).
  - Symlink and NTFS reparse-point (`FILE_ATTRIBUTE_REPARSE_POINT`) protection across cleaner and trash operations, plus OneDrive cloud-only placeholder skipping in Duplicate Finder.
  - All user-triggered file/folder deletions move items to the Windows Recycle Bin (`trash` crate on a dedicated COM STA thread).

---

## Architecture

```mermaid
flowchart LR
    UI["React 18 + TypeScript + Tailwind v4<br/>Frameless UI • Command Palette • EN/ID"] <-->|Tauri v2 Typed IPC| Core["Rust Backend (src-tauri/src)"]
    Core --> Mon["monitor.rs &amp; win_telemetry.rs<br/>Win32/PDH • NVMe SMART • 64-bit GPU • Process Guard"]
    Core --> Diag["diagnostics.rs<br/>&lt;50ms Root-Cause Engine"]
    Core --> Sto["storage.rs &amp; file_lock.rs<br/>jwalk • BLAKE3 • rstrtmgr.dll • Winget • trash"]
    Core --> Sec["security.rs &amp; network_shield.rs<br/>Audit • Firewall • UDP DNS Bench • Hosts Shield"]
    Core --> Tls["tools.rs &amp; i18n.rs<br/>Battery Wattage • Wake-Locks • Powercfg • HTML Report"]
    Core --> Sys["Desktop Shell (lib.rs)<br/>Single-Instance • Tray Temp Icon • Hotkey • Mini HUD"]
```

---

## Shortcuts & System Tray

| Control | Action |
| :--- | :--- |
| `Ctrl + K` | Open Command Palette (navigation & quick actions) |
| `Ctrl + Shift + M` | Global hotkey to show / hide MyDevice from anywhere |
| `Esc` | Close active modal or Command Palette |
| **Tray Left-Click** | Restore and focus main window |
| **Tray Hover** | Live tooltip (`Temp \| CPU % \| RAM \| GPU \| Battery`) |
| **Tray Right-Click** | Open app, Quick Diagnose, Safe RAM Trim, Flush DNS, toggle Mini HUD / Taskbar Temp, Power Plan submenu, or Quit |

---

## Getting Started

### Download (Recommended)
Grab the latest Windows installer (`MyDevice_3.0.1_x64-setup.exe` or `.msi`) with SHA-256 checksums from [GitHub Releases](https://github.com/mosyahi/mydevice/releases/latest).

### Build from Source

**Prerequisites:**
- Windows 10 (1903+) or Windows 11 (x64) with Microsoft Edge WebView2 Runtime
- Rust 1.80+ (`x86_64-pc-windows-msvc`) + Visual Studio 2022 C++ Build Tools
- Node.js 20+ and `npm`

```powershell
# Clone & install frontend deps
git clone https://github.com/mosyahi/mydevice.git
cd mydevice
npm install

# Run in dev mode
npm run tauri dev

# Verify build & unit tests
npm run build
cd src-tauri; cargo check --all-targets; cargo test --lib; cd ..

# Build Windows installers (.exe + .msi)
npm run tauri build
```

Release artifacts are written to `src-tauri/target/release/`:
- **Portable Executable:** `src-tauri/target/release/mydevice.exe`
- **NSIS Installer:** `src-tauri/target/release/bundle/nsis/MyDevice_3.0.1_x64-setup.exe`
- **MSI Installer:** `src-tauri/target/release/bundle/msi/MyDevice_3.0.1_x64_en-US.msi`

---

## Roadmap

- [x] **GitHub Actions CI/CD & Auto-Release** — automated Windows build, unit tests, and SHA-256 release publishing
- [x] **Full EN / ID Localization** — complete English & Indonesian UI, Tray, Mini HUD, backend messages, and HTML reports
- [ ] **Winget & Scoop Manifests** — one-command installation (`winget install mosyahi.mydevice`)
- [ ] **More Native Win32 Migration** — replace remaining PowerShell CIM queries with direct Win32 bindings

---

## Contributing

Bug reports, feature ideas, and pull requests are welcome. Please read [AGENTS.md](AGENTS.md) before opening a PR:

1. Fork the repo and create a branch from `main` (`feat/...`, `fix/...`, `docs/...`).
2. Use [Conventional Commits](https://www.conventionalcommits.org/) (`feat:`, `fix:`, `docs:`, `chore:`).
3. Make sure `npm run build`, `cargo check --all-targets`, and `cargo test --lib` pass cleanly.
4. Open a Pull Request describing what changed and how it was tested.

---

## License

MIT License — see [LICENSE](LICENSE) for details.

Copyright &copy; 2026 **Mosyahi**.
