"""Run with python3 scripts/test_scroll.py. No display, build or captured logs needed."""
import subprocess
import sys
import tempfile
import unittest
from pathlib import Path

CHECK = Path(__file__).with_name("check-scroll.py")
SAMPLE = """PASS inactive, invisible window
PASS price rows matches full repaint
PASS price rows matches full repaint
PASS shorter price counter matches full repaint
PASS concurrent font and price scroll matches full repaint
PASS 40 partial price scrolls, counter reversal and concurrent font layout
Price scrolling through flush: median 4.000 ms, p95 5.000 ms
Price scrolls through flush over 8.33 ms: 0 of 40, over 16.67 ms: 0 of 40, slowest 6.000 ms
PASS 10000 orders in 1667 blocks, three adjacent prices and one separate
"""


class ScrollCheck(unittest.TestCase):
    def setUp(self):
        temp = tempfile.TemporaryDirectory()
        self.addCleanup(temp.cleanup)
        self.folder = Path(temp.name)
        self.white = self.folder / "compare-prices-white.log"
        self.slate = self.folder / "compare-prices-slate.log"
        self.slate.write_text(SAMPLE, encoding="utf-8")

    def check_run(self, text, expected, *options):
        self.white.write_text(text, encoding="utf-8")
        result = subprocess.run([sys.executable, CHECK, self.folder, *options],
                                capture_output=True, text=True, timeout=10)
        self.assertEqual(result.returncode, expected, result.stderr + result.stdout)
        return result.stdout

    def test_pair(self):
        self.assertIn("80 measured steps", self.check_run(SAMPLE, 0, "--require-hz", "120"))
        self.check_run(SAMPLE, 2, self.folder)
        self.slate.unlink()
        self.check_run(SAMPLE, 2)

    def test_precise_requires_both_panes_and_clean_paints(self):
        partial = (SAMPLE + "PASS precise linked scroll matches full repaint\n" * 5
                   + "PASS 40 precise price steps, both panes, counter and reversal\n"
                   + "Precise price steps through flush: median 3.600 ms, p95 4.010 ms, max 9.100 ms, over 8.33 ms 1, over 16.67 ms 0\n")
        self.check_run(SAMPLE, 2, "--precise")
        self.slate.write_text(partial, encoding="utf-8")
        self.assertIn("4.010", self.check_run(partial, 0, "--precise"))
        self.check_run(partial, 1, "--precise", "--require-hz", "120")
        self.check_run(partial.replace("PASS precise linked", "Failed", 1), 2, "--precise")
        self.check_run(partial.replace("9.100", "6.000"), 2, "--precise")

    def test_incomplete_runs(self):
        for text in [SAMPLE[:len(SAMPLE)//2], SAMPLE + "thread panicked at line 1",
                     SAMPLE.replace("PASS price rows", "Missing PASS price rows", 1),
                     SAMPLE.replace("0 of 40", "41 of 40", 1), SAMPLE * 2]:
            with self.subTest(log=text):
                self.check_run(text, 2)

    def test_one_missed_frame(self):
        late = SAMPLE.replace("6.000 ms", "10.200 ms")
        self.check_run(late, 2)
        late = late.replace("0 of 40", "1 of 40", 1)
        self.check_run(late, 1, "--require-hz", "120")
        self.check_run(late, 0, "--require-hz", "60")
        late = late.replace("10.200", "20.300").replace("16.67 ms: 0", "16.67 ms: 1")
        self.check_run(late, 1, "--require-hz", "60")

    def test_ranks_and_rounding(self):
        self.check_run(SAMPLE.replace("6.000", "8.333").replace("0 of 40", "1 of 40", 1), 0)
        late = SAMPLE.replace("5.000", "9.000").replace("6.000", "9.200")
        self.check_run(late.replace("0 of 40", "2 of 40", 1), 2)
        self.check_run(late.replace("0 of 40", "3 of 40", 1), 0)
        self.check_run(late.replace("0 of 40", "20 of 40", 1), 2)


if __name__ == "__main__":
    unittest.main()
