#!/usr/bin/env bash
# Removes the MyDevice service. The login, the settings and the history are kept unless
# --purge is given.

set -euo pipefail

readonly SERVICE="mydevice.service"
readonly BIN_PATH="/usr/local/bin/mydevice-server"
readonly UNIT_PATH="/etc/systemd/system/mydevice.service"
readonly DROPIN_DIR="/etc/systemd/system/mydevice.service.d"
readonly ENV_PATH="/etc/default/mydevice"
readonly DATA_DIR="/var/lib/mydevice"
readonly SHARE_DIR="/usr/local/share/mydevice"

purge=0
assume_yes=0

usage() {
    cat <<'EOF_USAGE'
Usage: sudo ./uninstall.sh [options]

Stops and removes the systemd service "mydevice" and its program files.

Options:
  --purge     Also delete the login, the 24-hour history (/var/lib/mydevice), the settings
              (/etc/default/mydevice) and your own changes to the unit. This cannot be undone.
  --yes       Do not ask before deleting with --purge.
  -h, --help  Show this help.

A reverse proxy configuration (Caddy, Nginx) and firewall rules you added are not touched.
EOF_USAGE
}

say() { printf '%s\n' "$*"; }
step() { printf '==> %s\n' "$*"; }
die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --purge) purge=1 ;;
        --yes) assume_yes=1 ;;
        -h | --help)
            usage
            exit 0
            ;;
        *) die "unknown option: $1 (see --help)" ;;
    esac
    shift
done

main() {
    [[ "${EUID}" -eq 0 ]] || die "run this script as root:  sudo $0"

    if [[ "$purge" -eq 0 && ! -e "$UNIT_PATH" && ! -e "$BIN_PATH" && ! -e "$SHARE_DIR" ]]; then
        say "MyDevice is not installed. Nothing was changed."
        exit 0
    fi

    if [[ "$purge" -eq 1 && "$assume_yes" -eq 0 ]]; then
        [[ -t 0 ]] || die "--purge deletes data; confirm it with --yes when no terminal is attached"
        say "This deletes the login, the history and the settings of MyDevice:"
        say "  $DATA_DIR"
        say "  $ENV_PATH"
        local answer
        read -r -p "Type yes to delete them: " answer
        [[ "$answer" == "yes" ]] || die "nothing was changed"
    fi

    local has_systemd=0
    if command -v systemctl >/dev/null 2>&1 && [[ -d /run/systemd/system ]]; then
        has_systemd=1
    fi

    if [[ "$has_systemd" -eq 1 ]]; then
        step "Stopping the service"
        # Only the server is stopped. A package job that is running right now finishes.
        systemctl disable --now --quiet "$SERVICE" 2>/dev/null || true
    fi

    step "Removing files"
    rm -f -- "$UNIT_PATH" "$UNIT_PATH.new" "$BIN_PATH" "$BIN_PATH.new"
    rm -rf -- "$SHARE_DIR"
    if [[ "$purge" -eq 1 ]]; then
        rm -rf -- "$DATA_DIR" "$DROPIN_DIR"
        rm -f -- "$ENV_PATH" "$ENV_PATH.new"
    fi

    if [[ "$has_systemd" -eq 1 ]]; then
        systemctl daemon-reload
        systemctl reset-failed "$SERVICE" 2>/dev/null || true
    fi

    local -a kept=()
    local path
    for path in "$DATA_DIR" "$ENV_PATH" "$DROPIN_DIR"; do
        [[ -e "$path" ]] && kept+=("$path")
    done

    say ""
    if [[ "$purge" -eq 1 ]]; then
        say "MyDevice was removed, with its login, history and settings."
    elif [[ "${#kept[@]}" -eq 0 ]]; then
        say "MyDevice was removed."
    else
        say "MyDevice was removed. The login, the history and the settings are kept for a"
        say "later install. To delete them as well:"
        say "  sudo rm -rf ${kept[*]}"
    fi
    say "A reverse proxy configuration and firewall rules for MyDevice are yours to remove."
}

main
