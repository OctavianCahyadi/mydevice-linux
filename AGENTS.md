# MyDevice Engineering & GitHub Flow Rules

This repository follows strict open-source engineering, security, and GitHub Flow standards. Both human contributors and AI coding agents MUST follow these rules.

The project is the Linux web edition of MyDevice: a Rust server (`server/`) that serves a React web UI (`src/`). Code under `legacy/` is the original Windows desktop app and is kept as reference only.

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
  - Handle non-root permissions gracefully without crashing.
  - Write an audit line with `tracing` that names the signed-in user and the target.
- Never log passwords, session tokens, or cookie values.

## 4. Mandatory Self-Review & Verification Before Commit
Before staging and committing any change:
1. Run `git status` and `git diff` to audit every modified and untracked file.
2. Verify frontend typecheck & build: `npm run build` (`tsc && vite build`).
3. Verify the Rust server inside `server/`: `cargo fmt --check`, `cargo check --all-targets`, `cargo clippy --all-targets -- -D warnings`, and `cargo test`.
4. Test runtime behavior on Linux in a real browser against a running `mydevice-server` when modifying the UI, authentication, or system APIs.
5. Keep diffs focused and cleanly scoped to the current branch's purpose.
