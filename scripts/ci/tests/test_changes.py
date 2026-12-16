from __future__ import annotations

import copy
import importlib.util
import json
import os
from pathlib import Path
import re
import subprocess
import sys
import tempfile
import unittest
from unittest.mock import patch

SCRIPT = Path(__file__).resolve().parents[1] / "changes.py"
QUALITY = Path(__file__).resolve().parents[3] / ".github/workflows/quality.yml"
SPEC = importlib.util.spec_from_file_location("ci_changes", SCRIPT)
changes = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(changes)


def privacy(status="scanned", result="success"):
    return {"image-privacy": {"result": result, "outputs": {"status": status}}}


def workflow_jobs():
    """Quality's top-level job blocks by id, read as text (no YAML dependency)."""
    body = QUALITY.read_text(encoding="utf-8").split("\njobs:\n", 1)[1]
    parts = re.split(r"^  ([a-z][a-z0-9-]*):\n", body, flags=re.M)
    return dict(zip(parts[1::2], parts[2::2]))


LINUX_LABELS = ("linux-x86_64", "linux-aarch64")
UPLOADED = "uploaded by its release leg; downloaded and verified by the later job"
HELD = "held by its release leg; nothing uploaded and nothing verified"


def packaged(eligible="true", transfer="verified", labels=LINUX_LABELS):
    """The release job's and the later job's entries as a run leaves them, literally: for an upload each
    Linux leg hands on its answer, its artifact's ID and its provenance digest, and the later job its word."""
    release = {f"{label}-eligible": eligible for label in labels}
    if eligible == "true":
        release.update({f"{label}-artifact-id": "14598682882" for label in labels})
        release.update({f"{label}-provenance-sha256": "5e" * 32 for label in labels})
    return {"rust-release-linux": {"result": "success", "outputs": release},
            "package-transfer": {"result": "success", "outputs": {f"{label}-transfer": transfer for label in labels}}}


def needs_for(plan):
    privacy_entry = (
        privacy()
        if plan["has_images"]
        else {"image-privacy": {"result": "skipped", "outputs": {}}}
    )
    seed = changes.is_cache_seed(plan)
    needs = {
        "changes": {"result": "success", "outputs": {
            "plan": json.dumps(plan),
            "has-images": str(plan["has_images"]).lower(),
            "seed-only": str(seed).lower(),
            "image-privacy-matrix": json.dumps(changes.image_privacy_matrix(plan), separators=(",", ":")),
            **{lane: str(plan[lane]).lower() for lane in changes.LANES}}},
        "ci-tests": {"result": "success", "outputs": {}},
        **{job: {"result": "success" if plan[lane] else "skipped", "outputs": {}}
           for job, lane in changes.JOBS.items()},
        **privacy_entry,
    }
    return {**needs, **packaged()} if plan["product"] else needs


def expected_lines(results, privacy_line="image-privacy: added or changed images template-scanned; no match"):
    """What the gate prints for literal job results: ci-tests, a line a job in the given order, then a line for each
    Linux package when the release job ran, then the image privacy job's."""
    lines = ["ci-tests: success"] + [
        f"{job}: {'success' if result == 'success' else 'not needed by classification'}"
        for job, result in results.items()
    ]
    if results["rust-release-linux"] == "success":
        lines += [f"package-transfer: {label} {UPLOADED}" for label in LINUX_LABELS]
    return [*lines, privacy_line]


class ClassificationTests(unittest.TestCase):
    def test_representative_input_fixtures(self):
        cases = json.loads((Path(__file__).parent / "fixtures/change-routing.json").read_text())
        for case in cases:
            with self.subTest(case=case["name"]):
                plan = changes.classify_paths([path.encode() for path in case["paths"]])
                self.assertEqual({lane for lane in changes.LANES if plan[lane]}, set(case["required"]))
                changes.validate_plan(plan)

    def test_the_package_installation_helper_selects_the_full_plan_for_its_own_reason(self):
        # Only the Rust jobs' setup, the Image privacy job and the package transfer job run
        # it, so the tooling lane alone would let a change of it reach main unexercised.
        plan = changes.classify_paths([b"scripts/ci/apt_install.py"])
        self.assertEqual(plan, changes.full_plan("package-installation-helper", has_images=False, image_count=0))
        changes.validate_plan(plan)
        self.assertNotEqual(plan["reason"], changes.classify_paths([b"scripts/ci/tools.py"])["reason"])
        for paths in ([b"docs/ci.md", b"scripts/ci/apt_install.py"], [b"scripts/ci/executed_tests.py", b"scripts/ci/apt_install.py"]):
            with self.subTest(paths=paths):
                self.assertEqual(changes.classify_paths(paths), plan)
        # Its tests and a similar name are ordinary CI helpers.
        for path in (b"scripts/ci/tests/test_apt_install.py", b"scripts/ci/apt_install_old.py", b"scripts/ci/apt_install.py.orig"):
            with self.subTest(path=path):
                self.assertEqual({lane for lane in changes.LANES if changes.classify_paths([path])[lane]}, {"tooling"})

    def test_the_collector_selects_the_full_plan_for_its_own_reason(self):
        # Every Rust job runs its commands under it, so the tooling lane alone
        # would let a change of it reach main without one of them having run.
        plan = changes.classify_paths([b"scripts/ci/metrics.py"])
        self.assertEqual(plan, changes.full_plan("ci-collector", has_images=False, image_count=0))
        changes.validate_plan(plan)
        for other in (b"scripts/ci/packages.py", b"scripts/ci/tools.py", b"scripts/ci/apt_install.py"):
            self.assertNotEqual(plan["reason"], changes.classify_paths([other])["reason"])
        for paths in ([b"docs/ci.md", b"scripts/ci/metrics.py"], [b"scripts/ci/metrics.py", b"scripts/ci/tests/test_metrics.py"],
                      [b"scripts/ci/executed_tests.py", b"scripts/ci/metrics.py", b"website/check.py"]):
            with self.subTest(paths=paths):
                self.assertEqual(changes.classify_paths(paths), plan)
        # Its tests and a similar name are ordinary CI helpers.
        for path in (b"scripts/ci/tests/test_metrics.py", b"scripts/ci/metrics_old.py", b"scripts/ci/metrics.py.orig",
                     b"scripts/ci/tests/metrics.py"):
            with self.subTest(path=path):
                self.assertEqual({lane for lane in changes.LANES if changes.classify_paths([path])[lane]}, {"tooling"})

    def test_path_boundaries_do_not_match_similar_prefixes(self):
        for path in [b"website-old/public.js", b"docs-old/README.md", b"scripts/ci-other/tool.py",
                     b"scripts/native_qa-old/qa.py", b"scripts/dev-old/worktree.py", b".claude-old/settings.json",
                     b".agents-old/hooks.json", b".githooks-old/pre-commit", b".claudeignore",
                     b"crates/app/CLAUDE.md.orig", b"NOTCLAUDE.md", b"NOTGEMINI.md"]:
            with self.subTest(path=path):
                self.assertTrue(changes.classify_paths([path])["product"])

    def test_untrusted_or_ambiguous_names_select_full_coverage(self):
        for path in [b"docs/a\nproduct=false.md", b"docs/\xff.md", b"/docs/a.md", b"docs/../a.md",
                     b"docs//a.md", b"docs/./a.md", b"docs\\a.md", b"docs/a\x1b.md"]:
            with self.subTest(path=path):
                self.assertTrue(all(changes.classify_paths([path])[lane] for lane in changes.LANES))

    def test_nul_parser_retains_literal_shell_syntax_and_spaces(self):
        raw = b"docs/$(touch nope) `command` notes.md\0website/public/a b.js\0"
        paths = changes.parse_paths(raw)
        self.assertEqual(len(paths), 2)
        self.assertEqual(changes.classify_paths(paths)["product"], False)
        self.assertEqual(changes.classify_paths(paths)["website"], True)

    def test_parser_refuses_incomplete_or_oversized_comparison(self):
        for raw in [b"docs/a.md", b"docs/a.md\0\0", b"a" * (changes.MAX_INPUT_BYTES + 1),
                    b"docs/a.md\0" * (changes.MAX_PATHS + 1)]:
            with self.subTest(size=len(raw)):
                with self.assertRaises(changes.PolicyError):
                    changes.parse_paths(raw)

    def test_comparison_failure_requires_full_validation(self):
        with patch.object(changes, "git_read", side_effect=changes.PolicyError("unavailable")):
            plan = changes.classify_checkout(Path("."), "pull_request", {}, "a" * 40)
        self.assertTrue(all(plan[lane] for lane in changes.LANES))

    def test_manual_dispatch_always_requests_full_validation(self):
        plan = changes.classify_checkout(Path("."), "workflow_dispatch", {}, "")
        self.assertTrue(all(plan[lane] for lane in changes.LANES))
        self.assertIsNone(plan["image_count"])

    def test_image_privacy_shards_and_matrix_scale_with_image_count_and_fail_closed(self):
        expected = [
            (0, 1), (1, 1), (8, 1),
            (9, 2), (16, 2),
            (17, 3), (24, 3),
            (56, 7), (57, 8), (64, 8), (735, 8),
            (None, 8),
        ]
        for count, shards in expected:
            with self.subTest(image_count=count):
                self.assertEqual(changes.image_privacy_shards(count), shards)
                matrix = changes.image_privacy_matrix({"image_count": count})
                self.assertEqual(matrix, {"include": [{"shard": i, "shards": shards} for i in range(1, shards + 1)]})
        for invalid in (-1, True, False, "1", 1.5):
            with self.subTest(invalid=invalid), self.assertRaises(changes.PolicyError):
                changes.image_privacy_shards(invalid)
        # Classified plans record the exact image count; fallbacks leave it None (8 shards).
        for count, shards in ((0, 1), (1, 1), (8, 1), (9, 2), (17, 3), (57, 8)):
            paths = [b"docs/notes.md"] if count == 0 else [f"docs/img-{i}.png".encode() for i in range(count)]
            plan = changes.classify_paths(paths)
            self.assertEqual(plan["image_count"], count)
            self.assertEqual(plan["has_images"], count > 0)
            self.assertEqual(len(changes.image_privacy_matrix(plan)["include"]), shards)
            changes.validate_plan(plan)
        fallback = changes.full_plan("comparison-unavailable-or-inconsistent")
        self.assertIsNone(fallback["image_count"])
        self.assertEqual(len(changes.image_privacy_matrix(fallback)["include"]), 8)


class GateTests(unittest.TestCase):
    def test_independent_phase_results(self):
        # Literal job names here model the workflow's needs payload independently
        # of JOBS, so dropping an expected phase cannot silently update the test.
        cases = json.loads((Path(__file__).parent / "fixtures/phase-results.json").read_text())
        for case in cases:
            with self.subTest(case=case["name"]):
                plan = changes.classify_paths([case["path"].encode()])
                # A job that ran carries what a real run's does, so a refusal here is its result's alone.
                ran = packaged()
                needs = {"changes": needs_for(plan)["changes"], "ci-tests": {"result": "success", "outputs": {}}, **privacy(),
                         **{job: ran[job] if result == "success" and job in ran else {"result": result, "outputs": {}}
                            for job, result in case["results"].items()}}
                if case["accept"]:
                    self.assertEqual(changes.gate(needs), expected_lines(case["results"]))
                else:
                    with self.assertRaises(changes.PolicyError):
                        changes.gate(needs)
        # The fixture names the later job in every case that names the Linux release job, and fails it each way.
        self.assertEqual([case["name"] for case in cases if "rust-release-linux" in case["results"]
                          and "package-transfer" not in case["results"]], ["missing package transfer result cannot pass"])
        self.assertEqual(sorted(case["results"]["package-transfer"] for case in cases
                                if case["name"].startswith("package-transfer ")), ["cancelled", "failure", "skipped"])

    def test_required_lanes_pass_and_justified_skips_pass(self):
        jobs = ["rust-format", "rust-build-macos", "rust-test-macos", "rust-build-ubuntu", "rust-test-ubuntu",
                "rust-build-arch", "rust-test-arch", "rust-clippy", "rust-release-linux", "rust-release-macos",
                "package-transfer", "agent-tooling", "website"]
        lanes = {"product": jobs[:11], "tooling": jobs[11:12], "website": jobs[12:]}
        for paths, required in [([b"docs/user-guide.md"], set()), ([b"website/check.py"], {"website"}),
                                ([b"scripts/ci/executed_tests.py"], {"tooling"}),
                                ([b"scripts/ci/metrics.py"], {"product", "tooling", "website"}),
                                ([b"crates/app/src/main.rs"], {"product"})]:
            with self.subTest(paths=paths):
                results = {job: "success" if lane in required else "skipped" for job in jobs
                           for lane, members in lanes.items() if job in members}
                # Seventeen lines when the product lane ran (ci-tests + 13 jobs + 2 packages + privacy); fifteen otherwise.
                lines = changes.gate(needs_for(changes.classify_paths(paths)))
                self.assertEqual(lines, expected_lines(results, privacy_line=changes.PRIVACY_RESULTS["no-images"]))
                self.assertEqual(len(lines), 17 if "product" in required else 15)

    def test_required_failure_cancellation_and_skip_each_fail(self):
        baseline = needs_for(changes.full_plan("full"))
        for job in ["changes", "ci-tests", "image-privacy", *changes.JOBS]:
            for result in ["failure", "cancelled", "skipped", "timed_out", None]:
                with self.subTest(job=job, result=result):
                    needs = copy.deepcopy(baseline)
                    needs[job]["result"] = result
                    with self.assertRaises(changes.PolicyError):
                        changes.gate(needs)

    def test_unneeded_failure_is_not_silently_ignored(self):
        baseline = needs_for(changes.classify_paths([b"README.md"]))
        for job in ["rust-build-macos", "rust-test-macos", "rust-build-ubuntu", "rust-test-ubuntu",
                    "rust-build-arch", "rust-test-arch", "rust-clippy", "rust-release-linux",
                    "rust-release-macos", "package-transfer"]:
            for result in ["failure", "cancelled"]:
                with self.subTest(job=job, result=result):
                    needs = copy.deepcopy(baseline)
                    needs[job]["result"] = result
                    with self.assertRaises(changes.PolicyError):
                        changes.gate(needs)

    def test_workflow_gate_waits_for_every_required_job_and_each_job_follows_its_lane(self):
        # The gate refuses a needs payload with a missing or unknown job, so the
        # workflow's list and JOBS must agree or every Quality run fails.
        jobs = workflow_jobs()
        needs = re.search(r"^    needs: \[(.*)\]$", jobs["quality"], re.M)
        self.assertIsNotNone(needs)
        self.assertEqual({name.strip() for name in needs.group(1).split(",")},
                         {"changes", changes.CI_TESTS_JOB, changes.PRIVACY_JOB, *changes.JOBS})
        self.assertIn("\n    if: needs.changes.outputs.seed-only != 'true'\n", "\n" + jobs[changes.CI_TESTS_JOB])
        self.assertIn("      image-privacy-matrix: ${{ steps.classify.outputs.image-privacy-matrix }}\n",
                      jobs["changes"])
        seed_skipped = ("rust-format", "rust-test-macos", "rust-test-ubuntu", "rust-test-arch",
                        "rust-clippy", "package-transfer")
        for job, lane in changes.JOBS.items():
            with self.subTest(job=job):
                if job in seed_skipped:
                    self.assertIn(
                        f"\n    if: needs.changes.outputs.{lane} == 'true' && needs.changes.outputs.seed-only != 'true'\n",
                        "\n" + jobs[job],
                    )
                else:
                    self.assertIn(f"\n    if: needs.changes.outputs.{lane} == 'true'\n", "\n" + jobs[job])

    def test_extra_successful_coverage_is_harmless(self):
        needs = needs_for(changes.classify_paths([b"README.md"]))
        for job in changes.JOBS:
            needs[job]["result"] = "success"
        # A release job that ran although no lane asked for it is judged as any other: with its packages.
        with self.assertRaisesRegex(changes.PolicyError, "package-transfer: linux-x86_64 is neither"):
            changes.gate(needs)
        needs.update(packaged())
        lines = changes.gate(needs)
        self.assertEqual(lines, expected_lines({job: "success" for job in changes.JOBS},
                                               privacy_line=changes.PRIVACY_RESULTS["no-images"]))
        self.assertEqual(len(lines), 17)

    def test_each_linux_package_is_judged_as_the_pair_of_its_release_leg_and_the_later_job(self):
        baseline = needs_for(changes.full_plan("full"))
        jobs = ["ci-tests: success"] + [f"{job}: success" for job in changes.JOBS]
        privacy_line = changes.PRIVACY_RESULTS["scanned"]
        # Uploaded and verified, held on both sides, and one of each: a line a package either way.
        self.assertEqual(changes.gate(baseline), [*jobs, f"package-transfer: linux-x86_64 {UPLOADED}",
                                                  f"package-transfer: linux-aarch64 {UPLOADED}", privacy_line])
        self.assertEqual(changes.gate({**baseline, **packaged("false", "held")}),
                         [*jobs, f"package-transfer: linux-x86_64 {HELD}", f"package-transfer: linux-aarch64 {HELD}",
                          privacy_line])
        mixed = copy.deepcopy(baseline)
        mixed["rust-release-linux"]["outputs"] = {"linux-x86_64-eligible": "true", "linux-aarch64-eligible": "false"}
        mixed["package-transfer"]["outputs"] = {"linux-x86_64-transfer": "verified", "linux-aarch64-transfer": "held"}
        self.assertEqual(changes.gate(mixed)[len(jobs):-1], [f"package-transfer: linux-x86_64 {UPLOADED}",
                                                             f"package-transfer: linux-aarch64 {HELD}"])
        # Every other pair is refused for either label alone, the other label's pair being whole.
        absent = object()
        wrong = [("true", "held"), ("false", "verified"), ("true", ""), ("true", absent), ("true", None), ("", "verified"),
                 (absent, "verified"), (None, "verified"), (absent, absent), ("", ""), ("false", ""), ("false", absent),
                 (absent, "held"), ("TRUE", "verified"), ("true", "Verified"), ("true", "verified\n"), (" true", "verified"),
                 ("yes", "verified"), ("true", "success"), ("true", "passed"), (True, "verified"), ("true", True),
                 ("true", ["verified"]), (["true"], "verified"), ("true", {"verified": True}), ("held", "false"),
                 ("verified", "true")]
        for label in LINUX_LABELS:
            for eligible, transfer in wrong:
                with self.subTest(label=label, eligible=eligible, transfer=transfer):
                    needs = copy.deepcopy(baseline)
                    for job, name, value in (("rust-release-linux", f"{label}-eligible", eligible),
                                             ("package-transfer", f"{label}-transfer", transfer)):
                        if value is absent:
                            del needs[job]["outputs"][name]
                        else:
                            needs[job]["outputs"][name] = value
                    with self.assertRaisesRegex(changes.PolicyError, f"package-transfer: {label} is neither an uploaded and "
                                                                     "verified package nor a held one"):
                        changes.gate(needs)

    def test_a_package_pair_needs_both_jobs_outputs_and_both_jobs_to_have_run(self):
        baseline = needs_for(changes.full_plan("full"))
        absent = object()
        for job in ("rust-release-linux", "package-transfer"):
            for outputs in (absent, None, {}, [], "verified", {"linux-x86_64-transfer": "verified"}):
                with self.subTest(job=job, outputs=outputs):
                    needs = copy.deepcopy(baseline)
                    if outputs is absent:
                        del needs[job]["outputs"]
                    else:
                        needs[job]["outputs"] = outputs
                    with self.assertRaisesRegex(changes.PolicyError, "is neither an uploaded and verified package"):
                        changes.gate(needs)
        # A skipped later job while the product lane ran, whatever its outputs still say.
        skipped = copy.deepcopy(baseline)
        skipped["package-transfer"]["result"] = "skipped"
        with self.assertRaisesRegex(changes.PolicyError, r"package-transfer: required result was not successful \('skipped'\)"):
            changes.gate(skipped)
        # Where no lane asked for the product jobs, the two still stand or fall together.
        unasked = needs_for(changes.classify_paths([b"README.md"]))
        self.assertEqual(changes.gate(unasked)[9:12], ["rust-release-linux: not needed by classification",
                                                       "rust-release-macos: not needed by classification",
                                                       "package-transfer: not needed by classification"])
        for ran in ("rust-release-linux", "package-transfer"):
            with self.subTest(ran=ran):
                needs = {**unasked, ran: packaged()[ran]}
                with self.assertRaisesRegex(changes.PolicyError,
                                            "package-transfer: the release job and the later job did not both run"):
                    changes.gate(needs)

    def test_a_refused_pair_is_named_without_printing_what_was_handed_on(self):
        baseline = needs_for(changes.full_plan("full"))
        marker = "VALUE-7f3a"
        for job, name, shown in (("rust-release-linux", "linux-aarch64-eligible", "eligible: unexpected; transfer: verified"),
                                 ("package-transfer", "linux-aarch64-transfer", "eligible: true; transfer: unexpected")):
            with self.subTest(job=job):
                needs = copy.deepcopy(baseline)
                needs[job]["outputs"][name] = marker
                with self.assertRaises(changes.PolicyError) as refused:
                    changes.gate(needs)
                self.assertEqual(str(refused.exception), "package-transfer: linux-aarch64 is neither an uploaded and "
                                                         f"verified package nor a held one ({shown})")
                del needs[job]["outputs"][name]
                with self.assertRaises(changes.PolicyError) as refused:
                    changes.gate(needs)
                self.assertIn(shown.replace("unexpected", "missing"), str(refused.exception))

    def test_the_gate_reads_the_labels_and_words_that_the_package_helper_writes(self):
        spec = importlib.util.spec_from_file_location("ci_packages_for_gate", SCRIPT.with_name("packages.py"))
        packages = importlib.util.module_from_spec(spec)
        spec.loader.exec_module(packages)
        # A label for each target of a platform whose package is uploaded: today the two Linux targets.
        uploaded = [label for target, label in packages.TARGETS.items()
                    if packages.platform_of(target) in packages.HOSTED_UPLOAD_PLATFORMS]
        self.assertEqual(list(changes.TRANSFER_LABELS), uploaded)
        self.assertEqual(uploaded, list(LINUX_LABELS))
        self.assertEqual(set(changes.TRANSFER_PAIRS), {("true", packages.VERIFIED), ("false", packages.HELD)})
        self.assertEqual((packages.VERIFIED, packages.HELD), ("verified", "held"))
        self.assertEqual(changes.TRANSFER_PAIRS, {("true", "verified"): UPLOADED, ("false", "held"): HELD})
        self.assertEqual((changes.RELEASE_JOB, changes.TRANSFER_JOB), ("rust-release-linux", "package-transfer"))
        self.assertEqual(changes.JOBS[changes.RELEASE_JOB], changes.JOBS[changes.TRANSFER_JOB])

    def test_absent_and_unknown_jobs_fail(self):
        baseline = needs_for(changes.full_plan("full"))
        for job in baseline:
            needs = copy.deepcopy(baseline)
            del needs[job]
            with self.assertRaises(changes.PolicyError):
                changes.gate(needs)
        baseline["new-required-lane"] = {"result": "success"}
        with self.assertRaises(changes.PolicyError):
            changes.gate(baseline)

    def test_malformed_and_inconsistent_classification_fails(self):
        valid = changes.classify_paths([b"README.md"])
        invalid = [None, {}, {**valid, "version": 2}, {**valid, "product": "false"},
                   {**valid, "has_images": "false"},
                   {**valid, "image_count": None}, {**valid, "image_count": 1},
                   {**valid, "image_count": -1}, {**valid, "image_count": True},
                   {**valid, "image_count": "0"}, {**valid, "has_images": True, "image_count": 0},
                   {**changes.full_plan("comparison-unavailable-or-inconsistent"), "image_count": 1},
                   {**changes.full_plan("manual-full-validation", has_images=False), "image_count": 0},
                   {**changes.cache_seed_plan(), "image_count": 0},
                   {**valid, "path_count": 0}, {**valid, "path_count": True},
                   {**valid, "reason": "comparison-unavailable", "path_count": None},
                   {**valid, "unexpected": False}]
        for plan in invalid:
            with self.subTest(plan=plan):
                needs = needs_for(valid)
                needs["changes"]["outputs"]["plan"] = json.dumps(plan)
                with self.assertRaises(changes.PolicyError):
                    changes.gate(needs)
        needs = needs_for(valid)
        needs["changes"]["outputs"]["product"] = "true"
        with self.assertRaises(changes.PolicyError):
            changes.gate(needs)
        needs = needs_for(valid)
        needs["changes"]["outputs"]["has-images"] = "true"
        with self.assertRaises(changes.PolicyError):
            changes.gate(needs)
        # Mismatched image-privacy-matrix output must always fail the gate.
        for plan, bad_shards in (
            (changes.classify_paths([b"docs/img.png"]), 8),
            (changes.classify_paths([f"docs/img-{i}.png".encode() for i in range(9)]), 1),
            (changes.full_plan("full"), 1),
        ):
            with self.subTest(reason=plan["reason"], image_count=plan["image_count"], bad_shards=bad_shards):
                needs = needs_for(plan)
                tampered_matrix = {"include": [{"shard": i, "shards": bad_shards} for i in range(1, bad_shards + 1)]}
                needs["changes"]["outputs"]["image-privacy-matrix"] = json.dumps(tampered_matrix, separators=(",", ":"))
                with self.assertRaisesRegex(changes.PolicyError, "classification outputs disagree"):
                    changes.gate(needs)

    def test_image_privacy_reports_what_it_did_and_never_claims_an_absent_scan(self):
        baseline = needs_for(changes.classify_paths([b"docs/evidence/frame.png"]))
        for status, line in [("scanned", "image-privacy: added or changed images template-scanned; no match"),
                             ("no-images", "image-privacy: no added or changed images"),
                             ("unavailable", "image-privacy: NOT scanned; the templates secret is unavailable "
                                             "to this run (fork pull request or unconfigured repository)"),
                             ("no-comparison", "image-privacy: NOT scanned; this event has no comparison")]:
            with self.subTest(status=status):
                self.assertEqual(changes.gate({**baseline, **privacy(status)})[-1], line)
        for entry in [privacy("scan")["image-privacy"], privacy(["scanned"])["image-privacy"],
                      privacy(None)["image-privacy"], {"result": "success"}, {"result": "success", "outputs": []},
                      privacy("scanned", "failure")["image-privacy"], "success"]:
            with self.subTest(entry=entry), self.assertRaises(changes.PolicyError):
                changes.gate({**baseline, "image-privacy": entry})

    def test_gate_cli_reports_actual_exit_status(self):
        good = needs_for(changes.full_plan("full"))
        bad = copy.deepcopy(good)
        bad["rust-test-macos"]["result"] = "skipped"
        for needs, expected in [(good, 0), (bad, 1), ({}, 1)]:
            completed = subprocess.run([sys.executable, str(SCRIPT), "gate"],
                                       env={**os.environ, "NEEDS_JSON": json.dumps(needs)},
                                       capture_output=True, text=True)
            self.assertEqual(completed.returncode, expected, completed.stderr)


class GitComparisonTests(unittest.TestCase):
    def setUp(self):
        self.temporary = tempfile.TemporaryDirectory()
        self.addCleanup(self.temporary.cleanup)
        self.repo = Path(self.temporary.name)
        self.git("init", "-b", "main")
        self.git("config", "user.name", "CI Fixture")
        self.git("config", "user.email", "fixture@example.invalid")
        self.write("docs/guide.md", "before\n")
        self.write("crates/sample.rs", "fn sample() {}\n")
        self.base = self.commit("base")

    def git(self, *args):
        env = {**os.environ, "GIT_CONFIG_GLOBAL": os.devnull, "GIT_CONFIG_NOSYSTEM": "1"}
        return subprocess.run(["git", *args], cwd=self.repo, env=env, check=True,
                              capture_output=True).stdout.decode().strip()

    def write(self, path, content):
        file = self.repo / path
        file.parent.mkdir(parents=True, exist_ok=True)
        file.write_text(content)

    def commit(self, message):
        self.git("add", "--all")
        self.git("-c", "commit.gpgsign=false", "commit", "-m", message)
        return self.git("rev-parse", "HEAD")

    def classify_push(self, before):
        head = self.git("rev-parse", "HEAD")
        return changes.classify_checkout(self.repo, "push",
                                         {"before": before, "after": head, "deleted": False, "ref": "refs/heads/main"}, head)

    def classify_pull_request(self, base, branch="pull-request-base"):
        head = self.git("rev-parse", "HEAD")
        self.git("checkout", "-b", branch, base)
        self.git("-c", "commit.gpgsign=false", "merge", "--no-ff", "-m", "PR merge fixture", head)
        merge = self.git("rev-parse", "HEAD")
        return changes.classify_checkout(self.repo, "pull_request",
                                         {"pull_request": {"base": {"sha": base}, "head": {"sha": head}}}, merge)

    def test_main_push_preserves_classified_lanes_without_forcing_tooling_slot_starvation(self):
        for path, expects_product, expected_lanes, expected_reason in (
            ("docs/guide.md", False, set(), "classified-paths"),
            ("docs/development/STATE.md", False, set(), "classified-paths"),
            ("website/public/index.html", False, {"website"}, "classified-paths"),
            ("crates/sample.rs", True, {"product"}, "classified-paths"),
            ("scripts/ci/metrics.py", True, {"product", "tooling", "website"}, "ci-collector"),
        ):
            with self.subTest(path=path):
                before = self.git("rev-parse", "HEAD")
                self.write(path, "changed fixture content\n")
                self.commit("change " + path)
                plan = self.classify_push(before)
                self.assertEqual(plan["product"], expects_product)
                self.assertEqual({lane for lane in changes.LANES if plan[lane]}, expected_lanes)
                self.assertEqual(plan["reason"], expected_reason)
                changes.validate_plan(plan)

    def test_schedule_event_runs_narrowed_cache_seed_plan_without_image_privacy_or_ci_tests(self):
        plan = changes.classify_checkout(self.repo, "schedule", {}, "")
        self.assertEqual(plan, changes.cache_seed_plan())
        self.assertTrue(changes.is_cache_seed(plan))
        changes.validate_plan(plan)
        needs = needs_for(plan)
        needs["ci-tests"] = {"result": "skipped", "outputs": {}}
        for job in changes.JOBS:
            if job not in changes.CACHE_SEED_JOBS:
                needs[job] = {"result": "skipped", "outputs": {}}
        lines = changes.gate(needs)
        self.assertEqual(lines[0], "ci-tests: not needed by classification")
        self.assertEqual(lines[-1], changes.PRIVACY_RESULTS["no-comparison"])
        # Non-seed runs still require ci-tests to succeed (never skipped).
        non_seed = needs_for(changes.classify_paths([b"docs/guide.md"]))
        non_seed["ci-tests"] = {"result": "skipped", "outputs": {}}
        with self.assertRaisesRegex(changes.PolicyError, "ci-tests: required result was not successful"):
            changes.gate(non_seed)
        self.assertEqual(changes.CACHE_SEED_JOBS,
                         frozenset({"rust-build-macos", "rust-build-ubuntu", "rust-build-arch",
                                    "rust-release-linux", "rust-release-macos"}))
        # A non-seed plan paired with seed-only flag must fail the gate.
        full = needs_for(changes.full_plan("main-full-validation"))
        tampered = copy.deepcopy(full)
        tampered["changes"]["outputs"]["seed-only"] = "true"
        with self.assertRaisesRegex(changes.PolicyError, "classification outputs disagree"):
            changes.gate(tampered)

    def test_a_pull_request_that_changes_the_collector_runs_every_lane(self):
        self.write("scripts/ci/metrics.py", "collector\n")
        self.write("scripts/ci/executed_tests.py", "an ordinary helper\n")
        base = self.commit("helpers")
        plans = []
        # An ordinary helper, then the collector alone, with a documentation file and with a website file.
        for number, paths in enumerate((("scripts/ci/executed_tests.py",), ("scripts/ci/metrics.py",),
                                        ("docs/guide.md", "scripts/ci/metrics.py"),
                                        ("scripts/ci/metrics.py", "website/public/index.html"))):
            self.git("checkout", "-b", f"contribution-{number}", base)
            for path in paths:
                self.write(path, "changed by the pull request\n")
            self.commit("change " + ", ".join(paths))
            plans.append(self.classify_pull_request(base, f"pull-request-base-{number}"))
        self.assertEqual({lane for lane in changes.LANES if plans[0][lane]}, {"tooling"})
        self.assertEqual(plans[1:], [changes.full_plan("ci-collector", has_images=False, image_count=0)] * 3)

    def test_docs_move_preserves_cheap_routing(self):
        self.git("mv", "docs/guide.md", "docs/renamed.md")
        self.commit("rename docs")
        self.assertFalse(self.classify_pull_request(self.base)["product"])

    def test_product_renamed_into_docs_still_requires_product(self):
        self.git("mv", "crates/sample.rs", "docs/sample.md")
        self.commit("move former product")
        self.assertTrue(self.classify_pull_request(self.base)["product"])

    def test_deleted_product_is_not_lost(self):
        self.git("rm", "crates/sample.rs")
        self.commit("delete product")
        self.assertTrue(self.classify_pull_request(self.base)["product"])

    def test_deleted_docs_remain_cheap(self):
        self.git("rm", "docs/guide.md")
        self.commit("delete docs")
        self.assertFalse(self.classify_pull_request(self.base)["product"])

    def test_missing_before_and_checkout_mismatch_run_everything(self):
        zero_plan = self.classify_push("0" * 40)
        self.assertTrue(zero_plan["product"])
        self.assertEqual(zero_plan["reason"], "main-no-comparison")
        self.assertFalse(zero_plan["has_images"])
        self.assertEqual(changes.gate(needs_for(zero_plan))[-1], changes.PRIVACY_RESULTS["no-comparison"])
        self.assertTrue(self.classify_push("a" * 40)["product"])
        plan = changes.classify_checkout(self.repo, "push",
                                         {"before": self.base, "after": "b" * 40, "deleted": False},
                                         "b" * 40)
        self.assertTrue(plan["product"])

    def test_packaged_license_markdown_requires_product_and_invalid_path_forces_images(self):
        plan = changes.classify_paths([b"docs/licenses/assets/atom-one-LICENSE.md"])
        self.assertTrue(plan["product"])
        bad = changes.classify_paths([b".github/workflows/quality.yml", b"docs/../escape.png"], has_images=False)
        self.assertEqual(bad["reason"], "unrecognized-path")
        self.assertTrue(bad["has_images"])
        self.assertIsNone(bad["image_count"])
        self.assertEqual(changes.image_privacy_shards(bad["image_count"]), 8)

    def test_pull_request_compares_complete_head_and_actual_merge(self):
        self.git("checkout", "-b", "contribution")
        self.write("docs/guide.md", "contributor docs\n")
        head = self.commit("docs contribution")
        self.git("checkout", "main")
        self.write("website/public/index.html", "<html></html>\n")
        base = self.commit("new main")
        self.git("-c", "commit.gpgsign=false", "merge", "--no-ff", "-m", "test merge", "contribution")
        merge = self.git("rev-parse", "HEAD")
        event = {"pull_request": {"base": {"sha": base}, "head": {"sha": head}}}
        plan = changes.classify_checkout(self.repo, "pull_request", event, merge)
        self.assertFalse(any(plan[lane] for lane in changes.LANES))
        # Neither a stale event base nor checking out the branch head silently
        # establishes the merge-commit classification used by the workflow.
        event["pull_request"]["base"]["sha"] = self.base
        self.assertTrue(changes.classify_checkout(self.repo, "pull_request", event, merge)["product"])

    def test_literal_shell_filename_cannot_execute_during_diff(self):
        self.write("docs/$(touch ATTACKED).md", "literal name\n")
        self.commit("literal filename")
        self.assertFalse(self.classify_pull_request(self.base)["product"])
        self.assertFalse((self.repo / "ATTACKED").exists())

    def test_classifier_cli_writes_fixed_outputs_without_paths(self):
        self.write("docs/guide.md", "after\n")
        head = self.commit("docs")
        event_file, output_file = self.repo / "event.json", self.repo / "output.txt"
        event_file.write_text(json.dumps({"before": self.base, "after": head, "deleted": False, "ref": "refs/heads/main"}))
        result = subprocess.run([sys.executable, str(SCRIPT), "classify", "--repository", str(self.repo),
                                 "--output", str(output_file)], capture_output=True, text=True,
                                env={**os.environ, "GITHUB_EVENT_NAME": "push", "GITHUB_SHA": head,
                                     "GITHUB_EVENT_PATH": str(event_file)})
        self.assertEqual(result.returncode, 0, result.stderr)
        output = dict(line.split("=", 1) for line in output_file.read_text().splitlines())
        self.assertEqual(output["product"], "false")
        self.assertEqual(output["has-images"], "false")
        self.assertEqual(output["seed-only"], "false")
        self.assertEqual(output["image-privacy-matrix"], '{"include":[{"shard":1,"shards":1}]}')
        self.assertEqual(len(output), 7)
        self.assertNotIn("guide.md", result.stdout)
        parsed = changes.validate_plan(json.loads(output["plan"]))
        self.assertEqual(parsed["image_count"], 0)

    def test_checkout_image_count_tracks_non_deleted_images_only(self):
        before = self.git("rev-parse", "HEAD")
        for i in range(9):
            self.write(f"docs/shot-{i}.png", "png")
        self.commit("add 9 images")
        plan_add = self.classify_push(before)
        self.assertEqual((plan_add["has_images"], plan_add["image_count"]), (True, 9))
        self.assertEqual(changes.image_privacy_shards(plan_add["image_count"]), 2)
        changes.validate_plan(plan_add)

        before_del = self.git("rev-parse", "HEAD")
        self.git("rm", "docs/shot-0.png")
        self.commit("delete 1 image")
        plan_del = self.classify_push(before_del)
        self.assertEqual((plan_del["has_images"], plan_del["image_count"]), (False, 0))
        self.assertEqual(changes.image_privacy_shards(plan_del["image_count"]), 1)
        changes.validate_plan(plan_del)


class DashboardTests(unittest.TestCase):
    def test_wave_definitions_partition_every_gate_job_without_gaps_or_duplicates(self):
        wave1 = [job for job, _, _ in changes.WAVE1_JOBS]
        wave2 = [job for job, _, _ in changes.WAVE2_JOBS]
        self.assertEqual(len(wave1) + len(wave2), len(set(wave1) | set(wave2)))
        self.assertEqual(set(wave1) | set(wave2), {"changes", changes.CI_TESTS_JOB, changes.PRIVACY_JOB, *changes.JOBS})
        self.assertFalse(set(wave1) & set(wave2))

    def test_workflow_quality_job_enables_step_summary_and_preserves_gate_invocation(self):
        jobs = workflow_jobs()
        self.assertIn("          QUALITY_GATE_SUMMARY: 'true'\n", jobs["quality"])
        self.assertIn("          NEEDS_JSON: ${{ toJSON(needs) }}\n        run: python3 scripts/ci/changes.py gate\n", jobs["quality"])
        for job in ("rust-build-macos", "rust-build-ubuntu", "rust-build-arch", "rust-release-macos"):
            with self.subTest(job=job):
                self.assertIn("      cache-hit: ${{ steps.setup.outputs.cache-hit }}\n", jobs[job])
                self.assertIn("      cache-restore-seconds: ${{ steps.summary.outputs.cache-restore-seconds }}\n", jobs[job])
                self.assertIn("      wall-seconds: ${{ steps.summary.outputs.wall-seconds }}\n", jobs[job])
                self.assertIn("      peak-rss-mib: ${{ steps.summary.outputs.peak-rss-mib }}\n", jobs[job])
                self.assertIn('--github-output "$GITHUB_OUTPUT"', jobs[job])
        self.assertIn("      macos-cache-hit: ${{ steps.summary.outputs.macos-cache-hit }}\n", jobs["rust-clippy"])
        self.assertIn("      macos-cache-restore-seconds: ${{ steps.summary.outputs.macos-cache-restore-seconds }}\n", jobs["rust-clippy"])
        self.assertIn("      linux-cache-hit: ${{ steps.summary.outputs.linux-cache-hit }}\n", jobs["rust-clippy"])
        self.assertIn("      linux-cache-restore-seconds: ${{ steps.summary.outputs.linux-cache-restore-seconds }}\n", jobs["rust-clippy"])
        self.assertIn('--github-output "$GITHUB_OUTPUT" --prefix-os', jobs["rust-clippy"])

    def test_render_dashboard_shows_classification_waves_cache_timings_and_rss(self):
        plan = changes.classify_paths([b"crates/app/src/main.rs", b"docs/shot.png"])
        needs = needs_for(plan)
        needs["rust-build-macos"]["outputs"] = {
            "cache-hit": "true",
            "cache-restore-seconds": "14.2",
            "wall-seconds": "254.2",
            "compile-seconds": "210.5",
            "peak-rss-mib": "3210.4",
        }
        needs["rust-build-ubuntu"]["outputs"] = {
            "cache-hit": "false",
            "wall-seconds": "312.0",
            "compile-seconds": "285.1",
            "peak-rss-mib": "4096.0",
        }
        needs["rust-clippy"]["outputs"] = {
            "macos-cache-hit": "true",
            "macos-cache-restore-seconds": "8.4",
            "macos-wall-seconds": "195.0",
            "macos-peak-rss-mib": "1536.0",
            "linux-cache-hit": "true",
            "linux-wall-seconds": "120.4",
            "linux-peak-rss-mib": "1280.0",
        }
        needs["rust-release-macos"]["outputs"] = {
            "cache-hit": "true",
            "wall-seconds": "42.3",
            "peak-rss-mib": "512.0",
        }
        dashboard = changes.render_dashboard(needs)
        self.assertIn("## CI Health Dashboard", dashboard)
        self.assertIn("**Gate verdict:** ✅ PASS", dashboard)
        self.assertIn("| `classified-paths` | 2 | `product` | yes | no | no | yes (1 file, 1 shard) | no |", dashboard)
        self.assertIn("### Wave 1 — Classification, Build, Clippy, Release & Tooling", dashboard)
        self.assertIn("### Wave 2 — Test Shards, Package Transfer & Image Privacy", dashboard)
        self.assertIn("| Rust build · macos-15 | `product` | ✅ success | hit (14.2s) | 4m 14s (compile 3m 30s) | 3.14 GiB | nextest archive + doctests |", dashboard)
        self.assertIn("| Rust build · ubuntu-24.04 | `product` | ✅ success | miss | 5m 12s (compile 4m 45s) | 4.00 GiB | nextest archive + doctests |", dashboard)
        self.assertIn("| Rust Clippy · macos-15 / ubuntu-24.04 | `product` | ✅ success | mac: hit (8.4s), lin: hit | mac: 3m 15s, lin: 2m 00s | mac: 1.50 GiB, lin: 1.25 GiB | all-targets `-D warnings` |", dashboard)
        self.assertIn("| Rust release · macos-26 | `product` | ✅ success | hit | 42.3s | 512 MiB | release + bundle check |", dashboard)
        self.assertIn("| Rust release · ubuntu-24.04 / arm | `product` | ✅ success | — | — | — | x86_64: eligible, aarch64: eligible |", dashboard)
        self.assertIn("| Rust tests · macos-15 · 1–4/4 | `product` | ✅ success | 4 archived shards |", dashboard)
        self.assertIn("| Package transfer · ubuntu-24.04 / arm | `product` | ✅ success | x86_64: verified, aarch64: verified |", dashboard)
        self.assertIn("| Image privacy | `privacy` | ✅ success | template-scanned; no match (1 shard) |", dashboard)

    def test_render_dashboard_handles_docs_only_seed_manual_initial_and_boundaries(self):
        docs_needs = needs_for(changes.classify_paths([b"docs/guide.md"]))
        docs_dash = changes.render_dashboard(docs_needs)
        self.assertIn("| `classified-paths` | 1 | none (policy only) | no | no | no | no (0 files) | no |", docs_dash)
        self.assertIn("| Rust build · macos-15 | `product` | ⏭️ skipped | — | — | — | not needed |", docs_dash)
        self.assertIn("| Image privacy | `privacy` | ⏭️ skipped | no added/changed raster images (`no-images`) |", docs_dash)

        seed_plan = changes.cache_seed_plan()
        seed_needs = needs_for(seed_plan)
        seed_needs["ci-tests"] = {"result": "skipped", "outputs": {}}
        for job in changes.JOBS:
            if job not in changes.CACHE_SEED_JOBS:
                seed_needs[job] = {"result": "skipped", "outputs": {}}
        seed_needs["rust-build-macos"]["outputs"] = {"cache-hit": "true", "cache-restore-seconds": "11.5"}
        seed_needs["rust-build-arch"]["outputs"] = {"cache-hit": "true", "wall-seconds": "6.0"}
        seed_needs["rust-build-ubuntu"]["outputs"] = {"cache-hit": "false", "wall-seconds": "800.0"}
        seed_dash = changes.render_dashboard(seed_needs)
        self.assertIn("| `scheduled-cache-seed` | n/a (scheduled) | `product` | yes | no | no | no | yes |", seed_dash)
        self.assertIn("| Rust build · macos-15 | `product` | ✅ success | hit (11.5s) | — | — | cache hit (seed short-circuit) |", seed_dash)
        self.assertIn("| Rust build · archlinux | `product` | ✅ success | hit | 6.0s | — | cache hit (seed short-circuit) |", seed_dash)
        self.assertIn("| Rust build · ubuntu-24.04 | `product` | ✅ success | miss | 13m 20s | — | cache seed (nextest archive + doctests) |", seed_dash)
        self.assertIn("| Rust release · ubuntu-24.04 / arm | `product` | ✅ success | — | — | — | seed-only |", seed_dash)
        self.assertIn("| Image privacy | `privacy` | ⏭️ skipped | NOT scanned (`no-comparison`) |", seed_dash)

        for reason, expected_paths in (
            ("manual-full-validation", "n/a (manual)"),
            ("main-no-comparison", "n/a (initial)"),
        ):
            with self.subTest(reason=reason):
                dash = changes.render_dashboard(needs_for(changes.full_plan(reason, has_images=False)))
                self.assertIn(f"| `{reason}` | {expected_paths} |", dash)

        self.assertEqual(changes._format_duration(59.94), "59.9s")
        self.assertEqual(changes._format_duration(59.96), "1m 00s")
        self.assertEqual(changes._format_rss(1023.4), "1023 MiB")
        self.assertEqual(changes._format_rss(1023.8), "1.00 GiB")

    def test_render_dashboard_sanitizes_hostile_values_and_surfaces_failures(self):
        plan = changes.full_plan("full")
        needs = needs_for(plan)
        needs["rust-build-macos"]["result"] = "failure"
        needs["rust-build-macos"]["outputs"] = {
            "cache-hit": "true\n##[error]pwn",
            "wall-seconds": "10 | inject",
            "peak-rss-mib": "NaN",
        }
        needs["rust-test-macos"]["result"] = "skipped"
        needs["rust-release-linux"]["outputs"]["linux-x86_64-eligible"] = "SECRET-MARKER-99"
        needs["package-transfer"]["outputs"]["linux-x86_64-transfer"] = "SECRET-MARKER-88"
        needs["image-privacy"]["outputs"]["status"] = "SECRET-MARKER-77"
        dash = changes.render_dashboard(needs, error="bad | ##[error]boom\nnext <script>x</script>")
        self.assertIn("**Gate verdict:** ❌ FAIL — bad &#124; #\\x23[error]boom next &lt;script&gt;x&lt;/script&gt;", dash)
        self.assertIn("| Rust build · macos-15 | `product` | ❌ failure | — | — | — | — |", dash)
        self.assertIn("| Rust tests · macos-15 · 1–4/4 | `product` | ❌ skipped (required) | — |", dash)
        self.assertIn("x86_64: unexpected, aarch64: eligible", dash)
        self.assertIn("x86_64: unexpected, aarch64: verified", dash)
        self.assertIn("| Image privacy | `privacy` | ✅ success | missing/unexpected status |", dash)
        for forbidden in ("##[", "<script>", "SECRET-MARKER-99", "SECRET-MARKER-88", "SECRET-MARKER-77", "inject"):
            self.assertNotIn(forbidden, dash)
        # Image privacy failure / cancellation / required-skip render distinct details (not missing/unexpected status).
        for result, expected_detail in (("failure", "scan failed"), ("cancelled", "cancelled"), ("skipped", "—")):
            with self.subTest(privacy_result=result):
                p_needs = copy.deepcopy(needs)
                p_needs["image-privacy"] = {"result": result, "outputs": {}}
                p_dash = changes.render_dashboard(p_needs, error="")
                self.assertIn("**Gate verdict:** ❌ FAIL\n", p_dash)
                self.assertIn(f"| Image privacy | `privacy` | {changes._status_badge(result, required=True)} | {expected_detail} |", p_dash)
        # Malformed / non-dict needs never crashes.
        broken = changes.render_dashboard(None, error="invalid JSON")
        self.assertIn("**Gate verdict:** ❌ FAIL — invalid JSON", broken)
        self.assertIn("Classification plan unavailable or malformed.", broken)

    def test_gate_cli_writes_summary_only_when_explicitly_enabled_and_preserves_exit_status(self):
        good = needs_for(changes.full_plan("full"))
        bad = copy.deepcopy(good)
        bad["rust-test-macos"]["result"] = "failure"
        with tempfile.TemporaryDirectory() as tmp:
            summary = Path(tmp) / "summary.md"
            # Without QUALITY_GATE_SUMMARY=true or --summary, GITHUB_STEP_SUMMARY must stay untouched.
            untouched = subprocess.run(
                [sys.executable, str(SCRIPT), "gate"],
                env={**os.environ, "NEEDS_JSON": json.dumps(good), "GITHUB_STEP_SUMMARY": str(summary)},
                capture_output=True, text=True,
            )
            self.assertEqual(untouched.returncode, 0, untouched.stderr)
            self.assertFalse(summary.exists())

            # With QUALITY_GATE_SUMMARY=true, GITHUB_STEP_SUMMARY receives the PASS dashboard.
            enabled = subprocess.run(
                [sys.executable, str(SCRIPT), "gate"],
                env={
                    **os.environ,
                    "NEEDS_JSON": json.dumps(good),
                    "GITHUB_STEP_SUMMARY": str(summary),
                    "QUALITY_GATE_SUMMARY": "true",
                },
                capture_output=True, text=True,
            )
            self.assertEqual(enabled.returncode, 0, enabled.stderr)
            self.assertIn("**Gate verdict:** ✅ PASS", summary.read_text(encoding="utf-8"))

            # With --summary on failure or invalid JSON, FAIL dashboard is still written and exit is 1.
            fail_summary = Path(tmp) / "fail.md"
            failed = subprocess.run(
                [sys.executable, str(SCRIPT), "gate", "--summary", str(fail_summary)],
                env={**os.environ, "NEEDS_JSON": json.dumps(bad)},
                capture_output=True, text=True,
            )
            self.assertEqual(failed.returncode, 1)
            fail_text = fail_summary.read_text(encoding="utf-8")
            self.assertIn("**Gate verdict:** ❌ FAIL", fail_text)
            self.assertIn("| Rust tests · macos-15 · 1–4/4 | `product` | ❌ failure |", fail_text)

            # Hostile untrusted status / result values never echo into stderr or summary.
            for label, mutate in (
                ("privacy-status", lambda n: n["image-privacy"]["outputs"].__setitem__("status", "SECRET-77<script>pwn</script>")),
                ("job-result", lambda n: n["rust-build-macos"].__setitem__("result", "SECRET-66<img src=x>")),
            ):
                with self.subTest(hostile=label):
                    hostile = copy.deepcopy(good)
                    mutate(hostile)
                    hostile_summary = Path(tmp) / f"hostile-{label}.md"
                    res = subprocess.run(
                        [sys.executable, str(SCRIPT), "gate", "--summary", str(hostile_summary)],
                        env={**os.environ, "NEEDS_JSON": json.dumps(hostile)},
                        capture_output=True, text=True,
                    )
                    self.assertEqual(res.returncode, 1)
                    combined = res.stderr + hostile_summary.read_text(encoding="utf-8")
                    self.assertIn("unexpected", combined)
                    for secret in ("SECRET-77", "SECRET-66", "<script>", "<img"):
                        self.assertNotIn(secret, combined)

            bad_json_summary = Path(tmp) / "bad-json.md"
            bad_json = subprocess.run(
                [sys.executable, str(SCRIPT), "gate", "--summary", str(bad_json_summary)],
                env={**os.environ, "NEEDS_JSON": "{not-json"},
                capture_output=True, text=True,
            )
            self.assertEqual(bad_json.returncode, 1)
            self.assertIn("**Gate verdict:** ❌ FAIL", bad_json_summary.read_text(encoding="utf-8"))

    def test_post_release_pr_allowlist_routes_without_product_rebuild(self):
        """Every path in release.yml post-release-pr routes to product=false, tooling=true, website=true."""
        release_text = (QUALITY.parent / "release.yml").read_text(encoding="utf-8")
        post_pr = release_text.split("\n  post-release-pr:\n", 1)[1]
        match = re.search(r"git add -A -- \\\n((?:[ ]+[^\n]+\\\n)+[ ]+[^\n]+\n)", post_pr)
        self.assertIsNotNone(match, "post-release-pr git add allowlist not found in release.yml")
        allowlist = [line.strip().rstrip("\\").strip() for line in match.group(1).splitlines() if line.strip()]
        expected_allowlist = [
            "website/public/updates/",
            "website/public/apt/",
            "website/public/_redirects",
            "website/public/index.html",
            "website/public/install/",
            "website/public/releases/",
            "website/public/llms.txt",
            "website/public/llms-full.txt",
            "website/guides/reference/",
            "packaging/homebrew/gitturtle.rb",
            "packaging/aur/gitturtle-bin/",
            "README.md",
            "docs/linux.md",
            "docs/user-guide.md",
        ]
        self.assertEqual(allowlist, expected_allowlist)

        dir_samples = {
            "website/public/updates/": [
                "website/public/updates/macos/appcast.xml",
                "website/public/updates/macos/notes/0.1.6.html",
                "website/public/updates/linux.json",
                "website/public/updates/linux.json.minisig",
            ],
            "website/public/apt/": [
                "website/public/apt/dists/stable/InRelease",
                "website/public/apt/dists/stable/main/binary-amd64/Packages",
                "website/public/apt/dists/stable/main/binary-arm64/Packages.gz",
                "website/public/apt/gitturtle-archive-keyring.asc",
            ],
            "website/public/install/": [
                "website/public/install/index.html",
                "website/public/install/macos.html",
                "website/public/install/ubuntu.html",
                "website/public/install/arch-omarchy.html",
            ],
            "website/public/releases/": [
                "website/public/releases/index.html",
            ],
            "website/guides/reference/": [
                "website/guides/reference/install.html",
                "website/guides/reference/install/macos.html",
                "website/guides/reference/releases.html",
            ],
            "packaging/aur/gitturtle-bin/": [
                "packaging/aur/gitturtle-bin/PKGBUILD",
                "packaging/aur/gitturtle-bin/.SRCINFO",
            ],
        }
        expanded: list[bytes] = []
        for entry in allowlist:
            if entry.endswith("/"):
                self.assertIn(entry, dir_samples, f"missing sample files for allowlist dir {entry}")
                expanded.extend(sample.encode("utf-8") for sample in dir_samples[entry])
            else:
                expanded.append(entry.encode("utf-8"))

        plan = changes.classify_paths(expanded)
        changes.validate_plan(plan)
        self.assertEqual(plan["reason"], "classified-paths")
        self.assertFalse(plan["product"])
        self.assertTrue(plan["tooling"])
        self.assertTrue(plan["website"])
        self.assertFalse(plan["has_images"])
        self.assertEqual(plan["image_count"], 0)
        # Also confirm no individual path triggers product.
        for path in expanded:
            with self.subTest(path=path.decode()):
                single = changes.classify_paths([path])
                self.assertFalse(single["product"])
                self.assertFalse(single["has_images"])

    def test_weekly_schedule_warm_short_circuit_guards_cover_all_cache_seed_jobs(self):
        """Warm Sundays short-circuit every post-setup step; cold Sundays compile, save caches, and pass gate."""
        jobs = workflow_jobs()
        warm_skip = "needs.changes.outputs.seed-only != 'true' || steps.setup.outputs.cache-hit != 'true'"
        not_seed = "needs.changes.outputs.seed-only != 'true'"
        eligible_only = "steps.package.outputs.eligible == 'true'"

        for job in sorted(changes.CACHE_SEED_JOBS):
            with self.subTest(job=job):
                block = jobs[job]
                self.assertIn("id: setup\n", block)
                after_setup = block.split("id: setup\n", 1)[1]
                steps = re.split(r"\n      - (?=name:|uses:|id:)", after_setup)[1:]
                self.assertTrue(steps, f"{job}: expected post-setup steps")
                for step in steps:
                    step_name_m = re.search(r"name:\s*(.+)", step)
                    step_label = step_name_m.group(1).strip() if step_name_m else step.splitlines()[0]
                    if_m = re.search(r"^\s+if:\s*(.+)$", step, re.M)
                    self.assertIsNotNone(if_m, f"{job} step {step_label!r} lacks an if: guard for warm schedule")
                    cond = if_m.group(1).strip()
                    self.assertIn(
                        cond,
                        {"always()", warm_skip, not_seed, eligible_only},
                        f"{job} step {step_label!r} has unexpected seed condition: {cond!r}",
                    )
                # Every cache-seed job must guard its finish phase on warm_skip (runs on cold Sunday).
                finish_steps = [s for s in steps if "phase: finish" in s]
                self.assertEqual(len(finish_steps), 1, f"{job}: expected exactly one finish step")
                self.assertIn(f"if: {warm_skip}", finish_steps[0])

        # Verify setup-rust permits saving on schedule (cold Sunday).
        action_text = (QUALITY.parents[1] / "actions/setup-rust/action.yml").read_text(encoding="utf-8")
        self.assertEqual(action_text.count("(github.event_name == 'push' || github.event_name == 'schedule')"), 2)

        # Verify Quality gate accepts BOTH warm Sunday (empty release outputs) and cold Sunday (eligible=false).
        seed_plan = changes.cache_seed_plan()
        for mode, linux_outputs, hit in (
            ("warm-sunday", {}, "true"),
            ("cold-sunday", {"linux-x86_64-eligible": "false", "linux-aarch64-eligible": "false"}, "false"),
        ):
            with self.subTest(mode=mode):
                needs = needs_for(seed_plan)
                needs["ci-tests"] = {"result": "skipped", "outputs": {}}
                for job in changes.JOBS:
                    if job not in changes.CACHE_SEED_JOBS:
                        needs[job] = {"result": "skipped", "outputs": {}}
                needs["rust-release-linux"] = {"result": "success", "outputs": linux_outputs}
                for job in ("rust-build-macos", "rust-build-ubuntu", "rust-build-arch", "rust-release-macos"):
                    needs[job]["outputs"] = {"cache-hit": hit}
                lines = changes.gate(needs)
                self.assertEqual(lines[0], "ci-tests: not needed by classification")
                self.assertEqual(lines[-1], changes.PRIVACY_RESULTS["no-comparison"])


if __name__ == "__main__":
    unittest.main()
