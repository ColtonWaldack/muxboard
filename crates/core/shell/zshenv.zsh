# muxboard shell integration for zsh: tells muxboard the current folder at every prompt, and the
# command in progress. zsh reads this as .zshenv because muxboard points ZDOTDIR here. It first
# puts ZDOTDIR back, so that every other startup file is the user's own.
if [[ -n "${MUXBOARD_ZDOTDIR+set}" ]]; then
    export ZDOTDIR="$MUXBOARD_ZDOTDIR"
    unset MUXBOARD_ZDOTDIR
else
    unset ZDOTDIR
fi

{
    [[ ! -r "${ZDOTDIR:-$HOME}/.zshenv" ]] || source "${ZDOTDIR:-$HOME}/.zshenv"
} always {
    if [[ -o interactive ]]; then
        __mb_precmd() {
            local code=$? folder=$PWD host=$HOST
            if [[ -n "$WSL_DISTRO_NAME" ]]; then
                folder="/$WSL_DISTRO_NAME$PWD" host=wsl.localhost
            fi
            # Startup files may have rebuilt PATH, so put the muxboard command back in once.
            if [[ -n "$MUXBOARD_BIN" && -z "$__mb_ready" ]]; then
                [[ ":$PATH:" == *":$MUXBOARD_BIN:"* ]] || PATH="$MUXBOARD_BIN:$PATH"
            fi
            __mb_ready=1
            folder=${folder//[[:cntrl:]]/}
            [[ -n "$__mb_running" ]] && print -rn -- $'\e]6973;done;'"$code"$'\e\\'
            __mb_running=
            print -rn -- $'\e]7;file://'"$host${folder//\%/%25}"$'\e\\'
        }
        __mb_preexec() {
            __mb_running=1
            print -rn -- $'\e]6973;run;'"${1//[[:cntrl:]]/ }"$'\e\\'
        }
        typeset -ga precmd_functions preexec_functions
        # First, so that it sees the exit code.
        precmd_functions=(__mb_precmd $precmd_functions)
        preexec_functions=(__mb_preexec $preexec_functions)
    fi
}
