#!/usr/bin/env python3
"""Conservative Quality routing and its required-result boundary.

No network calls or contributor-provided shell fragments. Missing comparison
information selects all lanes; malformed or missing gate information fails.
"""

from __future__ import annotations

import argparse
import html
import json
import math
import os
from pathlib import Path, PurePosixPath
import re
import subprocess
import sys
import tempfile

MAX_INPUT_BYTES = 4 * 1024 * 1024
MAX_PATHS = 10000
LANES = ("product", "tooling", "website")
# Keep each independent required phase explicit. Build-once jobs compile and run
# doctests once per OS; sharded test jobs execute the archived binaries without
# recompiling; a successful build cannot compensate for a failed/skipped test
# matrix or sibling phase, and a successful release matrix cannot compensate for
# the later job that downloads and verifies what its Linux legs uploaded.
JOBS = {
    "rust-format": "product",
    "rust-build-macos": "product",
    "rust-test-macos": "product",
    "rust-build-ubuntu": "product",
    "rust-test-ubuntu": "product",
    "rust-build-arch": "product",
    "rust-test-arch": "product",
    "rust-clippy": "product",
    "rust-release-linux": "product",
    "rust-release-macos": "product",
    "package-transfer": "product",
    "agent-tooling": "tooling",
    "website": "website",
}
# Weekly schedule refreshes only the 6 cache-owning Rust build/release legs
# (2 macOS slots: rust-build-macos + rust-release-macos, plus Ubuntu/Arch builds
# and Linux x64/ARM64 release legs) with zero test shards and zero archive uploads.
CACHE_SEED_JOBS = frozenset({
    "rust-build-macos",
    "rust-build-ubuntu",
    "rust-build-arch",
    "rust-release-linux",
    "rust-release-macos",
})
# Runs unconditionally in parallel with other lanes once `changes` finishes,
# taking the full CI unit test suite off the serial `changes` critical path.
CI_TESTS_JOB = "ci-tests"
# A Linux release leg hands on `<label>-eligible` and its leg of the later job
# `<label>-transfer` (scripts/ci/packages.py writes both). A package counts only
# as one of these pairs, each with the line the gate prints for it. The labels
# are those of the platforms packages.py uploads; a test holds them equal.
RELEASE_JOB, TRANSFER_JOB = "rust-release-linux", "package-transfer"
TRANSFER_LABELS = ("linux-x86_64", "linux-aarch64")
TRANSFER_PAIRS = {
    ("true", "verified"): "uploaded by its release leg; downloaded and verified by the later job",
    ("false", "held"): "held by its release leg; nothing uploaded and nothing verified",
}
# The image privacy job runs whenever added or changed raster images exist (or
# when comparison fails closed). Only "scanned" is a scan; the other results
# succeed without claiming one, and the gate says so.
PRIVACY_JOB = "image-privacy"
MAX_IMAGE_SHARDS = 8
IMAGES_PER_SHARD = 8
PRIVACY_RESULTS = {
    "scanned": f"{PRIVACY_JOB}: added or changed images template-scanned; no match",
    "no-images": f"{PRIVACY_JOB}: no added or changed images",
    "unavailable": f"{PRIVACY_JOB}: NOT scanned; the templates secret is unavailable to this run "
                   "(fork pull request or unconfigured repository)",
    "no-comparison": f"{PRIVACY_JOB}: NOT scanned; this event has no comparison",
}
IMAGE_SUFFIXES = (b".png", b".jpg", b".jpeg", b".gif", b".webp")
ZERO_OID = "0" * 40
OID = re.compile(r"[0-9a-f]{40}\Z")
DOC_NAMES = {
    "README.md", "CONTRIBUTING.md", "CODE_OF_CONDUCT.md", "SECURITY.md",
    "DESIGN.md", "SUPPORT.md",
}
DOC_SUFFIXES = {".md", ".png", ".jpg", ".jpeg", ".svg", ".webp"}
BENCHMARK_DATA_SUFFIXES = {".json", ".csv", ".tsv"}
PURE_PRODUCT_PREFIXES = ("crates/", "vendor/", "assets/", ".cargo/")
PURE_PRODUCT_FILES = {
    "Cargo.toml", "Cargo.lock", "rust-toolchain.toml", "rustfmt.toml",
    "clippy.toml", "deny.toml",
}


class PolicyError(ValueError):
    """Input cannot establish the requested policy result."""


def paths_image_count(paths: list[bytes]) -> int:
    return sum(1 for path in paths if path.lower().endswith(IMAGE_SUFFIXES))


def paths_have_images(paths: list[bytes]) -> bool:
    return paths_image_count(paths) > 0


def image_privacy_shards(image_count: int | None) -> int:
    if image_count is None:
        return MAX_IMAGE_SHARDS
    if type(image_count) is not int or image_count < 0:
        raise PolicyError("invalid image count")
    if image_count <= IMAGES_PER_SHARD:
        return 1
    return min(MAX_IMAGE_SHARDS, (image_count + IMAGES_PER_SHARD - 1) // IMAGES_PER_SHARD)


def image_privacy_matrix(plan: dict) -> dict:
    shards = image_privacy_shards(plan["image_count"])
    return {"include": [{"shard": shard, "shards": shards} for shard in range(1, shards + 1)]}


def full_plan(reason: str, *, has_images: bool = True, image_count: int | None = None) -> dict:
    return {"version": 1, "product": True, "tooling": True, "website": True,
            "has_images": has_images, "image_count": image_count, "reason": reason, "path_count": None}


def classify_paths(paths: list[bytes], *, has_images: bool | None = None,
                   image_count: int | None = None) -> dict:
    if not paths or len(paths) > MAX_PATHS:
        return full_plan("empty-or-oversized-comparison", has_images=True)
    if image_count is not None:
        if type(image_count) is not int or not 0 <= image_count <= MAX_PATHS:
            return full_plan("empty-or-oversized-comparison", has_images=True)
        if has_images is not None and has_images != (image_count > 0):
            return full_plan("comparison-unavailable-or-inconsistent", has_images=True)
        count: int | None = image_count
        images = image_count > 0
    elif has_images is None:
        count = paths_image_count(paths)
        images = count > 0
    elif has_images is False:
        count = 0
        images = False
    else:
        detected = paths_image_count(paths)
        count = detected if detected > 0 else None
        images = True
    decoded: list[tuple[str, list[str]]] = []
    for raw in paths:
        try:
            path = raw.decode("utf-8", errors="strict")
        except UnicodeError:
            return full_plan("unrecognized-path", has_images=True)
        parts = path.split("/")
        if (not path or any(part in ("", ".", "..") for part in parts)
                or "\\" in path or any(ord(c) < 32 or ord(c) == 127 for c in path)):
            return full_plan("unrecognized-path", has_images=True)
        decoded.append((path, parts))
    selected = set()
    for path, parts in decoded:
        if path == "scripts/ci/packages.py":
            return full_plan("package-delivery", has_images=images, image_count=count)
        # The pinned tool installer only runs in the Rust jobs, so a pin change
        # must exercise them before it reaches main.
        if path == "scripts/ci/tools.py":
            return full_plan("pinned-ci-tool", has_images=images, image_count=count)
        # The package installation helper runs only inside the Rust jobs' setup,
        # the Image privacy job and the package transfer job, so a change of it
        # must exercise them before it reaches main.
        if path == "scripts/ci/apt_install.py":
            return full_plan("package-installation-helper", has_images=images, image_count=count)
        # Every Rust job runs its commands under the collector, and the Rust
        # cache action records with it, so a change of it must run them before
        # it reaches main.
        if path == "scripts/ci/metrics.py":
            return full_plan("ci-collector", has_images=images, image_count=count)
        # Linux Rust build jobs run this ELF inspector directly.
        if path == "scripts/ci/libdav1d_elf.py":
            return full_plan("elf-link-check", has_images=images, image_count=count)
        # macOS Rust build job invokes this fail-closed target selector directly.
        if path == "scripts/ci/nextest_targets.py":
            return full_plan("nextest-target-selection", has_images=images, image_count=count)
        if path in (".github/copilot-instructions.md", ".github/workflows/release.yml"):
            selected.add("tooling")
            continue
        if path.startswith(".github/"):
            return full_plan("workflow-or-repository-policy", has_images=images, image_count=count)
        if path in ("scripts/release/sync-release-docs.py", "scripts/release/prepare-post-release.py"):
            selected.update(("tooling", "website"))
            continue
        # Development guidance, hooks, tooling scripts, post-release packaging
        # metadata, and non-markdown development controller files are validated
        # by the guidance check and the tooling suite. Keep packaging/flatpak/**,
        # scripts/release/updater-config.json, and scripts/package-*.sh in
        # full_plan() below.
        if (path.startswith(("scripts/ci/", "scripts/dev/", "scripts/native_qa/",
                             ".agents/", ".codex/", ".claude/", ".githooks/"))
                or (path.startswith("docs/development/")
                    and PurePosixPath(path).suffix not in DOC_SUFFIXES)
                or path in ("scripts/check-agent-guidance.py", "scripts/check-docs-sync.py",
                            "docs/doc-manifest.json",
                            "scripts/gate.py", "scripts/test_gate.py",
                            "scripts/test_rm_hook.py", "scripts/test_claude_rm_hook.py",
                            "packaging/homebrew/gitturtle.rb",
                            "packaging/aur/gitturtle-bin/PKGBUILD",
                            "packaging/aur/gitturtle-bin/.SRCINFO")
                or parts[-1] in ("AGENTS.md", "CLAUDE.md", "GEMINI.md")):
            selected.add("tooling")
        elif path.startswith("website/"):
            selected.add("website")
        elif (path in DOC_NAMES
              or (path.startswith("docs/")
                  and not path.startswith("docs/licenses/")
                  and PurePosixPath(path).suffix in DOC_SUFFIXES)
              or (path.startswith("docs/benchmarks/")
                  and PurePosixPath(path).suffix in BENCHMARK_DATA_SUFFIXES)
              or (path.startswith("crates/app/docs/") and PurePosixPath(path).suffix == ".md")
              or path in ("crates/git-core/README.md", "packaging/aur/README.md")):
            pass  # Guidance and CI policy checks run in the mandatory changes job.
        elif path.startswith(PURE_PRODUCT_PREFIXES) or path in PURE_PRODUCT_FILES:
            # Pure Rust/app/vendor/manifest/asset edits run all product Rust
            # checks without holding a macOS slot on unrelated agent-tooling
            # or website jobs (ci-tests still runs in parallel on Ubuntu).
            selected.add("product")
        else:
            # Includes packaging/release scripts, root configuration, and
            # unknown future inputs: fail closed to full validation.
            return full_plan("product-or-unrecognized-input", has_images=images, image_count=count)
    return {"version": 1, **{lane: lane in selected for lane in LANES},
            "has_images": images, "image_count": count, "reason": "classified-paths", "path_count": len(paths)}


def parse_paths(raw: bytes) -> list[bytes]:
    # --no-renames presents both sides of a move. NUL delimiters preserve spaces,
    # tabs and non-UTF-8 names without interpreting them as shell/log syntax.
    if len(raw) > MAX_INPUT_BYTES or (raw and not raw.endswith(b"\0")):
        raise PolicyError("invalid-or-oversized-diff")
    paths = raw[:-1].split(b"\0") if raw else []
    if len(paths) > MAX_PATHS or any(not path for path in paths):
        raise PolicyError("invalid-or-oversized-diff")
    return paths


def git_read(repository: Path, *arguments: str) -> bytes:
    env = os.environ.copy()
    env.update({"GIT_CONFIG_NOSYSTEM": "1", "GIT_CONFIG_GLOBAL": os.devnull,
                "GIT_OPTIONAL_LOCKS": "0", "GIT_NO_LAZY_FETCH": "1",
                "GIT_TERMINAL_PROMPT": "0"})
    with tempfile.TemporaryFile() as output:
        try:
            subprocess.run(["git", "-c", "core.fsmonitor=false", "-c", "diff.external=",
                            *arguments], cwd=repository, env=env, stdout=output,
                           stderr=subprocess.DEVNULL, check=True, timeout=60)
        except (OSError, subprocess.SubprocessError) as error:
            raise PolicyError("comparison-unavailable") from error
        output.seek(0)
        result = output.read(MAX_INPUT_BYTES + 1)
    if len(result) > MAX_INPUT_BYTES:
        raise PolicyError("comparison-too-large")
    return result


def valid_oid(value: object) -> str:
    if not isinstance(value, str) or not OID.fullmatch(value) or set(value) == {"0"}:
        raise PolicyError("missing-comparison-identity")
    return value


def checkout_identity(repository: Path, checkout_sha: str) -> str:
    expected = valid_oid(checkout_sha)
    actual = git_read(repository, "rev-parse", "HEAD").decode("ascii").strip()
    if actual != expected:
        raise PolicyError("checkout-identity-mismatch")
    return expected


def pull_request_comparisons(repository: Path, event: dict, expected: str) -> list[tuple[str, str]]:
    """The PR head against its merge-base, and the base against the exercised merge commit."""
    pr = event["pull_request"]
    base, head = valid_oid(pr["base"]["sha"]), valid_oid(pr["head"]["sha"])
    parents = git_read(repository, "rev-list", "--parents", "-n", "1", expected).decode("ascii").split()
    if parents != [expected, base, head]:
        raise PolicyError("merge-identity-mismatch")
    merge_base = git_read(repository, "merge-base", base, head).decode("ascii").strip()
    valid_oid(merge_base)
    return [(merge_base, head), (base, expected)]


def compared_paths(repository: Path, comparisons: list[tuple[str, str]], diff_filter: str = "") -> list[bytes]:
    paths = set()
    for before, after in comparisons:
        paths.update(parse_paths(git_read(repository, "diff", "--no-ext-diff", "--no-textconv",
                                         "--name-only", "-z", "--no-renames",
                                         *([f"--diff-filter={diff_filter}"] if diff_filter else []),
                                         before, after, "--")))
    return sorted(paths)


def cache_seed_plan() -> dict:
    return {
        "version": 1,
        "product": True,
        "tooling": False,
        "website": False,
        "has_images": False,
        "image_count": None,
        "reason": "scheduled-cache-seed",
        "path_count": None,
    }


def is_cache_seed(plan: dict) -> bool:
    return plan.get("reason") == "scheduled-cache-seed"


def job_required(job: str, plan: dict) -> bool:
    if is_cache_seed(plan):
        return job in CACHE_SEED_JOBS
    return bool(plan[JOBS[job]])


def classify_checkout(repository: Path, event_name: str, event: dict, checkout_sha: str) -> dict:
    if event_name == "workflow_dispatch":
        return full_plan("manual-full-validation", has_images=False)
    if event_name == "schedule":
        return cache_seed_plan()
    try:
        expected = checkout_identity(repository, checkout_sha)
        if event_name == "pull_request":
            comparisons = pull_request_comparisons(repository, event, expected)
            paths = compared_paths(repository, comparisons)
            non_deleted = compared_paths(repository, comparisons, "d")
            return classify_paths(paths, image_count=paths_image_count(non_deleted))
        elif event_name == "push":
            head = valid_oid(event["after"])
            if (head != expected or event.get("deleted") is not False
                    or event.get("ref") != "refs/heads/main"):
                raise PolicyError("push-identity-mismatch")
            before = event.get("before")
            if before == ZERO_OID:
                return full_plan("main-no-comparison", has_images=False)
            before_oid = valid_oid(before)
            comparisons = [(before_oid, expected)]
            paths = compared_paths(repository, comparisons)
            non_deleted = compared_paths(repository, comparisons, "d")
            classified = classify_paths(paths, image_count=paths_image_count(non_deleted))
            # Preserve classified lanes on main pushes so pure product merges
            # stay within GitHub's 5-macOS concurrency cap (Wave 1:
            # rust-build-macos + Clippy + release-macos = 3/5; Wave 2: 4
            # macos-15 archived test shards + release-macos = 5/5) instead of
            # adding an unrelated macOS agent-tooling job. Workflows,
            # packaging scripts, and unknown inputs already fail closed to
            # full_plan() in classify_paths().
            return classified
        else:
            raise PolicyError("unsupported-event")
    except (PolicyError, KeyError, TypeError, UnicodeError):
        return full_plan("comparison-unavailable-or-inconsistent", has_images=True)


def validate_plan(plan: object) -> dict:
    if (not isinstance(plan, dict)
            or set(plan) != {"version", *LANES, "has_images", "image_count", "reason", "path_count"}):
        raise PolicyError("missing or malformed classification")
    if type(plan["version"]) is not int or plan["version"] != 1:
        raise PolicyError("unknown classification version")
    if any(type(plan[lane]) is not bool for lane in LANES) or type(plan["has_images"]) is not bool:
        raise PolicyError("classification flags must be booleans")
    image_count = plan["image_count"]
    if image_count is not None:
        if type(image_count) is not int or not 0 <= image_count <= MAX_PATHS:
            raise PolicyError("invalid image count")
        if plan["has_images"] != (image_count > 0):
            raise PolicyError("has_images disagrees with image_count")
    count = plan["path_count"]
    if plan["reason"] == "classified-paths":
        if type(count) is not int or not 1 <= count <= MAX_PATHS:
            raise PolicyError("classified paths lack a complete comparison")
        if image_count is None:
            raise PolicyError("classified paths lack an image count")
    elif plan["reason"] == "scheduled-cache-seed":
        if (count is not None or image_count is not None or not plan["product"] or plan["tooling"]
                or plan["website"] or plan["has_images"]):
            raise PolicyError("scheduled cache seed must select product cache lanes only")
    elif count is not None or not all(plan[lane] for lane in LANES):
        raise PolicyError("fallback must require all validation lanes")
    if (plan["reason"] in ("comparison-unavailable-or-inconsistent", "empty-or-oversized-comparison",
                           "unrecognized-path", "event-unavailable", "manual-full-validation",
                           "main-no-comparison")
            and image_count is not None):
        raise PolicyError("fallback or no-comparison plan must not claim an image count")
    if not isinstance(plan["reason"], str) or not re.fullmatch(r"[a-z-]{1,64}", plan["reason"]):
        raise PolicyError("invalid classification reason")
    return plan


def transfer_results(needs: dict) -> list[str]:
    """A line for each Linux package, from the pair of its release leg's answer and the later job's.

    Called once both jobs' results are a success or a justified skip.
    """
    ran = [needs[job]["result"] == "success" for job in (RELEASE_JOB, TRANSFER_JOB)]
    if not any(ran):
        return []  # The product lane did not run, so no package was built.
    if not all(ran):
        raise PolicyError(f"{TRANSFER_JOB}: the release job and the later job did not both run")

    def word(job: str, name: str, side: int) -> str:
        """The word a job handed on under a name when it is one a pair knows; otherwise how a
        refusal names what it found, since a value that is no such word is never printed."""
        outputs = needs[job].get("outputs")
        value = outputs.get(name) if isinstance(outputs, dict) else None
        if isinstance(value, str) and value in {pair[side] for pair in TRANSFER_PAIRS}:
            return value
        return "missing" if value is None or value == "" else "unexpected"

    results = []
    for label in TRANSFER_LABELS:
        pair = word(RELEASE_JOB, f"{label}-eligible", 0), word(TRANSFER_JOB, f"{label}-transfer", 1)
        if pair not in TRANSFER_PAIRS:
            raise PolicyError(f"{TRANSFER_JOB}: {label} is neither an uploaded and verified package nor a held one "
                              f"(eligible: {pair[0]}; transfer: {pair[1]})")
        results.append(f"{TRANSFER_JOB}: {label} {TRANSFER_PAIRS[pair]}")
    return results


KNOWN_JOB_RESULTS = frozenset({"success", "failure", "cancelled", "skipped"})
KNOWN_PRIVACY_STATUSES = frozenset({*PRIVACY_RESULTS, "scan"})


def _safe_enum_repr(value: object, allowed: frozenset[str]) -> str:
    if value is None:
        return "None"
    if isinstance(value, str) and value in allowed:
        return repr(value)
    return "'unexpected'"


def gate(needs: object) -> list[str]:
    if not isinstance(needs, dict) or set(needs) != {"changes", CI_TESTS_JOB, PRIVACY_JOB, *JOBS}:
        raise PolicyError("missing or unexpected job results")
    changes = needs["changes"]
    if not isinstance(changes, dict) or changes.get("result") != "success":
        raise PolicyError("change classification did not succeed")
    try:
        outputs = changes["outputs"]
        plan = validate_plan(json.loads(outputs["plan"]))
        seed = is_cache_seed(plan)
        expected_image_privacy = json.dumps(image_privacy_matrix(plan), separators=(",", ":"))
        if (any(outputs.get(lane) != str(plan[lane]).lower() for lane in LANES)
                or outputs.get("has-images") != str(plan["has_images"]).lower()
                or outputs.get("seed-only") != str(seed).lower()
                or outputs.get("image-privacy-matrix") != expected_image_privacy):
            raise PolicyError("classification outputs disagree")
    except (KeyError, TypeError, json.JSONDecodeError) as error:
        raise PolicyError("missing or malformed classification outputs") from error
    ci_tests = needs[CI_TESTS_JOB]
    ci_tests_result = ci_tests.get("result") if isinstance(ci_tests, dict) else None
    if ci_tests_result == "success":
        results = [f"{CI_TESTS_JOB}: success"]
    elif ci_tests_result == "skipped" and seed:
        results = [f"{CI_TESTS_JOB}: not needed by classification"]
    else:
        safe_result = _safe_enum_repr(ci_tests_result, KNOWN_JOB_RESULTS)
        raise PolicyError(f"{CI_TESTS_JOB}: required result was not successful ({safe_result})")
    for job, lane in JOBS.items():
        entry = needs[job]
        result = entry.get("result") if isinstance(entry, dict) else None
        if result == "success":
            results.append(f"{job}: success")
        elif result == "skipped" and not job_required(job, plan):
            results.append(f"{job}: not needed by classification")
        else:
            safe_result = _safe_enum_repr(result, KNOWN_JOB_RESULTS)
            raise PolicyError(f"{job}: required result was not successful ({safe_result})")
    if not (is_cache_seed(plan) and needs[TRANSFER_JOB].get("result") == "skipped"):
        results += transfer_results(needs)
    entry = needs[PRIVACY_JOB]
    result = entry.get("result") if isinstance(entry, dict) else None
    outputs = entry.get("outputs") if isinstance(entry, dict) else None
    status = outputs.get("status") if isinstance(outputs, dict) else None
    if result == "skipped" and not plan["has_images"]:
        skipped_status = (
            "no-comparison"
            if plan["reason"] in ("manual-full-validation", "scheduled-cache-seed", "main-no-comparison")
            else "no-images"
        )
        results.append(PRIVACY_RESULTS[skipped_status])
    elif result == "success" and isinstance(status, str) and status in PRIVACY_RESULTS:
        results.append(PRIVACY_RESULTS[status])
    else:
        safe_result = _safe_enum_repr(result, KNOWN_JOB_RESULTS)
        safe_status = _safe_enum_repr(status, KNOWN_PRIVACY_STATUSES)
        raise PolicyError(f"{PRIVACY_JOB}: required result was not successful ({safe_result}, {safe_status})")
    return results


WAVE1_JOBS = (
    ("changes", "Changes and CI policy", "policy"),
    (CI_TESTS_JOB, "CI unit tests · ubuntu-24.04", "policy"),
    ("rust-format", "Rust formatting", "product"),
    ("rust-build-macos", "Rust build · macos-15", "product"),
    ("rust-build-ubuntu", "Rust build · ubuntu-24.04", "product"),
    ("rust-build-arch", "Rust build · archlinux", "product"),
    ("rust-clippy", "Rust Clippy · macos-15 / ubuntu-24.04", "product"),
    ("rust-release-macos", "Rust release · macos-26", "product"),
    ("rust-release-linux", "Rust release · ubuntu-24.04 / arm", "product"),
    ("agent-tooling", "Development tooling · macos-15 / ubuntu-24.04", "tooling"),
    ("website", "Website", "website"),
)
WAVE2_JOBS = (
    ("rust-test-macos", "Rust tests · macos-15 · 1–4/4", "product"),
    ("rust-test-ubuntu", "Rust tests · ubuntu-24.04 · 1–4/4", "product"),
    ("rust-test-arch", "Rust tests · archlinux · 1–4/4", "product"),
    ("package-transfer", "Package transfer · ubuntu-24.04 / arm", "product"),
    (PRIVACY_JOB, "Image privacy", "privacy"),
)
SCALAR_NUMBER = re.compile(r"\d{1,7}(?:\.\d{1,3})?\Z")
LINE_SEPARATORS = str.maketrans({"\N{LINE SEPARATOR}": " ", "\N{PARAGRAPH SEPARATOR}": " ", "\x85": " ", "\r": " ", "\n": " "})


def _sanitize_inline(text: str) -> str:
    cleaned = "".join(
        ch for ch in str(text).translate(LINE_SEPARATORS)
        if not (ch < " " or "\x7f" <= ch <= "\x9f")
    )[:240]
    cleaned = html.escape(cleaned, quote=False)
    return cleaned.replace("|", "&#124;").replace("`", "&#96;").replace("##[", "#\\x23[")


def _parse_metric(outputs: object, key: str) -> float | None:
    if not isinstance(outputs, dict):
        return None
    raw = outputs.get(key)
    if not isinstance(raw, str) or not SCALAR_NUMBER.fullmatch(raw):
        return None
    value = float(raw)
    return value if math.isfinite(value) and value >= 0 else None


def _parse_cache_hit(outputs: object, key: str = "cache-hit") -> str | None:
    if not isinstance(outputs, dict):
        return None
    raw = outputs.get(key)
    if raw == "true":
        return "hit"
    if raw == "false":
        return "miss"
    return None


def _format_duration(seconds: float | None) -> str:
    if seconds is None:
        return "—"
    if round(seconds, 1) < 60.0:
        return f"{seconds:.1f}s"
    total = round(seconds)
    mins, secs = divmod(total, 60)
    return f"{mins}m {secs:02d}s"


def _format_cache(hit: str | None, restore_seconds: float | None) -> str | None:
    if hit is None:
        return None
    if restore_seconds is not None:
        return f"{hit} ({_format_duration(restore_seconds)})"
    return hit


def _format_rss(mib: float | None) -> str:
    if mib is None:
        return "—"
    if round(mib) >= 1024:
        return f"{mib / 1024.0:.2f} GiB"
    return f"{mib:.0f} MiB"


def _status_badge(result: object, *, required: bool | None) -> str:
    if result == "success":
        return "✅ success"
    if result == "skipped":
        if required is True:
            return "❌ skipped (required)"
        return "⏭️ skipped"
    if result == "failure":
        return "❌ failure"
    if result == "cancelled":
        return "🚫 cancelled"
    return "⚠️ unknown"


def _try_extract_plan(needs: object) -> dict | None:
    if not isinstance(needs, dict):
        return None
    changes_entry = needs.get("changes")
    if not isinstance(changes_entry, dict):
        return None
    outputs = changes_entry.get("outputs")
    if not isinstance(outputs, dict):
        return None
    raw_plan = outputs.get("plan")
    if not isinstance(raw_plan, str):
        return None
    try:
        return validate_plan(json.loads(raw_plan))
    except (PolicyError, TypeError, ValueError):
        return None


def _job_is_required(job: str, plan: dict | None) -> bool | None:
    if plan is None:
        return None
    if job == "changes":
        return True
    if job == CI_TESTS_JOB:
        return not is_cache_seed(plan)
    if job == PRIVACY_JOB:
        return bool(plan["has_images"])
    if job in JOBS:
        return job_required(job, plan)
    return None


def _linux_enum_pair(outputs: object, suffix: str, allowed: dict[str, str], *, ran: bool,
                     required: bool | None = None) -> str:
    if not ran:
        return "not needed" if required is False else "—"
    items = []
    for label, short in (("linux-x86_64", "x86_64"), ("linux-aarch64", "aarch64")):
        raw = outputs.get(f"{label}-{suffix}") if isinstance(outputs, dict) else None
        if isinstance(raw, str) and raw in allowed:
            word = allowed[raw]
        elif raw is None or raw == "":
            word = "missing"
        else:
            word = "unexpected"
        items.append(f"{short}: {word}")
    return ", ".join(items)


def _wave1_metrics(job: str, result: object, outputs: object, plan: dict | None,
                   *, required: bool | None) -> tuple[str, str, str, str]:
    ran = result == "success"
    seed = is_cache_seed(plan) if plan is not None else False
    if job == "changes":
        detail = f"`{plan['reason']}`" if plan is not None else "classification unavailable"
        return "—", "—", "—", detail
    if job == "rust-clippy":
        mac_cache = _format_cache(
            _parse_cache_hit(outputs, "macos-cache-hit"),
            _parse_metric(outputs, "macos-cache-restore-seconds"),
        )
        lin_cache = _format_cache(
            _parse_cache_hit(outputs, "linux-cache-hit"),
            _parse_metric(outputs, "linux-cache-restore-seconds"),
        )
        cache_parts = ([f"mac: {mac_cache}"] if mac_cache else []) + ([f"lin: {lin_cache}"] if lin_cache else [])
        mac_wall = _parse_metric(outputs, "macos-wall-seconds")
        lin_wall = _parse_metric(outputs, "linux-wall-seconds")
        wall_parts = ([f"mac: {_format_duration(mac_wall)}"] if mac_wall is not None else []) + (
            [f"lin: {_format_duration(lin_wall)}"] if lin_wall is not None else []
        )
        mac_rss = _parse_metric(outputs, "macos-peak-rss-mib")
        lin_rss = _parse_metric(outputs, "linux-peak-rss-mib")
        rss_parts = ([f"mac: {_format_rss(mac_rss)}"] if mac_rss is not None else []) + (
            [f"lin: {_format_rss(lin_rss)}"] if lin_rss is not None else []
        )
        detail = "all-targets `-D warnings`" if ran else ("not needed" if result == "skipped" and required is False else "—")
        return (
            ", ".join(cache_parts) or "—",
            ", ".join(wall_parts) or "—",
            ", ".join(rss_parts) or "—",
            detail,
        )
    if job == "rust-release-linux":
        detail = (
            "seed-only"
            if (ran and seed)
            else _linux_enum_pair(outputs, "eligible", {"true": "eligible", "false": "held"}, ran=ran, required=required)
        )
        return "—", "—", "—", detail
    cache_hit = _parse_cache_hit(outputs)
    cache_display = _format_cache(cache_hit, _parse_metric(outputs, "cache-restore-seconds"))
    wall = _parse_metric(outputs, "wall-seconds")
    comp = _parse_metric(outputs, "compile-seconds")
    rss = _parse_metric(outputs, "peak-rss-mib")
    if wall is not None and comp is not None:
        timing = f"{_format_duration(wall)} (compile {_format_duration(comp)})"
    elif wall is not None:
        timing = _format_duration(wall)
    elif comp is not None:
        timing = f"compile {_format_duration(comp)}"
    else:
        timing = "—"
    if result == "skipped":
        detail = "not needed" if required is False else "—"
    elif ran and seed and cache_hit == "hit":
        detail = "cache hit (seed short-circuit)"
    elif job.startswith("rust-build-"):
        detail = ("cache seed (nextest archive + doctests)" if seed else "nextest archive + doctests") if ran else "—"
    elif job == "rust-release-macos":
        detail = ("cache seed (release + bundle check)" if seed else "release + bundle check") if ran else "—"
    elif job == "rust-format":
        detail = "`cargo fmt --check`" if ran else "—"
    elif job == CI_TESTS_JOB:
        detail = "`scripts/ci/tests`" if ran else "—"
    elif job == "agent-tooling":
        detail = "macOS + Ubuntu tooling" if ran else "—"
    elif job == "website":
        detail = "static site checks" if ran else "—"
    else:
        detail = "—"
    return cache_display or "—", timing, _format_rss(rss), detail


def _wave2_detail(job: str, result: object, outputs: object, plan: dict | None, *, required: bool | None) -> str:
    if job.startswith("rust-test-"):
        if result == "success":
            return "4 archived shards"
        if result == "skipped" and required is False:
            return "not needed"
        return "—"
    if job == TRANSFER_JOB:
        return _linux_enum_pair(
            outputs, "transfer", {"verified": "verified", "held": "held"}, ran=(result == "success"), required=required
        )
    if job == PRIVACY_JOB:
        shards = image_privacy_shards(plan["image_count"]) if plan is not None else None
        if result == "skipped":
            if plan is not None and not plan["has_images"]:
                if plan["reason"] in ("manual-full-validation", "scheduled-cache-seed", "main-no-comparison"):
                    return "NOT scanned (`no-comparison`)"
                return "no added/changed raster images (`no-images`)"
            return "—"
        if result == "failure":
            return "scan failed"
        if result == "cancelled":
            return "cancelled"
        status = outputs.get("status") if isinstance(outputs, dict) else None
        if result == "success" and isinstance(status, str) and status in PRIVACY_RESULTS:
            if status == "scanned":
                suffix = f" ({shards} shard{'s' if shards != 1 else ''})" if shards is not None else ""
                return f"template-scanned; no match{suffix}"
            if status == "no-images":
                return "no added/changed raster images (`no-images`)"
            if status == "unavailable":
                return "NOT scanned (`unavailable` — secret absent)"
            return "NOT scanned (`no-comparison`)"
        return "missing/unexpected status" if result == "success" else "—"
    return "—"


def render_dashboard(needs: object, *, error: str | None = None) -> str:
    """Render a deterministic, offline, sanitized Markdown CI Health Dashboard."""
    if error is None:
        verdict = "✅ PASS"
    else:
        clean_error = _sanitize_inline(error).strip()
        verdict = f"❌ FAIL — {clean_error}" if clean_error else "❌ FAIL"
    lines = ["## CI Health Dashboard", "", f"**Gate verdict:** {verdict}", ""]
    plan = _try_extract_plan(needs)
    if plan is not None:
        seed = is_cache_seed(plan)
        if plan["path_count"] is not None:
            path_display = str(plan["path_count"])
        elif seed:
            path_display = "n/a (scheduled)"
        elif plan["reason"] == "manual-full-validation":
            path_display = "n/a (manual)"
        elif plan["reason"] == "main-no-comparison":
            path_display = "n/a (initial)"
        else:
            path_display = "fallback (full)"
        img_count = plan["image_count"]
        shards = image_privacy_shards(img_count)
        if plan["has_images"]:
            images_display = (
                f"yes ({img_count} file{'s' if img_count != 1 else ''}, {shards} shard{'s' if shards != 1 else ''})"
                if img_count is not None
                else f"yes (fallback, {shards} shards)"
            )
        else:
            images_display = "no (0 files)" if img_count == 0 else "no"
        active_lanes = [lane for lane in LANES if plan[lane]]
        lanes_display = ", ".join(f"`{lane}`" for lane in active_lanes) if active_lanes else "none (policy only)"
        lines += [
            "### Classification",
            "",
            "| Reason | Changed paths | Active lanes | `product` | `tooling` | `website` | `has-images` | `seed-only` |",
            "| --- | ---: | --- | :---: | :---: | :---: | --- | :---: |",
            (
                f"| `{plan['reason']}` | {path_display} | {lanes_display} | "
                f"{'yes' if plan['product'] else 'no'} | {'yes' if plan['tooling'] else 'no'} | "
                f"{'yes' if plan['website'] else 'no'} | {images_display} | {'yes' if seed else 'no'} |"
            ),
            "",
        ]
    else:
        lines += ["### Classification", "", "Classification plan unavailable or malformed.", ""]

    needs_map = needs if isinstance(needs, dict) else {}
    lines += [
        "### Wave 1 — Classification, Build, Clippy, Release & Tooling",
        "",
        "| Job | Lane | Status | Cache | Key timing | Peak RSS | Details |",
        "| --- | --- | --- | :---: | --- | ---: | --- |",
    ]
    for job, title, lane in WAVE1_JOBS:
        entry = needs_map.get(job) if isinstance(needs_map.get(job), dict) else {}
        result = entry.get("result")
        outputs = entry.get("outputs")
        req = _job_is_required(job, plan)
        badge = _status_badge(result, required=req)
        cache_col, timing_col, rss_col, detail_col = _wave1_metrics(job, result, outputs, plan, required=req)
        lines.append(f"| {title} | `{lane}` | {badge} | {cache_col} | {timing_col} | {rss_col} | {detail_col} |")

    lines += [
        "",
        "### Wave 2 — Test Shards, Package Transfer & Image Privacy",
        "",
        "| Job | Lane | Status | Details |",
        "| --- | --- | --- | --- |",
    ]
    for job, title, lane in WAVE2_JOBS:
        entry = needs_map.get(job) if isinstance(needs_map.get(job), dict) else {}
        result = entry.get("result")
        outputs = entry.get("outputs")
        req = _job_is_required(job, plan)
        badge = _status_badge(result, required=req)
        detail_col = _wave2_detail(job, result, outputs, plan, required=req)
        lines.append(f"| {title} | `{lane}` | {badge} | {detail_col} |")

    lines.append("")
    return "\n".join(lines)


def _summary_target(cli_summary: Path | None) -> Path | None:
    if cli_summary is not None:
        return cli_summary
    if os.environ.get("QUALITY_GATE_SUMMARY") == "true":
        env_path = os.environ.get("GITHUB_STEP_SUMMARY", "").strip()
        if env_path:
            return Path(env_path)
    return None


def _append_summary(path: Path | None, markdown: str) -> None:
    if path is None:
        return
    with path.open("a", encoding="utf-8") as stream:
        stream.write(markdown)
        if not markdown.endswith("\n"):
            stream.write("\n")


def load_json(path: Path) -> object:
    with path.open("rb") as stream:
        raw = stream.read(MAX_INPUT_BYTES + 1)
    if len(raw) > MAX_INPUT_BYTES:
        raise PolicyError("JSON input exceeds limit")
    return json.loads(raw)


def main() -> int:
    parser = argparse.ArgumentParser(description=__doc__)
    sub = parser.add_subparsers(dest="command", required=True)
    classify = sub.add_parser("classify", help="classify the checked-out Actions event; uncertainty runs everything")
    classify.add_argument("--repository", type=Path, default=Path("."))
    classify.add_argument("--output", type=Path, help="write fixed boolean flags and plan to GITHUB_OUTPUT")
    gate_parser = sub.add_parser("gate", help="validate JSON from the NEEDS_JSON environment variable")
    gate_parser.add_argument("--summary", type=Path, help="append Markdown CI Health Dashboard to this file")
    args = parser.parse_args()
    summary_path = _summary_target(args.summary) if args.command == "gate" else None
    parsed_needs: object = None
    try:
        if args.command == "classify":
            try:
                event = load_json(Path(os.environ["GITHUB_EVENT_PATH"]))
                plan = classify_checkout(args.repository, os.environ.get("GITHUB_EVENT_NAME", ""),
                                         event, os.environ.get("GITHUB_SHA", ""))
            except (KeyError, OSError, ValueError):
                plan = full_plan("event-unavailable")
            serialized = json.dumps(plan, separators=(",", ":"), sort_keys=True)
            print(serialized)
            if args.output:
                seed = is_cache_seed(plan)
                image_privacy_mat = json.dumps(image_privacy_matrix(plan), separators=(",", ":"))
                with args.output.open("a", encoding="utf-8") as output:
                    for lane in LANES:
                        output.write(f"{lane}={str(plan[lane]).lower()}\n")
                    output.write(f"has-images={str(plan['has_images']).lower()}\n")
                    output.write(f"seed-only={str(seed).lower()}\n")
                    output.write(f"image-privacy-matrix={image_privacy_mat}\n")
                    output.write(f"plan={serialized}\n")
        else:
            raw = os.environ.get("NEEDS_JSON", "")
            if len(raw.encode("utf-8")) > MAX_INPUT_BYTES:
                raise PolicyError("job results exceed limit")
            parsed_needs = json.loads(raw)
            results = gate(parsed_needs)
            _append_summary(summary_path, render_dashboard(parsed_needs))
            for result in results:
                print(result)
    except (PolicyError, OSError, ValueError) as error:
        if summary_path is not None:
            try:
                _append_summary(summary_path, render_dashboard(parsed_needs, error=str(error)))
            except OSError:
                pass
        print(f"CI policy failed: {error}", file=sys.stderr)
        return 1
    return 0


if __name__ == "__main__":
    sys.exit(main())
