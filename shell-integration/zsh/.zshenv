# hideTerm starts zsh with ZDOTDIR pointing here, so zsh runs this file
# first. Put ZDOTDIR back, run the user's own .zshenv as zsh would have, then
# load the shell integration. zsh reads the rest of the startup files
# (.zprofile, .zshrc, ...) from the restored ZDOTDIR.

if [[ -n ${HIDETERM_ZDOTDIR+set} ]]; then
    ZDOTDIR=$HIDETERM_ZDOTDIR
    unset HIDETERM_ZDOTDIR
else
    unset ZDOTDIR
fi

{
    typeset __hideterm_file=${ZDOTDIR-$HOME}/.zshenv
    [[ -r $__hideterm_file ]] && builtin source $__hideterm_file
} always {
    if [[ -o interactive && -n ${HIDETERM_SHELL_INTEGRATION-} ]]; then
        builtin source $HIDETERM_SHELL_INTEGRATION/hideterm.zsh
    fi
    unset __hideterm_file HIDETERM_SHELL_INTEGRATION
}
