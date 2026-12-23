#!/usr/bin/env bash
# The DuckDB library a development build links: the official release for this
# host, downloaded once, verified against the digest pinned here, unpacked
# under target/dev-duckdb/<version>/<platform> and pointed at by
# target/dev-duckdb/<version>/current, which `.cargo/config.toml` hands to
# cargo (a new version is a new path, so no build links the old library).
# `env` prints the variables it would set for cargo, one NAME=value a line:
# cargo xtask sets them on the builds it starts. The other actions run cargo
# with them (and, on musl, the flags a dynamic DuckDB needs).
set -euo pipefail
case "${1:-}" in
    run|test|build|check|clippy|env) action=$1; shift ;;
    *) echo 'usage: scripts/dev-analytics.sh {run|test|build|check|clippy|env} [cargo arguments]' >&2; exit 2 ;;
esac
cd "$(dirname "$0")/.."
version=2.0.1
host=$(rustc -vV | sed -n 's/^host: //p')
case "$host" in
    x86_64-unknown-linux-gnu)
        platform=linux-amd64
        digest=e25502612fed533a243b61f23a2a574daad030e7e88906222a5f0ab30d06769e ;;
    aarch64-unknown-linux-gnu)
        platform=linux-arm64
        digest=811e8b4d0226f5e531f583aadc798070ffb33b350e3823be563a2ebeb2c68593 ;;
    x86_64-unknown-linux-musl)
        platform=linux-amd64-musl
        digest=8c6309a332e9839e00eb766ea90e671b1e46b186a94f4aae69d3593ea16709a6 ;;
    aarch64-unknown-linux-musl)
        platform=linux-arm64-musl
        digest=229e78f13ba9ca71c75a537dc950b5908b492b18d0fdc1b894d308b28ea3cc75 ;;
    x86_64-apple-darwin)
        platform=osx-amd64
        digest=e12f174ef01575590ec6e27a5d475308680a9e15292691623d9848c0fc5a9ba8 ;;
    aarch64-apple-darwin)
        platform=osx-arm64
        digest=d71e4800350f1135bc3f80a2e5cbcc01e199ca03759edf5a376db308b514b341 ;;
    *) echo "No pinned DuckDB library for $host" >&2; exit 1 ;;
esac

# The checkout's own path, as cargo resolves `.cargo/config.toml` against it:
# a target/ that is a symlink is not followed, or the two would differ.
cache="$(pwd -P)/target/dev-duckdb/$version"
mkdir -p "$cache"
name="duckdb-shared-libs-$platform.tar.gz"
archive="$cache/$name"
verify() {
    if command -v sha256sum >/dev/null; then
        printf '%s  %s\n' "$digest" "$1" | sha256sum -c - >&2
    else
        printf '%s  %s\n' "$digest" "$1" | shasum -a 256 -c - >&2
    fi
}
if [[ ! -f $archive ]]; then
    part=$(mktemp "$cache/.download.XXXXXXXX")
    trap 'rm -f -- "$part"' EXIT
    curl -fsSL --proto '=https' --proto-redir '=https' --max-time 180 \
        "https://github.com/duckdb/duckdb/releases/download/v$version/$name" -o "$part"
    verify "$part"
    mv "$part" "$archive"
else
    verify "$archive"
fi
unpacked_dir="$cache/$platform"
unset DUCKDB_STATIC
# Unpacked once, whole, then renamed into place: the binaries built against
# the library load it from there, so a later run must not rewrite it.
if [[ ! -d $unpacked_dir ]]; then
    unpacked=$(mktemp -d "$cache/.unpack.XXXXXXXX")
    trap 'rm -rf -- "$unpacked"' EXIT
    tar -xzf "$archive" -C "$unpacked"
    mv "$unpacked" "$unpacked_dir"
    # When another run renamed its copy first, mv put this one inside it.
    rm -rf -- "${unpacked_dir:?}/${unpacked##*/}"
fi
# The one path every build names, plain cargo (through .cargo/config.toml)
# and this script alike: a different value would rerun DuckDB's build script
# and relink every binary each time a build switched between them.
current="$cache/current"
if [[ $(readlink "$current" 2>/dev/null) != "$platform" ]]; then
    ln -sfn "$platform" "$current"
fi
export DUCKDB_LIB_DIR="$current"
export DUCKDB_INCLUDE_DIR="$current"
exported=(DUCKDB_LIB_DIR DUCKDB_INCLUDE_DIR)
case "$host" in
    *-musl)
        export RUSTFLAGS="${RUSTFLAGS:-} -C target-feature=-crt-static"
        exported+=(RUSTFLAGS) ;;
esac
if [[ $action == env ]]; then
    for name in "${exported[@]}"; do
        printf '%s=%s\n' "$name" "${!name}"
    done
    exit 0
fi
exec cargo "$action" --locked "$@"
