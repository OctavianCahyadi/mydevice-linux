# Legacy Windows code (reference only)

This folder holds the parts of the original Windows desktop app
([MyDevice by Mosyahi](https://github.com/mosyahi/mydevice), v3.0.1) that have **not** been
ported to the Linux web edition yet. Nothing in here is compiled, shipped or tested any more.

| Path | What it is | Planned port |
| :--- | :--- | :--- |
| `src-tauri/` | Tauri v2 desktop shell and Windows-only Rust backend (Win32, PDH, PowerShell, registry) | Ideas reused in `server/`; the shell itself is not needed |
| `frontend/pages/StoragePage.tsx` | Cleaner, treemap, duplicate finder, installed apps | Phase 2 |
| `frontend/pages/SecurityPage.tsx` | Security audit, firewall, hosts file, watchdog | Phase 3 |
| `frontend/pages/ToolsPage.tsx` | Power plans, battery, S.M.A.R.T., privacy tweaks | Parts in phase 2–3; laptop-only tools are dropped |
| `frontend/pages/HelpPage.tsx` | Original help page | Replaced by `src/pages/HelpPage.tsx` |
| `frontend/components/` | Quick Diagnose modal, treemap, floating HUD widget | Phase 2–3 where useful |
| `frontend/api.ts`, `frontend/types.ts` | Original Tauri IPC client and its types | Replaced by `src/api.ts` and `src/types.ts` |

Each file is deleted from this folder once its Linux replacement lands. The full original
history stays available in Git and in the upstream repository.
