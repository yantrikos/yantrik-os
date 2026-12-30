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

INDEX = Path(__file__).with_name("voice-models.list")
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
    if (mode.st_uid != os.geteuid() or mode.st_mode & 0o022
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


def swap(source, dest):
    # Both directories live on the models filesystem. Never unlink the old
    # directory first, even on a filesystem without RENAME_EXCHANGE.
    if not dest.exists():
        source.rename(dest)
        return
    safe(dest, True)
    libc = ctypes.CDLL(None, use_errno=True)
    if libc.renameat2(-100, bytes(source), -100, bytes(dest), 2):
        raise OSError(ctypes.get_errno(), "Cannot switch voice directories")
    shutil.rmtree(source)


def matches(path, digest, size):
    return (not path.is_symlink() and path.is_file()
            and path.stat().st_size == size and sha(path) == digest)


def check_tree(root, files):
    # Refuse custom directories, unexpected entries and symlinks, including
    # intermediate components. Only replace or remove an OS model directory.
    expected = {root / f for f in files}
    dirs = {p.parent for p in expected} | {root}
    safe(root, True)
    for directory_path in dirs:
        if directory_path != root:
            if not os.path.lexists(directory_path):
                continue
            safe(directory_path, True)
        for p in directory_path.iterdir():
            if p not in expected and p not in dirs:
                raise Pause("Keeping custom voice files in " + root.name + ".")
            safe(p, p in dirs)


class Models:
    def __init__(self, prefix, index=INDEX):
        self.root = prefix / "models"
        self.state = self.root / ".voice"
        self.stop = self.state / "stop"
        # Parse the very bytes that are compared with the signed digest.
        with index.open("rb") as source:
            data = source.read(8193)
        if not data or len(data) > 8192 or not data.endswith(b"\n"):
            raise Pause("Invalid voice file list.")
        self.index = hashlib.sha256(data).hexdigest()
        self.groups = {}
        for line in data.decode("ascii").splitlines():
            match = re.fullmatch(
                r"([0-9a-f]{64}) ([1-9][0-9]{0,8}) (whisper|parakeet|kokoro)/"
                r"((?:voices/)?[a-z][a-z0-9_.-]*) https://[^ ]+", line)
            if not match:
                raise Pause("Invalid voice file list.")
            digest, size, group, name = match.groups()
            if name in self.groups.get(group, {}):
                raise Pause("Duplicate voice file.")
            self.groups.setdefault(group, {})[name] = (digest, int(size))

    def needed(self):
        return {g: files for g, files in self.groups.items()
                if not all(matches(self.root / g / f, *spec) for f, spec in files.items())}

    def prepare(self):
        safe(self.root.parent, True)
        directory(self.root)
        directory(self.state, 0o700)
        if self.state.stat().st_mode & 0o077:
            raise Pause("The voice staging directory must be private.")

    def lock(self):
        handle = os.fdopen(os.open(self.state / "lock",
                                   os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW, 0o600), "w")
        try:
            fcntl.flock(handle, fcntl.LOCK_EX | fcntl.LOCK_NB)
        except BlockingIOError:
            handle.close()
            raise Pause("A voice update is running.")
        return handle

    def guard(self, left=0):
        if self.stop.exists():
            raise Pause("Voice download stopped. Resume when ready.")
        if shutil.disk_usage(self.root).free < RESERVE + left:
            raise Pause("Skipped voice files. The download would leave less than 3 GB free.")
        if not unmetered():
            raise Pause("Voice files paused. Connect to an unmetered network.")

    def fetch(self, url, part, digest, size, fetch):
        # Only a fixed digest goes into the URL. The shell supplies its own
        # fetch_whole definition. All paths and URLs remain positional data.
        script = fetch + """
info() { :; }
curl() { command curl -q --silent --show-error --max-time 1800 --max-redirs 0 --max-filesize "$limit" "$@"; }
limit="$4"
if [ -s "$2" ]; then
    curl -f --connect-timeout 15 --speed-limit 100000 --speed-time 20 -C - -o "$2" "$1" && exit 0
    [ "$?" = 33 ] || exit 1
fi
fetch_whole "$1" "$2" "$3"
"""
        with subprocess.Popen(["bash", "-c", script, "voice", url, part, digest, str(size)],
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
        if process.returncode:
            raise Pause("Voice download interrupted. Resume when ready.")

    def install(self, base, updater, fetch):
        self.stop.unlink(missing_ok=True)
        self.guard()
        try:
            probe = subprocess.run([updater, "voice", "probe"], capture_output=True,
                                   text=True, timeout=30)
        except subprocess.TimeoutExpired:
            raise Pause("Voice update information took too long to arrive.")
        signed = probe.stdout.strip() if probe.returncode == 0 else ""
        if self.index != signed:
            raise Pause("No matching signed voice files. Check for system updates.")
        needed = self.needed()
        tasks = []
        left = 0
        for group, files in needed.items():
            active = self.root / group
            if os.path.lexists(active):
                check_tree(active, files)
                # Only replace the reviewed predecessor or a partial set of
                # matching files. A custom recogniser can use the same names.
                legacy = {
                    "config.json": "ffdccec4f3211f4c63310f2b7098f309fe70f3952cedc5e4d11e43f5b2379b98",
                    "model.safetensors": "7ebd0e69e78190ffe1438491fa05cc1f5c1aa3a4c4db3bc1723adbb551ea2395",
                } if group == "whisper" else {}
                for name, (digest, _) in files.items():
                    old = active / name
                    if old.exists() and (old.stat().st_size > 700_000_000
                                         or sha(old) not in (digest, legacy.get(name))):
                        raise Pause("Keeping custom voice files in " + group + ".")
            stage = self.state / group
            directory(stage)
            check_tree(stage, files)
            for name, (digest, size) in files.items():
                part = stage / name
                directory(part.parent)
                if matches(part, digest, size):
                    continue
                if part.exists() and part.stat().st_size >= size:
                    part.unlink()
                # Reserve the full file even if a server rejects a Range.
                left += size
                tasks.append((part, digest, size))
        self.guard(left)
        for part, digest, size in tasks:
            self.guard(left)
            self.fetch(base + "/voice-" + digest, part, digest, size, fetch)
            if not matches(part, digest, size):
                part.unlink(missing_ok=True)
                raise Pause("A voice file failed verification. Kept the current voice.")
            part.chmod(0o644)
            left -= size
        self.guard()
        if self.index != sha(INDEX):
            raise Pause("The system was updated. Check the voice files again.")
        # No active path changes until every file is complete and checked.
        for group in needed:
            swap(self.state / group, self.root / group)

    def remove(self):
        for group, files in self.groups.items():
            active = self.root / group
            stage = self.state / group
            if stage.exists():
                check_tree(stage, files)
                shutil.rmtree(stage)
            if os.path.lexists(active):
                check_tree(active, files)
                if all(matches(active / f, *spec) for f, spec in files.items()):
                    active.rename(stage)
                    shutil.rmtree(stage)

    def status(self):
        needed = self.needed()
        if not needed:
            print("ready=Offline voice files installed.")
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
        os.close(os.open(models.stop, os.O_WRONLY | os.O_CREAT | os.O_NOFOLLOW, 0o600))
        return
    with models.lock():
        if command == "install":
            models.install(*args)
            print("ready=Offline voice files installed.")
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
