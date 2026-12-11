# Yantrik Terminal shell integration (#1661): tells the Terminal where the prompt ends and the
# command begins (OSC 133 A B C D, the exit status in D) and where the shell is (OSC 7).
#
# Loaded as `bash --rcfile <this file> -i`, by Yantrik Terminal only. The Terminal gives the shell a
# nonce on fd 3 (an inherited pipe); this file reads it and closes the fd before anything of the
# person's runs. With no nonce on fd 3 (any other way of starting bash) it reads ~/.bashrc and does
# nothing more. It reads the person's own ~/.bashrc, exactly as bash would have, and then adds its
# marks around whatever PS1 and PROMPT_COMMAND that left. The prompt looks the same: every mark is
# inside \[ \] and prints nothing.
#
# Every mark carries the nonce, and the Terminal believes only marks that carry it: a file `cat`ed
# to the screen, or a remote shell with marks of its own, cannot pose as this shell. The nonce is
# in no environment variable and not in the text of PS1 or PS0: the prompt holds *references* to
# unexported shell variables, which bash expands when it draws the prompt, so an exported PS1 shows
# a child nothing.

# Before anything of the person's runs.
__yt_nonce=
if { true <&3; } 2>/dev/null; then
  IFS= read -r __yt_nonce <&3 2>/dev/null
  exec 3<&-
fi

[ -f "$HOME/.bashrc" ] && . "$HOME/.bashrc"

if [ -n "${BASH_VERSION:-}" ] && [ -n "$__yt_nonce" ] && [[ $- == *i* ]] && shopt -q promptvars && [ -z "${__yt_loaded:-}" ]; then
  __yt_loaded=1
  # Not exported, so no child has them; PS1 and PS0 say only their names.
  __yt_a=$'\e]133;A;'"$__yt_nonce"$'\a'
  __yt_b=$'\e]133;B;'"$__yt_nonce"$'\a'
  __yt_c=$'\e]133;C;'"$__yt_nonce"$'\a'
  __yt_started=

  # The directory as a file: URL, percent-encoded byte by byte.
  __yt_url() {
    local LC_ALL=C s=$1 out= c i
    for ((i = 0; i < ${#s}; i++)); do
      c=${s:i:1}
      case $c in
        [a-zA-Z0-9/._~-]) out+=$c ;;
        *) printf -v c '%%%02X' "'$c"; out+=$c ;;
      esac
    done
    printf '%s' "$out"
  }

  # Runs first in PROMPT_COMMAND and hands `$?` on unchanged to whatever the person put after it.
  __yt_prompt() {
    local status=$?
    if [ -n "$__yt_started" ]; then printf '\e]133;D;%s;%s\a' "$status" "$__yt_nonce"; fi
    __yt_started=1
    printf '\e]7;%s;file://%s%s\a' "$__yt_nonce" "${HOSTNAME:-}" "$(__yt_url "$PWD")"
    # A PS1 the person changed since the last prompt is marked again, once.
    case $PS1 in *'${__yt_a}'*) ;; *) PS1='\[${__yt_a}\]'"$PS1"'\[${__yt_b}\]' ;; esac
    case $PS0 in *'${__yt_c}'*) ;; *) PS0="${PS0}"'${__yt_c}' ;; esac
    return "$status"
  }

  if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
    PROMPT_COMMAND=(__yt_prompt "${PROMPT_COMMAND[@]}")
  else
    PROMPT_COMMAND="__yt_prompt${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  fi
fi
