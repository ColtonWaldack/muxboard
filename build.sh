#!/bin/sh
# Builds muxboard on a Mac and puts it in Applications. Needs nothing but git.
#   ./build.sh          asks before it gets or replaces anything
#   ./build.sh --yes    does not ask
set -eu
cd "$(dirname "$0")"
[ "$(uname)" = Darwin ] || { echo "This is for a Mac. On Windows, run build.cmd." >&2; exit 1; }

# To change the version, take both sums from https://nodejs.org/dist/v<version>/SHASUMS256.txt,
# and change build.ps1 as well.
node=24.24.0
case $(uname -m) in
    arm64) cpu=arm64 sum=a729e07b7a04780eaf657544ab0a6d6c25a64a06f835cbc4caf50d9fe4126e14 ;;
    *) cpu=x64 sum=584e8ea7a28ae61bd74d550c23883026b6febf7c0def35588a0ff62128875272 ;;
esac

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

tools=$PWD/target/tools
PATH="$tools/node-v$node-darwin-$cpu/bin:${CARGO_HOME:-$HOME/.cargo}/bin:$PATH"
export PATH
has_node() { node -e 'process.exit(process.versions.node.split(".")[0] >= 24 ? 0 : 1)' 2>/dev/null; }

if ! command -v rustup >/dev/null; then
    ask "Get Rust from rustup.rs, into ~/.cargo and ~/.rustup?" || exit 1
    curl --proto '=https' --tlsv1.2 -fsSL https://sh.rustup.rs | sh -s -- -y --profile minimal --default-toolchain none --no-modify-path
fi
if ! has_node; then
    ask "Get Node $node from nodejs.org, into this folder only?" || exit 1
    mkdir -p "$tools"
    curl --proto '=https' -fL --progress-bar -o "$tools/node.tar.gz" "https://nodejs.org/dist/v$node/node-v$node-darwin-$cpu.tar.gz"
    echo "$sum  $tools/node.tar.gz" | shasum -a 256 -c - >/dev/null || { echo "The download of Node is damaged." >&2; exit 1; }
    tar -xzf "$tools/node.tar.gz" -C "$tools"
    rm "$tools/node.tar.gz"
fi

echo "Building. The first time takes several minutes."
(cd app && npm ci --no-fund --no-audit && npm run bundle -- --bundles app)

built=$PWD/target/release/bundle/macos/muxboard.app
if ask "Put muxboard in Applications? This replaces one that is there."; then
    rm -rf /Applications/muxboard.app
    ditto "$built" /Applications/muxboard.app
    built=/Applications/muxboard.app
fi
echo "Done: $built"
[ "$yes" = --yes ] || open "$built"
