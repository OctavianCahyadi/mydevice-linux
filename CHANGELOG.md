# Changelog

All notable changes to **MyDevice** are documented here.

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
