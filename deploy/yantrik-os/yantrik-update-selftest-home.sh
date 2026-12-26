#!/bin/bash
# Sourced by `yantrik-update selftest` (from yantrik-update-selftest-bridge.sh), never run, and not installed: the selftest for
# reconcile_home_dirs, which gives ~/.config, ~/.local and ~/.cache back to the person when a root-run installer made
# them (a machine installed before the installer was fixed: every other program failed to save its settings). Never -R, never a link,
# never anything inside. Whose a folder is, and the chown, are what stands in; the rules under test are reconcile_home_dirs's own.
#
# Runs inside cmd_selftest and uses its `is` and `root`.

selftest_home_dirs() {
  local hd="$root/homedirs" h
  h="$hd/home/asha"
  rm -rf "$hd"; mkdir -p "$h/.config/yantrik" "$h/.local/share/keep" "$h/.cache" "$hd/elsewhere/.config"
  : > "$h/.config/yantrik/settings.yaml"; : > "$h/.config/inside-file"
  # who owns what, as a table (a file per path), and what chown was asked
  mkdir -p "$hd/own"
  ownkey() { local p="${1#"$hd/home/asha"}"; p="${p:-home}"; printf '%s' "${p////_}"; }
  own() { printf '%s' "$2" > "$hd/own/$(ownkey "$1")"; }
  own "$h" asha; own "$hd/home" root; own "$h/.config" root; own "$h/.config/yantrik" asha; own "$h/.local" root; own "$h/.local/share" root; own "$h/.cache" root
  hd_run() { # hd_run <owner-of-desktop>: the repair, with the world stood in
    ( dwho="$1"; id() { case "${1:-}" in -u) echo 0 ;; -gn) echo asha ;; *) command id "$@" ;; esac; }
      desktop_owner() { echo "$dwho"; }
      tree_is_roots() { return 0; }
      getent() { [ "$1 $2" = "passwd asha" ] && echo "asha:x:1000:1000::$h:/bin/bash"; }
      path_owner() { cat "$hd/own/$(ownkey "$1")" 2>/dev/null; }
      chown() { printf '%s\n' "$*" >> "$hd/chown.log"; local who="${2%%:*}" p="${@: -1}"; [ "$1" = -h ] && own "$p" "$who"; }
      info() { :; }
      rm -f "$hd/chown.log"; reconcile_home_dirs; cat "$hd/chown.log" 2>/dev/null )
  }
  local got; got="$(hd_run asha)"
  is "home dirs: a root-owned real .config is given to the person, alone" "yes" "$(printf '%s\n' "$got" | grep -qx -- "-h asha:asha -- $h/.config" && echo yes || echo no)"
  is "home dirs: ... and .local and .cache, and nothing that is not directly in the home (.local can be swapped for a link)" "3" "$(printf '%s\n' "$got" | grep -c -- '^-h asha:asha -- ')"
  is "home dirs: never recursive, never what is inside" "0" "$(printf '%s\n' "$got" | grep -c -e ' -R' -e 'inside-file' -e 'settings.yaml' -e '/keep')"
  is "home dirs: what the person already owns is left alone" "" "$(hd_run asha | grep -e '.config/yantrik' -e '/home/asha$' )"
  # A link is never followed, and a folder that is not in their home is not theirs to be given
  rm -rf "$h/.cache"; ln -s "$hd/elsewhere" "$h/.cache"; own "$h/.config" root; own "$h/.local" root; own "$h/.local/share" root
  is "home dirs: a link in the place of a folder is not touched" "0" "$(hd_run asha | grep -c -- '/.cache$')"
  rm -f "$h/.cache"; mkdir "$h/.cache"; own "$h/.cache" root
  # The folder the home is in must be root's, or the home itself could be swapped between the check and the chown.
  own "$h/.config" root; own "$hd/home" asha
  is "home dirs: a home in a folder that is not root's is not entered" "" "$(hd_run asha)"
  own "$hd/home" root
  is "home dirs: no path with a second folder in it is ever handed over" "0" "$(sed -n '/^reconcile_home_dirs() {/,/^}/p' "$SELF_PATH" | grep -c '\.local/')"
  # A person who is not a name, or root, or who has no home that is a real folder: nothing at all
  is "home dirs: root is not given a thing" "" "$(hd_run root)"
  is "home dirs: a name that is not a name is not given a thing" "" "$(hd_run 'a b')"
  mv "$h" "$hd/home/moved"; ln -s "$hd/home/moved" "$h"
  is "home dirs: a home that is a link is not entered" "" "$(hd_run asha)"
  rm -f "$h"; mv "$hd/home/moved" "$h"
  is "home dirs: the updater runs it where it already repairs the person's things" "yes" \
    "$(sed -n '/^reconcile_home_dirs() {/,/^}/p' "$SELF_PATH" | grep -q 'chown -h' && grep -c 'reconcile_home_dirs' "$SELF_PATH" | awk '{ print ($1 >= 3) ? "yes" : "no" }')"
  is "home dirs: never -R in the repair" "0" "$(sed -n '/^reconcile_home_dirs() {/,/^}/p' "$SELF_PATH" | grep -c 'chown -R')"
  rm -rf "$hd"
}
