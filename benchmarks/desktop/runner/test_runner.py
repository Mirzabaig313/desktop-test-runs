"""python3 -m unittest, in this folder. The tests of the counters need a Mac."""

import hashlib
import os
import signal
import subprocess
import sys
import tempfile
import time
import unittest
from pathlib import Path
from unittest import mock

import results
import runner
from runner import App, Case

HERE = Path(__file__).resolve().parent
CASE = Case(1_000, "virtual", "rest")
MB = 1e6
on_a_mac = unittest.skipUnless(sys.platform == "darwin", "needs a Mac")


def app(name, *words):
    program = Path(sys.executable)
    return App(name, program, HERE, [str(HERE / "fake_app.py"), *words], "a line", "1")


def row(name, number, status="ok", **values):
    return dict(CASE._asdict(), app=name, round=number, status=status, note="why", **values)


class Order(unittest.TestCase):
    def test_apps_take_turns_and_each_goes_first(self):
        apps = [app(name) for name in "abc"]
        cases = [CASE, Case(1_000, "all", "rest")]
        steps = list(runner.schedule(apps, cases, 3))
        self.assertEqual([(s[0], s[2].name) for s in steps[:3]], [(0, "a"), (0, "b"), (0, "c")])
        for case in cases:
            order = "".join(s[2].name for s in steps[3:] if s[3] == case)
            turns = [order[i : i + 3] for i in (0, 3, 6)]
            self.assertEqual(sorted(turns), ["abc", "bca", "cab"])

    def test_the_matrix_is_the_one_of_the_description(self):
        self.assertEqual(len(runner.FULL), 17)
        self.assertEqual(len(set(runner.FULL)), 17)
        long = [case.run for case in runner.FULL if case.rows == 1_000_000]
        self.assertEqual(long, ["rest", "scroll"])
        self.assertEqual({(case.rows, case.table) for case in runner.QUICK}, {(1_000, "virtual")})

    def test_the_time_is_told_before(self):
        self.assertAlmostEqual(runner.expected_minutes(5, runner.QUICK, 1), 5.5, delta=0.2)
        self.assertAlmostEqual(runner.expected_minutes(5, runner.FULL, 3), 50.6, delta=0.5)


class Files(unittest.TestCase):
    def test_a_link_is_not_followed_and_a_file_counts_once(self):
        with tempfile.TemporaryDirectory() as folder:
            bundle = Path(folder)
            (bundle / "in").mkdir()
            (bundle / "in" / "file").write_bytes(b"x" * 1000)
            os.link(bundle / "in" / "file", bundle / "again")
            (bundle / "link").symlink_to("in/file")
            self.assertEqual(runner.bundle_bytes(bundle), 1000 + len("in/file"))

    @on_a_mac
    def test_a_zip_is_checked_and_unpacked(self):
        with tempfile.TemporaryDirectory() as folder:
            source, bundle = Path(folder, "zips"), Path(folder, "A.app")
            (bundle / "Contents" / "MacOS").mkdir(parents=True)
            program = bundle / "Contents" / "MacOS" / "a"
            program.write_text("#!/bin/sh\n")
            program.chmod(0o755)
            source.mkdir()
            command = ["ditto", "-c", "-k", "--keepParent", bundle, source / "a.zip"]
            subprocess.run(command, check=True)
            checksum = hashlib.sha256((source / "a.zip").read_bytes()).hexdigest()
            lines, entry = source / "SHA256.txt", dict(name="a", zip="a.zip", first_frame="now")
            lines.write_text(f"{'0' * 64}  a.zip  0  old\n{checksum}  a.zip  1.2 (x)  A.app/Contents/MacOS/a\n")
            found = runner.unpack([entry], source, Path(folder, "one"))[0]
            self.assertEqual((found.version, found.bundle.name), ("1.2 (x)", "A.app"))
            self.assertTrue(found.program.is_file())
            for wrong in (f"{'0' * 64}  a.zip  1  A.app/Contents/MacOS/a", f"{checksum}  a.zip  1  B",
                          f"{checksum}  b.zip  1  B", f"{checksum}  a.zip  1  ../../zips/a.zip"):
                lines.write_text(wrong)
                with self.assertRaises(SystemExit, msg=wrong):
                    runner.unpack([entry], source, Path(folder, "two"))


class Summary(unittest.TestCase):
    def test_medians_and_every_odd_run_are_shown(self):
        rows = [row("a", 1, cpu_s=1.0, machine_w=5.0), row("a", 2, "disturbed", cpu_s=9.0)]
        rows += [row("a", 3, cpu_s=2.0, machine_w=None)]
        rows += [row("b", 0, cpu_s=7.0), row("b", 1, "failed", cpu_s=5.0)]
        text = results.summary([app("a"), app("b")], {"a": 2_500_000, "b": 1}, rows, ["A Mac"])
        self.assertIn("| a | 2.50 | 1 |", text)
        self.assertIn("| a | 3 of 3 | - | 2.00 (1.00 to 9.00) |", text)
        self.assertIn("| b | 0 of 1 | - | - |", text)
        self.assertIn("| 5.00 (5.00 to 5.00) |", text, "a run without a sensor has no part")
        self.assertIn("- a, rest, 1,000 rows, virtual, round 2: disturbed, why", text)
        self.assertIn("- b, rest, 1,000 rows, virtual, round 1: failed, why", text)


@on_a_mac
class Counters(unittest.TestCase):
    def setUp(self):
        import counters

        self.counters = counters
        # Whatever else the machine does, only one test is about it. The fake app has no window.
        for name in ("DISTURBED_CORES", "NOT_FRONT_S"):
            calm = mock.patch.object(runner, name, 1_000.0)
            calm.start()
            self.addCleanup(calm.stop)

    def measure(self, one, limit=20):
        with tempfile.TemporaryFile("w") as errors:
            return runner.measure(self.counters, one, CASE, limit, errors)

    def test_processor_time_and_memory_are_those_of_the_app(self):
        found = self.measure(app("a", "work", "200"))
        self.assertEqual((found["status"], found["exit_code"]), ("ok", 0), found)
        self.assertTrue(300 < found["start_ms"] < 2_000, found)
        # 0.4 s of work, of which some hundredths pass before the first reading.
        self.assertTrue(0.35 <= found["cpu_s"] < 0.6, found)
        self.assertTrue(200 * MB < found["peak_bytes"] < 300 * MB, found)
        self.assertLess(found["end_bytes"], 100 * MB, "the memory was given back")
        self.assertTrue(0.6 < found["work_s"] < 1.5, found)

    def test_children_and_helpers_are_counted(self):
        for behaviour in ("child", "helper"):
            found = self.measure(app("a", behaviour, "100"))
            self.assertEqual(found["status"], "ok", found)
            self.assertGreaterEqual(found["processes"], 2, found)
            self.assertGreaterEqual(found["cpu_s"], 0.35, found)
            self.assertGreater(found["end_bytes"], 100 * MB, found)

    def test_the_helpers_of_a_web_view_are_counted(self):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder, "web")
            subprocess.run(["swiftc", str(HERE / "web_view.swift"), "-o", str(program)], check=True)
            found = self.measure(App("web", program, program, [], "", ""), limit=60)
        self.assertEqual(found["status"], "ok", found)
        self.assertGreaterEqual(found["processes"], 3, found)
        self.assertGreaterEqual(found["cpu_s"], 0.9, found)
        self.assertGreater(found["end_bytes"], 30 * MB, found)

    def test_frames_are_counted_from_outside(self):
        with tempfile.TemporaryDirectory() as folder:
            program = Path(folder, "metal")
            source = str(HERE / "metal_frames.swift")
            subprocess.run(["swiftc", source, "-o", str(program)], check=True)
            found = self.measure(App("metal", program, program, [], "", ""))
        self.assertEqual(found["status"], "ok", found)
        self.assertTrue(108 <= found["frames"] <= 121, f"120 were drawn: {found}")
        self.assertGreater(found["gpu_s"], 0, found)

    def test_an_app_that_does_not_draw_has_no_frames(self):
        found = self.measure(app("a", "work"))
        self.assertEqual((found["frames"], found["gpu_s"]), (0, 0), found)

    def test_the_energy_is_that_of_the_work(self):
        import energy

        if energy.watts() is None:
            self.skipTest("a virtual Mac has no power sensor")
        with mock.patch.object(runner, "SENSOR_LAG_S", 0.2):
            found = self.measure(app("a", "work"))
        self.assertTrue(0.1 < found["energy_j"] < 8, f"0.4 s of one core: {found}")
        self.assertTrue(1 < found["machine_w"] < 300, found)

    def test_a_mac_without_a_power_sensor_is_measured_all_the_same(self):
        with mock.patch("energy.watts", lambda: None):
            found = self.measure(app("a", "work"))
            self.assertIn("(power unknown)", runner.about_machine(self.counters)[-1])
        self.assertEqual((found["status"], found["machine_w"]), ("ok", None), found)

    def test_processor_time_of_ps_is_read(self):
        self.assertAlmostEqual(self.counters.seconds_of(" 1:02.34"), 62.34)
        self.assertAlmostEqual(self.counters.seconds_of("1:00:03.5"), 3603.5)
        self.assertGreater(self.counters.cpu_of_another_user(self.counters.window_server()), 0)

    def test_an_app_behind_another_is_noticed(self):
        with mock.patch.object(runner, "NOT_FRONT_S", 0.0):
            found = self.measure(app("a", "work"))
        self.assertEqual(found["status"], "disturbed", found)
        self.assertIn("not in front for", found["note"])

    def test_what_goes_wrong_is_said_and_the_app_is_stopped(self):
        with mock.patch.object(runner, "EXIT_LIMIT_S", 1.0):
            for behaviour, note in [
                ("crash", "it ended before first-frame"),
                ("hang", "stopped: no first-frame within the time limit"),
                ("wrong-order", "end came instead of begin"),
                ("code", "it ended with code 3"),
                ("stay", "stopped: it still ran 1 s after end"),
                ("quick", "it was gone before its memory at end could be read"),
            ]:
                before = time.monotonic()
                found = self.measure(app("a", behaviour), limit=2)
                self.assertEqual((found["status"], found["note"]), ("failed", note))
                self.assertLess(time.monotonic() - before, 10)
            missing = App("a", Path("/no/program"), HERE, [], "", "")
            self.assertIn("did not start", self.measure(missing)["note"])

    def test_a_busy_machine_is_noticed(self):
        with mock.patch.object(runner, "DISTURBED_CORES", -1.0):
            self.assertEqual(self.measure(app("a", "work"))["status"], "disturbed")

    def test_a_hidden_screen_stops_everything(self):
        with tempfile.TemporaryDirectory() as folder:
            into = Path(folder, "results")
            words = ["runner.py", "quick", folder, str(into)]
            problem = mock.patch.object(self.counters, "screen_problems", lambda *_: ["it is dark"])
            with problem, mock.patch.object(sys, "argv", words), mock.patch("signal.signal"):
                with self.assertRaisesRegex(SystemExit, "it is dark"):
                    runner.main()
            self.assertFalse(into.exists())

    def test_ctrl_c_keeps_what_is_there_and_leaves_nothing_running(self):
        code = (
            "import counters, runner, signal, sys, test_runner as t; from pathlib import Path;"
            "signal.signal(signal.SIGINT, runner.interrupted);"
            "runner.run_all(counters, [t.app('a', 'work'), t.app('b', 'hang')], [t.CASE], 1, 40,"
            " Path(sys.argv[1]), ['A Mac'], 0)"
        )
        with tempfile.TemporaryDirectory() as folder:
            command = [sys.executable, "-c", code, folder]
            running = subprocess.Popen(command, cwd=HERE, stderr=subprocess.DEVNULL)
            try:
                raw, end = Path(folder, "raw.tsv"), time.monotonic() + 15
                while time.monotonic() < end:
                    if raw.exists() and len(raw.read_text().splitlines()) == 2:
                        break
                    time.sleep(0.1)
                time.sleep(1)
                running.send_signal(signal.SIGINT)
                self.assertEqual(running.wait(10), 0)
            finally:
                running.kill()
                running.wait()
            text = Path(folder, "summary.md").read_text()
        self.assertIn("**Stopped by hand.**", text)
        self.assertIn("1 of 4 runs", text)
        left = subprocess.run(["pgrep", "-f", "fake_app.py hang"], capture_output=True, text=True)
        self.assertEqual(left.stdout, "")

    def test_the_screen_is_asked(self):
        problems = self.counters.screen_problems(1 << 20, 1)
        self.assertTrue(problems, "no screen is that wide")

    def test_the_whole_program(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch("sys.stderr"):
            apps, into = [app("a", "work"), app("b", "child")], Path(folder)
            runner.run_all(self.counters, apps, [CASE], 2, 20, into, ["A Mac"], 0)
            self.assertEqual(len((into / "raw.tsv").read_text().splitlines()), 1 + 2 + 4)
            self.assertIn("| a | 2 of 2 |", (into / "summary.md").read_text())

    def test_an_app_that_fails_its_warm_up_stops_the_program(self):
        with tempfile.TemporaryDirectory() as folder, mock.patch("sys.stderr"):
            apps, into = [app("a", "work"), app("b", "code")], Path(folder)
            _, ending = runner.run_all(self.counters, apps, [CASE], 2, 20, into, ["A Mac"], 0)
            self.assertIn("warm-up of b: it ended with code 3", ending)
            self.assertEqual(len((into / "raw.tsv").read_text().splitlines()), 1 + 2)


if __name__ == "__main__":
    unittest.main()
