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
each managed folder. About compares file sizes, modification times and the
recorded pins. Download verifies hashes and repairs damaged managed files.
Unknown names and links still prevent replacement. On an unmarked tree
the updater first verifies ownership by content. Remove preflights the
entire set before deleting any managed folder.
