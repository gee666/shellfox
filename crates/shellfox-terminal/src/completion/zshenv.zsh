# Shellfox tab startup. The tab starts zsh with ZDOTDIR set to this file's
# temporary folder. ZDOTDIR is put back first, so the user's own files run as
# usual, and the folder is removed. `shellfox` completion then loads at the
# first prompt that has compinit's compdef, unless a completer already exists.
# Every prompt reports the folder with OSC 7, as the bash hook does.
'builtin' 'typeset' __shellfox_hook_dir=$ZDOTDIR
if [[ -n ${SHELLFOX_ZDOTDIR+x} ]]; then
  'builtin' 'export' ZDOTDIR=$SHELLFOX_ZDOTDIR
  'builtin' 'unset' SHELLFOX_ZDOTDIR
else
  'builtin' 'unset' ZDOTDIR
fi
if [[ ${__shellfox_hook_dir:t} == shellfox-zsh-* && -f $__shellfox_hook_dir/.zshenv ]]; then
  'command' 'rm' -rf -- $__shellfox_hook_dir
fi
'builtin' 'unset' __shellfox_hook_dir
if [[ -o interactive ]]; then
  __shellfox_completion() {
    'builtin' 'emulate' -L zsh
    (( $+functions[compdef] )) || return 0
    precmd_functions=(${precmd_functions:#__shellfox_completion})
    'builtin' 'unfunction' __shellfox_completion
    (( $+_comps[shellfox] )) && return 0
@COMPLETION@
  }
  __shellfox_cwd() {
    'builtin' 'emulate' -L zsh
    'builtin' 'local' LC_ALL=C dir=${PWD:A} uri= byte hex
    'builtin' 'local' -i i
    for (( i = 1; i <= $#dir; i++ )); do
      byte=$dir[i]
      case $byte in
        [a-zA-Z0-9._~/-]) uri+=$byte ;;
        *) 'builtin' 'printf' -v hex '%%%02X' "'$byte"; uri+=$hex ;;
      esac
    done
    'builtin' 'printf' '\033]7;file://%s\007' $uri
  }
  'builtin' 'typeset' -ga precmd_functions
  precmd_functions+=(__shellfox_completion __shellfox_cwd)
fi
[[ ! -r ${ZDOTDIR:-$HOME}/.zshenv ]] || 'builtin' 'source' -- ${ZDOTDIR:-$HOME}/.zshenv
