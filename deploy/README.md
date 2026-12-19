# Install MyDevice on a server

MyDevice runs as one program under systemd. It listens on `127.0.0.1:8787`, so nothing is
reachable from outside until you open an SSH tunnel or put an HTTPS reverse proxy in front.

| File in this folder | Purpose |
| :--- | :--- |
| `install.sh` | Installs or upgrades the service |
| `uninstall.sh` | Removes it again |
| `mydevice.service` | The systemd unit |
| `Caddyfile`, `nginx.conf` | HTTPS reverse proxy, ready to adapt |
| `package.sh` | Builds a release archive (repository only) |

What the installer puts on the machine:

| Path | Content |
| :--- | :--- |
| `/usr/local/bin/mydevice-server` | The program, web UI included |
| `/etc/systemd/system/mydevice.service` | The service |
| `/etc/default/mydevice` | Settings: listen address, log level |
| `/var/lib/mydevice` | The login (password hash) and the 24-hour history, readable by root only |
| `/usr/local/share/mydevice` | The uninstaller, the proxy examples and this guide |

The service runs as root. It needs that to stop any process, change packages, manage services
and the firewall, and read the sign-in log.

## 1. Get the files

**A release archive** is the short way. If the project's
[Releases page](https://github.com/OctavianCahyadi/mydevice-linux/releases) has one, download
the archive for your CPU (`x86_64` or `aarch64`) and its `.sha256` file, then:

```bash
sha256sum -c mydevice-linux-0.1.0-x86_64.tar.gz.sha256
```

```bash
tar -xzf mydevice-linux-0.1.0-x86_64.tar.gz
```

```bash
cd mydevice-linux-0.1.0-x86_64
```

**Or build the archive yourself**, on your own computer or in CI. A small VPS is a poor place
to compile. You need Rust 1.95 or newer, Node.js 20 or newer and `build-essential`:

```bash
rustup target add x86_64-unknown-linux-musl
```

```bash
deploy/package.sh --target x86_64-unknown-linux-musl
```

```bash
scp release/mydevice-linux-*.tar.gz user@your-server:
```

The `musl` target gives a binary without library dependencies: it runs on every Linux
distribution of that CPU type. Without `--target` the binary is built for the machine you
are on and needs a C library at least as new as that machine's.

**Or build on the server itself**: follow "Build" in the main README, then run
`sudo deploy/install.sh` from the repository. It picks up `server/target/release/mydevice-server`.

## 2. Install

```bash
sudo ./install.sh
```

The installer downloads nothing. It:

1. checks that the binary runs on this machine and that the port is free,
2. asks for the password of the web UI (first install only),
3. copies the program, the unit and the settings file,
4. enables and starts the service, and waits until it answers.

If a check fails or no password is saved, nothing has been installed yet.

| Option | Meaning |
| :--- | :--- |
| `--port PORT` | Listen on `127.0.0.1:PORT` instead of 8787 |
| `--username NAME` | Login name for a new account (default `admin`) |
| `--password-stdin` | Read the password from standard input, for scripts |
| `--set-password` | Ask for a new password although a login exists |
| `--binary PATH` | Install this binary instead of the one found next to the script |

Without a terminal (Ansible, cloud-init) pass the password on standard input. Read it from a
secret store, not from a file in the repository:

```bash
printf '%s\n' "$MYDEVICE_PASSWORD" | sudo ./install.sh --password-stdin
```

Running the installer again is safe. The login, the settings file and the history are kept.

## 3. Open the web UI

### SSH tunnel

Nothing is exposed and nothing more has to be installed. Run this on your own computer, then
open <http://localhost:8787>:

```bash
ssh -L 8787:127.0.0.1:8787 user@your-server
```

### HTTPS with Caddy

Caddy gets and renews the certificate by itself. Point a DNS name at the server, then add the
block from [`Caddyfile`](Caddyfile) to `/etc/caddy/Caddyfile` with your name in it:

```bash
sudo apt install caddy
```

```bash
sudo systemctl reload caddy
```

### HTTPS with Nginx

[`nginx.conf`](nginx.conf) has the complete site and the steps as comments at the top:
get the certificate with `certbot`, save the file under `/etc/nginx/sites-available/`,
enable it and reload Nginx.

The three `X-Forwarded-*` lines in it matter. MyDevice believes these headers only when the
request comes from the same machine, and uses them for the login rate limit, the `Secure`
cookie flag and the firewall lockout guard.

### Firewall

Open the proxy's ports, not MyDevice's own:

```bash
sudo ufw allow 80,443/tcp
```

Port 8787 stays closed. The Firewall tab of MyDevice refuses changes that would block SSH,
the port you are reaching the web UI on (with a proxy on this machine: the proxy's port) or
your own address.

### Let only your own addresses in

A login page that the whole internet can reach gets password guesses all day. If you always
come from the same addresses, allow only those. Both proxy files have the lines for it,
commented out. With an SSH tunnel there is nothing to do.

### Another proxy in front (Cloudflare, a load balancer)

MyDevice takes the last address in `X-Forwarded-For`, which is the one your local proxy saw.
Behind a second proxy that is the second proxy's address for every visitor, and one person's
wrong passwords would lock out everybody. Tell the local proxy which addresses belong to the
outer one, so that it passes on the real visitor address: `trusted_proxies` in Caddy,
`set_real_ip_from` and `real_ip_header` in Nginx.

### Not supported

The web UI needs a host name of its own (`monitor.example.com`). It cannot live under a path
of another site (`example.com/monitor/`).

## 4. Day to day

| Task | Command |
| :--- | :--- |
| Status | `systemctl status mydevice` |
| Log | `journalctl -u mydevice` (every change made through the UI is written there with the user name) |
| Restart | `sudo systemctl restart mydevice` |
| Change the password | `sudo mydevice-server set-password` (signs out all sessions within a minute, no restart) |
| Change the port | `sudo ./install.sh --port 9000`, or edit `/etc/default/mydevice` and restart |
| Upgrade | Unpack the new archive and run `sudo ./install.sh` in it |
| Back up | `/var/lib/mydevice` and `/etc/default/mydevice` |
| Remove | `sudo /usr/local/share/mydevice/uninstall.sh` (add `--purge` to delete the login, history and settings too) |

A restart or an upgrade does not interrupt a package job that is running; apt and dpkg finish
their work. The page loses the output of that job, because the new server process does not
know it.

Your own changes to the unit belong in a drop-in, which upgrades leave alone:

```bash
sudo systemctl edit mydevice
```

## 5. Why the unit looks the way it does

- **`KillMode=process`** must stay. A package job started from the web UI runs inside the
  service. The default kill mode would stop it together with the server and leave dpkg
  half-way through an upgrade.
- **`OOMPolicy=continue`** keeps the service and a running job alive when the kernel kills one
  process of the unit for lack of memory.
- **`Restart=on-failure` with a start limit**: a crashed server comes back after five seconds.
  With a setting that cannot work, systemd gives up after five tries within 30 seconds, and
  `systemctl status mydevice` shows why.
- **`TimeoutStopSec=15`** is only a backstop. The server ends by itself within ten seconds of a
  stop signal, also when a request or a disk scan is still running.
- **No sandbox options** (`ProtectSystem=`, `PrivateTmp=`, `NoNewPrivileges=`, …). The server
  manages packages, services, the firewall and files of the whole machine, and package
  scripts started from it would inherit every restriction. What protects it is the login,
  the localhost-only listen address and HTTPS in front.

## Troubleshooting

| What you see | What to do |
| :--- | :--- |
| `port 8787 is in use already` | Another program has the port, often a MyDevice server started by hand. Stop it, or install with `--port`. |
| `the service did not come up` | The installer prints the last log lines. More: `journalctl -u mydevice -n 50` |
| `cannot run on this machine` | The binary is for another CPU type, was built against a newer C library (use the `musl` build), or lies in a folder mounted `noexec`. |
| "Too many attempts" for everybody at once | The proxy does not pass the visitor's address. Check the `X-Forwarded-For` line, and see "Another proxy in front". |
| `start-limit-hit` after several restarts in a row | systemd stops trying after five starts within 30 seconds. Run `sudo systemctl reset-failed mydevice`, then start it again. |
| Forgotten password | `sudo mydevice-server set-password` |
| `Found left-over process … (apt-get)` in the journal after a restart | Harmless: a package job that outlived the restart, as intended. |
