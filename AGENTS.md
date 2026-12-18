# MyDevice Engineering & GitHub Flow Rules

This repository follows strict open-source engineering, security, and GitHub Flow standards. Both human contributors and AI coding agents MUST follow these rules.

The project is the Linux web edition of MyDevice: a Rust server (`server/`) that serves a React web UI (`src/`). `deploy/` holds the systemd unit, the install scripts and the reverse proxy configurations. Code under `legacy/` is the original Windows desktop app and is kept as reference only.

## 1. Branching Strategy (GitHub Flow)
- **NEVER push directly to `main`** after the initial repository setup.
- Always create a dedicated branch from the latest `main` before making changes:
  - `feat/<short-description>` — new features or enhancements
  - `fix/<short-description>` — bug fixes and security/accuracy fixes
  - `docs/<short-description>` — documentation-only updates
  - `refactor/<short-description>` — code restructuring without behavior changes
  - `chore/<short-description>` — tooling, dependencies, CI/CD, maintenance
- Merge changes into `main` only via Pull Request after verification.

## 2. Commit Message Convention (Conventional Commits)
Use clear, atomic Conventional Commits:
- `feat(scope): add ...`
- `fix(scope): resolve ...`
- `docs(scope): update ...`
- `refactor(scope): simplify ...`
- `perf(scope): optimize ...`
- `chore(scope): configure ...`

## 3. Security & Privacy First
- **Never commit** `.env`, credentials, API keys, tokens, private keys, password hashes (`auth.json`), or personal logs.
- The web UI is reachable over the network, so every API route except `/api/health` and `/api/auth/login` MUST require an authenticated session, and every state-changing route MUST go through the CSRF header check.
- Do not weaken the defaults (localhost bind, session lifetime, cookie flags, login rate limit, security headers) without a security review in the Pull Request.
- All system-modifying features (process killer, cleaner, package, service and firewall actions) MUST:
  - Prefer safe/reversible operations where possible (`SIGTERM` before `SIGKILL`, `apt-get remove` instead of `purge`).
  - Where no reversible form exists (a server has no trash, so a file delete or a cleaner run is permanent), show the target and its size first, require an explicit confirmation in the UI, and check again on the server right before acting (package plan, file size and modification time).
  - Validate inputs strictly. Never build a shell command string from user input: pass arguments as a list to `std::process::Command` and never go through `sh -c`.
  - Keep the protected-process rules (PID 1, kernel threads, the server itself, core systemd services, the main SSH daemon) intact.
  - Keep the protected-package rules (essential and required packages, package manager, init, SSH server, boot loader, running kernel) and the delete-protected locations (system and service directories, the server's own files) intact.
  - Never follow symbolic links when deleting, and never leave the file system or the fixed directory list a cleaner category starts from.
  - Keep the protected-unit rules intact: SSH, D-Bus, networking, ufw, the `systemd-*` core services, login consoles, user sessions and the server's own unit may be started or enabled, never stopped, restarted or disabled. Unit names are checked against a strict pattern and against what systemd knows before `systemctl` runs.
  - Keep the firewall lockout guards intact: refuse a rule or a delete that would block an SSH port, the web UI port or the administrator's own address, verify the result after `ufw enable`, and switch the firewall off again when SSH or the web UI would be blocked. The web UI port is the server's own port for a direct connection and the proxy's port behind a reverse proxy on the same machine.
  - Handle non-root permissions gracefully without crashing.
  - Write an audit line with `tracing` that names the signed-in user and the target.
- Never log passwords, session tokens, or cookie values.
- Never send password hashes, private keys or whole public keys to the browser. `/etc/shadow` is read only to tell "set", "locked" and "empty" apart.
- SSH settings, accounts, `authorized_keys`, cron jobs and timers are view only. Show the fix as text; do not add write access to them without a security review in the Pull Request.
- A security check that cannot read its source reports "unknown". It must never report a pass for something it did not see.
- Believe `X-Forwarded-For`, `X-Forwarded-Proto`, `X-Forwarded-Port` and the forwarded host name only when the TCP peer is this machine itself. Use them for the login rate limit, the `Secure` cookie flag and the firewall lockout guard, never to decide whether a request is authenticated.
- Deployment files (`deploy/`):
  - The systemd unit keeps `KillMode=process`: a package job must survive a stop, restart or upgrade of the server. Do not add sandbox options that package scripts started by the server would inherit (`ProtectSystem=`, `PrivateTmp=`, `NoNewPrivileges=`, …) without testing a real package upgrade.
  - The installer keeps the server on `127.0.0.1`. It downloads nothing, never runs the settings file as a script, never prints or stores the password, and does every check that can fail before it changes the machine.
  - The scripts create and delete only their own fixed paths. Deleting the login, the history or the settings needs `--purge` and a confirmation.
  - The proxy configurations replace a visitor's `X-Forwarded-For` instead of appending to it, and send HSTS.

## 4. Mandatory Self-Review & Verification Before Commit
Before staging and committing any change:
1. Run `git status` and `git diff` to audit every modified and untracked file.
2. Verify frontend typecheck & build: `npm run build` (`tsc && vite build`).
3. Verify the Rust server inside `server/`: `cargo fmt --check`, `cargo check --all-targets`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`.
4. Test runtime behavior on Linux in a real browser against a running `mydevice-server` when modifying the UI, authentication, or system APIs.
5. When a file under `deploy/` changes: `shellcheck deploy/*.sh`, then install, upgrade and uninstall on a machine with systemd (a privileged container will do). A change to the unit also needs a service restart in the middle of a real package job.
6. Keep diffs focused and cleanly scoped to the current branch's purpose.
