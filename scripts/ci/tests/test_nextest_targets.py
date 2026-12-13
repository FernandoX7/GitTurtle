"""Unit tests for fail-closed target selection in scripts/ci/nextest_targets.py."""

from __future__ import annotations

import contextlib
import importlib.util
import io
import os
from pathlib import Path
import stat
import subprocess
import sys
import tempfile
import unittest


ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location("ci_nextest_targets", ROOT / "scripts/ci/nextest_targets.py")
nextest_targets = importlib.util.module_from_spec(SPEC)
sys.modules["ci_nextest_targets"] = nextest_targets
SPEC.loader.exec_module(nextest_targets)


def synthetic_metadata(workspace_root: Path, app_tests: list[tuple[str, Path]], other_tests: list[tuple[str, str, Path]] | None = None) -> dict:
    """Build minimal cargo-metadata-v1 JSON for unit tests."""
    app_targets = [
        {
            "kind": ["bin"],
            "name": "gitturtle",
            "src_path": str(workspace_root / "crates/app/src/main.rs"),
            "test": True,
        },
        *[
            {
                "kind": ["test"],
                "name": name,
                "src_path": str(path),
                "test": True,
            }
            for name, path in app_tests
        ],
    ]
    core_targets = [
        {
            "kind": ["lib"],
            "name": "gitturtle_core",
            "src_path": str(workspace_root / "crates/git-core/src/lib.rs"),
            "test": True,
        },
        *[
            {
                "kind": ["test"],
                "name": name,
                "src_path": str(path),
                "test": True,
            }
            for pkg, name, path in (other_tests or [])
            if pkg == "gitturtle-core"
        ],
    ]
    packages = [
        {"id": "pkg-app", "name": "gitturtle", "targets": app_targets},
        {"id": "pkg-core", "name": "gitturtle-core", "targets": core_targets},
    ]
    return {
        "workspace_root": str(workspace_root),
        "workspace_members": ["pkg-app", "pkg-core"],
        "packages": packages,
    }


class CfgParserTests(unittest.TestCase):
    def test_accepts_unambiguous_linux_only_crate_cfg_attributes(self):
        linux_only_cases = [
            '#![cfg(target_os = "linux")]\nfn x() {}',
            '//! Doc comment\n#![cfg(all(\n    target_os = "linux",\n    any(target_arch = "x86_64", target_arch = "aarch64")\n))]\n',
            '#![allow(dead_code)]\n#![cfg(target_os = "linux")]\n',
            '\ufeff/* outer /* nested */ comment */\n#![cfg(all(unix, target_os = "linux",))]\n',
            '#![cfg(unix)]\n#![cfg(target_os = "linux")]\n',
            '#![cfg(not(not(target_os = "linux")))]\n',
            '#![cfg(any(target_os = "linux", target_os = "linux"))]\n',
            '#![cfg(all(/* inline */ target_os = "linux", target_arch = "aarch64"))]\n',
            '#![cfg(not(any(not(target_os = "linux"), target_arch = "wasm32")))]\n',
            '/*! inner block doc */\n//// normal 4-slash comment\n/**/\n/*** normal block comment */\n#![cfg(target_os = "linux")]\n',
            '#![doc = c"c-string ]"]\n#![doc = cr#"raw c-string ]"#]\n#![cfg(target_os = "linux")]\n',
            '#![cfg_attr(any(), custom(r#match, \'a, \'r#type, b\'[\', \']\', "a"r, r#"b"#r))]\n#![cfg(target_os = "linux")]\n',
        ]
        for source in linux_only_cases:
            with self.subTest(source=source):
                self.assertTrue(nextest_targets.is_linux_only_source(source))

    def test_fails_closed_for_cross_platform_commented_nested_or_malformed_sources(self):
        must_include_cases = [
            # Plain cross-platform test file (no cfg).
            "#[test]\nfn runs_everywhere() {}\n",
            # Disjunctions that can hold on macOS.
            '#![cfg(any(target_os = "linux", target_os = "macos"))]\n',
            '#![cfg(any(target_os = "linux", unix))]\n',
            # Negations that hold on macOS or do not name Linux.
            '#![cfg(not(target_os = "linux"))]\n',
            '#![cfg(not(target_os = "macos"))]\n',
            # Other OSes and empty combinators stay conservative.
            '#![cfg(target_os = "windows")]\n',
            "#![cfg(any())]\n",
            "#![cfg(all())]\n",
            "#![cfg(not(all()))]\n",
            "#![cfg(not(any()))]\n",
            # Deeply nested cfg predicates fail closed without RecursionError.
            '#![cfg(' + 'all(' * 1500 + 'target_os = "linux"' + ')' * 1500 + ')]\n',
            # Outer doc comments begin an item and cannot precede crate-level inner attrs.
            '/// outer doc comment\n#![cfg(target_os = "linux")]\n',
            '/** outer block doc comment */\n#![cfg(target_os = "linux")]\n',
            # Identifiers ending in r/br before a regular string MUST NOT trigger raw-string lexing.
            '#![custom(bar"\\" ] #![cfg(target_os = "linux")]")]\n#[test]\nfn runs_on_macos() {}\n',
            '#![custom(foo_br"\\" ] #![cfg(target_os = "linux")]")]\n#[test]\nfn runs_on_macos() {}\n',
            '#![doc = c"\\" ] #![cfg(target_os = "linux")]"]\n#[test]\nfn runs_on_macos() {}\n',
            '#![doc = cr#"] #![cfg(target_os = "linux")]"#]\n#[test]\nfn runs_on_macos() {}\n',
            # Raw identifiers, lifetimes, raw lifetimes, and literal suffixes before a regular
            # string MUST NOT misparse the following regular string as a raw string.
            '#![cfg_attr(any(), custom(r#r"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            '#![cfg_attr(any(), custom(r#br"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            '#![cfg_attr(any(), custom(r#cr"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            "#![cfg_attr(any(), custom('r\"\\\" ] #![cfg(target_os = \"linux\")]\"))]\n#[test]\nfn runs_on_macos() {}\n",
            "#![cfg_attr(any(), custom('br\"\\\" ] #![cfg(target_os = \"linux\")]\"))]\n#[test]\nfn runs_on_macos() {}\n",
            "#![cfg_attr(any(), custom('cr\"\\\" ] #![cfg(target_os = \"linux\")]\"))]\n#[test]\nfn runs_on_macos() {}\n",
            "#![cfg_attr(any(), custom('r#r\"\\\" ] #![cfg(target_os = \"linux\")]\"))]\n#[test]\nfn runs_on_macos() {}\n",
            '#![cfg_attr(any(), custom("a"r"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            '#![cfg_attr(any(), custom("a"br"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            '#![cfg_attr(any(), custom(b"a"r"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            '#![cfg_attr(any(), custom(c"a"r"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            '#![cfg_attr(any(), custom(r"a"r"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            '#![cfg_attr(any(), custom(r#"a"#r"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            "#![cfg_attr(any(), custom('a'r\"\\\" ] #![cfg(target_os = \"linux\")]\"))]\n#[test]\nfn runs_on_macos() {}\n",
            "#![cfg_attr(any(), custom(b'a'r\"\\\" ] #![cfg(target_os = \"linux\")]\"))]\n#[test]\nfn runs_on_macos() {}\n",
            '#![cfg_attr(any(), custom(0r"\\" ] #![cfg(target_os = "linux")]"))]\n#[test]\nfn runs_on_macos() {}\n',
            # Invalid raw-prefix or quote tokens before a crate cfg fail closed.
            '#![custom(r#123)]\n#![cfg(target_os = "linux")]\n',
            "#![custom(')]\n#![cfg(target_os = \"linux\")]\n",
            # cfg_attr is not crate-disabling cfg.
            '#![cfg_attr(target_os = "linux", allow(dead_code))]\n',
            # Commented-out attributes MUST NOT match.
            '// #![cfg(target_os = "linux")]\n#[test] fn a() {}\n',
            '//! #![cfg(target_os = "linux")]\n#[test] fn a() {}\n',
            '/* outer /* nested */ #![cfg(target_os = "linux")] */\n#[test] fn a() {}\n',
            # Attributes inside items, modules, or strings MUST NOT match.
            'const S: &str = r#"#![cfg(target_os = "linux")]"#;\n',
            'use std::io;\n#![cfg(target_os = "linux")]\n',
            'mod linux_only { #![cfg(target_os = "linux")] }\n',
            '#[cfg(target_os = "linux")]\nfn helper() {}\n',
            # Shebang stops before inner attrs conservatively.
            '#!/usr/bin/env cargo\n#![cfg(target_os = "linux")]\n',
            # Malformed / unbalanced / extra tokens fail closed.
            '#![cfg(all(target_os = "linux"\n',
            '#![cfg(all(target_os = "linux", , unix))]\n',
            '#![cfg(target_os = "linux") extra]\n',
            '#![cfg(not(target_os = "linux", unix))]\n',
            '#![cfg(unknown_combinator(target_os = "linux"))]\n',
            '#![cfg(target_os = "lin\\u{75}x")]\n',
            '/* unterminated block comment #![cfg(target_os = "linux")]\n',
            '#![allow("unterminated string)]\n#![cfg(target_os = "linux")]\n',
            '#![allow(r#"unterminated raw)]\n#![cfg(target_os = "linux")]\n',
        ]
        for source in must_include_cases:
            with self.subTest(source=source):
                self.assertFalse(nextest_targets.is_linux_only_source(source))


class TargetSelectionTests(unittest.TestCase):
    def test_real_workspace_skips_exact_five_linux_app_tests_on_macos_and_zero_on_linux(self):
        metadata = nextest_targets.load_metadata(cwd=ROOT)

        macos_plan = nextest_targets.select_targets(metadata, target_os="macos")
        self.assertEqual(len(macos_plan.libs), 18)
        self.assertEqual([(b.package, b.name) for b in macos_plan.bins], [("gitturtle", "gitturtle")])
        self.assertEqual(
            [item.name for item in macos_plan.skipped_tests],
            ["image_decode_bench", "image_helper", "mesh_helper", "pdf_helper", "pdf_pages_bench"],
        )
        self.assertEqual(macos_plan.name_collisions, ())
        # 24 gitturtle-core + 1 gitturtle-preview integration tests remain included.
        self.assertEqual(len(macos_plan.included_tests), 25)
        self.assertEqual(macos_plan.cargo_args[:3], ("--workspace", "--lib", "--bins"))
        self.assertNotIn("--tests", macos_plan.cargo_args)
        for skipped in macos_plan.skipped_tests:
            self.assertNotIn(skipped.name, macos_plan.cargo_args)
        self.assertIn("parser_proptests", macos_plan.cargo_args)

        linux_plan = nextest_targets.select_targets(metadata, target_os="linux")
        self.assertEqual(linux_plan.skipped_tests, ())
        self.assertEqual(len(linux_plan.included_tests), 30)
        self.assertEqual(linux_plan.cargo_args, ("--workspace", "--lib", "--bins", "--tests"))

    def test_new_cross_platform_app_test_is_automatically_included_on_macos(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as td:
            ws = Path(td)
            tests_dir = ws / "crates/app/tests"
            tests_dir.mkdir(parents=True)
            linux_file = tests_dir / "linux_only.rs"
            linux_file.write_text('#![cfg(all(target_os = "linux", target_arch = "x86_64"))]\n', encoding="utf-8")
            cross_file = tests_dir / "cross_platform.rs"
            cross_file.write_text("#[test]\nfn runs_on_macos() {}\n", encoding="utf-8")
            core_file = ws / "crates/git-core/tests/history.rs"
            core_file.parent.mkdir(parents=True)
            core_file.write_text("#[test]\nfn core_test() {}\n", encoding="utf-8")

            meta = synthetic_metadata(
                ws,
                app_tests=[("linux_only", linux_file), ("cross_platform", cross_file)],
                other_tests=[("gitturtle-core", "history", core_file)],
            )
            plan = nextest_targets.select_targets(meta, target_os="macos")
            self.assertEqual([item.name for item in plan.skipped_tests], ["linux_only"])
            self.assertEqual(
                [(item.package, item.name) for item in plan.included_tests],
                [("gitturtle", "cross_platform"), ("gitturtle-core", "history")],
            )
            self.assertEqual(
                plan.cargo_args,
                ("--workspace", "--lib", "--bins", "--test", "cross_platform", "--test", "history"),
            )

    def test_symlinks_missing_nonregular_oversized_and_other_crates_fail_closed(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as td:
            ws = Path(td)
            tests_dir = ws / "crates/app/tests"
            tests_dir.mkdir(parents=True)
            real_linux = ws / "outside_linux.rs"
            real_linux.write_text('#![cfg(target_os = "linux")]\n', encoding="utf-8")

            symlink_file = tests_dir / "sym_test.rs"
            symlink_file.symlink_to(real_linux)

            missing_file = tests_dir / "missing_test.rs"

            oversized_file = tests_dir / "huge_test.rs"
            oversized_file.write_text(
                '//! ' + ("x" * (nextest_targets.MAX_SOURCE_BYTES + 16)) + '\n#![cfg(target_os = "linux")]\n',
                encoding="utf-8",
            )

            fifo_file = tests_dir / "fifo_test.rs"
            os.mkfifo(fifo_file)

            core_linux = ws / "crates/git-core/tests/core_linux.rs"
            core_linux.parent.mkdir(parents=True)
            core_linux.write_text('#![cfg(target_os = "linux")]\n', encoding="utf-8")

            meta = synthetic_metadata(
                ws,
                app_tests=[
                    ("sym_test", symlink_file),
                    ("missing_test", missing_file),
                    ("huge_test", oversized_file),
                    ("fifo_test", fifo_file),
                ],
                other_tests=[("gitturtle-core", "core_linux", core_linux)],
            )
            plan = nextest_targets.select_targets(meta, target_os="macos")
            # Every single refusal fails closed: zero tests skipped, full --tests emitted.
            self.assertEqual(plan.skipped_tests, ())
            self.assertEqual(len(plan.included_tests), 5)
            self.assertEqual(plan.cargo_args, ("--workspace", "--lib", "--bins", "--tests"))

    def test_symlinked_tests_directory_fails_closed(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as td:
            ws = Path(td)
            real_dir = ws / "real_tests"
            real_dir.mkdir(parents=True)
            (real_dir / "linux_only.rs").write_text('#![cfg(target_os = "linux")]\n', encoding="utf-8")
            (ws / "crates/app").mkdir(parents=True)
            (ws / "crates/app/tests").symlink_to(real_dir)

            meta = synthetic_metadata(ws, app_tests=[("linux_only", ws / "crates/app/tests/linux_only.rs")])
            plan = nextest_targets.select_targets(meta, target_os="macos")
            self.assertEqual(plan.skipped_tests, ())
            self.assertEqual(plan.cargo_args, ("--workspace", "--lib", "--bins", "--tests"))

    def test_name_collision_with_included_crate_stays_fail_closed_and_warns(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as td:
            ws = Path(td)
            tests_dir = ws / "crates/app/tests"
            tests_dir.mkdir(parents=True)
            app_int = tests_dir / "integration.rs"
            app_int.write_text('#![cfg(target_os = "linux")]\n', encoding="utf-8")
            core_int = ws / "crates/git-core/tests/integration.rs"
            core_int.parent.mkdir(parents=True)
            core_int.write_text("#[test]\nfn core() {}\n", encoding="utf-8")

            meta = synthetic_metadata(
                ws,
                app_tests=[("integration", app_int)],
                other_tests=[("gitturtle-core", "integration", core_int)],
            )
            plan = nextest_targets.select_targets(meta, target_os="macos")
            self.assertEqual(plan.name_collisions, ("integration",))
            self.assertEqual(plan.cargo_args, ("--workspace", "--lib", "--bins", "--test", "integration"))
            report = nextest_targets.format_audit_report(plan)
            self.assertIn("warning: skipped test name(s) also exist", report)

    def test_rejects_malformed_target_names_and_symlinked_args_file(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as td:
            ws = Path(td)
            meta = synthetic_metadata(ws, app_tests=[("bad name;rm", ws / "crates/app/tests/bad.rs")])
            with self.assertRaises(nextest_targets.TargetSelectionError):
                nextest_targets.select_targets(meta, target_os="macos")

            real_out = ws / "real.txt"
            real_out.write_text("keep\n", encoding="utf-8")
            sym_out = ws / "args.txt"
            sym_out.symlink_to(real_out)
            with self.assertRaises(nextest_targets.TargetSelectionError):
                nextest_targets.write_args_file(sym_out, ("--workspace", "--lib"))
            self.assertEqual(real_out.read_text(encoding="utf-8"), "keep\n")

            good_out = ws / "good.txt"
            nextest_targets.write_args_file(good_out, ("--workspace", "--lib", "--bins", "--test", "history"))
            self.assertEqual(
                good_out.read_text(encoding="utf-8").splitlines(),
                ["--workspace", "--lib", "--bins", "--test", "history"],
            )

            real_dir = ws / "real_dir"
            real_dir.mkdir()
            sym_dir = ws / "sym_dir"
            sym_dir.symlink_to(real_dir)
            with self.assertRaises(nextest_targets.TargetSelectionError):
                nextest_targets.write_args_file(sym_dir / "args.txt", ("--workspace", "--lib"))

    def test_test_false_required_features_and_proc_macro_targets_are_handled_fail_closed(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as td:
            ws = Path(td)
            tests_dir = ws / "crates/app/tests"
            tests_dir.mkdir(parents=True)
            linux_file = tests_dir / "linux_only.rs"
            linux_file.write_text('#![cfg(target_os = "linux")]\n', encoding="utf-8")
            core_dir = ws / "crates/git-core/tests"
            core_dir.mkdir(parents=True)
            normal_test = core_dir / "history.rs"
            normal_test.write_text("#[test]\nfn ok() {}\n", encoding="utf-8")
            disabled_test = core_dir / "manual_only.rs"
            disabled_test.write_text("#[test]\nfn manual() {}\n", encoding="utf-8")
            req_test = core_dir / "opt_feat.rs"
            req_test.write_text("#[test]\nfn opt() {}\n", encoding="utf-8")

            # 1) test = false integration test is omitted; proc-macro lib is recognized.
            meta = synthetic_metadata(
                ws,
                app_tests=[("linux_only", linux_file)],
                other_tests=[("gitturtle-core", "history", normal_test)],
            )
            meta["packages"][1]["targets"][0]["kind"] = ["proc-macro"]
            meta["packages"][1]["targets"].append(
                {
                    "kind": ["test"],
                    "name": "manual_only",
                    "src_path": str(disabled_test),
                    "test": False,
                }
            )
            plan = nextest_targets.select_targets(meta, target_os="macos")
            self.assertEqual(len(plan.libs), 1)
            self.assertEqual([t.name for t in plan.included_tests], ["history"])
            self.assertEqual(plan.cargo_args, ("--workspace", "--lib", "--bins", "--test", "history"))

            # 2) Any non-skipped [[test]] declaring required-features falls back to --tests
            #    so Cargo never fails with `target requires the features`.
            meta["packages"][1]["targets"].append(
                {
                    "kind": ["test"],
                    "name": "opt_feat",
                    "src_path": str(req_test),
                    "test": True,
                    "required-features": ["opt"],
                }
            )
            fallback_plan = nextest_targets.select_targets(meta, target_os="macos")
            self.assertEqual(fallback_plan.required_feature_tests, ("gitturtle-core::opt_feat",))
            self.assertEqual(fallback_plan.cargo_args, ("--workspace", "--lib", "--bins", "--tests"))
            report = nextest_targets.format_audit_report(fallback_plan)
            self.assertIn("declare required-features; falling back to --tests", report)

            # 3) A colliding skipped app test with required-features also falls back to --tests
            #    so `--workspace --test <name>` never fails on unmet features.
            collision_app = tests_dir / "history.rs"
            collision_app.write_text('#![cfg(target_os = "linux")]\n', encoding="utf-8")
            meta_skip_req = synthetic_metadata(
                ws,
                app_tests=[("history", collision_app)],
                other_tests=[("gitturtle-core", "history", normal_test)],
            )
            meta_skip_req["packages"][0]["targets"][1]["required-features"] = ["linux-only"]
            skip_req_plan = nextest_targets.select_targets(meta_skip_req, target_os="macos")
            self.assertEqual(skip_req_plan.required_feature_tests, ("gitturtle::history",))
            self.assertEqual(skip_req_plan.cargo_args, ("--workspace", "--lib", "--bins", "--tests"))

            # 4) A colliding `test = false` [[test]] target falls back to --tests so explicit
            #    `--test <name>` does not unintentionally compile or run a disabled test target.
            meta_disabled_col = synthetic_metadata(
                ws,
                app_tests=[("linux_only", linux_file)],
                other_tests=[("gitturtle-core", "history", normal_test)],
            )
            meta_disabled_col["packages"][0]["targets"].append(
                {
                    "kind": ["test"],
                    "name": "history",
                    "src_path": str(disabled_test),
                    "test": False,
                }
            )
            disabled_col_plan = nextest_targets.select_targets(meta_disabled_col, target_os="macos")
            self.assertEqual(disabled_col_plan.disabled_test_collisions, ("gitturtle::history",))
            self.assertEqual(disabled_col_plan.cargo_args, ("--workspace", "--lib", "--bins", "--tests"))
            self.assertIn("test = false [[test]] target(s) collide", nextest_targets.format_audit_report(disabled_col_plan))

            # 5) Non-boolean `test` metadata fails closed with TargetSelectionError.
            meta_bad_test = synthetic_metadata(ws, app_tests=[("linux_only", linux_file)])
            meta_bad_test["packages"][0]["targets"][1]["test"] = "false"
            with self.assertRaises(nextest_targets.TargetSelectionError):
                nextest_targets.select_targets(meta_bad_test, target_os="macos")

    def test_cli_writes_args_file_and_prints_audit_report(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as td:
            args_file = Path(td) / "targets.txt"
            buf = io.StringIO()
            err = io.StringIO()
            with contextlib.redirect_stdout(buf), contextlib.redirect_stderr(err):
                rc = nextest_targets.main(["--target-os", "macos", "--manifest-path", str(ROOT / "Cargo.toml"), "--args-file", str(args_file)])
            self.assertEqual((rc, err.getvalue()), (0, ""))
            self.assertIn("skipped_linux_only_tests=5", buf.getvalue())
            self.assertIn("gitturtle::pdf_helper", buf.getvalue())
            written = args_file.read_text(encoding="utf-8").splitlines()
            self.assertEqual(written[:3], ["--workspace", "--lib", "--bins"])
            self.assertNotIn("pdf_helper", written)


if __name__ == "__main__":
    unittest.main()
