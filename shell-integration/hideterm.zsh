# hideTerm shell integration for zsh.
#
# Tells the terminal where each prompt and each command's output start and
# how the command ended (OSC 133), and which directory the shell is in
# (OSC 7). hideTerm loads it by itself; to load it by hand (over ssh, say),
# source it at the end of ~/.zshrc:
#
#     [[ $TERM_PROGRAM == hideTerm ]] && source /path/to/hideterm.zsh

# Only interactive shells have prompts, and only load once.
[[ -o interactive ]] || return 0
(( ${+__hideterm_loaded} )) && return 0
typeset -g __hideterm_loaded=1

autoload -Uz add-zsh-hook

__hideterm_precmd() {
    local exit_status=$?
    builtin print -n "\e]133;D;${exit_status}\a"
    local dir=${PWD//\%/%25}
    builtin print -n "\e]7;file://${HOST}${dir// /%20}\a"
    builtin print -n "\e]133;A\a"
}

__hideterm_preexec() {
    builtin print -n "\e]133;C\a"
}

add-zsh-hook precmd __hideterm_precmd
add-zsh-hook preexec __hideterm_preexec
