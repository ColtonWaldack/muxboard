# Starts the user's own shell inside WSL with muxboard's integration. MUXBOARD_SHELL is the
# folder this file is in, as WSL sees it.
MUXBOARD_BIN="$MUXBOARD_SHELL/bin"
export MUXBOARD_BIN
shell=${SHELL:-/bin/sh}
case "${shell##*/}" in
    bash)
        MUXBOARD_LOGIN=1
        export MUXBOARD_LOGIN
        exec "$shell" --rcfile "$MUXBOARD_SHELL/muxboard.bash" -i
        ;;
    zsh)
        [ -n "${ZDOTDIR+set}" ] && export MUXBOARD_ZDOTDIR="$ZDOTDIR"
        ZDOTDIR="$MUXBOARD_SHELL/zsh"
        export ZDOTDIR
        exec "$shell" -l
        ;;
    *)
        exec "$shell" -l
        ;;
esac
