[ -f ~/.bashrc ] && . ~/.bashrc
__mb_prompt() { printf '\033]7;file://%s%s\033\\' "$HOSTNAME" "$PWD"; }
PROMPT_COMMAND="__mb_prompt${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
