#!/usr/bin/env bash
# Installs or upgrades MyDevice for Linux as a systemd service.
#
# The script downloads nothing. It installs the mydevice-server binary that lies next to it
# (release archive) or the one built in this repository (server/target/release).

set -euo pipefail

readonly SERVICE="mydevice.service"
readonly BIN_PATH="/usr/local/bin/mydevice-server"
readonly UNIT_PATH="/etc/systemd/system/mydevice.service"
readonly ENV_PATH="/etc/default/mydevice"
readonly DATA_DIR="/var/lib/mydevice"
# The uninstaller, the proxy examples and the guide stay here after the download is deleted.
readonly SHARE_DIR="/usr/local/share/mydevice"
readonly DEFAULT_PORT=8787
readonly PASSWORD_ATTEMPTS=3

SCRIPT_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")" && pwd)"
readonly SCRIPT_DIR

binary=""
port=""
username=""
password_stdin=0
change_password=0

usage() {
    cat <<'EOF'
Usage: sudo ./install.sh [options]

Installs MyDevice as the systemd service "mydevice", or upgrades an existing installation.
Running it again is safe: the login, the settings and the history are kept.

Options:
  --binary PATH       The mydevice-server binary to install. Default: the one next to this
                      script, then server/target/release/mydevice-server of the repository.
  --port PORT         Listen on 127.0.0.1:PORT (default 8787, or what is configured already).
  --username NAME     Login name for a new account (default: admin).
  --password-stdin    Read the password from standard input instead of asking for it.
  --set-password      Ask for a new password even when a login exists already.
  -h, --help          Show this help.

The server listens on 127.0.0.1 only. To reach it from outside, use an SSH tunnel or an HTTPS
reverse proxy. Ready-made configurations for Caddy and Nginx lie next to this script.
EOF
}

say() { printf '%s\n' "$*"; }
step() { printf '==> %s\n' "$*"; }
die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

need_value() {
    [[ $# -ge 2 && -n "$2" ]] || die "option $1 needs a value (see --help)"
}

parse_args() {
    while [[ $# -gt 0 ]]; do
        case "$1" in
            --binary)
                need_value "$@"
                binary="$2"
                shift 2
                ;;
            --port)
                need_value "$@"
                port="$2"
                shift 2
                ;;
            --username)
                need_value "$@"
                username="$2"
                shift 2
                ;;
            --password-stdin)
                password_stdin=1
                shift
                ;;
            --set-password)
                change_password=1
                shift
                ;;
            -h | --help)
                usage
                exit 0
                ;;
            *)
                die "unknown option: $1 (see --help)"
                ;;
        esac
    done

    if [[ -n "$port" ]]; then
        if [[ ! "$port" =~ ^[0-9]{1,5}$ ]] || ((10#$port < 1 || 10#$port > 65535)); then
            die "--port must be a number between 1 and 65535"
        fi
        port=$((10#$port))
    fi
}

check_system() {
    [[ "$(uname -s)" == "Linux" ]] || die "this installer is for Linux"
    [[ "${EUID}" -eq 0 ]] || die "run this script as root:  sudo $0"
    if [[ ! -d /run/systemd/system ]] || ! command -v systemctl >/dev/null 2>&1; then
        die "systemd is not running on this machine (a container?). MyDevice needs a system
       with systemd; without it, start the server by hand: mydevice-server --help"
    fi
}

locate_files() {
    if [[ -z "$binary" ]]; then
        local candidate
        for candidate in \
            "$SCRIPT_DIR/mydevice-server" \
            "$SCRIPT_DIR/../server/target/release/mydevice-server"; do
            if [[ -f "$candidate" ]]; then
                binary="$candidate"
                break
            fi
        done
    fi
    [[ -n "$binary" ]] || die "no mydevice-server binary found.
       Build it first (see the README: npm ci, npm run build, cargo build --release),
       or name it with --binary PATH"
    [[ -f "$binary" ]] || die "$binary does not exist"
    # A bare file name would be looked up in PATH when it is run, and another file could answer.
    [[ "$binary" == */* ]] || binary="./$binary"
    [[ -f "$SCRIPT_DIR/mydevice.service" ]] || die "mydevice.service is missing next to this script"

    # Running the binary proves that it fits this machine (CPU type, C library).
    local output
    if ! output="$("$binary" --version 2>&1)"; then
        die "$binary cannot run on this machine: ${output:-no output}
       (wrong CPU type, or the folder does not allow programs to run)"
    fi
    [[ "$output" == mydevice-server\ * ]] || die "$binary is not a mydevice-server binary"
    new_version="${output#mydevice-server }"
}

# The value of MYDEVICE_BIND in the settings file, or nothing. The file is read as text and
# never run as a script.
configured_bind() {
    [[ -f "$ENV_PATH" ]] || return 0
    sed -n -E 's/^[[:space:]]*MYDEVICE_BIND=[[:space:]]*//p' "$ENV_PATH" |
        tail -n 1 | tr -d "\"' \t\r"
}

# Decides the address the service will listen on and where the health check connects to.
plan_address() {
    local bind
    if [[ -n "$port" ]]; then
        bind="127.0.0.1:$port"
    else
        bind="$(configured_bind)"
        [[ -n "$bind" ]] || bind="127.0.0.1:$DEFAULT_PORT"
    fi
    [[ "$bind" =~ ^(.+):([0-9]{1,5})$ ]] || die "cannot understand MYDEVICE_BIND=$bind in $ENV_PATH"
    listen_address="$bind"
    listen_port="${BASH_REMATCH[2]}"
    local host="${BASH_REMATCH[1]}"
    host="${host#[}"
    host="${host%]}"
    case "$host" in
        0.0.0.0) check_host="127.0.0.1" ;;
        ::) check_host="::1" ;;
        *) check_host="$host" ;;
    esac
    case "$host" in
        127.* | ::1) local_only=1 ;;
        *) local_only=0 ;;
    esac
}

service_is_active() { systemctl is-active --quiet "$SERVICE"; }

# Refuses before anything is changed when another program holds the port: the service could
# never start there.
check_port_is_free() {
    # The service itself on its current port is not in the way.
    if service_is_active; then
        local current
        current="$(configured_bind)"
        [[ -n "$current" ]] || current="127.0.0.1:$DEFAULT_PORT"
        [[ "${current##*:}" == "$listen_port" ]] && return 0
    fi
    command -v ss >/dev/null 2>&1 || return 0
    local holder
    holder="$(ss -H -ltnp "sport = :$listen_port" 2>/dev/null || true)"
    [[ -n "$holder" ]] || return 0
    say "$holder" >&2
    die "port $listen_port is in use already (shown above).
       If that is a MyDevice server you started by hand, stop it first.
       Otherwise pick another port with --port"
}

has_login() { [[ -s "$DATA_DIR/auth.json" ]]; }

# Fails before anything is changed when a password is needed and cannot be asked for.
check_password_input() {
    needs_password=0
    if ! has_login || [[ "$change_password" -eq 1 ]]; then
        needs_password=1
    fi
    if [[ "$needs_password" -eq 1 && "$password_stdin" -eq 0 && ! -t 0 ]]; then
        die "a password is needed, but there is no terminal to ask for it.
       Pass it on standard input with --password-stdin"
    fi
    if [[ "$needs_password" -eq 0 && ( -n "$username" || "$password_stdin" -eq 1 ) ]]; then
        say "note: a login exists already and is kept. Use --set-password to change it."
    fi
}

set_password() {
    [[ "$needs_password" -eq 1 ]] || return 0
    step "Setting the login"
    install -d -m 0700 -o root -g root "$DATA_DIR"

    local -a args=(--data-dir "$DATA_DIR" set-password)
    [[ -n "$username" ]] && args+=(--username "$username")

    if [[ "$password_stdin" -eq 1 ]]; then
        "$binary" "${args[@]}" --password-stdin >/dev/null ||
            die "the login was not saved (see the message above). Nothing else was changed."
        return 0
    fi

    say "Choose the password for the web UI."
    local attempt
    for ((attempt = 1; attempt <= PASSWORD_ATTEMPTS; attempt++)); do
        if "$binary" "${args[@]}" >/dev/null; then
            return 0
        fi
        [[ "$attempt" -lt "$PASSWORD_ATTEMPTS" ]] && say "Try again."
    done
    die "the login was not saved. Nothing else was changed; run the installer again."
}

install_files() {
    step "Installing files"
    old_version=""
    if [[ -x "$BIN_PATH" ]]; then
        old_version="$("$BIN_PATH" --version 2>/dev/null || true)"
        old_version="${old_version#mydevice-server }"
    fi

    # Copy first, then rename: the running server keeps its old file until it restarts, and
    # a half-written binary is never in place.
    install -d -m 0755 "$(dirname "$BIN_PATH")"
    install -m 0755 -o root -g root "$binary" "$BIN_PATH.new"
    mv -f "$BIN_PATH.new" "$BIN_PATH"

    install -m 0644 -o root -g root "$SCRIPT_DIR/mydevice.service" "$UNIT_PATH.new"
    mv -f "$UNIT_PATH.new" "$UNIT_PATH"

    install -d -m 0700 -o root -g root "$DATA_DIR"
    write_settings

    install -d -m 0755 -o root -g root "$SHARE_DIR"
    local name
    for name in uninstall.sh Caddyfile nginx.conf README.md LICENSE; do
        [[ -f "$SCRIPT_DIR/$name" ]] || continue
        local mode=0644
        [[ "$name" == *.sh ]] && mode=0755
        install -m "$mode" -o root -g root "$SCRIPT_DIR/$name" "$SHARE_DIR/$name"
    done
}

write_settings() {
    if [[ ! -f "$ENV_PATH" ]]; then
        install -d -m 0755 "$(dirname "$ENV_PATH")"
        cat >"$ENV_PATH.new" <<EOF
# Settings for mydevice.service. After a change:  sudo systemctl restart mydevice

# Address and port the web UI listens on. Keep it on 127.0.0.1 and reach the UI through an
# SSH tunnel or an HTTPS reverse proxy. On any other address the password and the session
# cookie travel unencrypted.
MYDEVICE_BIND=$listen_address

# Log detail: error, warn, info, debug or trace.
#MYDEVICE_LOG_LEVEL=info
EOF
        chmod 0644 "$ENV_PATH.new"
        mv -f "$ENV_PATH.new" "$ENV_PATH"
        return 0
    fi
    [[ -n "$port" ]] || return 0
    # Only the one line changes; everything else in the file stays as the administrator wrote it.
    if grep -q -E '^[[:space:]]*MYDEVICE_BIND=' "$ENV_PATH"; then
        sed -i -E "s|^[[:space:]]*MYDEVICE_BIND=.*|MYDEVICE_BIND=$listen_address|" "$ENV_PATH"
    else
        printf '\nMYDEVICE_BIND=%s\n' "$listen_address" >>"$ENV_PATH"
    fi
}

start_service() {
    step "Starting the service"
    systemctl daemon-reload
    systemctl enable --quiet "$SERVICE"
    # Forget earlier failed starts: they must not count against this one.
    systemctl reset-failed "$SERVICE" 2>/dev/null || true
    # A package job that is running right now is not interrupted (KillMode=process).
    if service_is_active; then
        systemctl restart "$SERVICE" || true
    else
        systemctl start "$SERVICE" || true
    fi
}

# One request to /api/health, without needing curl or wget.
health_ok() {
    # shellcheck disable=SC2016  # $1 and $2 belong to the inner shell
    timeout 3 bash -c '
        exec 3<>"/dev/tcp/$1/$2" || exit 1
        printf "GET /api/health HTTP/1.0\r\nHost: localhost\r\n\r\n" >&3
        grep -q "\"status\":\"ok\"" <&3
    ' _ "$check_host" "$listen_port" 2>/dev/null
}

wait_until_healthy() {
    local attempt
    for ((attempt = 0; attempt < 30; attempt++)); do
        if service_is_active && health_ok; then
            return 0
        fi
        sleep 0.5
    done
    say "" >&2
    journalctl -u "$SERVICE" -n 15 --no-pager -o cat >&2 2>/dev/null || true
    die "the service did not come up on $listen_address (its last log lines are above).
       More: systemctl status mydevice"
}

print_summary() {
    local host
    host="$(hostname -f 2>/dev/null || hostname 2>/dev/null || echo your-server)"
    say ""
    if [[ -z "$old_version" ]]; then
        say "MyDevice $new_version is installed and running."
    elif [[ "$old_version" == "$new_version" ]]; then
        say "MyDevice $new_version was installed again and is running."
    else
        say "MyDevice was upgraded from $old_version to $new_version and is running."
    fi
    say ""
    say "  Service    mydevice (starts at boot)   status: systemctl status mydevice"
    say "  Listens    $listen_address"
    say "  Settings   $ENV_PATH"
    say "  Data       $DATA_DIR (login, 24-hour history)"
    say "  Logs       journalctl -u mydevice"
    say "  Password   sudo mydevice-server set-password"
    say "  Remove     sudo $SHARE_DIR/uninstall.sh"
    say ""
    if [[ "$local_only" -eq 1 ]]; then
        say "The web UI is not reachable from outside yet. Two ways to open it:"
        say ""
        say "  1. SSH tunnel. Run this on your own computer, then open http://localhost:$listen_port"
        say "       ssh -L $listen_port:127.0.0.1:$listen_port <user>@$host"
        say ""
        say "  2. HTTPS with your own domain: see README.md, Caddyfile and nginx.conf in"
        say "       $SHARE_DIR"
    else
        say "WARNING: $listen_address is not a local address. Without an HTTPS proxy in front,"
        say "the password and the session cookie travel unencrypted. See $ENV_PATH"
    fi
}

main() {
    parse_args "$@"
    check_system
    locate_files
    plan_address
    check_port_is_free
    check_password_input
    set_password
    install_files
    start_service
    wait_until_healthy
    print_summary
}

main "$@"
