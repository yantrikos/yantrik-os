import json, os, subprocess, sys, unittest
H = os.path.dirname(os.path.abspath(__file__)); S = os.path.dirname(H)
sys.path.insert(0, S)
import perf_scoreboard as p
F = lambda n: os.path.join(H, "fixtures", n)
B = p.parse_budgets(open(os.path.join(S, "perf-budgets.conf")).read())

class T(unittest.TestCase):
    def test_boot(self):
        self.assertEqual(p.parse_boot_ms(open(F("journal.txt")).read()), 11730)
        self.assertIsNone(p.parse_boot_ms("[ 1.0] vm kernel: hi"))
    def test_budgets_file(self):
        self.assertEqual(B["launch_ms"], 400); self.assertIsNone(B["boot_ms"])
    def test_median_cpu(self):
        self.assertEqual(p.median([5, 1, 3]), 3); self.assertEqual(p.cpu_pct(100, 160, 60), 1.0)
    def test_over(self):
        f = p.check(json.load(open(F("over.json"))), B)
        self.assertEqual(len(f), 2); self.assertIn("terminal", f[0]); self.assertIn("455", f[0]); self.assertIn("400", f[0])
    def test_ok_and_record_only(self):
        self.assertEqual(p.check(json.load(open(F("ok.json"))), B), [])
    def test_cli_exit(self):
        r = lambda n: subprocess.run([sys.executable, os.path.join(S, "perf_scoreboard.py"), "check", F(n), os.path.join(S, "perf-budgets.conf")], capture_output=True)
        self.assertEqual(r("ok.json").returncode, 0); self.assertEqual(r("over.json").returncode, 1)
unittest.main()
