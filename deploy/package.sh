#!/usr/bin/env bash
# Builds the web UI and the server and packs them, together with the install files, into
#   release/mydevice-linux-<version>-<cpu>.tar.gz   (and a .sha256 file next to it)
#
# Unpack the archive on the server and run  sudo ./install.sh  inside it.

set -euo pipefail

REPO_DIR="$(cd "$(dirname "${BASH_SOURCE[0]}")/.." && pwd)"
readonly REPO_DIR

target=""

usage() {
    cat <<'EOF_USAGE'
Usage: deploy/package.sh [--target TRIPLE]

Options:
  --target TRIPLE   Rust target to build for. Use x86_64-unknown-linux-musl (or the aarch64
                    one) for a binary without library dependencies that runs on every Linux
                    distribution; add it first with: rustup target add TRIPLE
                    Default: this machine. Such a binary needs a C library at least as new
                    as the one it was built with.
  -h, --help        Show this help.
EOF_USAGE
}

die() {
    printf 'error: %s\n' "$*" >&2
    exit 1
}

while [[ $# -gt 0 ]]; do
    case "$1" in
        --target)
            [[ $# -ge 2 && -n "$2" ]] || die "--target needs a value"
            target="$2"
            shift 2
            ;;
        -h | --help)
            usage
            exit 0
            ;;
        *) die "unknown option: $1 (see --help)" ;;
    esac
done

for tool in npm cargo tar sha256sum; do
    command -v "$tool" >/dev/null 2>&1 || die "$tool is needed to build the archive"
done

version="$(sed -n -E 's/^version = "([^"]+)"$/\1/p' "$REPO_DIR/server/Cargo.toml" | head -n 1)"
[[ -n "$version" ]] || die "cannot read the version from server/Cargo.toml"

if [[ -n "$target" ]]; then
    cpu="${target%%-*}"
    binary="$REPO_DIR/server/target/$target/release/mydevice-server"
else
    cpu="$(uname -m)"
    binary="$REPO_DIR/server/target/release/mydevice-server"
fi

echo "==> Building the web UI"
(cd "$REPO_DIR" && npm ci && npm run build)
[[ -f "$REPO_DIR/dist/index.html" ]] || die "the web UI build left no dist/index.html"

echo "==> Building the server"
# The web UI in dist/ is embedded into the binary.
(cd "$REPO_DIR/server" && cargo build --release --locked ${target:+--target "$target"})
[[ -f "$binary" ]] || die "the build left no binary at $binary"

name="mydevice-linux-$version-$cpu"
out_dir="$REPO_DIR/release"
stage="$out_dir/$name"

echo "==> Packing $name.tar.gz"
rm -rf -- "$stage"
mkdir -p "$stage"
install -m 0755 "$binary" "$stage/mydevice-server"
install -m 0755 "$REPO_DIR/deploy/install.sh" "$REPO_DIR/deploy/uninstall.sh" "$stage/"
install -m 0644 \
    "$REPO_DIR/deploy/mydevice.service" \
    "$REPO_DIR/deploy/Caddyfile" \
    "$REPO_DIR/deploy/nginx.conf" \
    "$REPO_DIR/deploy/README.md" \
    "$REPO_DIR/LICENSE" \
    "$stage/"

# Files belong to root in the archive: unpacked by root they must not end up owned by
# whatever account built them.
tar -C "$out_dir" --owner=0 --group=0 --numeric-owner --sort=name -czf "$out_dir/$name.tar.gz" "$name"
(cd "$out_dir" && sha256sum "$name.tar.gz" >"$name.tar.gz.sha256")
rm -rf -- "$stage"

echo
echo "Done:"
echo "  $out_dir/$name.tar.gz"
echo "  $out_dir/$name.tar.gz.sha256"
