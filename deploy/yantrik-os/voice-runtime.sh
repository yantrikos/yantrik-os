#!/usr/bin/env bash
# The same release layout in the image and after an update. No model access.
set -euo pipefail
prefix="$1"
helpers="$2"
safe_dir() {
    [[ ! -L "$1" ]] || exit 1
    if [[ ! -d "$1" ]]; then mkdir -m0755 "$1"; fi
    local mode
    mode="$(stat -c %a "$1")"
    [[ "$(stat -c %u "$1")" == "$EUID" ]] && (( (8#$mode & 022) == 0 ))
}

safe_dir "$prefix"
safe_dir "$prefix/lib"
safe_dir "$prefix/lib/hearing"
safe_dir "$helpers"
put() {
    local src="$prefix/bin/$1" dest="$2/$1" tmp
    [[ -f "$src" && ! -L "$src" ]] || exit 1
    tmp="$(mktemp "$2/.voice.XXXXXXXX")"
    install -m "$3" "$src" "$tmp"
    mv -fT "$tmp" "$dest"
}
put libonnxruntime.so "$prefix/lib/hearing" 0644
put libsherpa-onnx-c-api.so "$prefix/lib/hearing" 0644
put yantrik-hearing "$prefix/lib/hearing" 0755
if [[ -x "$prefix/bin/yantrik-speaking" ]]; then
    put yantrik-speaking "$helpers" 0755
fi
