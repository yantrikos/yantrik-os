# Updating offline voice pins

Keep `voice-models.list` as data only. Its exact bytes are signed.

When replacing a model, keep the old path and SHA-256 in `PREDECESSORS` in
`voice-models.py` and append the new path and SHA-256 there too. Never replace
an older entry. This lets an unmarked installation upgrade from any known
release. Only the current signed list authorizes incoming bytes.

Run `python3 -I deploy/yantrik-os/voice-models-test.py` as a normal user.
The history test checks the current list and the original release pins.
Review the new list with the release operator before publishing it as
described in [the receiver instructions](server/README.md).

Image builds and successful installs put a `.yantrik-voice` receipt inside
each managed folder. About compares sizes, modification times and recorded
pins without reading the models. A changed time in a marked folder is
shown as custom until an explicit install verifies the bytes.

Download and Remove check each file, including names retired from the
current list. A matching hash must belong to that path in the current
list or its receipt. Historical pins only identify unmarked installations.
For a file matching neither the current pin nor the receipt hash,
the updater treats the file as repairable damage only if its modification
time still matches its receipt entry exactly. A replacement with a new
time stays in place. **Keep custom models outside managed folders if you
preserve timestamps.** A replacement with the original time can look like
disk damage. A same-size edit that also preserves the time is invisible
to About. Run `yantrik-update voice install` to verify the hashes.

An unreadable or malformed receipt grants no ownership. Install can rebuild
it over verified files. Unexpected names and links prevent replacement.
Remove checks the entire set before deleting any managed folder. Messages
name private staging folders as `.voice/whisper`, for example, to distinguish
them from installed models in `whisper`.
