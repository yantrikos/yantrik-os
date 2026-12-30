#!/usr/bin/env bash
# Build inputs only. Installed machines read the release server, never the Hub.
set -euo pipefail
here="$(cd "$(dirname "$0")" && pwd)"
cache="${YANTRIK_VOICE_CACHE:-${XDG_CACHE_HOME:-$HOME/.cache}/yantrik-voice}"
mkdir -p "$cache"
work="$(mktemp -d "$cache/.incoming.XXXXXXXX")"
trap 'rm -rf "$work"' EXIT

checked() {
    local sum="$1" url="$2" file="$cache/$1"
    if [[ ! -f "$file" || "$(sha256sum "$file" | cut -d' ' -f1)" != "$sum" ]]; then
        curl -q -fsSL --retry 3 --connect-timeout 15 "$url" -o "$work/file"
        [[ "$(sha256sum "$work/file" | cut -d' ' -f1)" == "$sum" ]] || {
            echo "Wrong SHA-256 for $url" >&2
            exit 1
        }
        mv "$work/file" "$file"
    fi
}

sdk() {
    local archive=dcf27991f0c4becbc631087df6bb7459ebd9a87cbf7d92d5fbd4c77a7ba61293
    local header=584fab7e0a2e5efc2655fcf181f5949bf2fb506fbec0994c042cdf57b3ed277b
    local name=sherpa-onnx-v2.0.4-linux-x64-shared-no-tts-lib
    checked "$archive" "https://github.com/k2-fsa/sherpa-onnx/releases/download/v2.0.4/$name.tar.bz2"
    checked "$header" https://raw.githubusercontent.com/k2-fsa/sherpa-onnx/v2.0.4/sherpa-onnx/c-api/c-api.h
    tar xjf "$cache/$archive" -C "$work" "$name/lib/libonnxruntime.so" "$name/lib/libsherpa-onnx-c-api.so"
    install -Dm0644 "$cache/$header" "$cache/sdk/include/sherpa-onnx/c-api/c-api.h"
    install -d "$cache/sdk/lib"
    install -m0644 "$work/$name/lib/"*.so "$cache/sdk/lib/"
    local license=2f07c72751aed99790b8a4869cf2311df85a860b22ded05fa22803587a48922c
    local notices=0e07b95f3a8d6230037707c5c4a2b554d12c4cb67369669ac255635528ffcee2
    local ort=https://raw.githubusercontent.com/microsoft/onnxruntime/v1.28.2
    checked "$license" "$ort/LICENSE"
    checked "$notices" "$ort/ThirdPartyNotices.txt"
    install -m0644 "$cache/$license" "$cache/sdk/ONNX-LICENSE"
    install -m0644 "$cache/$notices" "$cache/sdk/ONNX-ThirdPartyNotices.txt"
    printf '%s\n' "$cache/sdk"
}

case "${1:-}" in
    sdk) sdk ;;
    image|base|publish|stage)
        # Whole seconds survive both squashfs and release tar archives.
        stamp="$(date +%s)"
        declare -A records=()
        while read -r digest size path url; do
            if [[ "$1" == base && "$path" != whisper/* ]]; then continue; fi
            [[ "$digest" =~ ^[a-f0-9]{64}$ && "$size" =~ ^[0-9]{1,9}$ &&
               "$path" =~ ^(whisper|parakeet|kokoro)/(voices/)?[a-z][a-z0-9_.-]*$ &&
               "$url" =~ ^https://huggingface.co/[^[:space:]]+/resolve/[0-9a-f]{40}/ ]] ||
                { echo "Invalid voice input" >&2; exit 1; }
            checked "$digest" "$url"
            test "$(stat -c %s "$cache/$digest")" = "$size"
            case "$1" in
                base|image)
                    install -Dm0644 "$cache/$digest" "$2/$path"
                    touch -d "@$stamp" "$2/$path"
                    group="${path%%/*}"
                    records[$group]+="$digest ${path#*/} ${stamp}000000000"$'\n' ;;
                stage) install -m0644 "$cache/$digest" "$2/voice-$digest" ;;
                publish)
                    if [[ "$(curl -q -fsS --max-time 15 "https://releases.yantrikos.com/$2/voice-$digest.sha256" | cut -d' ' -f1 || :)" != "$digest" ]]; then
                        ln "$cache/$digest" "$work/voice-$digest"
                        "$here/publish.sh" voice "$2" "$work/voice-$digest" </dev/null
                    fi ;;
            esac
        done < "$here/voice-models.list"
        # Same record as voice-models.py:receipt. Mark only after all the
        # selected inputs have been verified and installed.
        for group in "${!records[@]}"; do
            tmp="$(mktemp "$2/$group/.receipt.XXXXXXXX")"
            printf 'yantrik-voice-v1 %s\n%s' "$group" "${records[$group]}" > "$tmp"
            chmod 0644 "$tmp"
            mv -fT "$tmp" "$2/$group/.yantrik-voice"
        done ;;
    *) echo "usage: $0 sdk | image MODELS | base MODELS | stage DIR | publish CHANNEL" >&2; exit 2 ;;
esac
