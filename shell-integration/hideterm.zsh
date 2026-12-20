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

# The command's output starts, and which command it is (percent-encoded,
# at most its first 1024 characters).
__hideterm_preexec() {
    builtin emulate -L zsh
    local LC_ALL=C
    local text=${1[1,1024]} out= c hex
    local -i i
    for (( i = 1; i <= ${#text}; i++ )); do
        c=${text[i]}
        case $c in
            ([a-zA-Z0-9.~_/=:,+-]) out+=$c ;;
            (*) builtin printf -v hex '%%%02X' "'$c"; out+=$hex ;;
        esac
    done
    builtin print -rn -- $'\e]133;C;cmdline_url='"$out"$'\a'
}

add-zsh-hook precmd __hideterm_precmd
add-zsh-hook preexec __hideterm_preexec
