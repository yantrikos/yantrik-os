# Yantrik Terminal shell integration (#1661): tells the Terminal where the prompt ends and the
# command begins (OSC 133 A B C D, the exit status in D) and where the shell is (OSC 7).
#
# Loaded as `bash --rcfile <this file> -i`, by Yantrik Terminal only: it sets YANTRIK_TERMINAL=1 in
# the shell it starts. It reads the person's own ~/.bashrc first, exactly as bash would have, and
# then adds its marks around whatever PS1 and PROMPT_COMMAND that left. The prompt looks the same:
# every mark is inside \[ \] and prints nothing. In any other shell (no YANTRIK_TERMINAL, not
# interactive, not bash) it reads ~/.bashrc and does nothing more.
#
# Every mark carries a nonce the Terminal made for this shell (YANTRIK_TERMINAL_NONCE). It is read
# into a shell variable here and unset, with YANTRIK_TERMINAL, so no child process sees either, and
# the Terminal believes only marks that carry it: a file `cat`ed to the screen, or a remote shell
# with marks of its own, cannot pose as this shell.

# Taken before anything of the person's runs, so not even their ~/.bashrc starts a child that has them.
__yt_nonce=${YANTRIK_TERMINAL_NONCE:-}
unset YANTRIK_TERMINAL_NONCE
__yt_ours=${YANTRIK_TERMINAL:-}
unset YANTRIK_TERMINAL

[ -f "$HOME/.bashrc" ] && . "$HOME/.bashrc"

if [ -n "${BASH_VERSION:-}" ] && [ -n "$__yt_ours" ] && [ -n "$__yt_nonce" ] && [[ $- == *i* ]] && [ -z "${__yt_loaded:-}" ]; then
  __yt_loaded=1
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
    case $PS1 in *'133;A'*) ;; *) PS1='\[\e]133;A;'"$__yt_nonce"'\a\]'"$PS1"'\[\e]133;B;'"$__yt_nonce"'\a\]' ;; esac
    case $PS0 in *'133;C'*) ;; *) PS0="${PS0}"$'\e]133;C;'"$__yt_nonce"$'\a' ;; esac
    return "$status"
  }

  if [[ "$(declare -p PROMPT_COMMAND 2>/dev/null)" == "declare -a"* ]]; then
    PROMPT_COMMAND=(__yt_prompt "${PROMPT_COMMAND[@]}")
  else
    PROMPT_COMMAND="__yt_prompt${PROMPT_COMMAND:+;$PROMPT_COMMAND}"
  fi
fi
unset __yt_ours
