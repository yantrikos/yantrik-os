"""Local fixtures only. Run as a normal user with python3 -I voice-models-test.py."""
import hashlib
import http.server
import importlib.util
import os
from pathlib import Path
import shutil
import subprocess
import tempfile
import threading
import time
import unittest
from unittest.mock import patch

HERE = Path(__file__).resolve().parent
SPEC = importlib.util.spec_from_file_location("voice", HERE / "voice-models.py")
voice = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(voice)
DATA = b"checked bytes" * 8192
SHA = hashlib.sha256(DATA).hexdigest()


class Server(http.server.BaseHTTPRequestHandler):
    def log_message(self, *_):
        pass

    def do_GET(self):
        self.server.requests.append((self.path, self.headers.get("Range")))
        if self.path == "/nightly/release.signed":
            data = self.server.manifest
        elif self.path == "/nightly/voice-" + SHA:
            data = self.server.model
        else:
            self.send_error(404)
            return
        offset = int(self.headers.get("Range", "bytes=0-")[6:-1])
        self.send_response(206 if offset else 200)
        self.send_header("Content-Length", str(len(data) - offset))
        if offset:
            self.send_header("Content-Range", f"bytes {offset}-{len(data)-1}/{len(data)}")
        self.end_headers()
        self.wfile.write(data[offset:offset + 32768])
        if self.server.hold and self.path.endswith(SHA):
            self.server.release.wait(10)
        try:
            self.wfile.write(data[offset + 32768:])
        except (BrokenPipeError, ConnectionResetError):
            pass


class Tests(unittest.TestCase):
    def setUp(self):
        self.temp = tempfile.TemporaryDirectory()
        self.addCleanup(self.temp.cleanup)
        self.root = Path(self.temp.name)
        self.bin = self.root / "bin"
        self.bin.mkdir()
        self.index = self.bin / "voice-models.list"
        self.index.write_text(f"{SHA} {len(DATA)} whisper/config.json https://invalid.invalid/file\n")
        self.models = voice.Models(self.root, self.index)
        self.active = self.root / "models/whisper"
        self.active.mkdir(parents=True)
        self.part = self.root / "models/.voice/whisper/config.json"

    def serve(self):
        self.http = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server)
        self.http.requests = []
        self.http.hold = False
        self.http.model = DATA
        self.http.release = threading.Event()
        threading.Thread(target=self.http.serve_forever, daemon=True).start()
        self.addCleanup(self.http.server_close)
        self.addCleanup(self.http.shutdown)
        self.addCleanup(self.http.release.set)
        self.env = dict(os.environ, YANTRIK_SELFTEST="1", YANTRIK_VERIFY_ROOT_UID=str(os.getuid()),
                        YANTRIK_PREFIX=str(self.root), PATH=str(self.bin) + ":" + os.environ["PATH"])
        (self.root / "update.conf").write_text(
            f"CHANNEL=nightly\nHOST=127.0.0.1:{self.http.server_port}\nSCHEME=http\n")
        for name in ("yantrik-update", "yantrik-update-verify", "yantrik-update-args", "voice-models.py"):
            shutil.copyfile(HERE / name, self.bin / name)
            (self.bin / name).chmod(0o755)
        self.meter(2)
        key = self.root / "key"
        pub = self.root / "share/update-keys/nightly.test.pub"
        pub.parent.mkdir(parents=True)
        subprocess.run(["openssl", "genpkey", "-algorithm", "ed25519", "-out", key], check=True)
        subprocess.run(["openssl", "pkey", "-in", key, "-pubout", "-out", pub], check=True)
        (self.bin / "yantrik-root-files.sha256").write_text(
            voice.sha(pub) + "  update-keys/nightly.test.pub\n")
        manifest = self.root / "release.signed"
        subprocess.run(["bash", HERE / "sign-manifest.sh", "--channel", "nightly", "--git", "ab12345",
                        "--version", "1.0", "--artifact", "os.tar.zst", "--sha256", SHA,
                        "--key-file", key, "--voice-index", self.index, "--out", manifest], check=True)
        self.http.manifest = manifest.read_bytes()

    def meter(self, value):
        stub = self.bin / "busctl"
        stub.write_text(f"#!/bin/sh\necho 'u {value}'\n")
        stub.chmod(0o755)

    def command(self, action, ok=True):
        result = subprocess.run([self.bin / "yantrik-update", "voice", action],
                                capture_output=True, text=True, env=self.env, timeout=15)
        self.assertEqual(result.returncode == 0, ok, result.stdout + result.stderr)
        return result.stdout

    def test_signed_offer_resume_and_remove(self):
        self.serve()
        self.assertIn("offer=Whisper base", self.command("status"))
        self.assertEqual(self.http.requests, [])
        self.part.parent.mkdir(parents=True)
        self.part.parent.parent.chmod(0o700)
        self.part.write_bytes(DATA[:5000])
        self.assertIn("ready=", self.command("install"))
        self.assertEqual(self.http.requests[-1], ("/nightly/voice-" + SHA, "bytes=5000-"))
        self.assertEqual((self.active / "config.json").read_bytes(), DATA)
        self.assertIn("ready=", self.command("status"))
        self.command("remove")
        self.assertFalse(self.active.exists())

    def test_bad_signature_or_different_index_gets_no_model(self):
        self.serve()
        self.index.write_text(self.index.read_text().replace("file", "other"))
        self.assertIn("signed", self.command("install", False))
        self.index.write_text(self.index.read_text().replace("other", "file"))
        self.http.manifest = self.http.manifest.replace(b"ab12345", b"abcdef1")
        self.assertIn("signed", self.command("install", False))
        self.assertEqual(self.http.requests, [("/nightly/release.signed", None)] * 2)

    def test_wrong_bytes_do_not_replace_the_active_directory(self):
        self.serve()
        inode = self.active.stat().st_ino
        self.http.model = b"x" * len(DATA)
        self.assertIn("verification", self.command("install", False))
        self.assertEqual(inode, self.active.stat().st_ino)
        self.assertFalse(self.part.exists())

    def test_metered_or_unknown_never_probes(self):
        self.serve()
        for value in (0, 1, 3):
            self.meter(value)
            self.assertIn("unmetered", self.command("install", False))
        self.assertEqual(self.http.requests, [])

    def test_stop_then_resume(self):
        self.serve()
        self.http.hold = True
        with subprocess.Popen([self.bin / "yantrik-update", "voice", "install"], env=self.env,
                              stdout=subprocess.PIPE, text=True) as running:
            for _ in range(100):
                if self.part.exists() and self.part.stat().st_size:
                    break
                time.sleep(0.05)
            self.assertIn("running", self.command("remove", False))
            self.command("stop")
            self.assertIn("stopped", running.communicate(timeout=6)[0])
        self.http.release.set()
        self.assertLess(self.part.stat().st_size, len(DATA))
        self.assertIn("ready=", self.command("install"))
        self.assertTrue(self.http.requests[-1][1].startswith("bytes="))

    def test_metered_mid_transfer(self):
        self.serve()
        self.http.hold = True
        with subprocess.Popen([self.bin / "yantrik-update", "voice", "install"], env=self.env,
                              stdout=subprocess.PIPE, text=True) as running:
            for _ in range(100):
                if self.part.exists() and self.part.stat().st_size:
                    break
                time.sleep(0.05)
            self.assertTrue(self.part.exists())
            self.meter(1)
            self.assertIn("unmetered", running.communicate(timeout=6)[0])
        self.assertEqual(list(self.active.iterdir()), [])

    def test_bad_path_or_repeated_entry_is_refused(self):
        line = self.index.read_text()
        for bad in (line + line, line.replace("config.json", "../secret"), "x" * 8193):
            self.index.write_text(bad)
            with self.assertRaises(voice.Pause):
                voice.Models(self.root, self.index)

    def test_reserve(self):
        with patch.object(voice.shutil, "disk_usage") as usage, patch.object(voice, "unmetered", return_value=True):
            usage.return_value.free = voice.RESERVE + len(DATA)
            self.models.guard(len(DATA))
            usage.return_value.free -= 1
            with self.assertRaisesRegex(voice.Pause, "3 GB"):
                self.models.guard(len(DATA))

    def test_custom_directory_or_symlink_survives(self):
        self.serve()
        other = self.active / "extra"
        other.touch()
        self.assertIn("custom", self.command("install", False))
        other.unlink()
        (self.active / "config.json").symlink_to(self.index)
        self.assertIn("unsafe", self.command("remove", False))
        self.assertTrue(self.index.exists())

    def test_cached_build_inputs_are_checked_before_install(self):
        script = self.bin / "voice-assets.sh"
        shutil.copyfile(HERE / script.name, script)
        self.index.write_text(f"{SHA} {len(DATA)} whisper/config.json "
                              f"https://huggingface.co/example/resolve/{'1' * 40}/config.json\n")
        cache = self.root / "cache"
        cache.mkdir()
        (cache / SHA).write_bytes(DATA)
        stub = self.bin / "curl"
        stub.write_text("#!/bin/sh\nexit 22\n")
        stub.chmod(0o755)
        env = dict(os.environ, PATH=str(self.bin) + ":" + os.environ["PATH"],
                   YANTRIK_VOICE_CACHE=str(cache))
        for action in ("base", "image"):
            args = ["bash", script, action, self.root / "models"]
            (cache / SHA).write_bytes(DATA)
            subprocess.run(args, env=env, check=True)
            (cache / SHA).write_bytes(b"x" * len(DATA))
            self.assertNotEqual(subprocess.run(args, env=env).returncode, 0)
            self.assertEqual((self.active / "config.json").read_bytes(), DATA)

    def test_worker_paths_share_the_runtime_and_reject_links(self):
        for name in ("libonnxruntime.so", "libsherpa-onnx-c-api.so",
                     "yantrik-hearing", "yantrik-speaking"):
            (self.bin / name).write_text(name)
            (self.bin / name).chmod(0o755)
        subprocess.run(["bash", HERE / "bundle-root-helpers.sh", self.root], check=True)
        helpers = self.root / "share/root-helpers"
        args = ["bash", HERE / "voice-runtime.sh", self.root]
        subprocess.run(args, check=True)
        hearing = self.root / "lib/hearing"
        self.assertEqual(sorted(p.name for p in hearing.iterdir()),
                         ["libonnxruntime.so", "libsherpa-onnx-c-api.so", "yantrik-hearing"])
        self.assertEqual((helpers / "yantrik-speaking").read_text(), "yantrik-speaking")
        hearing.rename(self.root / "old")
        hearing.symlink_to(helpers)
        self.assertNotEqual(subprocess.run(args).returncode, 0)
        self.assertFalse((helpers / "yantrik-hearing").exists())

    def test_real_index_is_complete(self):
        models = voice.Models(self.root)
        self.assertEqual(set(models.groups), set(voice.NAMES))
        sizes = [size for files in models.groups.values() for _, size in files.values()]
        self.assertEqual((len(sizes), sum(sizes)), (9, 1142480648))


if __name__ == "__main__":
    if os.getuid() == 0:
        raise SystemExit("Run as an unprivileged user")
    unittest.main()
