"""Tests for the build-free architectural fitness linter."""
from __future__ import annotations

from pathlib import Path
import sys
import tempfile
import unittest

ROOT = Path(__file__).resolve().parents[2]
if str(ROOT / "scripts") not in sys.path:
    sys.path.insert(0, str(ROOT / "scripts"))

from dev import check_invariants  # noqa: E402


def _make_clean_repo(root: Path) -> None:
    (root / "crates/git-core/src").mkdir(parents=True)
    (root / "crates/preview/src").mkdir(parents=True)
    (root / "crates/app/src").mkdir(parents=True)
    (root / "crates/git-core/Cargo.toml").write_text(
        '[package]\nname = "gitturtle-core"\n[dependencies]\nanyhow = "1"\n',
        encoding="utf-8",
    )
    (root / "crates/git-core/src/lib.rs").write_text(
        "#![forbid(unsafe_code)]\n"
        "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
        'fn git_command() { let _ = std::process::Command::new("git").env("GIT_NO_LAZY_FETCH", "1").env("GIT_OPTIONAL_LOCKS", "0"); }\n',
        encoding="utf-8",
    )
    (root / "crates/preview/Cargo.toml").write_text(
        '[package]\nname = "gitturtle-preview"\n[dependencies]\nanyhow = "1"\n',
        encoding="utf-8",
    )
    (root / "crates/preview/src/lib.rs").write_text(
        "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
        "pub fn decode(bytes: &[u8]) -> usize { bytes.len() }\n"
        "#[cfg(test)]\nmod tests {\n    fn fixture() { let _ = std::fs::read(\"a\"); }\n}\n",
        encoding="utf-8",
    )
    (root / "crates/app/src/main.rs").write_text(
        "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
        "struct View;\nimpl View { fn render(&mut self) -> i32 { 0 } }\n",
        encoding="utf-8",
    )


class CheckInvariantsTests(unittest.TestCase):
    def test_clean_repo_and_live_workspace_pass(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            self.assertEqual(check_invariants.check_repo(repo), [])
        self.assertEqual(check_invariants.check_repo(ROOT), [])

    def test_flags_git_command_outside_centralized_builders(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/app/src/sneaky.rs").write_text(
                'fn run() { let _ = std::process::Command::new("git"); }\n',
                encoding="utf-8",
            )
            violations = check_invariants.check_repo(repo)
            self.assertEqual([v.rule for v in violations], ["git-command-boundary"])
            self.assertEqual(violations[0].path, "crates/app/src/sneaky.rs")

    def test_ignores_cfg_test_blocks_and_external_test_modules(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/app/src/main.rs").write_text(
                "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
                "#[cfg(\n    all(\n        test,\n        unix\n    )\n)]\n#[path = \"helper_bench.rs\"]\nmod benchmarks;\n"
                "#[cfg(all(test, unix))]\nmod inline_tests {\n"
                '    fn t() { let _ = std::process::Command::new("git"); }\n'
                "}\n",
                encoding="utf-8",
            )
            (repo / "crates/app/src/helper_bench.rs").write_text(
                'pub fn setup() { let _ = std::process::Command::new("git"); }\n',
                encoding="utf-8",
            )
            self.assertEqual(check_invariants.check_repo(repo), [])

    def test_flags_preview_fs_net_gpui_and_cargo_deps(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/preview/src/bad.rs").write_text(
                "use std::net::TcpStream;\n"
                "pub fn bad() { let _ = std::fs::read(\"x\"); let _ = gpui::div(); }\n",
                encoding="utf-8",
            )
            (repo / "crates/preview/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-preview"\n[dependencies]\ngpui-kit = "0.10"\n',
                encoding="utf-8",
            )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertIn("crate-boundary", rules)
            self.assertGreaterEqual(rules.count("preview-purity"), 3)

    def test_flags_blocking_io_inside_render(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/app/src/view.rs").write_text(
                "impl View {\n"
                "    fn render(&mut self, _window: &mut Window) -> i32 {\n"
                '        let _ = std::fs::write("out.txt", b"hi");\n'
                "        0\n"
                "    }\n"
                "}\n",
                encoding="utf-8",
            )
            violations = check_invariants.check_repo(repo)
            self.assertEqual([v.rule for v in violations], ["ui-render-nonblocking"])
            self.assertEqual(violations[0].line, 3)

    def test_flags_missing_git_core_safety_attributes(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/git-core/src/lib.rs").write_text("pub fn ok() {}\n", encoding="utf-8")
            violations = check_invariants.check_repo(repo)
            self.assertEqual(len(violations), 2)
            self.assertTrue(all(v.rule == "crate-safety" for v in violations))

    def test_cfg_boolean_parser_never_skips_production_or_nested_not(self) -> None:
        self.assertTrue(check_invariants._is_test_cfg("test"))
        self.assertTrue(check_invariants._is_test_cfg('all(test, target_os = "linux")'))
        self.assertTrue(check_invariants._is_test_cfg('any(test, feature = "test-support")'))
        self.assertFalse(check_invariants._is_test_cfg('any(target_os = "linux", test)'))
        self.assertFalse(
            check_invariants._is_test_cfg('any(target_os = "linux", test, feature = "test-support")')
        )
        self.assertFalse(check_invariants._is_test_cfg("not(test)"))
        self.assertFalse(
            check_invariants._is_test_cfg('not(all(not(target_os = "windows"), test))')
        )

    def test_flags_production_test_support_feature_and_headless_crate_boundaries(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/diff-model/src").mkdir(parents=True)
            (repo / "crates/diff-model/src/lib.rs").write_text(
                "#![forbid(unsafe_code)]\n#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n",
                encoding="utf-8",
            )
            (repo / "crates/diff-model/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-diff-model"\n[dependencies]\ngitturtle-theme = { path = "../theme" }\n',
                encoding="utf-8",
            )
            (repo / "crates/app/Cargo.toml").write_text(
                '[package]\nname = "gitturtle"\n[dependencies]\n'
                'gitturtle-github = { path = "../github", features = ["test-support"] }\n',
                encoding="utf-8",
            )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertIn("crate-boundary", rules)
            self.assertIn("test-support-isolation", rules)

    def test_flags_helper_gpui_and_app_unconfined_model3d(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/helper/src").mkdir(parents=True)
            (repo / "crates/helper/src/lib.rs").write_text(
                "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n",
                encoding="utf-8",
            )
            (repo / "crates/helper/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-helper"\n[dependencies]\ngpui-kit = "0.10"\ngitturtle = { path = "../app" }\n',
                encoding="utf-8",
            )
            (repo / "crates/app/src/bad_model.rs").write_text(
                "pub fn bad(b: &[u8]) { let _ = model3d::decode_geometry(b, \"a.obj\", &|| Ok(())); }\n",
                encoding="utf-8",
            )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertEqual(rules.count("crate-boundary"), 2)
            self.assertIn("model3d-confinement", rules)

    def test_enforces_ui_and_diff_ui_layering_and_safety(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/ui/src").mkdir(parents=True)
            (repo / "crates/ui/src/lib.rs").write_text("pub fn ui() {}\n", encoding="utf-8")
            (repo / "crates/ui/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-ui"\n[dependencies]\ngitturtle-diff-ui = { path = "../diff-ui" }\n',
                encoding="utf-8",
            )
            (repo / "crates/diff-ui/src").mkdir(parents=True)
            (repo / "crates/diff-ui/src/lib.rs").write_text(
                "#![forbid(unsafe_code)]\n#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
                'fn render(&mut self) { let _ = std::fs::write("x", b"y"); }\n',
                encoding="utf-8",
            )
            (repo / "crates/diff-ui/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-diff-ui"\n[dependencies]\ngitturtle = { path = "../app" }\n',
                encoding="utf-8",
            )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertEqual(rules.count("crate-safety"), 2)
            self.assertEqual(rules.count("crate-boundary"), 2)
            self.assertIn("ui-render-nonblocking", rules)

    def test_enforces_cold_ui_crate_layering_and_safety(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/github-ui/src").mkdir(parents=True)
            (repo / "crates/github-ui/src/lib.rs").write_text("pub fn gh() {}\n", encoding="utf-8")
            (repo / "crates/github-ui/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-github-ui"\n[dependencies]\ngitturtle-settings-ui = { path = "../settings-ui" }\n',
                encoding="utf-8",
            )
            (repo / "crates/settings-ui/src").mkdir(parents=True)
            (repo / "crates/settings-ui/src/lib.rs").write_text(
                "#![forbid(unsafe_code)]\n#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
                'fn render(&mut self) { let _ = std::fs::write("x", b"y"); }\n',
                encoding="utf-8",
            )
            (repo / "crates/settings-ui/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-settings-ui"\n[dependencies]\ngitturtle = { path = "../app" }\n',
                encoding="utf-8",
            )
            (repo / "crates/updater-ui/src").mkdir(parents=True)
            (repo / "crates/updater-ui/src/lib.rs").write_text("pub fn up() {}\n", encoding="utf-8")
            (repo / "crates/updater-ui/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-updater-ui"\n[dependencies]\ngitturtle-diff-ui = { path = "../diff-ui" }\n',
                encoding="utf-8",
            )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertEqual(rules.count("crate-safety"), 4)
            self.assertEqual(rules.count("crate-boundary"), 3)
            self.assertIn("ui-render-nonblocking", rules)

    def test_enforces_wave3b_wave4_cold_ui_crate_layering_and_safety(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            for rel, dep in (
                ("crates/preview-ui", "gitturtle-worker"),
                ("crates/recovery-ui", "gitturtle-projects-ui"),
                ("crates/projects-ui", "gitturtle-history-ui"),
                ("crates/history-ui", "gitturtle-recovery-ui"),
                ("crates/worker", "gitturtle"),
            ):
                (repo / f"{rel}/src").mkdir(parents=True)
                (repo / f"{rel}/src/lib.rs").write_text("pub fn f() {}\n", encoding="utf-8")
                (repo / f"{rel}/Cargo.toml").write_text(
                    f'[package]\nname = "gitturtle-{rel.split("/")[-1]}"\n[dependencies]\n{dep} = {{ path = "../x" }}\n',
                    encoding="utf-8",
                )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertEqual(rules.count("crate-safety"), 10)
            self.assertEqual(rules.count("crate-boundary"), 5)

    def test_flags_unconfined_model3d_decoder_in_extracted_ui_crates(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/preview-ui/src").mkdir(parents=True)
            (repo / "crates/preview-ui/src/lib.rs").write_text(
                "#![deny(unsafe_code)]\n#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
                "pub fn bad() { let _ = model3d::decode_geometry(&[]); }\n",
                encoding="utf-8",
            )
            (repo / "crates/preview-ui/Cargo.toml").write_text(
                '[package]\nname = "gitturtle-preview-ui"\n',
                encoding="utf-8",
            )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertIn("model3d-confinement", rules)

    def test_flags_gpui_retries_unguarded_macos_copy_and_partial_cmp_unwrap(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/app/src/ui.rs").write_text(
                'pub fn bad_copy() -> &\'static str { "Drafts stay on this Mac" }\n'
                'pub fn good_copy() -> &\'static str { if cfg!(target_os = "macos") { "Show in Finder" } else { "Show in files" } }\n'
                'pub fn bad_cmp(a: f32, b: f32) -> std::cmp::Ordering { a.partial_cmp(&b).unwrap() }\n'
                "#[gpui::test(retries = 3)]\n"
                "fn flaky() {}\n",
                encoding="utf-8",
            )
            violations = check_invariants.check_repo(repo)
            rules = [v.rule for v in violations]
            self.assertEqual(rules.count("platform-copy-guard"), 1, violations)
            self.assertEqual(rules.count("no-partial-cmp-unwrap"), 1, violations)
            self.assertEqual(rules.count("no-gpui-test-retries"), 1, violations)

    def test_flags_unpinned_github_actions_and_non_stdlib_scripts(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / ".github/workflows").mkdir(parents=True)
            (repo / ".github/workflows/ci.yml").write_text(
                "jobs:\n  b:\n    steps:\n"
                "      - uses: actions/checkout@v4\n"
                "      - uses: actions/cache@0123456789abcdef0123456789abcdef01234567\n"
                "      - uses: ./local-action\n",
                encoding="utf-8",
            )
            (repo / "scripts/dev").mkdir(parents=True)
            (repo / "scripts/dev/bad_tool.py").write_text("import requests\n", encoding="utf-8")
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertEqual(rules.count("github-actions-sha-pinning"), 1)
            self.assertEqual(rules.count("scripts-stdlib-only"), 1)

    def test_flags_manifest_inheritance_profile_preview_unsafe_and_updater_error(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["crates/git-core"]\n'
                '[profile.dev.package."*"]\ndebug = true\n'
                '[profile.dev.package.gitturtle]\nopt-level = 0\n'
                '[profile.release]\npanic = "abort"\n',
                encoding="utf-8",
            )
            (repo / "crates/preview/src/pdf_helper.rs").write_text("pub fn serve() {}\n", encoding="utf-8")
            (repo / "crates/preview/src/extra.rs").write_text("pub fn bad() { unsafe {} }\n", encoding="utf-8")
            (repo / "crates/updater/src").mkdir(parents=True)
            (repo / "crates/updater/src/lib.rs").write_text(
                "#![forbid(unsafe_code)]\n#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n",
                encoding="utf-8",
            )
            (repo / "crates/updater/src/error.rs").write_text(
                "#[derive(Clone, Debug)]\npub enum UpdaterError { Bad(String) }\n",
                encoding="utf-8",
            )
            (repo / "crates/updater/src/other.rs").write_text(
                'pub fn sneak() { let _ = std::process::Command::new("curl"); }\n',
                encoding="utf-8",
            )
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertGreaterEqual(rules.count("workspace-manifest-inheritance"), 5)
            self.assertEqual(rules.count("cargo-profile-invariants"), 3)
            self.assertEqual(rules.count("preview-unsafe-boundary"), 2)
            self.assertEqual(rules.count("updater-error-sanitized"), 2)

    def test_flags_passive_flag_drop_unredacted_diagnostic_prefs_deny_unknown_and_bloated_agents(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/git-core/src/lib.rs").write_text(
                "#![forbid(unsafe_code)]\n#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
                'fn git_command() { let _ = std::process::Command::new("git"); }\n'
                "fn reported(b: &[u8]) -> String { String::from_utf8_lossy(b).into_owned() }\n",
                encoding="utf-8",
            )
            (repo / "crates/prefs/src").mkdir(parents=True)
            (repo / "crates/prefs/src/lib.rs").write_text(
                '#![cfg_attr(not(any(test, feature = "test-support")), forbid(unsafe_code))]\n'
                "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n",
                encoding="utf-8",
            )
            (repo / "crates/prefs/src/preferences.rs").write_text(
                "#[serde(deny_unknown_fields)]\nstruct StoredCustomTheme;\n#[serde(deny_unknown_fields)]\nstruct StoredPinnedBranches;\n",
                encoding="utf-8",
            )
            (repo / "AGENTS.md").write_text("# Root\nsee foo::tests::bar\n" + "x" * 2100, encoding="utf-8")
            rules = [v.rule for v in check_invariants.check_repo(repo)]
            self.assertEqual(rules.count("git-passive-command-policy"), 1)
            self.assertEqual(rules.count("git-diagnostic-redaction"), 1)
            self.assertEqual(rules.count("prefs-forward-compat"), 1)
            self.assertEqual(rules.count("agents-md-concise"), 2)

    def test_cfg_item_spans_and_edge_cases_never_bypass_or_false_positive(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            # 1. #[cfg(test)] on struct field must NOT swallow subsequent production code.
            (repo / "crates/preview/src/field_cfg.rs").write_text(
                "struct S {\n"
                "    #[cfg(test)]\n"
                "    alive: usize,\n"
                "}\n"
                'fn bad() { let _ = std::fs::read("secret"); }\n',
                encoding="utf-8",
            )
            # 2. Nested if cfg!(all(...)), if cfg!(not(macos)) else-branch, match-arm & array-elem cfg boundaries.
            (repo / "crates/app/src/copy_edges.rs").write_text(
                'fn ok1() -> &str { if cfg!(all(target_os = "macos", not(test))) { "Cmd+K" } else { "Ctrl+K" } }\n'
                'fn ok2() -> &str { if cfg!(not(target_os = "macos")) { "Ctrl+K" } else { "Cmd+K" } }\n'
                "fn bad_match(x: Option<u8>) -> &'static str {\n"
                "    match x {\n"
                '        #[cfg(target_os = "macos")]\n'
                '        Some(_) => "Cmd+K",\n'
                '        None => "Keychain",\n'
                "    }\n"
                "}\n"
                'fn bad_arr() -> Vec<&\'static str> { vec![#[cfg(target_os = "macos")] "Cmd+K", "Finder"] }\n'
                'fn bad_after() -> &\'static str { "Reveal in Finder" }\n'
                'fn bad_cmp(a: f64, b: f64) { let _ = a.partial_cmp(&(b + 1.0)).unwrap(); let _ = a.partial_cmp(&b).expect("nan"); }\n'
                "#[::gpui::test(retries = 2)]\n"
                "fn flaky_qualified() {}\n",
                encoding="utf-8",
            )
            # 3. Missing [profile.dev.package.*] when crates/app is a member & unregistered workspace crate.
            (repo / "Cargo.toml").write_text(
                '[workspace]\nmembers = ["crates/app", "crates/unregistered"]\n'
                "[profile.release]\nopt-level = 3\n",
                encoding="utf-8",
            )
            (repo / "crates/app/Cargo.toml").write_text(
                '[package]\nname = "gitturtle"\nversion.workspace = true\nedition.workspace = true\n'
                'rust-version.workspace = true\nlicense.workspace = true\n[lints]\nworkspace = true\n',
                encoding="utf-8",
            )
            # 4. git_command wrong env value / env_remove, renamed builder, and work.rs passive_user_config_command.
            (repo / "crates/git-core/src/lib.rs").write_text(
                "#![forbid(unsafe_code)]\n#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
                'fn git_command<P>(_: P) { Command::new("git").env("GIT_NO_LAZY_FETCH", "0").env_remove("GIT_OPTIONAL_LOCKS"); }\n'
                "fn reported_redacted() {}\n",
                encoding="utf-8",
            )
            (repo / "crates/git-core/src/work.rs").write_text(
                'pub(crate) fn passive_user_config_command() { Command::new("git"); }\n',
                encoding="utf-8",
            )
            # 5. deny_unknown_fields in sibling prefs store & string-literal immunity in preferences.rs.
            (repo / "crates/prefs/src").mkdir(parents=True)
            (repo / "crates/prefs/src/lib.rs").write_text(
                '#![cfg_attr(not(any(test, feature = "test-support")), forbid(unsafe_code))]\n'
                "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n",
                encoding="utf-8",
            )
            (repo / "crates/prefs/src/preferences.rs").write_text(
                '#[serde(deny_unknown_fields)]\nstruct StoredCustomTheme;\n'
                'const DOC: &str = "#[serde(deny_unknown_fields)]";\n',
                encoding="utf-8",
            )
            (repo / "crates/prefs/src/profiles.rs").write_text(
                "#[serde(deny_unknown_fields)]\nstruct StoredProfiles;\n",
                encoding="utf-8",
            )
            # 6. Transitive test submodule under non-mod.rs test file must not false-positive.
            (repo / "crates/app/src/main.rs").write_text(
                "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\nmod feat;\n",
                encoding="utf-8",
            )
            (repo / "crates/app/src/feat.rs").write_text("#[cfg(test)]\nmod tests;\n", encoding="utf-8")
            (repo / "crates/app/src/feat/tests.rs").parent.mkdir(parents=True)
            (repo / "crates/app/src/feat/tests.rs").write_text("mod helpers;\n", encoding="utf-8")
            (repo / "crates/app/src/feat/tests/helpers.rs").parent.mkdir(parents=True)
            (repo / "crates/app/src/feat/tests/helpers.rs").write_text('fn h() { let _ = "Finder"; }\n', encoding="utf-8")
            # 7. Orphaned generated adapter file when .agents/roles/ is absent.
            (repo / ".claude/agents").mkdir(parents=True)
            (repo / ".claude/agents/rogue.md").write_text("stale\n", encoding="utf-8")

            violations = check_invariants.check_repo(repo)
            rules = [v.rule for v in violations]
            self.assertEqual(rules.count("preview-purity"), 1, violations)
            self.assertEqual(rules.count("platform-copy-guard"), 3, violations)
            self.assertEqual(rules.count("no-partial-cmp-unwrap"), 2, violations)
            self.assertEqual(rules.count("no-gpui-test-retries"), 1, violations)
            self.assertEqual(rules.count("cargo-profile-invariants"), 2, violations)
            self.assertEqual(rules.count("workspace-manifest-inheritance"), 1, violations)
            self.assertEqual(rules.count("git-passive-command-policy"), 2, violations)
            self.assertEqual(rules.count("git-diagnostic-redaction"), 1, violations)
            self.assertEqual(rules.count("prefs-forward-compat"), 1, violations)
            self.assertEqual(rules.count("adapter-sync"), 1, violations)

    def test_cfg_whitespace_before_paren_still_excludes_test_support_only(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/preview/src/spaced_cfg.rs").write_text(
                '#[cfg (feature = "test-support")]\n'
                'pub fn fixture() { let _ = std::fs::read("fixture"); }\n'
                'pub fn prod() { let _ = std::fs::read("prod"); }\n',
                encoding="utf-8",
            )
            violations = check_invariants.check_repo(repo)
            self.assertEqual([(v.rule, v.line) for v in violations], [("preview-purity", 3)], violations)

    def test_comment_interleaved_cfg_mod_discovery_partial_cmp_and_mixed_case_adapters(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            (repo / "crates/preview/src/lib.rs").write_text(
                "#![cfg_attr(not(test), deny(clippy::unwrap_used))]\n"
                "/*\n"
                "#[cfg(test)]\n"
                "mod evil;\n"
                "*/\n"
                "#[cfg(all(\n"
                "    test,\n"
                '    target_os = "macos"\n'
                "))] // macos tests\n"
                "mod macos_tests;\n"
                "#[cfg(test)]\n"
                "/* only for unit tests */\n"
                "mod unit_tests;\n"
                "#[cfg /* note */ (\n"
                "    all(\n"
                '        /* inside */ feature = "test-support",\n'
                '        target_os = "macos",\n'
                "    )\n"
                ")]\n"
                'pub fn fixture() { let _ = std::fs::read("fixture"); }\n',
                encoding="utf-8",
            )
            (repo / "crates/preview/src/evil.rs").write_text(
                'pub fn leak() { let _ = std::fs::read("secret"); }\n',
                encoding="utf-8",
            )
            (repo / "crates/preview/src/macos_tests.rs").write_text(
                'pub fn helper() { let _ = std::fs::read("ok"); }\n',
                encoding="utf-8",
            )
            (repo / "crates/preview/src/unit_tests.rs").write_text(
                'pub fn helper() { let _ = std::fs::read("ok"); }\n',
                encoding="utf-8",
            )
            (repo / "crates/app/src/spaced_cmp.rs").write_text(
                "fn cmp(a: f64, b: f64) {\n"
                "    let _ = a.partial_cmp(&b)\n"
                "        . unwrap();\n"
                '    let _ = a.partial_cmp(&b) . expect("nan");\n'
                "}\n",
                encoding="utf-8",
            )
            (repo / ".Claude/agents").mkdir(parents=True)
            (repo / ".Claude/agents/rogue.md").write_text("stale\n", encoding="utf-8")

            violations = check_invariants.check_repo(repo)
            preview_hits = [(v.path, v.line) for v in violations if v.rule == "preview-purity"]
            self.assertEqual(preview_hits, [("crates/preview/src/evil.rs", 1)], violations)
            cmp_hits = [(v.path, v.line) for v in violations if v.rule == "no-partial-cmp-unwrap"]
            self.assertEqual(
                cmp_hits,
                [("crates/app/src/spaced_cmp.rs", 2), ("crates/app/src/spaced_cmp.rs", 4)],
                violations,
            )
            adapter_hits = [v for v in violations if v.rule == "adapter-sync"]
            self.assertTrue(
                any(v.path == ".Claude" and "runtime config path must be lowercase: .Claude" in v.message for v in adapter_hits),
                violations,
            )

    def test_gpui_test_scale_before_resize_loop_invariant(self) -> None:
        with tempfile.TemporaryDirectory() as tmp:
            repo = Path(tmp)
            _make_clean_repo(repo)
            target = repo / "crates/ui/src/scale_order_tests.rs"
            target.parent.mkdir(parents=True, exist_ok=True)
            target.write_text(
                "#[cfg(test)]\n"
                "mod tests {\n"
                "    fn bad_inline() {\n"
                "        for scale in [1.0, 1.5] {\n"
                "            cx.update(|window, _| window.set_scale_factor(scale));\n"
                "            for width in [480., 220.] {\n"
                "                if width > 0. {\n"
                "                    cx.simulate_resize(size(px(width), px(120.)));\n"
                "                }\n"
                "            }\n"
                "        }\n"
                "    }\n"
                "    fn bad_block_closure() {\n"
                "        cx.update(|window, cx| {\n"
                "            window.set_scale_factor(1.25);\n"
                "            appearance::apply_text_sizes(18, 12, window, cx);\n"
                "        });\n"
                "        for width in [300., 600.] {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "        }\n"
                "    }\n"
                "    fn bad_direct_and_intervening_let_and_loops() {\n"
                "        cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        cx.simulate_resize(size(px(400.), px(200.)));\n"
                "        cx.update(|w, _| w.set_scale_factor(1.25));\n"
                "        let widths = [480., 220.];\n"
                "        'widths: for width in widths {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "        }\n"
                "        cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        let mut width = 300.;\n"
                "        while width <= 600. {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "            width += 50.;\n"
                "        }\n"
                "        cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        for width in { let a = 320.; [a, 640.] } {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "        }\n"
                "        cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        loop {\n"
                "            cx.simulate_resize(size(px(320.), px(120.)));\n"
                "            break;\n"
                "        }\n"
                "        for width in [400., 800.] {\n"
                "            cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "        }\n"
                "    }\n"
                "    fn good_block_scoping_and_resets() {\n"
                "        // Correct loop followed by an unrelated loop must NOT trigger.\n"
                "        for width in [300., 600.] {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "            cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        }\n"
                "        for other in [800., 1000.] {\n"
                "            cx.simulate_resize(size(px(other), px(200.)));\n"
                "        }\n"
                "        // Deferred closures (with or without args) must NOT leak into following loops.\n"
                "        let apply = |cx: &mut VisualTestContext| {\n"
                "            cx.simulate_resize(size(px(400.), px(200.)));\n"
                "            cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        };\n"
                "        let zero_arg = || {\n"
                "            cx.simulate_resize(size(px(400.), px(200.)));\n"
                "            cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        };\n"
                "        let cases = [\n"
                "            Box::new(|cx| cx.update(|w, _| w.set_scale_factor(1.5))),\n"
                "            Box::new(|cx| cx.simulate_resize(size(px(500.), px(400.)))),\n"
                "        ];\n"
                "        if check_one {\n"
                "            cx.simulate_resize(size(px(300.), px(120.)));\n"
                "            cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        }\n"
                "        for width in [480., 220.] {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "        }\n"
                "        // Scale consumed by draw/assert before a later default-scale resize.\n"
                "        cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        draw(cx);\n"
                "        cx.simulate_resize(size(px(1200.), px(800.)));\n"
                "        // Explicit reset to 2.0 before resize.\n"
                "        cx.update(|w, _| w.set_scale_factor(2.));\n"
                "        cx.simulate_resize(size(px(1200.), px(800.)));\n"
                "    }\n"
                "    fn good_reapplies_inside_loop() {\n"
                "        cx.update(|window, _| window.set_scale_factor(1.5));\n"
                "        for width in [480., 220.] {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "            cx.update(|window, _| window.set_scale_factor(1.5));\n"
                "        }\n"
                "    }\n"
                "    fn good_uses_helper_and_comment() {\n"
                "        // cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "        for width in [480., 220.] {\n"
                "            cx.simulate_resize(size(px(width), px(120.)));\n"
                "        }\n"
                "        cx.update(|window, _| window.set_scale_factor(1.5));\n"
                "        for width in [480., 220.] {\n"
                "            resize_at_scale(cx, size(px(width), px(120.)), 1.5);\n"
                "        }\n"
                "    }\n"
                "}\n",
                encoding="utf-8",
            )
            int_test = repo / "crates/app/tests/scale_integration.rs"
            int_test.parent.mkdir(parents=True, exist_ok=True)
            int_test.write_text(
                "fn t() {\n"
                "    cx.update(|w, _| w.set_scale_factor(1.5));\n"
                "    for w in [400., 600.] { cx.simulate_resize(size(px(w), px(200.))); }\n"
                "}\n",
                encoding="utf-8",
            )
            violations = check_invariants.check_repo(repo)
            scale_hits = [(v.path, v.line) for v in violations if v.rule == "gpui-test-scale-order"]
            self.assertEqual(
                scale_hits,
                [
                    ("crates/ui/src/scale_order_tests.rs", 5),
                    ("crates/ui/src/scale_order_tests.rs", 15),
                    ("crates/ui/src/scale_order_tests.rs", 23),
                    ("crates/ui/src/scale_order_tests.rs", 25),
                    ("crates/ui/src/scale_order_tests.rs", 30),
                    ("crates/ui/src/scale_order_tests.rs", 36),
                    ("crates/ui/src/scale_order_tests.rs", 40),
                    ("crates/ui/src/scale_order_tests.rs", 46),
                    ("crates/app/tests/scale_integration.rs", 2),
                ],
                violations,
            )


if __name__ == "__main__":
    unittest.main()
