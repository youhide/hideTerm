# hideTerm shell integration for bash.
#
# Tells the terminal where each prompt and each command's output start and
# how the command ended (OSC 133), and which directory the shell is in
# (OSC 7). hideTerm loads it by itself; to load it by hand (over ssh, say),
# source it at the end of ~/.bashrc:
#
#     [[ $TERM_PROGRAM == hideTerm ]] && source /path/to/hideterm.bash

# When hideTerm starts bash with this file as $ENV (in POSIX mode, so bash
# reads nothing else), leave POSIX mode and run the startup files bash would
# have run. See INVOCATION in bash(1).
if [[ -n ${HIDETERM_BASH_INJECT-} ]]; then
    builtin unset ENV HIDETERM_BASH_INJECT
    builtin set +o posix
    builtin shopt -u inherit_errexit 2>/dev/null
    if [[ -n ${HIDETERM_BASH_HISTFILE-} ]]; then
        builtin export -n HISTFILE
        builtin unset HIDETERM_BASH_HISTFILE
    fi
    if builtin shopt -q login_shell; then
        [[ -r /etc/profile ]] && builtin source /etc/profile
        for __hideterm_file in ~/.bash_profile ~/.bash_login ~/.profile; do
            if [[ -r $__hideterm_file ]]; then
                builtin source "$__hideterm_file"
                break
            fi
        done
    else
        # Where the system-wide bashrc is depends on how bash was built.
        for __hideterm_file in /etc/bash.bashrc /etc/bash/bashrc; do
            if [[ -r $__hideterm_file ]]; then
                builtin source "$__hideterm_file"
                break
            fi
        done
        [[ -r ~/.bashrc ]] && builtin source ~/.bashrc
    fi
    builtin unset __hideterm_file
fi

# Only interactive shells have prompts, and only load once.
[[ $- == *i* ]] || builtin return 0
[[ -z ${__hideterm_loaded-} ]] || builtin return 0
__hideterm_loaded=1

# Runs first, before the user's own prompt commands: the command that just
# ended, and where the shell is.
__hideterm_precmd() {
    builtin local status=$?
    builtin printf '\e]133;D;%s\a' "$status"
    # Quoted: bash 5.3 splits the words of `builtin local` like any
    # command's, so a directory with a space came out cut.
    builtin local dir="${PWD//%/%25}"
    builtin printf '\e]7;file://%s%s\a' "${HOSTNAME-}" "${dir// /%20}"
    builtin return "$status"
}

# Runs last, after the user's prompt commands, right before the prompt.
__hideterm_prompt_start() {
    builtin local status=$?
    builtin printf '\e]133;A\a'
    # The newest history entry before the next command.
    __hideterm_history_number=$((HISTCMD - 1))
    builtin return "$status"
}

if [[ $(builtin declare -p PROMPT_COMMAND 2>/dev/null) == "declare -a"* ]]; then
    PROMPT_COMMAND=(__hideterm_precmd "${PROMPT_COMMAND[@]}" __hideterm_prompt_start)
else
    PROMPT_COMMAND="__hideterm_precmd${PROMPT_COMMAND:+;$PROMPT_COMMAND};__hideterm_prompt_start"
fi

# The command's output starts, and which command it is. PS0 runs this in a
# subshell, where the command just typed is the newest history entry; if no
# entry was added (history off, or a command history skips), the command is
# left out. PS0 needs bash 4.4; older versions only get prompt marks.
__hideterm_command_start() {
    local entry command=
    entry=$(HISTTIMEFORMAT= builtin history 1)
    if [[ $entry =~ ^[[:space:]]*([0-9]+)[*]?[[:space:]]+ ]] &&
        [[ ${BASH_REMATCH[1]} != "${__hideterm_history_number-}" ]]; then
        __hideterm_urlencode "${entry:${#BASH_REMATCH[0]}}"
        command=";cmdline_url=$REPLY"
    fi
    builtin printf '\e]133;C%s\a' "$command"
}

# Percent-encodes $1, at most its first 1024 characters, into REPLY.
__hideterm_urlencode() {
    local LC_ALL=C
    local text="${1:0:1024}" out= c i
    for (( i = 0; i < ${#text}; i++ )); do
        c=${text:i:1}
        case $c in
            [a-zA-Z0-9.~_/=:,+-]) out+=$c ;;
            *) builtin printf -v c '%%%02X' "'$c"; out+=$c ;;
        esac
    done
    REPLY=$out
}

if (( BASH_VERSINFO[0] > 4 || (BASH_VERSINFO[0] == 4 && BASH_VERSINFO[1] >= 4) )); then
    PS0='$(__hideterm_command_start)'"${PS0-}"
fi
