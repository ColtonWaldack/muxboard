#!/bin/sh
# Builds muxboard on a Mac and puts it in Applications. Needs nothing but git.
#   ./build.sh          asks before it gets or replaces anything
#   ./build.sh --yes    does not ask
set -eu
cd "$(dirname "$0")"
[ "$(uname)" = Darwin ] || { echo "This is for a Mac. On Windows, run build.cmd." >&2; exit 1; }

yes=${1:-}
ask() {
    [ "$yes" = --yes ] && return 0
    printf '%s [Y/n] ' "$1"
    read -r answer </dev/tty
    case $answer in [nN]*) return 1 ;; esac
}

if ! xcode-select -p >/dev/null 2>&1; then
    xcode-select --install || true
    echo "Apple's developer tools are missing. Finish their installer, then run this again."
    exit 1
fi

PATH="${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
export PATH
if ! command -v rustup >/dev/null; then
    ask "Get Rust from rustup.rs, into ~/.cargo and ~/.rustup?" || exit 1
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none --no-modify-path
fi

echo "Building. The first time takes several minutes."
cargo run --quiet --package bundle

built=$PWD/target/bundle/muxboard.app
if ask "Put muxboard in Applications? This replaces one that is there."; then
    rm -rf /Applications/muxboard.app
    ditto "$built" /Applications/muxboard.app
    built=/Applications/muxboard.app
fi
echo "Done: $built"
[ "$yes" = --yes ] || open "$built"
