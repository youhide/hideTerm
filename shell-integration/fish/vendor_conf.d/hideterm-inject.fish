# hideTerm starts fish with its shell integration directory added to
# XDG_DATA_DIRS, so fish runs this file. Take the directory back out, then
# load the shell integration.

if set -q HIDETERM_SHELL_INTEGRATION
    set -l dirs (string split : -- $XDG_DATA_DIRS)
    set -l kept
    for dir in $dirs
        test "$dir" = "$HIDETERM_SHELL_INTEGRATION"; or set -a kept $dir
    end
    if test (count $kept) -gt 0
        set -gx XDG_DATA_DIRS (string join : -- $kept)
    else
        set -e XDG_DATA_DIRS
    end
    set -l script $HIDETERM_SHELL_INTEGRATION/hideterm.fish
    set -e HIDETERM_SHELL_INTEGRATION
    source $script
end
