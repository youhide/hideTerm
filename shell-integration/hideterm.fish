# hideTerm shell integration for fish.
#
# Tells the terminal where each prompt and each command's output start and
# how the command ended (OSC 133), and which directory the shell is in
# (OSC 7). hideTerm loads it by itself; to load it by hand (over ssh, say),
# source it from ~/.config/fish/config.fish:
#
#     test "$TERM_PROGRAM" = hideTerm; and source /path/to/hideterm.fish

# Only interactive shells have prompts, and only load once.
if status is-interactive; and not set -q __hideterm_loaded
    set -g __hideterm_loaded 1

    function __hideterm_prompt --on-event fish_prompt
        set -l dir (string replace -a % %25 -- $PWD | string replace -a ' ' %20)
        printf '\e]7;file://%s%s\a' $hostname $dir
        printf '\e]133;A\a'
    end

    function __hideterm_preexec --on-event fish_preexec
        printf '\e]133;C\a'
    end

    function __hideterm_postexec --on-event fish_postexec
        printf '\e]133;D;%s\a' $status
    end
end
