"""Local fixtures only. Run as a normal user with python3 -I voice-models-test.py."""
import hashlib
import http.server
import importlib.util
import os
from pathlib import Path
import shutil
import socket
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
        if getattr(self.server, "ignore_range", False):
            offset = 0
        self.send_response(206 if offset else 200)
        self.send_header("Content-Length", str(len(data) - offset))
        if offset:
            self.send_header("Content-Range", f"bytes {offset}-{len(data)-1}/{len(data)}")
        self.end_headers()
        self.wfile.write(data[offset:offset + 32768])
        if self.server.hold and self.path.endswith(SHA):
            self.connection.settimeout(0.1)
            until = time.monotonic() + 10
            while not self.server.release.is_set() and time.monotonic() < until:
                try:
                    if not self.connection.recv(1):
                        self.server.closed.set()
                        return
                except socket.timeout:
                    continue
                except ConnectionResetError:
                    self.server.closed.set()
                    return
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
        self.part = self.root / "models/.voice/parts" / SHA

    def serve(self):
        self.http = http.server.ThreadingHTTPServer(("127.0.0.1", 0), Server)
        self.http.requests = []
        self.http.hold = False
        self.http.model = DATA
        self.http.closed = threading.Event()
        self.http.release = threading.Event()
        threading.Thread(target=self.http.serve_forever, daemon=True).start()
        self.addCleanup(self.http.server_close)
        self.addCleanup(self.http.shutdown)
        self.addCleanup(self.http.release.set)
        self.env = dict(os.environ, YANTRIK_SELFTEST="1", YANTRIK_VERIFY_ROOT_UID=str(os.getuid()),
                        YANTRIK_PREFIX=str(self.root), PATH=str(self.bin) + ":" + os.environ["PATH"])
        (self.root / "update.conf").write_text(
            f"CHANNEL=nightly\nHOST=127.0.0.1:{self.http.server_port}\nSCHEME=http\n")
        for name in ("yantrik-update", "yantrik-update-verify", "yantrik-update-args",
                     "yantrik-harness-bridge.sh", "voice-models.py"):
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
            self.assertIn("running=", self.command("status"))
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

    def test_stop_before_install_and_during_startup(self):
        self.serve()
        self.assertIn("No voice download", self.command("stop", False))
        self.models.prepare()
        with self.models.lock(), self.models.announce():
            self.command("stop")
            with self.assertRaisesRegex(voice.Pause, "stopped"):
                self.models.install("", "", "")
        self.assertEqual(self.http.requests, [])
        self.assertIn("ready=", self.command("install"))

    def test_progress_reopens_with_current_bytes_and_stale_stop_is_harmless(self):
        self.serve()
        self.models.prepare()
        with self.models.lock(), self.models.announce(), patch.object(voice, "unmetered", return_value=True):
            with self.models.state.joinpath("sparse").open("wb") as part:
                part.truncate(340_000_000)
                self.models.transfers[Path(part.name)] = 1_142_480_648
                self.models.guard()
                self.assertIn("340 of 1,143 MB", self.command("status"))
                part.truncate(1_142_480_648)
                self.models.guard()
                self.assertIn("1,143 of 1,143 MB", self.command("status"))
                self.command("stop")
        self.assertIn("offer=", self.command("status"))
        self.assertIn("ready=", self.command("install"))

    def test_kill_closes_socket_and_releases_lock(self):
        self.serve()
        self.http.hold = True
        with subprocess.Popen([self.bin / "yantrik-update", "voice", "install"], env=self.env) as running:
            for _ in range(100):
                if self.part.exists() and self.part.stat().st_size:
                    break
                time.sleep(0.05)
            running.kill()
            running.wait(timeout=2)
            self.assertTrue(self.http.closed.wait(3))
            self.assertIn("offer=", self.command("status"))
            self.assertIn("No voice download", self.command("stop", False))
        self.http.release.set()
        self.assertIn("ready=", self.command("install"))
        self.assertTrue(self.http.requests[-1][1].startswith("bytes="))

    def test_short_success_keeps_partial_until_the_next_install(self):
        self.serve()
        self.http.model = DATA[:32768]
        self.assertIn("interrupted", self.command("install", False))
        self.assertEqual(self.part.read_bytes(), self.http.model)
        self.http.model = DATA
        self.assertIn("ready=", self.command("install"))
        self.assertEqual(self.http.requests[-1][1], "bytes=32768-")

    def test_two_separate_resume_refusals_restart_the_signed_transfer(self):
        self.serve()
        self.models.prepare()
        self.part.parent.mkdir()
        self.part.write_bytes(DATA[:5000])
        self.http.ignore_range = True
        self.assertIn("interrupted", self.command("install", False))
        self.assertEqual(self.part.read_bytes(), DATA[:5000])
        self.assertIn("ready=", self.command("install"))
        self.assertEqual([r for url, r in self.http.requests if url.endswith(SHA)],
                         ["bytes=5000-", "bytes=5000-", None])
        self.assertEqual((self.active / "config.json").read_bytes(), DATA)
        self.assertFalse(list(self.part.parent.iterdir()))

    def test_marked_damage_offers_repair_and_can_be_removed(self):
        self.serve()
        self.command("install")
        file = self.active / "config.json"
        damaged = b"!" + DATA[1:]
        stamp = file.stat().st_mtime_ns
        file.write_bytes(damaged)
        os.utime(file, ns=(stamp, stamp))
        # Same size and time are invisible to About. Explicit install hashes.
        self.assertIn("ready=", self.command("status"))
        file.write_bytes(b"cut short")
        os.utime(file, ns=(stamp, stamp))
        self.assertIn("offer=", self.command("status"))
        self.http.model = damaged
        self.assertIn("verification", self.command("install", False))
        self.assertEqual(file.read_bytes(), b"cut short")
        file.write_bytes(damaged)
        os.utime(file, ns=(stamp, stamp))
        self.http.model = DATA
        self.assertIn("ready=", self.command("install"))
        self.assertEqual(file.read_bytes(), DATA)
        self.assertIn("ready=", self.command("status"))
        stamp = file.stat().st_mtime_ns
        file.write_bytes(b"cut short")
        os.utime(file, ns=(stamp, stamp))
        self.command("remove")
        self.assertFalse(self.active.exists())

    def test_replacement_over_managed_file_survives_install_and_remove(self):
        self.serve()
        self.command("install")
        file = self.active / "config.json"
        marker = self.active / voice.MANAGED
        record = marker.read_bytes()
        stamp = file.stat().st_mtime_ns
        for personal in (b"!" + DATA[1:], DATA + b"larger model"):
            file.write_bytes(personal)
            os.utime(file, ns=(stamp, stamp + 1))
            self.assertIn("custom voice files in whisper", self.command("status"))
            self.assertIn("custom voice files in whisper", self.command("install"))
            self.assertIn("whisper", self.command("remove", False))
            self.assertEqual(file.read_bytes(), personal)
            self.assertEqual(marker.read_bytes(), record)
        self.assertEqual(sum(url.endswith(SHA) for url, _ in self.http.requests), 1)
        file.write_bytes(DATA)
        os.utime(file, ns=(stamp, stamp + 1))
        self.assertIn("installed", self.command("install"))
        self.assertIn("installed", self.command("status"))

    def test_old_receipt_names_follow_the_same_ownership_rule(self):
        self.serve()
        old = self.active / "voices/previous.bin"
        old.parent.mkdir()
        old.write_bytes(b"previous")
        stamp = old.stat().st_mtime_ns
        marker = self.active / voice.MANAGED
        marker.write_text(f"yantrik-voice-v1 whisper\n{voice.sha(old)} voices/previous.bin {stamp}\n")
        old.write_bytes(b"personal")
        os.utime(old, ns=(stamp, stamp + 1))
        self.assertIn("custom", self.command("install"))
        self.assertIn("whisper", self.command("remove", False))
        self.assertEqual(old.read_bytes(), b"personal")
        os.utime(old, ns=(stamp, stamp))
        self.assertIn("offer=", self.command("status"))
        self.assertIn("installed", self.command("install"))
        self.assertFalse(old.exists())
        self.assertEqual((self.active / "config.json").read_bytes(), DATA)

    def test_predecessor_does_not_override_a_different_receipt(self):
        self.models.prepare()
        file = self.active / "config.json"
        file.write_bytes(DATA)
        stamp = file.stat().st_mtime_ns
        voice.mark("whisper", self.active, self.models.groups["whisper"], self.models.state)
        file.write_bytes(b"earlier release")
        os.utime(file, ns=(stamp, stamp + 1))
        with patch.object(voice, "PREDECESSORS", (("whisper/config.json", voice.sha(file)),)):
            self.assertEqual(self.models.inspect(verify=True), ({}, ["whisper"]))
            with self.assertRaisesRegex(voice.Pause, "whisper"):
                self.models.remove()
        self.assertEqual(file.read_bytes(), b"earlier release")

    def test_bad_marker_is_rebuilt_only_over_verified_files(self):
        self.serve()
        file = self.active / "config.json"
        marker = self.active / voice.MANAGED
        file.write_bytes(DATA)
        marker.write_bytes(b"torn")
        self.assertIn("installed", self.command("install"))
        self.assertIn("installed", self.command("status"))
        self.assertEqual(self.http.requests, [("/nightly/release.signed", None)])
        marker.write_bytes(b"torn")
        file.write_bytes(b"mine")
        self.assertIn("custom", self.command("install"))
        self.assertIn("Nothing removed", self.command("remove", False))
        self.assertEqual(file.read_bytes(), b"mine")

    def test_unreadable_marker_on_matching_files_is_replaced(self):
        self.serve()
        self.command("install")
        marker = self.active / voice.MANAGED
        marker.chmod(0)
        self.assertIn("installed", self.command("install"))
        self.assertIn("installed", self.command("status"))
        self.assertEqual(marker.stat().st_mode & 0o777, 0o644)
        self.assertEqual(sum(url.endswith(SHA) for url, _ in self.http.requests), 1)

    def test_obsolete_staged_file_cannot_be_activated_or_discarded_if_replaced(self):
        self.serve()
        self.models.prepare()
        stage = self.models.state / "whisper"
        stage.mkdir()
        old = stage / "old.bin"
        old.write_bytes(b"previous")
        stamp = old.stat().st_mtime_ns
        voice.mark("whisper", stage, {"old.bin": (voice.sha(old), 8)}, self.models.state)
        old.write_bytes(b"personal")
        os.utime(old, ns=(stamp, stamp + 1))
        self.assertIn(".voice/whisper", self.command("install", False))
        self.assertIn(".voice/whisper", self.command("remove", False))
        self.assertEqual(old.read_bytes(), b"personal")
        old.write_bytes(b"previous")
        os.utime(old, ns=(stamp, stamp + 1))
        self.assertIn("installed", self.command("install"))
        self.assertFalse((self.active / "old.bin").exists())
        self.assertEqual((self.active / "config.json").read_bytes(), DATA)

    def test_receipt_sync_failure_preserves_previous_marker(self):
        self.models.prepare()
        marker = self.active / voice.MANAGED
        previous = f"yantrik-voice-v1 whisper\n{SHA} config.json 0\n".encode()
        marker.write_bytes(previous)
        (self.active / "config.json").write_bytes(DATA)
        with patch.object(voice.os, "fsync", side_effect=OSError("sync failed")), self.assertRaises(OSError):
            voice.mark("whisper", self.active, self.models.groups["whisper"], self.models.state)
        self.assertEqual(marker.read_bytes(), previous)
        self.assertFalse(list(self.models.state.iterdir()))

    def test_foreign_staging_entry_names_the_private_folder(self):
        self.serve()
        self.command("install")
        stage = self.models.state / "whisper"
        stage.mkdir()
        (stage / "mine").write_bytes(b"personal")
        self.assertIn(".voice/whisper", self.command("install", False))
        self.assertIn(".voice/whisper", self.command("remove", False))
        self.assertEqual((stage / "mine").read_bytes(), b"personal")
        self.assertEqual((self.active / "config.json").read_bytes(), DATA)

    def test_marker_does_not_authorize_unexpected_files_or_links(self):
        self.serve()
        self.command("install")
        foreign = self.active / "mine"
        foreign.touch()
        self.assertIn("custom", self.command("install"))
        self.assertIn("Nothing removed", self.command("remove", False))
        foreign.unlink()
        file = self.active / "config.json"
        file.unlink()
        file.symlink_to(self.index)
        self.assertIn("custom", self.command("install"))
        self.assertTrue(file.is_symlink())
        self.assertIn("Nothing removed", self.command("remove", False))

    def test_incomplete_or_linked_marker_does_not_claim_a_custom_directory(self):
        self.serve()
        file = self.active / "config.json"
        file.write_bytes(b"personal")
        marker = self.active / ".yantrik-voice"
        marker.write_bytes(b"yantrik-voice-v1 whisper\ninvalid\n")
        self.assertIn("custom", self.command("install"))
        marker.unlink()
        marker.symlink_to(self.index)
        self.assertIn("Nothing removed", self.command("remove", False))
        self.assertEqual(file.read_bytes(), b"personal")
        self.assertEqual(voice.sha(self.index), self.models.index)

    def test_recovery_cleans_exchanged_tree_and_stale_parts_only_on_success(self):
        self.serve()
        self.command("install")
        old = self.models.state / "whisper"
        shutil.copytree(self.active, old)
        # An interrupted exchange keeps the predecessor's receipt and mtime.
        file = old / "config.json"
        stamp = file.stat().st_mtime_ns
        file.write_bytes(b"predecessor")
        os.utime(file, ns=(stamp, stamp))
        stale = self.part.parent / ("b" * 64)
        stale.write_bytes(b"partial")
        stale.with_suffix(".refused").touch()
        other = self.part.parent / "unrelated"
        other.touch()
        link = self.part.parent / ("c" * 64)
        link.symlink_to(self.index)
        signed = self.http.manifest
        self.http.manifest = b"invalid"
        self.command("install", False)
        self.assertTrue(old.exists() and stale.exists())
        self.http.manifest = signed
        self.assertIn("ready=", self.command("install"))
        self.assertFalse(old.exists())
        self.assertEqual(set(self.part.parent.iterdir()), {other, link})
        self.assertEqual(voice.sha(self.index), self.models.index)
        self.assertEqual((self.active / "config.json").read_bytes(), DATA)
        self.assertEqual(sum(url.endswith(SHA) for url, _ in self.http.requests), 1)

    def test_old_partial_never_supplies_new_digest(self):
        self.serve()
        self.models.prepare()
        self.part.parent.mkdir()
        (self.part.parent / ("a" * 64)).write_bytes(b"old")
        # A predecessor of ours, left in staging with its receipt.
        self.marked(b"old")
        self.active.rename(self.models.state / "whisper")
        self.assertIn("ready=", self.command("install"))
        self.assertEqual(self.http.requests[-1], ("/nightly/voice-" + SHA, None))
        self.assertFalse(list(self.part.parent.iterdir()))

    def test_personal_replacement_during_download_survives(self):
        self.serve()
        self.http.hold = True
        file = self.active / "config.json"
        with subprocess.Popen([self.bin / "yantrik-update", "voice", "install"], env=self.env,
                              stdout=subprocess.PIPE, text=True) as running:
            for _ in range(100):
                if self.part.exists() and self.part.stat().st_size:
                    break
                time.sleep(0.05)
            self.assertTrue(self.part.exists())
            file.write_bytes(b"mine")
            self.http.release.set()
            self.assertIn("changed in whisper", running.communicate(timeout=6)[0])
        self.assertIn("custom", self.command("install"))
        self.assertEqual(file.read_bytes(), b"mine")

    def test_status_uses_metadata_install_checks_hashes(self):
        (self.active / "config.json").write_bytes(b"x" * len(DATA))
        with patch.object(voice, "sha", side_effect=AssertionError("status hashed a file")):
            self.models.status()
        self.serve()
        self.assertIn("custom", self.command("install"))
        self.assertIn("custom", self.command("status"))

    def test_off_pin_and_foreign_groups_do_not_block_or_repeat(self):
        self.index.write_text(self.index.read_text() +
                              f"{'b' * 64} 20 parakeet/encoder https://invalid.invalid/model\n"
                              f"{'c' * 64} 20 kokoro/speaker https://invalid.invalid/speaker\n")
        for name in ("parakeet/encoder", "kokoro/personal"):
            file = self.active.parent / name
            file.parent.mkdir()
            file.write_bytes(b"my model")
        self.serve()
        self.models.prepare()
        self.part.parent.mkdir()
        saved = self.part.parent / ("b" * 64)
        saved.write_bytes(b"partial")
        self.assertIn("custom", self.command("install"))
        self.assertEqual(saved.read_bytes(), b"partial")
        self.assertEqual((self.active / "config.json").read_bytes(), DATA)
        self.assertIn("ready=Kept custom", self.command("status"))
        (self.active.parent / "parakeet/encoder").unlink()
        self.assertIn("offer=Parakeet", self.command("status"))

    def test_remove_preflights_all_groups_and_reports_damage(self):
        self.index.write_text(self.index.read_text() +
                              f"{'a' * 64} 3 kokoro/model https://invalid.invalid/file\n")
        self.serve()
        (self.active / "config.json").write_bytes(DATA)
        second = self.active.parent / "kokoro"
        second.mkdir()
        for name in ("mine", "model"):
            (second / name).write_bytes(b"bad")
            self.assertIn("Nothing removed", self.command("remove", False))
            self.assertTrue(self.active.exists())
            (second / name).unlink()

    def test_offline_is_distinct_from_no_matching_release(self):
        self.serve()
        self.http.shutdown()
        self.http.server_close()
        self.assertIn("reach the voice update server", self.command("install", False))

    def test_switch_syncs_inner_directory_and_retains_old_on_sync_error(self):
        stage = self.root / "stage"
        (stage / "voices").mkdir(parents=True)
        file = stage / "voices/voice.bin"
        file.write_bytes(DATA)
        (self.active / "original").touch()
        seen = []

        def observe(path):
            seen.append(path)
            if path == self.active.parent:
                self.assertTrue((stage / "original").exists())
                raise OSError("failed to sync parent")

        with patch.object(voice, "sync", side_effect=observe), self.assertRaises(OSError):
            voice.swap(stage, self.active, ["voices/voice.bin"])
        self.assertEqual(seen, [file, file.parent, stage, self.active.parent])
        self.assertTrue((stage / "original").exists())

    def marked(self, data=b"old bytes"):
        # Our own earlier set, with its receipt, in the active place.
        file = self.active / "config.json"
        file.write_bytes(data)
        digest = hashlib.sha256(data).hexdigest()
        (self.active / voice.MANAGED).write_text(
            f"yantrik-voice-v1 whisper\n{digest} config.json {file.stat().st_mtime_ns}\n")
        return file

    def staged(self):
        self.models.prepare()
        self.models.parts.mkdir(mode=0o700, exist_ok=True)

    def during(self, moment, action):
        # Does `action` once, the first time that `voice.<moment>` is reached.
        real, once = getattr(voice, moment), []

        def reached(*args, **kwargs):
            if not once:
                once.append(1)
                action()
            return real(*args, **kwargs)
        return patch.object(voice, moment, side_effect=reached)

    def fetch_here(self):
        def fetch(url, part, digest, size, script):
            part.write_bytes(DATA)
        return (patch.object(self.models, "fetch", side_effect=fetch), patch.object(self.models, "guard"),
                patch.object(voice, "INDEX", self.index),
                patch.object(voice.subprocess, "run", return_value=subprocess.CompletedProcess(
                    [], 0, voice.sha(self.index) + "\n", "")))

    def test_model_put_in_place_while_ours_is_written_to_disk_survives(self):
        file = self.active / "config.json"
        self.staged()
        for name, act in (("same name", lambda: file.write_bytes(b"mine, my own")),
                          ("another name", lambda: (self.active / "extra.bin").write_bytes(b"mine too"))):
            with self.subTest(name):
                shutil.rmtree(self.active)
                self.active.mkdir()
                self.marked()
                a, b, c, d = self.fetch_here()
                # `swap` begins with a sync of each file of ours: that is where the seconds go.
                with a, b, c, d, self.during("exchange_trees", act), self.assertRaises(voice.Pause) as pause:
                    self.models.install("", "", "")
                self.assertIn("changed in whisper", str(pause.exception))
                self.assertIn(b"mine", b"".join(p.read_bytes() for p in self.active.iterdir()))
                self.assertNotEqual(file.read_bytes(), DATA)

    def test_model_put_in_place_while_remove_checks_survives(self):
        file = self.marked()
        self.staged()
        with self.during("same_tree", lambda: (self.models.state / "whisper/config.json").write_bytes(b"mine, my own")):
            with self.assertRaises(voice.Pause):
                self.models.remove()
        self.assertEqual(file.read_bytes(), b"mine, my own")

    def test_two_kills_and_new_pins_do_not_turn_our_files_into_the_persons(self):
        self.staged()
        # First kill: right after an exchange, the marked predecessor lies in staging.
        self.marked()
        self.active.rename(self.models.state / "whisper")
        # Second kill: our new file is moved in, its receipt is not written yet.
        a, b, c, d = self.fetch_here()
        with a, b, c, d, patch.object(voice, "mark", side_effect=KeyboardInterrupt), self.assertRaises(KeyboardInterrupt):
            self.models.install("", "", "")
        self.assertEqual((self.models.state / "whisper/config.json").read_bytes(), DATA)
        # Then a release with another file: Download and Remove both go on.
        self.index.write_text(f"{'0' * 64} 7 whisper/config.json https://invalid.invalid/file\n")
        later = voice.Models(self.root, self.index)
        # The pin of the earlier release is in the history (voice-models.md).
        with patch.object(voice, "PREDECESSORS", (("whisper/config.json", SHA),)):
            voice.check_discard(later.state / "whisper", later.groups["whisper"], staged=True)
            later.remove()
        self.assertFalse((later.state / "whisper").exists())

    def test_a_kill_at_any_point_of_a_deletion_leaves_nothing_stuck(self):
        # A set with a file name that no list knows any more, and a damaged file:
        # only the receipt says that they are ours.
        self.staged()
        stage = self.models.state / "whisper"
        real = Path.unlink
        for kill_at in range(1, 5):
            for action in ("remove", "install"):
                with self.subTest(action, kill_at=kill_at):
                    stage.mkdir()
                    lines = ["yantrik-voice-v1 whisper\n"]
                    (stage / "voices").mkdir()
                    for name in ("config.json", "older.bin", "voices/one.bin"):
                        (stage / name).write_bytes(b"ours")
                        lines.append(f"{'a' * 64} {name} {(stage / name).stat().st_mtime_ns}\n")
                    (stage / voice.MANAGED).write_text("".join(lines))
                    left = [kill_at]

                    def unlink(path, *args, **kwargs):
                        if stage in path.parents:
                            left[0] -= 1
                            if not left[0]:
                                raise KeyboardInterrupt
                        return real(path, *args, **kwargs)
                    if self.active.exists():
                        shutil.rmtree(self.active)

                    def go():
                        if action == "remove":
                            return self.models.remove()
                        a, b, c, d = self.fetch_here()
                        with a, b, c, d:
                            self.models.install("", "", "")
                    with patch.object(Path, "unlink", unlink), self.assertRaises(KeyboardInterrupt):
                        go()
                    go()
                    self.assertFalse(stage.exists())
                    self.assertEqual((self.active / "config.json").exists(), action == "install")

    def test_model_left_in_staging_by_a_kill_without_a_receipt_is_kept(self):
        self.staged()
        stage = self.models.state / "whisper"
        stage.mkdir()
        (stage / "config.json").write_bytes(b"mine, my own")
        a, b, c, d = self.fetch_here()
        with a, b, c, d, self.assertRaises(voice.Pause) as pause:
            self.models.install("", "", "")
        self.assertIn(".voice/whisper", str(pause.exception))
        with self.assertRaises(voice.Pause):
            self.models.remove()
        self.assertEqual((stage / "config.json").read_bytes(), b"mine, my own")
        # A whole file of ours goes on being used, or thrown away.
        (stage / "config.json").write_bytes(DATA)
        self.active.rmdir()
        self.models.remove()
        self.assertFalse(stage.exists())

    def test_unsafe_parts_and_progress_are_refused(self):
        self.serve()
        self.models.prepare()
        self.part.parent.mkdir()
        self.part.symlink_to(self.index)
        self.assertIn("unsafe", self.command("install", False))
        self.part.unlink()
        os.mkfifo(self.part)
        self.assertIn("unsafe", self.command("install", False))
        self.models.progress.symlink_to(self.index)
        self.command("stop", False)
        self.assertEqual(voice.sha(self.index), self.models.index)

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
        self.assertIn("custom", self.command("install"))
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
            models = voice.Models(self.root, self.index)
            self.assertEqual(models.inspect(), ({}, []))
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
        before = {p.name: p.stat().st_ino for p in hearing.iterdir()}
        subprocess.run(args, check=True)
        self.assertEqual(before, {p.name: p.stat().st_ino for p in hearing.iterdir()})
        (hearing / "yantrik-hearing").chmod(0o644)
        subprocess.run(args, check=True)
        self.assertEqual((hearing / "yantrik-hearing").stat().st_mode & 0o777, 0o755)
        hearing.rename(self.root / "old")
        hearing.symlink_to(helpers)
        self.assertNotEqual(subprocess.run(args).returncode, 0)
        self.assertFalse((helpers / "yantrik-hearing").exists())

    def test_voice_precedes_bundle_and_signed_manifest_on_both_publish_paths(self):
        iso = (HERE.parents[1] / ".github/workflows/iso.yml").read_text()
        local = (HERE / "build-release.sh").read_text()
        self.assertLess(iso.index("voice-assets.sh publish"), iso.index("publish.sh release"))
        self.assertLess(iso.index("publish.sh release"), iso.index("publish.sh manifest"))
        self.assertLess(local.index('fail "voice upload"'), local.index('scp $SSH_OPTS "$TARBALL"'))
        self.assertLess(local.index('scp $SSH_OPTS "$TARBALL"'), local.index('scp $SSH_OPTS "$SIGNED_MANIFEST"'))

    def test_pin_history_keeps_current_and_original_path_hash_pairs(self):
        current = voice.Models(self.root)
        for group, files in current.groups.items():
            for name, (digest, _) in files.items():
                self.assertIn((f"{group}/{name}", digest), voice.PREDECESSORS)
        # First nine release pins plus both tiny predecessors. Append only.
        original = "".join(sorted(f"{p} {h}\n" for p, h in voice.PREDECESSORS[:11]))
        self.assertEqual(hashlib.sha256(original.encode()).hexdigest(),
                         "4047ab8421abce310f02c605a75b3c48f872bd83258b7c52cb35281ca7913b41")

    def test_same_size_pin_change_accepts_only_the_right_predecessor_path(self):
        self.models.prepare()
        old = b"!" + DATA[1:]
        (self.active / "config.json").write_bytes(old)
        digest = hashlib.sha256(old).hexdigest()
        with patch.object(voice, "PREDECESSORS", (("other/config.json", digest),)):
            self.assertEqual(self.models.inspect(verify=True), ({}, ["whisper"]))
        with patch.object(voice, "PREDECESSORS", (("whisper/config.json", digest),)):
            self.assertEqual(self.models.inspect(verify=True), (self.models.groups, []))
        self.serve()
        (self.active / "config.json").write_bytes(DATA)
        self.command("install")
        self.assertEqual(self.http.requests, [("/nightly/release.signed", None)])
        self.index.write_text(self.index.read_text().replace(SHA, digest))
        self.assertIn("offer=", self.command("status"))

    def test_real_index_is_complete(self):
        models = voice.Models(self.root)
        self.assertEqual(set(models.groups), set(voice.NAMES))
        sizes = [size for files in models.groups.values() for _, size in files.values()]
        self.assertEqual((len(sizes), sum(sizes)), (9, 1142480648))


if __name__ == "__main__":
    if os.getuid() == 0:
        raise SystemExit("Run as an unprivileged user")
    unittest.main()
