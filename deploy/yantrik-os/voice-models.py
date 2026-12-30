"""Local voice files (#1786). Run by yantrik-update, never by a voice client."""
import ctypes
import fcntl
import hashlib
import os
import re
from pathlib import Path
import shutil
import signal
import stat
import subprocess
import sys
import tempfile
from contextlib import contextmanager

INDEX = Path(__file__).with_name("voice-models.list")
MANAGED = ".yantrik-voice"
# Append each pin here before changing voice-models.list (see voice-models.md).
# A known old digest permits replacement at that path only. It never authorizes
# a download, which still needs the current signed index and exact hash.
PREDECESSORS = (
    ("parakeet/decoder.int8.onnx", "0222a86147299d4dee90edf95b6d13827edb42ad8b7c9cf0b2582f030937c0b5"),
    ("parakeet/encoder.int8.onnx", "75746d7d8c3c386eb12e4a853f97bc821c577f2635aba078777ed3466c5dfd2f"),
    ("parakeet/joiner.int8.onnx", "cbd02f3696e9944970111fb439d9c3fd365a80374565f13f2b9c7007d253fc98"),
    ("parakeet/tokens.txt", "d58544679ea4bc6ac563d1f545eb7d474bd6cfa467f0a6e2c1dc1c7d37e3c35d"),
    ("whisper/config.json", "a153c53883a6799b6f056b4a8d1a515c9926d03994682ba88a7616618d7da0c1"),
    ("whisper/model.safetensors", "07cadb9f25677c8d50df603e66a98fbd842cce45047139baeb16e6219a1e807b"),
    ("whisper/tokenizer.json", "27fc476bfe7f17299480be2273fc0608e4d5a99aba2ab5dec5374b4482d1a566"),
    ("kokoro/model_uint8.onnx", "6607a397d77b8514065420b7c1e7320117f7aabfdb45ce15f0050c5b0fe75aea"),
    ("kokoro/voices/af_heart.bin", "d583ccff3cdca2f7fae535cb998ac07e9fcb90f09737b9a41fa2734ec44a8f0b"),
    ("whisper/config.json", "ffdccec4f3211f4c63310f2b7098f309fe70f3952cedc5e4d11e43f5b2379b98"),
    ("whisper/model.safetensors", "7ebd0e69e78190ffe1438491fa05cc1f5c1aa3a4c4db3bc1723adbb551ea2395"),
)
RESERVE = 3_000_000_000
NAMES = {"parakeet": "Parakeet", "whisper": "Whisper base", "kokoro": "Kokoro"}


class Pause(Exception):
    pass


def sha(path):
    with path.open("rb") as source:
        digest = hashlib.sha256()
        for block in iter(lambda: source.read(1024 * 1024), b""):
            digest.update(block)
        return digest.hexdigest()


def safe(path, directory=False):
    mode = path.lstat()
    # The desktop reads installed, root-owned files without elevation.
    if (mode.st_uid not in (0, os.geteuid()) or mode.st_mode & 0o022
            or not (stat.S_ISDIR if directory else stat.S_ISREG)(mode.st_mode)):
        raise Pause("Voice files have unsafe permissions.")


def directory(path, mode=0o755):
    path.mkdir(mode=mode, exist_ok=True)
    safe(path, True)


def unmetered():
    # NM_METERED_NO and NM_METERED_GUESS_NO. Unknown or no NM means wait.
    nm = "org.freedesktop.NetworkManager"
    try:
        result = subprocess.run(
            ["busctl", "--system", "get-property", nm,
             "/org/freedesktop/NetworkManager", nm, "Metered"],
            capture_output=True, timeout=2, check=True)
        return result.stdout.strip() in (b"u 2", b"u 4")
    except (OSError, subprocess.SubprocessError):
        return False


def sync(path):
    fd = os.open(path, os.O_RDONLY | os.O_NOFOLLOW)
    try:
        os.fsync(fd)
    finally:
        os.close(fd)


def discard(root):
    # The receipt goes last. After a kill, or a power cut, it still says that
    # what is left is ours, so that the next run can finish the work.
    for folder_path, folders, names in os.walk(root, topdown=False):
        for name in names:
            path = Path(folder_path) / name
            if path != root / MANAGED:
                path.unlink()
        for name in folders:
            (Path(folder_path) / name).rmdir()
    sync(root)
    (root / MANAGED).unlink(missing_ok=True)
    root.rmdir()


def exchange_trees(source, dest):
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.renameat2(-100, bytes(source), -100, bytes(dest), 2):
        raise OSError(ctypes.get_errno(), "Cannot switch voice directories")


def swap(source, dest, files, unchanged=lambda old: True):
    for name in files:
        sync(source / name)
    for parent in {Path(name).parent for name in files} - {Path(".")}:
        sync(source / parent)
    sync(source)
    # Never unlink the predecessor until the exchange is durable on both sides.
    exchange = dest.exists()
    if exchange:
        safe(dest, True)
        exchange_trees(source, dest)
    else:
        source.rename(dest)
    sync(dest.parent)
    sync(source.parent)
    if exchange:
        # Writing our files to disk takes a while. A model that the person put
        # in place meanwhile is in the old tree now: give it back, never delete it.
        if not unchanged(source):
            exchange_trees(source, dest)
            sync(dest.parent)
            sync(source.parent)
            raise Pause(f"Voice files changed in {dest.name}. Check again.")
        discard(source)


def matches(path, digest, size):
    return (not path.is_symlink() and path.is_file()
            and path.stat().st_size == size and sha(path) == digest)


def is_part(path):
    return re.fullmatch(r"[a-f0-9]{64}(?:\.refused)?", path.name)


def receipt(root, files):
    return {name: (digest, (root / name).stat().st_mtime_ns)
            for name, (digest, _) in files.items()}


def read_receipt(root):
    marker = root / MANAGED
    if not os.path.lexists(marker):
        return {}
    safe(marker)  # A link or unsafe file is never an absent receipt.
    try:
        with marker.open("rb") as source:
            record = source.read(8193)
    except OSError:
        return {}
    lines = record.splitlines(keepends=True)
    if (len(record) > 8192 or len(lines) < 2
            or lines[0] != f"yantrik-voice-v1 {root.name}\n".encode()):
        return {}
    entries = {}
    for line in lines[1:]:
        match = re.fullmatch(rb"([0-9a-f]{64}) ((?:voices/)?[a-z][a-z0-9_.-]*) (-?[0-9]{1,20})\n", line)
        if not match:
            return {}
        digest, name, stamp = match.groups()
        name = name.decode("ascii")
        if name in entries:
            return {}
        entries[name] = (digest.decode("ascii"), int(stamp))
    return entries


def mark(group, root, files, state):
    previous = check_tree(root, files)
    record = receipt(root, files)
    if record == previous:
        return
    with tempfile.NamedTemporaryFile(dir=state, delete=False) as tmp:
        try:
            tmp.write(f"yantrik-voice-v1 {group}\n".encode("ascii"))
            for name, (digest, stamp) in record.items():
                tmp.write(f"{digest} {name} {stamp}\n".encode("ascii"))
            os.fchmod(tmp.fileno(), 0o644)
            tmp.flush()
            os.fsync(tmp.fileno())
            os.replace(tmp.name, root / MANAGED)
        finally:
            Path(tmp.name).unlink(missing_ok=True)
    sync(root)


def check_tree(root, files):
    # Refuse custom directories, unexpected entries and symlinks, including
    # intermediate components. Only replace or remove an OS model directory.
    safe(root, True)
    recorded = read_receipt(root)
    expected = {root / f for f in files.keys() | recorded.keys()} | {root / MANAGED}
    dirs = {p.parent for p in expected} | {root}
    for directory_path in dirs:
        if directory_path != root:
            if not os.path.lexists(directory_path):
                continue
            safe(directory_path, True)
        for p in directory_path.iterdir():
            if p not in expected and p not in dirs:
                raise Pause(f"Keeping custom voice files in {folder(root)}.")
            safe(p, p in dirs)
    return recorded


def folder(root):
    return ".voice/" + root.name if root.parent.name == ".voice" else root.name


def owned(group, name, digest, meta, files, recorded):
    # A receipt covers individual files. An unknown hash with a new mtime
    # could be a personal model copied over ours, even at the exact same size.
    if name in files and digest == files[name][0]:
        return True
    if not recorded:
        return (f"{group}/{name}", digest) in PREDECESSORS
    return name in recorded and (digest == recorded[name][0] or meta.st_mtime_ns == recorded[name][1])


def inventory(root, files):
    recorded = check_tree(root, files)
    present = {}
    for name in files.keys() | recorded.keys():
        path = root / name
        if path.exists():
            present[name] = path.stat()
    return recorded, present


def fingerprint(index, recorded, present):
    stamp = hashlib.sha256(index.encode())
    for name, entry in sorted(recorded.items()):
        stamp.update(f"{name}:{entry};".encode())
    for name, meta in sorted(present.items()):
        stamp.update(f"{name}:{meta.st_ino}:{meta.st_size}:{meta.st_ctime_ns};".encode())
    return stamp.digest()


def check_discard(root, files, *, staged):
    recorded, present = inventory(root, files)
    # Only private staging may hold an incomplete set. Each of its files is
    # whole and one of our pins, new or old. After a kill it can also hold a
    # predecessor, or a model of the person's that was not given back yet.
    if not recorded and not staged:
        if not all(matches(root / f, *spec) for f, spec in files.items()):
            raise Pause(f"Keeping custom voice files in {folder(root)}.")
        return recorded
    for name, meta in present.items():
        if name in recorded and meta.st_mtime_ns == recorded[name][1]:
            continue
        digest = sha(root / name) if meta.st_size <= 700_000_000 else None
        if not owned(root.name, name, digest, meta, files, recorded):
            raise Pause(f"Keeping custom voice files in {folder(root)}.")
    return recorded


def same_tree(index, root, files, stamp):
    # The files keep their inode and change time when their directory moves.
    try:
        return fingerprint(index, *inventory(root, files)) == stamp
    except Pause:
        return False


class Models:
    def __init__(self, prefix, index=INDEX):
        self.root = prefix / "models"
        self.state = self.root / ".voice"
        self.parts = self.state / "parts"
        self.progress = self.root / ".voice-progress"
        self.session = None
        self.lock_fd = None
        self.transfers = {}
        self.checked = {}
        # Parse the very bytes that are compared with the signed digest.
        with index.open("rb") as source:
            data = source.read(8193)
        if not data or len(data) > 8192 or not data.endswith(b"\n"):
            raise Pause("Invalid voice file list.")
        self.index = hashlib.sha256(data).hexdigest()
        self.groups = {}
        digests = set()
        for line in data.decode("ascii").splitlines():
            match = re.fullmatch(
                r"([0-9a-f]{64}) ([1-9][0-9]{0,8}) (whisper|parakeet|kokoro)/"
                r"((?:voices/)?[a-z][a-z0-9_.-]*) https://[^ ]+", line)
            if not match:
                raise Pause("Invalid voice file list.")
            digest, size, group, name = match.groups()
            if name in self.groups.get(group, {}) or digest in digests:
                raise Pause("Duplicate voice file.")
            digests.add(digest)
            self.groups.setdefault(group, {})[name] = (digest, int(size))

    def inspect(self, verify=False):
        needed, kept = {}, []
        if verify:
            self.checked.clear()
        for group, files in self.groups.items():
            active = self.root / group
            if not os.path.lexists(active):
                needed[group] = files
                continue
            try:
                recorded, present = inventory(active, files)
            except Pause:
                kept.append(group)
                continue
            # A legacy tiny or a custom recogniser can have the same names.
            # Remember a rejected tree only until it or the signed list changes.
            marker = self.root / (".voice-kept-" + group)
            stamp = fingerprint(self.index, recorded, present)
            if not verify and recorded and any(
                    name not in recorded or meta.st_mtime_ns != recorded[name][1]
                    for name, meta in present.items()):
                kept.append(group)
                continue
            if not verify and not recorded and os.path.lexists(marker):
                safe(marker)
                with marker.open("rb") as source:
                    if source.read(33) == stamp:
                        kept.append(group)
                        continue
            complete = present.keys() == files.keys() and all(
                present[f].st_size == size for f, (_, size) in files.items())
            if not verify and complete:
                complete = recorded == receipt(active, files)
            if verify:
                custom = False
                for name, meta in present.items():
                    digest = sha(active / name) if meta.st_size <= 700_000_000 else None
                    if name not in files or digest != files[name][0]:
                        complete = False
                        if not owned(group, name, digest, meta, files, recorded):
                            custom = True
                            break
                if custom:
                    with tempfile.NamedTemporaryFile(dir=self.state, delete=False) as tmp:
                        tmp.write(stamp)
                        os.fchmod(tmp.fileno(), 0o644)
                    os.replace(tmp.name, marker)
                    kept.append(group)
                    continue
                marker.unlink(missing_ok=True)
                self.checked[group] = stamp
            if not complete:
                needed[group] = files
        return needed, kept

    @contextmanager
    def announce(self):
        # Publish a new, already locked inode only after acquiring the private
        # update lock. Byte zero belongs to Stop. A late Stop on an old inode
        # cannot cancel a new session. Death releases the lock automatically.
        with tempfile.NamedTemporaryFile(dir=self.state, delete=False) as tmp:
            fcntl.flock(tmp, fcntl.LOCK_EX)
            os.fchmod(tmp.fileno(), 0o644)
            os.write(tmp.fileno(), b"0")
            os.replace(tmp.name, self.progress)
            self.session = tmp.fileno()
            try:
                yield
            finally:
                self.session = None
                self.progress.unlink(missing_ok=True)

    def running(self, stop=False):
        try:
            fd = os.open(self.progress, os.O_NOFOLLOW | os.O_NONBLOCK |
                         (os.O_RDWR if stop else os.O_RDONLY))
        except FileNotFoundError:
            return None
        try:
            meta = os.fstat(fd)
            if not stat.S_ISREG(meta.st_mode) or meta.st_uid not in (0, os.geteuid()) or meta.st_mode & 0o022:
                raise Pause("Unsafe voice progress file.")
            try:
                fcntl.flock(fd, fcntl.LOCK_SH | fcntl.LOCK_NB)
                return None
            except BlockingIOError:
                if stop:
                    os.pwrite(fd, b"1", 0)
                counts = os.pread(fd, 20, 1)
                if len(counts) == 20 and counts.isdigit():
                    done, total = int(counts[:10]), int(counts[10:])
                    mb = (total + 999999) // 1000000
                    shown = mb if done == total else done // 1000000
                    return f"Offline voice · {shown:,} of {mb:,} MB"
                return "Checking offline voice files…"
        finally:
            os.close(fd)

    def prepare(self):
        safe(self.root.parent, True)
        directory(self.root)
        directory(self.state, 0o700)
        if self.state.stat().st_mode & 0o077:
            raise Pause("The voice staging directory must be private.")

    def lock(self):
        flags = os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW | os.O_NONBLOCK
        handle = os.fdopen(os.open(self.state / "lock", flags, 0o600), "w")
        meta = os.fstat(handle.fileno())
        if not stat.S_ISREG(meta.st_mode) or meta.st_uid != os.geteuid() or meta.st_nlink != 1:
            handle.close()
            raise Pause("Unsafe voice lock.")
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            handle.close()
            raise Pause("A voice update is running.")
        return handle

    def guard(self, left=0):
        if self.session is not None:
            if os.pread(self.session, 1, 0) == b"1":
                raise Pause("Voice download stopped. Resume when ready.")
            if self.transfers:
                total = sum(self.transfers.values())
                done = sum(min(p.stat().st_size, size) for p, size in self.transfers.items() if p.exists())
                os.pwrite(self.session, f"{done:010}{total:010}".encode(), 1)
                left = total - done
        if shutil.disk_usage(self.root).free < RESERVE + left:
            raise Pause("Skipped voice files. The download would leave less than 3 GB free.")
        if not unmetered():
            raise Pause("Voice files paused. Connect to an unmetered network.")

    def fetch(self, url, part, digest, size, fetch):
        # Only a fixed digest goes into the URL. The shell supplies its own
        # fetch_whole definition. All paths and URLs remain positional data.
        script = fetch + """
info() { :; }
# The shared loop overrides the stall threshold on its first four attempts.
# On the last, even a very slow line is fine while bytes keep arriving.
curl() {
    command curl -q --silent --show-error --max-time 86400 --max-redirs 0 \
        --speed-limit 1 --speed-time 60 --max-filesize "$limit" "$@"
}
limit="$4"
# The helper owns the pipe's only writer. Even SIGKILL closes it. Keep the
# private update lock until this entire process group has stopped writing.
exec {watch}<&0
( read -r _ <&"$watch" || kill -KILL -- "-$$" ) &
watcher=$!
trap 'kill "$watcher" 2>/dev/null || :' EXIT
fetch_whole "$@" </dev/null
"""
        with subprocess.Popen(["bash", "-c", script, "voice", url, part, digest, str(size)],
                              stdin=subprocess.PIPE, pass_fds=(self.lock_fd,),
                              start_new_session=True) as process:
            try:
                while process.poll() is None:
                    self.guard()
                    try:
                        process.wait(timeout=1)
                    except subprocess.TimeoutExpired:
                        pass
            finally:
                if process.poll() is None:
                    os.killpg(process.pid, signal.SIGKILL)
        if process.returncode == 65:
            raise Pause("A voice file failed verification. Kept the current voice.")
        if process.returncode:
            raise Pause("Voice download interrupted. Resume when ready.")

    def install(self, base, updater, fetch):
        self.guard()
        try:
            probe = subprocess.run([updater, "voice", "probe"], capture_output=True,
                                   text=True, timeout=30)
        except subprocess.TimeoutExpired:
            raise Pause("Could not reach the voice update server. Try again later.")
        if probe.returncode == 12:
            raise Pause("Could not reach the voice update server. Try again later.")
        signed = probe.stdout.strip() if probe.returncode == 0 else ""
        if self.index != signed:
            raise Pause("No matching signed voice files. Check for system updates.")
        self.guard()
        needed, kept = self.inspect(verify=True)
        directory(self.parts, 0o700)
        tasks = {}
        for group, files in needed.items():
            stage = self.state / group
            directory(stage)
            if check_discard(stage, files, staged=True).keys() - files.keys():
                # Never activate obsolete receipt entries alongside new pins.
                discard(stage)
                directory(stage)
            for name, (digest, size) in files.items():
                dest = stage / name
                directory(dest.parent)
                # A crash while assembling the tree can leave a finished file.
                # Never continue a partial by its role or its old model name.
                if matches(dest, digest, size):
                    self.transfers[dest] = size
                    continue
                part = self.parts / digest
                if os.path.lexists(part):
                    safe(part)
                    if part.stat().st_nlink != 1:
                        raise Pause("Unsafe staged voice file.")
                self.transfers[part] = size
                tasks[part] = (dest, digest, size)
        for part, (_, digest, size) in tasks.items():
            self.guard()
            self.fetch(base + "/voice-" + digest, part, digest, size, fetch)
            if not matches(part, digest, size):
                raise Pause("A voice file failed verification. Kept the current voice.")
            part.chmod(0o644)
        self.guard()
        if self.index != sha(INDEX):
            raise Pause("The system was updated. Check the voice files again.")
        # A power cut must not leave a name without its bytes. This is the slow
        # part, so it comes before anything in staging changes.
        for part in tasks:
            sync(part)
        # The receipt of an exchanged predecessor may still be in staging. It
        # says nothing of the files that come now. Were it kept, a kill before
        # the next mark would make our own files look like the person's. First
        # goes what it alone vouches for, then the receipt itself.
        for dest, _, _ in tasks.values():
            dest.unlink(missing_ok=True)
        for group in needed:
            sync(self.state / group)
            (self.state / group / MANAGED).unlink(missing_ok=True)
            sync(self.state / group)
        # No active path changes until every file is complete and checked.
        for part, (dest, _, _) in tasks.items():
            part.replace(dest)
        for group, files in self.groups.items():
            if group in kept:
                continue
            active = self.root / group
            # A person may replace a model during a long transfer. Recheck
            # before adopting or exchanging the tree we verified earlier.
            current = fingerprint(self.index, *inventory(active, files)) if os.path.lexists(active) else None
            if current != self.checked.get(group):
                raise Pause(f"Voice files changed in {group}. Check again.")
            if group in needed:
                stage = self.state / group
                mark(group, stage, files, self.state)
                swap(stage, active, files,
                     lambda old: same_tree(self.index, old, files, current))
            else:
                # Adopt an unmarked set only after verifying every file.
                mark(group, active, files, self.state)
        self.cleanup(kept)
        self.ready(kept)

    def cleanup(self, kept):
        # A kill between exchange and deletion leaves the predecessor in
        # private staging. Recheck the active set first, even on a no-op run.
        for group, files in self.groups.items():
            stage = self.state / group
            if group in kept or not os.path.lexists(stage):
                continue
            check_discard(stage, files, staged=True)
            sync(self.root)
            sync(self.state)
            discard(stage)
        # A custom group might be temporary. Keep any resumable bytes for
        # its current pins, even when another group installed successfully.
        reserved = {digest for group in kept for digest, _ in self.groups[group].values()}
        for part in self.parts.iterdir():
            if is_part(part) and part.stem not in reserved and stat.S_ISREG(part.lstat().st_mode):
                safe(part)
                part.unlink()

    def remove(self):
        # Preflight the entire operation. Never remove the first group before
        # discovering that a later group contains damaged or personal files.
        plan, kept, stamps = [], [], {}
        for group, files in self.groups.items():
            active = self.root / group
            stage = self.state / group
            for root in (stage, active):
                if not os.path.lexists(root):
                    continue
                try:
                    if root == active:
                        stamps[active] = fingerprint(self.index, *inventory(active, files))
                    check_discard(root, files, staged=root == stage)
                except Pause:
                    kept.append(folder(root))
            plan.append((active, stage, files))
        if os.path.lexists(self.parts):
            safe(self.parts, True)
            for part in self.parts.iterdir():
                safe(part)
                if not is_part(part):
                    raise Pause("Nothing removed. Unrecognised staged voice files.")
        if kept:
            raise Pause("Nothing removed. Custom, unsafe or damaged files in " + ", ".join(kept) + ".")
        for active, stage, files in plan:
            if stage.exists():
                discard(stage)
            if active.exists():
                active.rename(stage)
                # Checking every file takes seconds: see `swap`.
                if not same_tree(self.index, stage, files, stamps.get(active)):
                    stage.rename(active)
                    raise Pause(f"Voice files changed in {active.name}. Check again.")
                discard(stage)
        if self.parts.exists():
            shutil.rmtree(self.parts)

    def ready(self, kept):
        if kept:
            print("ready=Kept custom voice files in " + ", ".join(kept) + ".")
        else:
            print("ready=Offline voice files installed.")

    def status(self):
        running = self.running()
        if running:
            print("running=" + running)
            return
        needed, kept = self.inspect()
        if not needed:
            self.ready(kept)
            return
        total = sum(size for files in needed.values() for _, size in files.values())
        names = ", ".join(NAMES[g] for g in needed)
        label = f"{names} · up to {(total + 999999) // 1000000:,} MB"
        if shutil.disk_usage(self.root if self.root.exists() else self.root.parent).free < RESERVE + total:
            print(f"skip={label} skipped. Less than 3 GB would remain.")
        else:
            print("offer=" + label)


def main():
    command, prefix, *args = sys.argv[1:]
    models = Models(Path(prefix))
    if command == "status":
        models.status()
        return
    models.prepare()
    if command == "stop":
        if models.running(stop=True) is None:
            raise Pause("No voice download is running.")
        return
    with models.lock() as lock:
        if command == "install":
            models.lock_fd = lock.fileno()
            with models.announce():
                models.install(*args)
        elif command == "remove":
            models.remove()
        else:
            raise Pause("Unknown voice command.")


if __name__ == "__main__":
    try:
        main()
    except Pause as err:
        print("retry=" + str(err))
        sys.exit(1)
    except (OSError, UnicodeError):
        print("retry=Could not update the voice files on disk.")
        sys.exit(1)
