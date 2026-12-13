from __future__ import annotations

import base64
import contextlib
import importlib.util
import io
import lzma
import math
import os
import random
import shutil
import subprocess
import sys
import tempfile
import threading
import unittest
from pathlib import Path
from unittest import mock

_SCRIPTS_DIR = str(Path(__file__).resolve().parents[1])
if _SCRIPTS_DIR not in sys.path:
    sys.path.insert(0, _SCRIPTS_DIR)

from native_qa import frames, privacy

HAVE_PIL = importlib.util.find_spec("PIL") is not None
HAVE_CC = any(shutil.which(name) for name in ("cc", "gcc", "clang"))
REPO = Path(__file__).resolve().parents[2]
QA = Path(__file__).resolve().parent / "qa.py"


def synthetic(width: int = 90, height: int = 40, at: tuple[int, int] = (30, 12), invert: bool = False):
    """A flat frame with a seeded noise patch standing in for a rendered string, and that patch."""
    rng = random.Random(7)
    tw, th = 16, 8
    patch = bytes(rng.randrange(256) for _ in range(tw * th))
    frame = bytearray([40] * (width * height))
    for y in range(th):
        for x in range(tw):
            value = patch[y * tw + x]
            frame[(at[1] + y) * width + at[0] + x] = 255 - value if invert else value
    return bytes(frame), width, height, (patch, tw, th)


class EngineTest(unittest.TestCase):
    def test_python_engine_finds_the_patch(self) -> None:
        frame, width, height, template = synthetic()
        result = privacy.ncc_python(frame, width, height, *template)
        self.assertEqual((result["best"], result["at"], result["sign"], result["hits"]), (1.0, [30, 12], "+", 1))
        self.assertEqual(result["hit_list"], [[30, 12, 1.0]])

    def test_inverted_rendering_matches_with_a_negative_sign(self) -> None:
        frame, width, height, template = synthetic(invert=True)
        result = privacy.ncc_python(frame, width, height, *template)
        self.assertEqual((result["best"], result["at"], result["sign"], result["hits"]), (1.0, [30, 12], "-", 1))

    def test_flat_frame_and_flat_template_never_match(self) -> None:
        _, width, height, template = synthetic()
        flat = bytes([40] * (width * height))
        self.assertEqual(privacy.ncc_python(flat, width, height, *template)["hits"], 0)
        frame, *_ = synthetic()
        blank = (bytes([9] * 128), 16, 8)
        self.assertEqual(privacy.ncc_python(frame, width, height, *blank)["best"], 0.0)

    def test_parse_ncc_output(self) -> None:
        text = "tpl 0 best 0.9912 30 12 sign + hits 1\nhit 30 12 0.9912\ntpl 1 best 0.2100 4 5 sign - hits 0\n"
        parsed = privacy.parse_ncc_output(text, ["a", "b"])
        self.assertEqual(parsed["a"], dict(best=0.9912, at=[30, 12], sign="+", hits=1, hit_list=[[30, 12, 0.9912]]))
        self.assertEqual(parsed["b"]["hits"], 0)
        with self.assertRaises(RuntimeError):
            privacy.parse_ncc_output(text, ["a", "b", "c"])

    @unittest.skipUnless(HAVE_CC, "no C compiler")
    def test_c_helper_agrees_with_python_and_builds_outside_the_repository(self) -> None:
        with tempfile.TemporaryDirectory() as cache, mock.patch.dict(os.environ, {"XDG_CACHE_HOME": cache}):
            binary = privacy.helper()
            self.assertTrue(binary.is_relative_to(Path(cache)))
            self.assertEqual(privacy.helper(build=False), binary)  # cached per source/compiler/flags digest
            for invert in (False, True):
                frame, width, height, template = synthetic(invert=invert)
                ours = privacy.ncc_python(frame, width, height, *template)
                theirs = privacy.ncc_c(binary, frame, width, height, {"t": template}, privacy.THRESHOLD)["t"]
                self.assertEqual((theirs["at"], theirs["sign"], theirs["hits"]), (ours["at"], ours["sign"], ours["hits"]))
                self.assertAlmostEqual(theirs["best"], ours["best"], places=3)

    @staticmethod
    def _correlated_patch(template: bytes, target_corr: float, seed: int = 19) -> bytes:
        """Build a uint8 patch with variance >> 16 and exact NCC close to `target_corr` (positive or negative)."""
        rng = random.Random(seed)
        n = len(template)
        mean_t = sum(template) / n
        t = [v - mean_t for v in template]
        norm_t = math.sqrt(sum(v * v for v in t))
        u = [v / norm_t for v in t]
        raw_noise = [rng.gauss(0.0, 1.0) for _ in range(n)]
        mean_n = sum(raw_noise) / n
        z = [v - mean_n for v in raw_noise]
        proj = sum(zi * ui for zi, ui in zip(z, u))
        z = [zi - proj * ui for zi, ui in zip(z, u)]
        norm_z = math.sqrt(sum(v * v for v in z))
        v = [zi / norm_z for zi in z]
        sin_part = math.sqrt(max(0.0, 1.0 - target_corr * target_corr))
        amp = 32.0 * math.sqrt(n)
        mixed = [target_corr * ui + sin_part * vi for ui, vi in zip(u, v)]
        return bytes(max(0, min(255, int(round(128.0 + amp * val)))) for val in mixed)

    @staticmethod
    def _paste(frame: bytearray, width: int, patch: bytes, tw: int, th: int, x: int, y: int) -> None:
        for r in range(th):
            frame[(y + r) * width + x:(y + r) * width + x + tw] = patch[r * tw:(r + 1) * tw]

    def _assert_parity(self, theirs: dict, ours: dict, threshold: float = privacy.THRESHOLD) -> None:
        self.assertEqual(theirs["hits"], ours["hits"], (theirs, ours))
        self.assertEqual(len(theirs["hit_list"]), len(ours["hit_list"]), (theirs, ours))
        for (tx, ty, tc), (ox, oy, oc) in zip(theirs["hit_list"], ours["hit_list"]):
            self.assertEqual((tx, ty), (ox, oy))
            self.assertAlmostEqual(tc, oc, places=3)
        if ours["hits"] > 0:
            self.assertEqual((theirs["at"], theirs["sign"]), (ours["at"], ours["sign"]))
            self.assertAlmostEqual(theirs["best"], ours["best"], places=3)
        else:
            self.assertLess(theirs["best"], threshold)

    @unittest.skipUnless(HAVE_CC, "no C compiler")
    def test_c_engine_two_sided_polarity_and_boundary_parity_with_python(self) -> None:
        with tempfile.TemporaryDirectory() as cache, mock.patch.dict(os.environ, {"XDG_CACHE_HOME": cache}):
            binary = privacy.helper()
            self.assertIsNotNone(binary)
            rng = random.Random(101)
            tw, th = 24, 12
            # High-contrast template with concentrated energy in early rows to stress row-energy pruning.
            tpl_bytes = bytearray()
            for r in range(th):
                span = 120 if r < 4 else 40
                for _ in range(tw):
                    tpl_bytes.append(128 + rng.randint(-span, span))
            template = (bytes(tpl_bytes), tw, th)

            # 1. Both positive (+) and inverted dark-mode (-) hits in the same frame.
            width, height = 140, 70
            frame = bytearray([128] * (width * height))
            self._paste(frame, width, bytes(tpl_bytes), tw, th, 16, 10)
            inverted = bytes(255 - p for p in tpl_bytes)
            self._paste(frame, width, inverted, tw, th, 84, 38)
            ours = privacy.ncc_python(bytes(frame), width, height, *template)
            theirs = privacy.ncc_c(binary, bytes(frame), width, height, {"t": template}, privacy.THRESHOLD)["t"]
            self.assertEqual(ours["hits"], 2)
            self.assertEqual({h[2] > 0 for h in ours["hit_list"]}, {True, False})
            self._assert_parity(theirs, ours)

            # 2. Near-threshold boundary cases on BOTH positive and negative polarities around 0.80.
            for target in (0.815, 0.804, 0.796, 0.785, -0.815, -0.804, -0.796, -0.785):
                with self.subTest(target_corr=target):
                    patch = self._correlated_patch(bytes(tpl_bytes), target, seed=40 + int(abs(target) * 1000))
                    buf = bytearray([128] * (90 * 44))
                    self._paste(buf, 90, patch, tw, th, 30, 14)
                    ours = privacy.ncc_python(bytes(buf), 90, 44, *template, privacy.THRESHOLD)
                    theirs = privacy.ncc_c(binary, bytes(buf), 90, 44, {"t": template}, privacy.THRESHOLD)["t"]
                    expected_hits = 1 if abs(target) > privacy.THRESHOLD else 0
                    self.assertEqual(ours["hits"], expected_hits, (target, ours))
                    if expected_hits:
                        self.assertEqual(theirs["sign"], "-" if target < 0 else "+")
                    self._assert_parity(theirs, ours)

    @unittest.skipUnless(HAVE_CC, "no C compiler")
    def test_c_engine_flat_window_skip_matches_python(self) -> None:
        with tempfile.TemporaryDirectory() as cache, mock.patch.dict(os.environ, {"XDG_CACHE_HOME": cache}):
            binary = privacy.helper()
            tw, th = 20, 10
            rng = random.Random(202)
            raw = [rng.choice((-1, 1)) for _ in range(tw * th)]
            # High-contrast template (+/- 50 around 128).
            tpl = bytes(128 + 50 * v for v in raw)
            # Low-contrast exact copy (stddev = 3.0 < 4.0 -> var = 9 * n < 16 * n -> MUST skip).
            flat_copy = bytes(128 + 3 * v for v in raw)
            # Above-threshold contrast copy (stddev = 6.0 > 4.0 -> var = 36 * n >= 16 * n -> MUST match).
            visible_copy = bytes(128 + 6 * v for v in raw)

            width, height = 120, 50
            buf = bytearray([128] * (width * height))
            self._paste(buf, width, flat_copy, tw, th, 10, 10)
            self._paste(buf, width, visible_copy, tw, th, 70, 20)
            ours = privacy.ncc_python(bytes(buf), width, height, tpl, tw, th)
            theirs = privacy.ncc_c(binary, bytes(buf), width, height, {"t": (tpl, tw, th)}, privacy.THRESHOLD)["t"]
            self.assertEqual((ours["hits"], ours["at"]), (1, [70, 20]))
            self._assert_parity(theirs, ours)

            # Frame with ONLY the flat copy must yield 0 hits in both engines.
            flat_only = bytearray([128] * (width * height))
            self._paste(flat_only, width, flat_copy, tw, th, 10, 10)
            ours_flat = privacy.ncc_python(bytes(flat_only), width, height, tpl, tw, th)
            theirs_flat = privacy.ncc_c(binary, bytes(flat_only), width, height, {"t": (tpl, tw, th)}, privacy.THRESHOLD)["t"]
            self.assertEqual((ours_flat["hits"], theirs_flat["hits"]), (0, 0))

    @unittest.skipUnless(HAVE_CC, "no C compiler")
    def test_c_engine_threaded_determinism_and_strip_boundary_nms(self) -> None:
        with tempfile.TemporaryDirectory() as cache, mock.patch.dict(os.environ, {"XDG_CACHE_HOME": cache}):
            binary = privacy.helper()
            rng = random.Random(303)
            # Taller than the 128-row parallel strip size so multi-threaded strips straddle hits.
            width, height = 100, 290
            frame = bytearray(rng.randint(110, 145) for _ in range(width * height))
            templates = {}
            specs = [
                ("pos", 18, 10, (20, 30), False),
                ("neg_dark", 20, 10, (45, 125), True),   # straddles y=128 strip boundary
                ("clean_a", 16, 8, None, False),
                ("clean_b", 22, 12, None, False),
                ("neg_boundary", 16, 10, (30, 250), True),
                ("flat_tpl", 14, 8, None, None),
            ]
            for name, tw, th, pos, invert in specs:
                if invert is None:
                    patch = bytes([77] * (tw * th))
                else:
                    patch = bytes(rng.randrange(256) for _ in range(tw * th))
                    if pos is not None:
                        placed = bytes(255 - p for p in patch) if invert else patch
                        self._paste(frame, width, placed, tw, th, pos[0], pos[1])
                templates[name] = (patch, tw, th)

            single = privacy.ncc_c(binary, bytes(frame), width, height, templates, privacy.THRESHOLD, threads=1)
            multi = privacy.ncc_c(binary, bytes(frame), width, height, templates, privacy.THRESHOLD, threads=4)
            self.assertEqual(list(single), list(templates))
            self.assertEqual(single, multi)
            for name, (data, tw, th) in templates.items():
                ours = privacy.ncc_python(bytes(frame), width, height, data, tw, th, privacy.THRESHOLD)
                self._assert_parity(single[name], ours)

            # Verify raw stdout ordering is strictly deterministic across --threads 1, --threads 4, and NCC_THREADS=4.
            with tempfile.TemporaryDirectory() as scratch:
                root = Path(scratch)
                (root / "frame.raw").write_bytes(frame)
                base_args = [str(root / "frame.raw"), str(width), str(height), str(privacy.THRESHOLD)]
                for i, (data, tw, th) in enumerate(templates.values()):
                    (root / f"{i}.raw").write_bytes(data)
                    base_args += [str(root / f"{i}.raw"), str(tw), str(th)]
                out_1 = subprocess.run([str(binary), "--threads", "1", *base_args], capture_output=True, text=True, check=True).stdout
                out_4 = subprocess.run([str(binary), "--threads", "4", *base_args], capture_output=True, text=True, check=True).stdout
                out_env = subprocess.run([str(binary), *base_args], capture_output=True, text=True, check=True,
                                         env={**os.environ, "NCC_THREADS": "4"}).stdout
                self.assertEqual(out_1, out_4)
                self.assertEqual(out_1, out_env)
                tpl_indices = [int(line.split()[1]) for line in out_4.splitlines() if line.startswith("tpl ")]
                self.assertEqual(tpl_indices, list(range(len(templates))))
                bad = subprocess.run([str(binary), "--threads", "0", *base_args], capture_output=True, text=True, check=False)
                self.assertEqual(bad.returncode, 2)

    @unittest.skipUnless(HAVE_CC, "no C compiler")
    def test_helper_falls_back_from_march_native_and_keys_cache_by_compiler_and_flags(self) -> None:
        real_cc = shutil.which("cc") or shutil.which("gcc") or shutil.which("clang")
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            cache = root / "cache"
            wrapper = root / "fallback_cc.sh"
            wrapper.write_text(
                f"#!/bin/sh\n"
                f"for arg in \"$@\"; do\n"
                f"  if [ \"$arg\" = \"-march=native\" ] || [ \"$arg\" = \"-ffast-math\" ]; then\n"
                f"    echo \"unsupported flag $arg\" >&2\n"
                f"    exit 1\n"
                f"  fi\n"
                f"done\n"
                f"exec \"{real_cc}\" \"$@\"\n"
            )
            wrapper.chmod(0o755)
            with mock.patch.dict(os.environ, {"XDG_CACHE_HOME": str(cache), "CC": str(real_cc)}):
                fast_bin = privacy.helper()
            with mock.patch.dict(os.environ, {"XDG_CACHE_HOME": str(cache), "CC": str(wrapper)}):
                fallback_bin = privacy.helper()
                self.assertEqual(privacy.helper(build=False), fallback_bin)
            self.assertNotEqual(fast_bin, fallback_bin)
            frame, width, height, template = synthetic(invert=True)
            result = privacy.ncc_c(fallback_bin, frame, width, height, {"t": template}, privacy.THRESHOLD, threads=2)["t"]
            self.assertEqual((result["at"], result["sign"], result["hits"]), ([30, 12], "-", 1))

    def test_threads_per_image_bounds_total_threads_by_jobs(self) -> None:
        cases = [
            (1, 1, (1, 1)),
            (1, 8, (1, 1)),
            (4, 1, (1, 4)),
            (4, 2, (2, 2)),
            (4, 3, (3, 1)),
            (4, 8, (4, 1)),
            (8, 2, (2, 4)),
            (8, 3, (3, 2)),
            (8, 0, (1, 1)),
        ]
        for jobs, count, expected in cases:
            with self.subTest(jobs=jobs, count=count):
                workers, per_image = privacy.threads_per_image(jobs, count)
                self.assertEqual((workers, per_image), expected)
                self.assertLessEqual(workers * per_image, max(1, jobs))


class PackTest(unittest.TestCase):
    def test_round_trip_keeps_pixels_in_name_order_and_drops_names(self) -> None:
        _, _, _, template = synthetic()
        wide = (bytes(range(24)), 6, 4)
        packed = privacy.pack_templates({"QA-TEMPLATE-b": wide, "QA-TEMPLATE-a": template})
        self.assertNotIn("QA-TEMPLATE", base64.b64decode(packed).decode("latin-1"))
        self.assertEqual(privacy.unpack_templates(packed[:40] + "\n" + packed[40:]), {"t1": template, "t2": wide})

    def test_malformed_or_unbounded_packs_are_refused(self) -> None:
        good = base64.b64decode(privacy.pack_templates({"a": (bytes(12), 4, 3)}))
        header = privacy.PACK_MAGIC
        cases = {
            "not base64": "%%%",
            "unknown format": base64.b64encode(b"GTPRIV0\n" + good[len(header):]).decode(),
            "truncated stream": base64.b64encode(good[:-8]).decode(),
            "trailing data": base64.b64encode(good + b"x").decode(),
            "short record": base64.b64encode(header + lzma.compress(b"\x00\x04\x00\x03" + bytes(5))).decode(),
            "zero width": base64.b64encode(header + lzma.compress(b"\x00\x00\x00\x03")).decode(),
            "oversized side": base64.b64encode(header + lzma.compress(b"\x10\x00\x00\x01" + bytes(4096))).decode(),
            "empty": base64.b64encode(header + lzma.compress(b"")).decode(),
        }
        for name, text in cases.items():
            with self.subTest(name), self.assertRaises(SystemExit) as refused:
                privacy.unpack_templates(text)
            self.assertEqual(str(refused.exception), "the packed templates are malformed")

    def test_the_real_limit_fits_a_github_secret(self) -> None:
        self.assertLessEqual(privacy.SECRET_LIMIT, 48 * 1000)


class HelperFailureTest(unittest.TestCase):
    def test_a_failing_helper_reports_fixed_text_without_its_arguments(self) -> None:
        frame, width, height, template = synthetic()
        with tempfile.TemporaryDirectory() as scratch:
            fake = Path(scratch) / "ncc"
            fake.write_text("#!/bin/sh\necho \"$@\" >&2\nexit 3\n")
            fake.chmod(0o755)
            with self.assertRaises(SystemExit) as failed:
                privacy.ncc_c(fake, frame, width, height, {"QA-TEMPLATE": template}, privacy.THRESHOLD)
        self.assertEqual(str(failed.exception), "the ncc helper failed with exit status 3")


class TrackedPathTest(unittest.TestCase):
    def test_templates_inside_the_work_tree_must_be_ignored(self) -> None:
        if not (REPO / ".git").exists():
            self.skipTest("not a Git work tree")
        with self.assertRaises(SystemExit):
            privacy.refuse_tracked(REPO / "scripts" / "native_qa" / "templates", "template directory")
        privacy.refuse_tracked(REPO / ".local" / "privacy-templates", "template directory")  # ignored
        with tempfile.TemporaryDirectory() as scratch:
            privacy.refuse_tracked(Path(scratch) / "tpl", "template directory")  # outside any work tree


class PipeStandIn(io.StringIO):
    """`flushed` is what a reader at the other end of a pipe would have received."""

    flushed = ""

    def flush(self) -> None:
        self.flushed = self.getvalue()


class ProgressTest(unittest.TestCase):
    """`privacy scan` prints a frame's lines when its scan ends, not when the whole scan does."""

    def scan_cli(self, results: list[tuple[str, dict]], *flags: str) -> tuple[int, str, list[str]]:
        """(exit status, everything printed, what a pipe's reader had each time the next frame was awaited)."""
        from native_qa import qa

        stream, received = PipeStandIn(), []

        def scan_each(frames, templates, threshold, engine, jobs):
            for frame, result in results:
                yield frame, result
                received.append(stream.flushed)

        with tempfile.TemporaryDirectory() as scratch:
            packed = Path(scratch) / "set.b64"
            packed.write_text(privacy.pack_templates({"t": (bytes(12), 4, 3)}))
            with mock.patch.object(privacy, "scan_each", scan_each), contextlib.redirect_stdout(stream):
                status = qa.main(["privacy", "scan", "--packed", str(packed), *flags,
                                  *(frame for frame, _ in results)])
        return status, stream.getvalue(), received

    def test_each_redacted_verdict_is_out_before_the_next_frame_ends(self) -> None:
        status, printed, received = self.scan_cli([("a.png", {"hits": 0}), ("b.png", {"hits": 2}),
                                                   ("c.png", {"hits": 0})], "--redacted")
        self.assertEqual(received, ["a.png: clean\n", "a.png: clean\nb.png: MATCH\n",
                                    "a.png: clean\nb.png: MATCH\nc.png: clean\n"])
        self.assertEqual((status, printed), (1, received[-1] + "privacy scan: 3 image(s), 1 matched a template\n"))

    def test_each_named_result_is_out_before_the_next_frame_ends(self) -> None:
        def result(hits: int) -> dict:
            found = {"best": 1.0 if hits else 0.2, "at": [30, 12], "hit_list": [[30, 12, 1.0]] * hits}
            return {"hits": hits, "frames": 1, "engine": "python", "templates": {"name": found}}

        status, printed, received = self.scan_cli([("shots/a.png", result(1)), ("shots/b.png", result(0))])
        first = "a.png: 1 hit(s) >= 0.8; best name 1.00 at [30, 12] (python)\n    HIT name at (30,12) ncc +1.000\n"
        self.assertEqual(received, [first, first + "b.png: 0 hit(s) >= 0.8; best name 0.20 at [30, 12] (python)\n"])
        self.assertEqual((status, printed), (1, received[-1]))

    def test_a_frame_given_twice_keeps_its_one_line_and_one_count(self) -> None:
        status, printed, _ = self.scan_cli([("a.png", {"hits": 0}), ("a.png", {"hits": 0})], "--redacted")
        self.assertEqual((status, printed), (0, "a.png: clean\nprivacy scan: 1 image(s), 0 matched a template\n"))


@unittest.skipUnless(HAVE_PIL, "Pillow is not installed")
class ScanTest(unittest.TestCase):
    def test_scan_each_yields_an_image_when_its_scan_ends_in_the_order_given(self) -> None:
        from PIL import Image

        _, _, _, template = synthetic()
        with tempfile.TemporaryDirectory() as scratch:
            paths = [Path(scratch) / "first.png", Path(scratch) / "second.png"]
            for path, width in zip(paths, (90, 100)):  # told apart by width in `held`
                Image.frombytes("L", (width, 40), synthetic(width)[0]).save(path)
            real, names = privacy.match, [str(path) for path in paths]

            # One at a time: the first image is out while the second's scan is held.
            released, waits = threading.Event(), []

            def held(data, width, *rest):
                if width == 100:
                    waits.append(released.wait(20))
                return real(data, width, *rest)

            with mock.patch.object(privacy, "match", held):
                results = privacy.scan_each(paths, {"t1": template}, engine="python")
                self.assertEqual(next(results)[0], names[0])
                released.set()
                self.assertEqual([name for name, _ in results], names[1:])
            self.assertEqual(waits, [True])

            # Two at a time: the second ends first and is still yielded second.
            second_ended, waits = threading.Event(), []

            def reordered(data, width, *rest):
                if width == 90:
                    waits.append(second_ended.wait(20))
                result = real(data, width, *rest)
                if width == 100:
                    second_ended.set()
                return result

            with mock.patch.object(privacy, "match", reordered):
                report = privacy.scan(paths, {"t1": template}, engine="python", jobs=2)
            self.assertEqual((list(report), waits, [found["hits"] for found in report.values()]), (names, [True], [1, 1]))

    def test_scan_and_cli_on_synthetic_frames(self) -> None:
        from PIL import Image

        frame, width, height, (patch, tw, th) = synthetic()
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            (root / "tpl").mkdir()
            Image.frombytes("L", (tw, th), patch).save(root / "tpl" / "name.png")
            Image.frombytes("L", (width, height), frame).convert("RGB").save(root / "leaky.png")
            Image.new("RGB", (width, height), (40, 40, 40)).save(root / "clean.png")
            templates = privacy.load_templates(root / "tpl")
            report = privacy.scan([root / "leaky.png", root / "clean.png"], templates, engine="python")
            self.assertEqual(report[str(root / "leaky.png")]["templates"]["name"]["at"], [30, 12])
            self.assertEqual((report[str(root / "leaky.png")]["hits"], report[str(root / "clean.png")]["hits"]), (1, 0))

            run = [sys.executable, "-B", str(QA), "privacy", "scan", "--templates", str(root / "tpl"), "--engine", "python"]
            leaky = subprocess.run(run + [str(root / "leaky.png")], capture_output=True, text=True)
            self.assertEqual(leaky.returncode, 1, leaky.stderr)
            self.assertIn("HIT name at (30,12)", leaky.stdout)
            clean = subprocess.run(run + [str(root / "clean.png")], capture_output=True, text=True)
            self.assertEqual(clean.returncode, 0, clean.stderr)

            privacy.crop(root / "leaky.png", (30, 12, 30 + tw, 12 + th), root / "cut" / "again.png")
            with Image.open(root / "cut" / "again.png") as cut:
                self.assertEqual(cut.tobytes(), patch)

    def test_redacted_scan_and_pack_never_print_a_template_name(self) -> None:
        from PIL import Image

        frame, width, height, (patch, tw, th) = synthetic()
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            (root / "tpl").mkdir()
            Image.frombytes("L", (tw, th), patch).save(root / "tpl" / "QA-TEMPLATE.png")
            Image.frombytes("L", (width, height), frame).convert("RGB").save(root / "leaky.png")
            Image.new("RGB", (width, height), (40, 40, 40)).save(root / "clean.png")
            self.assertEqual(list(privacy.load_templates(root / "tpl", anonymous=True)), ["t1"])

            pack = subprocess.run([sys.executable, "-B", str(QA), "privacy", "pack", "--templates", str(root / "tpl"),
                                   "--output", str(root / "set.b64")], capture_output=True, text=True)
            self.assertEqual(pack.returncode, 0, pack.stderr)
            self.assertEqual((root / "set.b64").stat().st_mode & 0o777, 0o600)
            frames = [str(root / "leaky.png"), str(root / "clean.png")]
            for source in (["--templates", str(root / "tpl")], ["--packed", str(root / "set.b64")]):
                with self.subTest(source=source[0]):
                    run = subprocess.run([sys.executable, "-B", str(QA), "privacy", "scan", "--redacted", "--jobs", "2",
                                          "--engine", "python", *source, *frames], capture_output=True, text=True)
                    self.assertEqual(run.returncode, 1, run.stderr)
                    self.assertEqual(run.stdout.splitlines(), [f"{frames[0]}: MATCH", f"{frames[1]}: clean",
                                                               "privacy scan: 2 image(s), 1 matched a template"])
                    self.assertNotIn("QA-TEMPLATE", run.stdout + run.stderr + pack.stdout + pack.stderr)

            (root / "tpl" / "QA-TEMPLATE-broken.png").write_bytes(b"not an image")
            with self.assertRaises(SystemExit) as refused:
                privacy.load_templates(root / "tpl", anonymous=True)
            self.assertNotIn("QA-TEMPLATE", str(refused.exception))

    def test_a_magnified_crop_is_also_scanned_at_1x(self) -> None:
        from PIL import Image

        frame, width, height, (patch, tw, th) = synthetic()
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            (root / "tpl").mkdir()
            Image.frombytes("L", (tw, th), patch).save(root / "tpl" / "name.png")
            leaky = Image.frombytes("L", (width, height), frame).convert("RGB")
            leaky.save(root / "leaky.png")
            # A scenario's 4x crop around the string: 1x templates cannot match its 4x4 blocks.
            frames.compose(leaky, [(20, 6, 60, 26)], scale=4)[0].save(root / "leaky-4x.png")
            report = privacy.scan([root / "leaky-4x.png", root / "leaky.png"], privacy.load_templates(root / "tpl"),
                                  engine="python")
            scaled, plain = report[str(root / "leaky-4x.png")], report[str(root / "leaky.png")]
            self.assertEqual((scaled["size"], scaled["magnified"], scaled["hits"]), ([160, 80], [2, 4], 1))
            self.assertEqual((scaled["templates"]["name"]["at"], scaled["templates"]["name"]["magnified"],
                              scaled["templates"]["name"]["hit_list"]), ([40, 24], 4, [[40, 24, 1.0]]))
            self.assertEqual((plain["magnified"], plain["hits"]), ([], 1))
            self.assertNotIn("magnified", plain["templates"]["name"])
            run = [sys.executable, "-B", str(QA), "privacy", "scan", "--templates", str(root / "tpl"), "--engine",
                   "python", str(root / "leaky-4x.png")]
            named = subprocess.run(run, capture_output=True, text=True)
            redacted = subprocess.run(run + ["--redacted"], capture_output=True, text=True)
        self.assertEqual((named.returncode, redacted.returncode), (1, 1), named.stderr + redacted.stderr)
        self.assertIn("best name 1.00 at [40, 24] (read at 1/4 size, as an exact 4x magnification)", named.stdout)
        self.assertIn("HIT name at (40,24)", named.stdout)
        self.assertIn("leaky-4x.png: MATCH", redacted.stdout)

    def test_a_4x_crop_of_blocky_content_is_read_at_every_exact_factor(self) -> None:
        from PIL import Image

        frame, width, height, _ = synthetic()
        # The app drew the string 2x2-blocky, so its template, cut at the app's size, is blocky too.
        drawn = Image.frombytes("L", (width, height), frame).resize((width * 2, height * 2), Image.Resampling.NEAREST)
        template = drawn.crop((60, 24, 92, 40))
        crop = frames.compose(drawn.convert("RGB"), [(40, 12, 120, 52)], scale=4)[0]  # an exact 8x as well
        with tempfile.TemporaryDirectory() as scratch:
            path = Path(scratch) / "blocky-4x.png"
            crop.save(path)
            report = privacy.scan([path], {"t1": privacy.gray(template)}, engine="python")[str(path)]
        self.assertEqual((report["magnified"], report["hits"]), ([2, 4, 8], 1))
        self.assertEqual((report["templates"]["t1"]["magnified"], report["templates"]["t1"]["at"]), (4, [80, 48]))

    def test_every_animation_frame_is_scanned_up_to_the_cap(self) -> None:
        from PIL import Image

        frame, width, height, (patch, tw, th) = synthetic()
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            flat = Image.new("L", (width, height), 40)
            leaky = Image.frombytes("L", (width, height), frame)
            flat.save(root / "late.gif", save_all=True, append_images=[leaky], duration=100, loop=0)
            templates = {"t1": (patch, tw, th)}
            report = privacy.scan([root / "late.gif"], templates, engine="python")[str(root / "late.gif")]
            self.assertEqual((report["frames"], report["hits"], report["templates"]["t1"]["frame"]), (2, 1, 1))
            with mock.patch.object(privacy, "MAX_SCAN_FRAMES", 1), self.assertRaises(SystemExit) as refused:
                privacy.scan([root / "late.gif"], templates, engine="python")
            self.assertEqual(str(refused.exception), f"cannot scan {root / 'late.gif'}: more than 1 animation frames")

    def test_anonymous_loading_never_names_the_directory(self) -> None:
        from PIL import Image

        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch) / "QA-TEMPLATE-dir"
            with self.assertRaises(SystemExit) as missing:
                privacy.load_templates(root, anonymous=True)
            root.mkdir()
            with self.assertRaises(SystemExit) as empty:
                privacy.load_templates(root, anonymous=True)
            (root / "a.png").write_bytes(b"not an image")
            with self.assertRaises(SystemExit) as unreadable:
                privacy.load_templates(root, anonymous=True)
            subprocess.run(["git", "init", "-q", str(root)], check=True)
            (root / "a.png").unlink()
            Image.new("L", (4, 4), 9).save(root / "a.png")
            with self.assertRaises(SystemExit) as tracked:
                privacy.load_templates(root, anonymous=True)
        messages = [str(error.exception) for error in (missing, empty, unreadable, tracked)]
        self.assertEqual(messages[:3], ["the template directory cannot be read",
                                        "no PNG or JPEG templates in the template directory",
                                        "template 1 in the template directory is not a readable image"])
        self.assertTrue(messages[3].startswith("refusing: the template directory is inside a Git work tree"))
        self.assertFalse(any("QA-TEMPLATE" in message or scratch in message for message in messages))

    def test_pack_refuses_a_set_above_the_secret_limit(self) -> None:
        from PIL import Image

        from native_qa import qa

        rng = random.Random(3)
        with tempfile.TemporaryDirectory() as scratch:
            root = Path(scratch)
            (root / "tpl").mkdir()
            Image.frombytes("L", (64, 64), bytes(rng.randrange(256) for _ in range(4096))).save(root / "tpl" / "a.png")
            with mock.patch.object(privacy, "SECRET_LIMIT", 100), mock.patch("sys.stderr"):
                self.assertEqual(qa.main(["privacy", "pack", "--templates", str(root / "tpl"),
                                          "--output", str(root / "set.b64")]), 1)
            self.assertFalse((root / "set.b64").exists())


if __name__ == "__main__":
    unittest.main()
