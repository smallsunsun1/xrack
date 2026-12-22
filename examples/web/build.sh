#!/usr/bin/env bash
# Build a self-contained static site, including wasm-bindgen's JS snippets.
set -euo pipefail
cd "$(dirname "$0")/../.."
target=wasm32-unknown-unknown
mode=${1:-full}
case "$mode" in
    full|2d|2d-gl|contract|all) ;;
    *) echo "Usage: $0 [full|2d|2d-gl|contract|all]" >&2; exit 2 ;;
esac
export CARGO_TARGET_DIR="${CARGO_TARGET_DIR:-$PWD/.tools/cargo-build/web}"
if ! rustup target list --installed | grep -qx "$target"; then
    rustup target add "$target"
fi
if [[ -z "${XRACKC:-}" ]]; then
    export CARGO_BAZEL_ISOLATED=false
    bazel build --config=fast-ui --lockfile_mode=error //crates/xrack-compiler:xrackc
    XRACKC="$(bazel info --config=fast-ui --lockfile_mode=error bazel-bin)/crates/xrack-compiler/xrackc"
    export XRACKC
fi
[[ -x "$XRACKC" ]] || { echo "Set XRACKC to the absolute path of the host compiler" >&2; exit 1; }
# The CLI and the wasm-bindgen library must agree on their schema version.
version=$(awk '/^name = "wasm-bindgen"$/ { getline; gsub(/"/, "", $3); print $3; exit }' Cargo.lock)
export PATH="$PWD/.tools/wasm-sdk/bin:$PATH"
if [[ "$(wasm-bindgen --version 2>/dev/null || true)" != "wasm-bindgen $version" ]]; then
    cargo install --locked --root "$PWD/.tools/wasm-sdk" --bin wasm-bindgen --version "=$version" wasm-bindgen-cli
fi
# Keep panic locations useful without embedding the build machine's paths.
# Cargo encodes individual flags with a unit separator so paths can contain spaces.
append_remap() {
    local flag="--remap-path-prefix=$1=$2"
    if [[ -n "${CARGO_ENCODED_RUSTFLAGS:-}" ]]; then
        CARGO_ENCODED_RUSTFLAGS+=$'\x1f'
    fi
    CARGO_ENCODED_RUSTFLAGS+="$flag"
}
if [[ -z "${CARGO_ENCODED_RUSTFLAGS+x}" ]]; then
    CARGO_ENCODED_RUSTFLAGS="${RUSTFLAGS:-}"
    CARGO_ENCODED_RUSTFLAGS="${CARGO_ENCODED_RUSTFLAGS// /$'\x1f'}"
fi
# rustc prefers the last matching mapping.
append_remap "$HOME" /home
append_remap "$PWD" /xrack
append_remap "${CARGO_HOME:-$HOME/.cargo}/registry/src" /deps
append_remap "$(rustc --print sysroot)" /rust
append_remap "$CARGO_TARGET_DIR" /build
export CARGO_ENCODED_RUSTFLAGS

# Seed each independent consumer with the repository dependency versions.
build_wasm() {
    local package=$1 name=$2 site=$3
    shift 3
    if [[ ! -e "$package/Cargo.lock" ]]; then cp Cargo.lock "$package/Cargo.lock"; fi
    cargo build --release --manifest-path "$package/Cargo.toml" --target "$target" "$@"
    wasm-bindgen --target web --remove-name-section --out-dir "$site" \
        "$CARGO_TARGET_DIR/$target/release/$name.wasm"
}
build_site() {
    local mode=$1 site=examples/web/pkg
    shift
    if [[ "$mode" != full ]]; then site="examples/web/pkg-$mode"; fi
    build_wasm examples/web xrack_web_example "$site" "$@"
    cp examples/web/index.html examples/web/Hack-Regular.txt "$site/"
    cp crates/xrack/src/web/{host.js,worker.js,worker.d.ts} examples/web/entry.js "$site/"
    if [[ "$mode" == full ]]; then cp examples/web/{sdk.html,places.json,workers.html,relay.html} "$site/"; fi
    local module="$site/xrack_web_example_bg.wasm"
    if [[ -n "${WASM_OPT:-}" ]]; then
        "$WASM_OPT" -Oz --enable-bulk-memory --enable-nontrapping-float-to-int \
            --enable-sign-ext --enable-reference-types --enable-multivalue --enable-simd \
            "$module" -o "$module.opt"
        mv "$module.opt" "$module"
    fi
    printf '%s: %d bytes (%d bytes gzip)\n' "$mode" "$(wc -c <"$module")" "$(gzip -9nc "$module" | wc -c)"
    echo "Serve with python3 -m http.server 8080 --bind 127.0.0.1 --directory $site"
}
if [[ "$mode" == contract ]]; then build_wasm tests/web xrack_browser_consumer tests/web/pkg; fi
if [[ "$mode" == 2d || "$mode" == all ]]; then build_site 2d --no-default-features; fi
if [[ "$mode" == 2d-gl || "$mode" == all ]]; then build_site 2d-gl --no-default-features --features webgl; fi
if [[ "$mode" == full || "$mode" == all ]]; then build_site full; fi
