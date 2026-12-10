import json, os, subprocess, sys, tempfile, unittest
H = os.path.dirname(os.path.abspath(__file__)); S = os.path.dirname(H)
sys.path.insert(0, S)
import perf_scoreboard as p
F = lambda n: os.path.join(H, "fixtures", n)
RD = lambda n: open(F(n)).read()
B = p.parse_budgets(open(os.path.join(S, "perf-budgets.conf")).read())
BTIME = 1796871600 + 0      # 2026-12-10T03:00:00Z

class T(unittest.TestCase):
    def test_boot_takes_the_first_ready_since_this_boot_and_strips_colour(self):
        self.assertEqual(p.parse_boot_ms(RD("shell.log"), BTIME), 19250)
    def test_boot_none_without_a_line_since_boot(self):
        self.assertIsNone(p.parse_boot_ms(RD("shell.log"), BTIME + 99999))
        self.assertIsNone(p.parse_boot_ms("2026-12-10T03:00:19Z INFO x: started\n", BTIME))
    def test_btime(self):
        self.assertEqual(p.btime_of("cpu 1 2\nbtime 1796871600\nprocs 3\n"), BTIME)
    def test_stat_with_spaces_and_parens_in_comm(self):
        self.assertEqual(p.parse_stat(RD("stat-spaced.txt")), ("yantrik (ui) x", 450, 987654))
    def test_screen_of(self):
        self.assertEqual(p.screen_of(json.loads(RD("describe-shell.json"))), "settings")
        self.assertIsNone(p.screen_of({"a": [1, {"b": 2}]}))
    def test_build_id_order(self):
        files = {"/opt/yantrik/VERSION": "1.2\n"}
        def rd(path):
            if path in files: return files[path]
            raise OSError
        self.assertEqual(p.build_id(rd), "1.2")
        files["/opt/yantrik/BUILD"] = "abc123"
        self.assertEqual(p.build_id(rd), "abc123")
        self.assertEqual(p.build_id(lambda _: (_ for _ in ()).throw(OSError())), "unknown")
    def test_median_keeps_zero(self):
        self.assertEqual(p.median([0, 0, 0]), 0); self.assertIsNone(p.median([]))
    def test_idle_counts_only_pids_alive_at_both_ends(self):
        before = {1: (100, 7, 2048), 2: (500, 8, 1024)}
        after = {1: (160, 7, 4096), 3: (900, 9, 8192), 2: (10, 99, 1024)}   # 3 is new; 2 was replaced
        self.assertEqual(p.idle_numbers(before, after, 60), (1.0, 4, 1))
    def test_snapshot_picks_by_name_not_command_line(self):
        with tempfile.TemporaryDirectory() as d:
            for pid, comm in ((10, "yantrik-ui"), (11, "python3"), (12, "labwc"), (13, "yantrik-os-edit")):
                os.makedirs(f"{d}/{pid}")
                open(f"{d}/{pid}/stat", "w").write(f"{pid} ({comm}) S 1 1 1 0 -1 0 0 0 0 0 5 5 0 0 20 0 1 0 77 0 0\n")
                open(f"{d}/{pid}/status", "w").write("VmRSS:\t 1024 kB\n")
            snap = p.snapshot(d, skip={13})
            self.assertEqual(sorted(snap), [10, 12]); self.assertEqual(snap[10], (10, 77, 1024))
    def test_over(self):
        f = p.check(json.load(open(F("over.json"))), B)
        self.assertEqual(len(f), 2); self.assertIn("terminal", f[0]); self.assertIn("455", f[0]); self.assertIn("400", f[0])
    def test_ok_and_record_only(self):
        self.assertEqual(p.check(json.load(open(F("ok.json"))), B), [])
    def test_unknown_budget_key(self):
        self.assertEqual(p.unknown_budget_keys(p.parse_budgets("lanch_ms = 5\nboot_ms = record\n")), ["lanch_ms"])
        self.assertEqual(p.unknown_budget_keys(B), [])
    def test_validate_refuses_nan_and_missing(self):
        base = {"ts": "t", "build": "b", "launch_ms": {}, "idle_cpu_pct": 0.1, "skipped": []}
        self.assertTrue(json.loads(p.validate(base)))
        with self.assertRaises(ValueError): p.validate({**base, "idle_cpu_pct": float("nan")})
        with self.assertRaises(ValueError): p.validate({"ts": "t"})
    def test_exit_codes(self):
        sh = os.path.join(S, "perf-scoreboard.sh"); bud = os.path.join(S, "perf-budgets.conf")
        r = lambda *a: subprocess.run([sh, "check", *a], capture_output=True, text=True)
        self.assertEqual(r(F("ok.json"), bud).returncode, 0)
        o = r(F("over.json"), bud); self.assertEqual(o.returncode, 1); self.assertIn("455", o.stderr)
        self.assertEqual(r(F("ok.json"), "/nonexistent").returncode, 2)
        self.assertEqual(r("/nonexistent", bud).returncode, 2)
unittest.main()
