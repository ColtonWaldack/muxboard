# muxboard shell integration for bash: tells muxboard the current folder at every prompt, and,
# from bash 4.4 on, the command in progress. Bash reads this file instead of ~/.bashrc, so it
# starts by reading what bash would have read.
if [ -n "$MUXBOARD_LOGIN" ]; then
    unset MUXBOARD_LOGIN
    [ -r /etc/profile ] && . /etc/profile
    for __mb_file in ~/.bash_profile ~/.bash_login ~/.profile; do
        if [ -r "$__mb_file" ]; then
            . "$__mb_file"
            break
        fi
    done
    unset __mb_file
elif [ -r ~/.bashrc ]; then
    . ~/.bashrc
fi

# Startup files may have rebuilt PATH, so put the folder with the muxboard command back in.
if [ -n "$MUXBOARD_BIN" ]; then
    case ":$PATH:" in *":$MUXBOARD_BIN:"*) ;; *) PATH="$MUXBOARD_BIN:$PATH" ;; esac
fi

__mb_prompt() {
    local code=$? folder=$PWD host=$HOSTNAME
    if [ -n "$MSYSTEM" ]; then
        folder="/$(pwd -W)" host=
    elif [ -n "$WSL_DISTRO_NAME" ]; then
        # The name Windows knows this folder by.
        folder="/$WSL_DISTRO_NAME$PWD" host=wsl.localhost
    fi
    folder=${folder//[[:cntrl:]]/}
    [ -n "$__mb_running" ] && printf '\033]6973;done;%s\033\\' "$code"
    __mb_running=$__mb_unmarked
    __mb_history=$(HISTTIMEFORMAT= history 1)
    printf '\033]7;file://%s%s\033\\' "$host" "${folder//%/%25}"
    return $code
}

# Runs after a command line is entered and before it starts, by way of PS0.
__mb_start() {
    local line
    line=$(HISTTIMEFORMAT= history 1)
    # The same entry as before means that this command was kept out of the history. It may have
    # been hidden on purpose, so it is not named.
    if [ "$line" = "$__mb_history" ]; then
        line=
    else
        line=${line#"${line%%[![:space:]]*}"} # leading spaces
        line=${line#*[[:space:]]}             # the entry's number
        line=${line//[[:cntrl:]]/ }
    fi
    printf '\033]6973;run;%s\033\\' "$line"
}

# First, so that it sees the exit code, which it passes on to the user's own prompt commands.
if [ "${#PROMPT_COMMAND[@]}" -gt 1 ]; then
    PROMPT_COMMAND=(__mb_prompt "${PROMPT_COMMAND[@]}")
else
    PROMPT_COMMAND="__mb_prompt${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
fi

if [ "${BASH_VERSINFO[0]}" -gt 4 ] || { [ "${BASH_VERSINFO[0]}" -eq 4 ] && [ "${BASH_VERSINFO[1]}" -ge 4 ]; }; then
    # The second part sets a variable in this shell, which the first, a subshell, cannot do.
    PS0='$(__mb_start)${PS0:$((__mb_running = 1, 0)):0}'"$PS0"
else
    # Without that mark, every prompt counts as the end of a command.
    __mb_unmarked=1
fi
