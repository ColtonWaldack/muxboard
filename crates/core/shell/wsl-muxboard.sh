#!/bin/sh
# The muxboard command inside WSL: runs the Windows program, which is what the terminals belong
# to. Outside a muxboard pane, such as in an agent's hook, it does nothing.
if [ -z "$MUXBOARD_EXE" ]; then
    [ "$1" = hook ] && exit 0
    echo "muxboard: this is not a muxboard pane" >&2
    exit 1
fi
if [ "$1" = hooks ]; then
    # An agent running here has its settings here, not on the Windows side.
    export CLAUDE_CONFIG_DIR="${CLAUDE_CONFIG_DIR:-$HOME/.claude}"
    export CODEX_HOME="${CODEX_HOME:-$HOME/.codex}"
    export MUXBOARD_HOOK_PROGRAM="$0"
    export WSLENV="$WSLENV:CLAUDE_CONFIG_DIR/p:CODEX_HOME/p:MUXBOARD_HOOK_PROGRAM"
fi
[ "$1" = hook ] && exec "$MUXBOARD_EXE" "$@"
# WSL gives a running Windows program everything typed meanwhile, which would then be lost.
exec "$MUXBOARD_EXE" "$@" </dev/null
