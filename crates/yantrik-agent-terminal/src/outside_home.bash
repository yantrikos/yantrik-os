# The outside view has a private home with existing entries mounted over it.
# Run the command in its own shell so exit, exec, cd, redirects and changes to
# HOME or the EXIT trap cannot prevent this check. Nothing is copied out.
shopt -s dotglob nullglob
before=("$HOME"/*)
# Leave signal handling to the command, including its own TERM cleanup.
trap ':' TERM
"$BASH" --noprofile --norc -c "$1" bash "$2"
status=$?

# Never source a name or follow a new link. Use shell quoting for control
# characters. Never descend into a pre-existing directory.
LC_ALL=C
kept=()
known=$'\n'
for path in "${before[@]}"; do
    printf -v key '%q' "${path##*/}"
    known+="$key"$'\n'
    if (( ${#kept[@]} < 6 )) && [[ $path != "$HOME"/.* && ! -L $path && -d $path && -w $path ]]; then
        kept+=("~/$key")
    fi
done
lost=()
while IFS= read -r -d '' path; do
    printf -v key '%q' "${path##*/}"
    [[ $known == *$'\n'"$key"$'\n'* ]] && continue
    if (( ${#lost[@]} >= 8 )); then
        lost+=("and more")
        break
    fi
    lost+=("~/$key")
    # Name a file too, so the person can tell which work was lost. Bound
    # traversal and output, including when the command made a very large tree.
    if [[ ! -L $path && -d $path ]]; then
        count=0
        while IFS= read -r -d '' child; do
            if [[ ! -L $child && -d $child ]]; then
                (( ++count < 32 )) || break
                continue
            fi
            printf -v name '%q' "${child#"$HOME"/}"
            lost+=("~/${name:0:200}")
            break
        done < <(/usr/bin/find -P "$path" -xdev -mindepth 1 -maxdepth 6 -print0 2>/dev/null)
    fi
done < <(/usr/bin/find -P "$HOME" -mindepth 1 -maxdepth 1 -print0)
if (( ${#lost[@]} )); then
    printf '\nThese files or folders were in temporary storage and are gone: %s.\n' "${lost[*]}" >&2
    if (( ${#kept[@]} )); then
        printf 'Write into an existing folder such as %s.\n' "${kept[*]}" >&2
    else
        printf 'Create the folder with files_new_folder first, then write into it.\n' >&2
    fi
    (( status == 0 )) && status=73
fi
exit "$status"
