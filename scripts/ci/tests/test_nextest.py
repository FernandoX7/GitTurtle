"""Pinned cargo-nextest installation and the Quality tests-step policy; no network required."""

import contextlib
import email.message
import importlib.util
import hashlib
import io
import os
from pathlib import Path
import re
import socket
import stat
import subprocess
import sys
import tarfile
import tempfile
import tomllib
from types import SimpleNamespace
import unittest
from unittest import mock
import urllib.error
import urllib.parse
import urllib.request
import urllib.response


ROOT = Path(__file__).resolve().parents[3]
SPEC = importlib.util.spec_from_file_location("ci_tools", ROOT / "scripts/ci/tools.py")
tools = importlib.util.module_from_spec(SPEC)
SPEC.loader.exec_module(tools)


def archive(members):
    buffer = io.BytesIO()
    with tarfile.open(fileobj=buffer, mode="w:gz") as tar:
        for name, data, kind in members:
            info = tarfile.TarInfo(name)
            info.type = kind
            if kind == tarfile.SYMTYPE:
                info.linkname = "/bin/sh"
            else:
                info.size = len(data)
            tar.addfile(info, io.BytesIO(data) if kind != tarfile.SYMTYPE else None)
    return buffer.getvalue()


RELEASE_HOST = "github.com"
ASSET_HOST = "release-assets.githubusercontent.com"
# What a release download is answered with: a redirect to a signed asset URL.
SIGNED_ASSET = f"https://{ASSET_HOST}/github-production-release-asset/1/2?sp=r&sig=SIGNED&skoid=KEY"
REDIRECT = (302, {"Location": SIGNED_ASSET}, b"")


class Transport:
    """Every HTTPS request `download` makes, answered by host with no network: (status, headers, body) or an error."""

    def __init__(self, answers):
        self.answers, self.requests = answers, []

    def __call__(self, request):
        self.requests.append(request)
        answer = self.answers[urllib.parse.urlsplit(request.full_url).hostname]
        if isinstance(answer, BaseException):
            raise answer
        status, headers, body = answer
        message = email.message.Message()
        for name, value in headers.items():
            message[name] = value
        response = urllib.response.addinfourl(io.BytesIO(body), message, request.full_url, status)
        response.msg = "status"
        return response

    def hosts(self):
        return [urllib.parse.urlsplit(request.full_url).hostname for request in self.requests]

    @contextlib.contextmanager
    def installed(self):
        with mock.patch.object(urllib.request.HTTPSHandler, "https_open", self), \
                mock.patch.object(urllib.request, "getproxies", return_value={}):
            yield self


def uncommented(text):
    return "\n".join(line for line in text.splitlines() if not line.lstrip().startswith("#"))


def quality_job_steps(name):
    text = (ROOT / ".github/workflows/quality.yml").read_text(encoding="utf-8")
    job = re.split(r"\n  [a-z][a-z0-9-]*:\n", text.split(f"\n  {name}:\n", 1)[1], maxsplit=1)[0]
    return job, job.split("\n      - ")[1:]


def job_header(job, key):
    """A job-level block (`if`, `env`, `strategy`) up to the next job-level key."""
    return re.search(rf"^    {key}:.*\n(?:      .*\n)*", job, re.M).group(0)


def step_index(steps, markers):
    return {
        name: next(i for i, step in enumerate(steps) if marker in uncommented(step))
        for name, marker in markers.items()
    }


def matrix_include_entries(job):
    """Parse matrix `include:` entries into a list of dicts, or None if not an `include:` matrix."""
    strategy = job_header(job, "strategy")
    if "        include:\n" not in strategy:
        return None
    block = strategy.split("        include:\n", 1)[1]
    entries = []
    for raw in block.splitlines():
        if raw.startswith("          - "):
            entries.append({})
            key, value = raw[len("          - "):].split(": ", 1)
            entries[-1][key.strip()] = value.strip()
        elif raw.startswith("            ") and entries:
            key, value = raw.strip().split(": ", 1)
            entries[-1][key.strip()] = value.strip()
    return entries


def matrix_axis(job, key):
    """One matrix axis, written as an inline list or collected from `include:` entries."""
    entries = matrix_include_entries(job)
    if entries is not None:
        return list(dict.fromkeys(entry[key] for entry in entries))
    found = re.findall(rf"^        {key}: \[(.*)\]$", job_header(job, "strategy"), re.M)
    if len(found) != 1:
        raise AssertionError(f"matrix axis {key} is not one inline list")
    return [item.strip() for item in found[0].split(",")]


def leg_names(job):
    """The names GitHub gives the job's legs: expanded from `include:` or inline axes."""
    template = re.search(r"^    name: (.+)$", job, re.M).group(1)
    entries = matrix_include_entries(job)
    if entries is not None:
        names = []
        for entry in entries:
            rendered = template
            for key, value in entry.items():
                rendered = rendered.replace(f"${{{{ matrix.{key} }}}}", value)
            names.append(rendered)
        return names
    names = [template]
    for axis in dict.fromkeys(re.findall(r"\$\{\{ matrix\.([a-z-]+) \}\}", names[0])):
        names = [name.replace(f"${{{{ matrix.{axis} }}}}", value) for name in names for value in matrix_axis(job, axis)]
    return names


def step_conditions(steps):
    """Each conditional step's `if`, by the step's name."""
    conditions = {}
    for step in steps:
        found = re.findall(r"^        if: (.*)$", step, re.M)
        if found:
            (conditions[re.match(r"name: (.*)", step).group(1)],) = found
    return conditions


# Build-once jobs and their downstream 4-shard test matrices: 4 macOS, 4 Ubuntu, 4 Arch.
BUILD_JOBS = ("rust-build-macos", "rust-build-ubuntu", "rust-build-arch")
TEST_LEGS = {
    "rust-test-macos": [f"Rust tests · macos-15 · {shard}/4" for shard in range(1, 5)],
    "rust-test-ubuntu": [f"Rust tests · ubuntu-24.04 · {shard}/4" for shard in range(1, 5)],
    "rust-test-arch": [f"Rust tests · archlinux · {shard}/4" for shard in range(1, 5)],
}
TEST_BUILD_PARENT = {
    "rust-test-macos": "rust-build-macos",
    "rust-test-ubuntu": "rust-build-ubuntu",
    "rust-test-arch": "rust-build-arch",
}
ARCHIVE_BUILD_LINUX = (
    'python3 scripts/ci/metrics.py measure --name test-build --directory "$RUNNER_TEMP/ci-metrics" -- '
    'cargo nextest archive --locked --workspace --lib --bins --tests --timings --archive-format tar-zst '
    '--archive-file "$RUNNER_TEMP/nextest-bundle/nextest-archive.tar.zst"'
)
ARCHIVE_BUILD_MACOS_CMD = (
    'python3 scripts/ci/metrics.py measure --name test-build --directory "$RUNNER_TEMP/ci-metrics" -- '
    'cargo nextest archive --locked "${NEXTEST_TARGETS[@]}" --timings --archive-format tar-zst '
    '--archive-file "$RUNNER_TEMP/nextest-bundle/nextest-archive.tar.zst"'
)
PARTITIONED_TESTS = ('python3 scripts/ci/metrics.py measure --name tests --directory "$RUNNER_TEMP/ci-metrics" -- '
                     'cargo-nextest nextest run --archive-file "$RUNNER_TEMP/nextest-bundle/nextest-archive.tar.zst" '
                     '--workspace-remap "$GITHUB_WORKSPACE" -P ci --no-fail-fast --partition "hash:$SHARD/4"')
WARM_SEED_SKIP = "needs.changes.outputs.seed-only != 'true' || steps.setup.outputs.cache-hit != 'true'"
NOT_SEED = "needs.changes.outputs.seed-only != 'true'"
SHARD_ARTIFACT = ("ci-diagnostics-${{ github.job }}-${{ runner.os }}-${{ runner.arch }}-shard-${{ matrix.shard }}-"
                  "${{ github.run_id }}-${{ github.run_attempt }}")


class InstallerTests(unittest.TestCase):
    def test_pins_are_exact_versioned_release_archives(self):
        self.assertRegex(tools.NEXTEST_VERSION, r"^\d+\.\d+\.\d+$")
        self.assertEqual(set(tools.NEXTEST_ARCHIVES), {("Linux", "X64"), ("macOS", "ARM64")})
        self.assertTrue(tools.NEXTEST_RELEASE.startswith("https://github.com/nextest-rs/nextest/releases/download/"))
        self.assertIn(f"cargo-nextest-{tools.NEXTEST_VERSION}/", tools.NEXTEST_RELEASE)
        for name, sha256 in tools.NEXTEST_ARCHIVES.values():
            self.assertTrue(name.startswith(f"cargo-nextest-{tools.NEXTEST_VERSION}-") and name.endswith(".tar.gz"))
            self.assertRegex(sha256, r"^[0-9a-f]{64}$")

    def test_verified_member_returns_the_executable_only_for_the_pinned_digest(self):
        data = archive([("cargo-nextest", b"binary", tarfile.REGTYPE)])
        digest = hashlib.sha256(data).hexdigest()
        self.assertEqual(tools.verified_member(data, digest, "cargo-nextest"), b"binary")
        with self.assertRaisesRegex(tools.ToolError, "checksum mismatch"):
            tools.verified_member(data + b"x", digest, "cargo-nextest")

    def test_missing_or_linked_member_is_refused(self):
        for members in ([("other", b"x", tarfile.REGTYPE)], [("cargo-nextest", b"", tarfile.SYMTYPE)]):
            data = archive(members)
            with self.subTest(members=members[0][0]), self.assertRaises(tools.ToolError):
                tools.verified_member(data, hashlib.sha256(data).hexdigest(), "cargo-nextest")
        with self.assertRaises(tools.ToolError):
            tools.verified_member(b"not a tarball", hashlib.sha256(b"not a tarball").hexdigest(), "cargo-nextest")

    def test_download_is_one_anonymous_request_and_an_oversized_body_is_refused(self):
        url = tools.NEXTEST_RELEASE + "archive.tar.gz"
        with Transport({RELEASE_HOST: REDIRECT, ASSET_HOST: (200, {}, b"abc")}).installed() as transport:
            self.assertEqual(tools.download(url, limit=3), b"abc")
        self.assertEqual(transport.hosts(), [RELEASE_HOST, ASSET_HOST])
        # No token and no header of ours on either hop.
        for request in transport.requests:
            self.assertEqual({name.lower() for name in {**request.headers, **request.unredirected_hdrs}} - {"host", "user-agent"}, set())
        with Transport({RELEASE_HOST: (200, {}, b"abcd")}).installed() as transport:
            with self.assertRaisesRegex(tools.ToolError, "size limit"):
                tools.download(url, limit=3)
        self.assertEqual(len(transport.requests), 1)
        self.assertFalse(hasattr(tools, "ATTEMPTS"))

    def test_one_failed_request_is_not_followed_by_a_second(self):
        url = tools.NEXTEST_RELEASE + "archive.tar.gz"
        for answers, hosts in (
                ({RELEASE_HOST: (504, {}, b"")}, [RELEASE_HOST]),
                ({RELEASE_HOST: urllib.error.URLError(ConnectionResetError("reset"))}, [RELEASE_HOST]),
                ({RELEASE_HOST: TimeoutError("timed out")}, [RELEASE_HOST]),
                # One request a hop: the redirect's target fails and nothing is asked again.
                ({RELEASE_HOST: REDIRECT, ASSET_HOST: (504, {}, b"")}, [RELEASE_HOST, ASSET_HOST]),
                ({RELEASE_HOST: REDIRECT, ASSET_HOST: (500, {}, b"")}, [RELEASE_HOST, ASSET_HOST])):
            with self.subTest(answers=answers), Transport(answers).installed() as transport:
                with self.assertRaises(tools.ToolError):
                    tools.download(url)
                self.assertEqual(transport.hosts(), hosts)

    def test_a_failure_names_the_failing_hops_host_and_status_or_error_class_and_never_a_query(self):
        url = tools.NEXTEST_RELEASE + "archive.tar.gz"
        unresolved = urllib.error.URLError(socket.gaierror(-2, "Name or service not known"))
        for answers, message in (
                ({RELEASE_HOST: REDIRECT, ASSET_HOST: (504, {}, b"")}, f"tool download failed: HTTP 504 from {ASSET_HOST}"),
                ({RELEASE_HOST: (504, {}, b"")}, f"tool download failed: HTTP 504 from {RELEASE_HOST}"),
                ({RELEASE_HOST: REDIRECT, ASSET_HOST: unresolved}, f"tool download failed: gaierror from {ASSET_HOST}"),
                ({RELEASE_HOST: unresolved}, f"tool download failed: gaierror from {RELEASE_HOST}"),
                ({RELEASE_HOST: REDIRECT, ASSET_HOST: TimeoutError("timed out")}, f"tool download failed: TimeoutError from {ASSET_HOST}"),
                # A reason that is text and not an error: the error's own class.
                ({RELEASE_HOST: urllib.error.URLError(f"unknown url type: {SIGNED_ASSET}")}, f"tool download failed: URLError from {RELEASE_HOST}"),
                # A host that is no hostname is not printed either.
                ({RELEASE_HOST: (302, {"Location": "https://bad_host/x?sig=SIGNED"}, b""), "bad_host": (504, {}, b"")},
                 "tool download failed: HTTP 504 from an unnamed host")):
            with self.subTest(message=message), Transport(answers).installed():
                with self.assertRaises(tools.ToolError) as failed:
                    tools.download(url)
                self.assertEqual(str(failed.exception), message)
                for leaked in ("?", "SIGNED", "sig=", "github-production-release-asset"):
                    self.assertNotIn(leaked, str(failed.exception))
        # The step's own line is that message and nothing more.
        with Transport({RELEASE_HOST: REDIRECT, ASSET_HOST: (504, {}, b"")}).installed(), \
                contextlib.redirect_stdout(io.StringIO()) as output, contextlib.redirect_stderr(io.StringIO()) as errors:
            status = tools.main(["install-nextest", "--directory", "unused", "--os", "Linux", "--arch", "X64"])
        self.assertEqual((status, output.getvalue(), errors.getvalue()),
                         (1, "", f"error: tool download failed: HTTP 504 from {ASSET_HOST}\n"))

    ARCHIVE = "cargo-nextest-test.tar.gz"
    VERSION_LINE = f"cargo-nextest {tools.NEXTEST_VERSION} (abc 2026-09-21)"

    ARCHIVE_BYTES = archive([("cargo-nextest", b"#!/bin/sh\n", tarfile.REGTYPE)])

    def archive_bytes(self):
        return self.ARCHIVE_BYTES

    def install(self, directory, version_output, platform=("Linux", "X64"), returncode=0, *, cache=None, fetched=None):
        """One install with the pin set to a small archive; `cache` is the --archive-cache, `fetched` what a fetch returns."""
        data = self.archive_bytes()
        pins = {platform: (self.ARCHIVE, hashlib.sha256(data).hexdigest())}
        completed = subprocess.CompletedProcess([], returncode, stdout=version_output, stderr="")
        path_file = Path(directory) / "github-path"
        arguments = [] if cache is None else ["--archive-cache", str(cache)]
        with mock.patch.object(tools, "NEXTEST_ARCHIVES", pins), \
                mock.patch.object(tools, "download", return_value=data if fetched is None else fetched) as download, \
                mock.patch.object(tools.subprocess, "run", return_value=completed) as run, \
                contextlib.redirect_stdout(io.StringIO()) as output, contextlib.redirect_stderr(io.StringIO()) as errors:
            status = tools.main(["install-nextest", "--directory", str(Path(directory) / "bin"),
                                 "--path-file", str(path_file), "--os", "Linux", "--arch", "X64", *arguments])
        return SimpleNamespace(status=status, path_file=path_file, run=run, download=download, output=output.getvalue(),
                               errors=errors.getvalue(), data=data, sha256=pins[platform][1])

    def tree(self, directory):
        """Every path under a directory, with a link's target or a file's bytes."""
        return {str(path.relative_to(directory)): (os.readlink(path) if path.is_symlink() else path.read_bytes() if path.is_file() else None)
                for path in sorted(Path(directory).rglob("*"))}

    def test_a_restored_archive_is_verified_and_used_with_no_request(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            cache = Path(directory) / "cargo/registry/archives"
            cache.mkdir(parents=True)
            (cache / self.ARCHIVE).write_bytes(self.archive_bytes())
            before = self.tree(cache)
            result = self.install(directory, self.VERSION_LINE + "\n", cache=cache)
            self.assertEqual((result.status, result.errors), (0, ""))
            result.download.assert_not_called()
            self.assertEqual(result.output, f"{self.VERSION_LINE}; {self.ARCHIVE} sha256 {result.sha256}; archive from: cache\n")
            # The executable is unpacked where --directory says, and the cache still holds the archive alone.
            self.assertEqual((Path(directory) / "bin/cargo-nextest").read_bytes(), b"#!/bin/sh\n")
            self.assertEqual(self.tree(cache), before)
            self.assertEqual(list(before), [self.ARCHIVE])

    def test_a_miss_is_one_fetch_whose_verified_archive_is_stored_by_rename_for_the_next_run(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            cache = Path(directory) / "cargo/registry/archives"
            with mock.patch.object(tools.os, "rename", wraps=os.rename) as rename:
                first = self.install(directory, self.VERSION_LINE + "\n", cache=cache)
            self.assertEqual((first.status, first.errors), (0, ""))
            first.download.assert_called_once_with(tools.NEXTEST_RELEASE + self.ARCHIVE)
            self.assertEqual(first.output, f"{self.VERSION_LINE}; {self.ARCHIVE} sha256 {first.sha256}; archive from: fetch\n")
            # The archive and nothing else: no executable and no temporary file.
            self.assertEqual(self.tree(cache), {self.ARCHIVE: first.data})
            self.assertEqual([call.args for call in rename.call_args_list], [(f".{self.ARCHIVE}.partial", self.ARCHIVE)])
            self.assertTrue(all(call.kwargs["src_dir_fd"] == call.kwargs["dst_dir_fd"] for call in rename.call_args_list))
            second = self.install(directory, self.VERSION_LINE + "\n", cache=cache)
            second.download.assert_not_called()
            self.assertTrue(second.output.endswith("; archive from: cache\n"))
            # A temporary file that a killed run left is replaced, never trusted.
            (cache / self.ARCHIVE).unlink()
            (cache / f".{self.ARCHIVE}.partial").write_bytes(b"half")
            self.assertEqual(self.install(directory, self.VERSION_LINE + "\n", cache=cache).status, 0)
            self.assertEqual(self.tree(cache), {self.ARCHIVE: first.data})

    def test_a_fetched_archive_with_another_digest_is_never_stored(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            cache = Path(directory) / "cargo/registry/archives"
            result = self.install(directory, self.VERSION_LINE + "\n", cache=cache, fetched=self.archive_bytes() + b"x")
            self.assertEqual(result.status, 1)
            self.assertRegex(result.errors, rf"^error: checksum mismatch for fetched archive {re.escape(self.ARCHIVE)}: "
                                            rf"expected {result.sha256}, got [0-9a-f]{{64}}\n$")
            self.assertEqual(self.tree(directory), {})
            # Without a cache directory nothing is stored anywhere, as before.
            plain = self.install(directory, self.VERSION_LINE + "\n")
            self.assertEqual(plain.status, 0)
            plain.download.assert_called_once()
            self.assertTrue(plain.output.endswith("; archive from: fetch\n"))
            self.assertEqual(sorted(self.tree(directory)), ["bin", "bin/cargo-nextest", "github-path"])

    def test_a_cached_archive_that_is_not_the_pinned_regular_file_fails_by_name_and_is_left_as_it_is(self):
        good = self.archive_bytes()

        def wrong_digest(path, base):
            path.write_bytes(good + b"x")

        def link(path, base):
            (base / "elsewhere.tar.gz").write_bytes(good)
            path.symlink_to(base / "elsewhere.tar.gz")

        def dangling(path, base):
            path.symlink_to(base / "missing.tar.gz")

        def directory_there(path, base):
            path.mkdir()

        def oversized(path, base):
            path.write_bytes(good)

        name = re.escape(self.ARCHIVE)
        cases = {
            "another digest": (wrong_digest, rf"checksum mismatch for cached archive {name}, which is left in place: "
                                             r"expected [0-9a-f]{64}, got [0-9a-f]{64}", None),
            "a link to the pinned archive": (link, rf"cached archive {name} is a link or cannot be opened: ELOOP", None),
            "a dangling link": (dangling, rf"cached archive {name} is a link or cannot be opened: ELOOP", None),
            "a directory": (directory_there, rf"cached archive {name} is not a regular file", None),
            "an oversized file": (oversized, rf"cached archive {name} exceeds its size limit", len(good) - 1),
        }
        for label, (place, message, limit) in cases.items():
            with self.subTest(case=label), tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
                base = Path(directory)
                cache = base / "cargo/registry/archives"
                cache.mkdir(parents=True)
                place(cache / self.ARCHIVE, base)
                before = self.tree(base)
                with mock.patch.object(tools, "MAX_ARCHIVE", limit or tools.MAX_ARCHIVE), \
                        mock.patch.object(tools.tarfile, "open") as parsed, \
                        mock.patch.object(tools.hashlib, "sha256", wraps=hashlib.sha256) as hashed:
                    result = self.install(directory, self.VERSION_LINE + "\n", cache=cache)
                self.assertEqual(result.status, 1)
                self.assertRegex(result.errors, rf"^error: {message}\n$")
                # Not replaced by a fetch, not parsed, and nothing written or removed.
                result.download.assert_not_called()
                parsed.assert_not_called()
                self.assertEqual(self.tree(base), before)
                self.assertFalse(result.path_file.exists())
                # Only the regular file within the bound was read as far as its hash.
                self.assertEqual(hashed.call_count > 1, label == "another digest")

    # The installer as the step runs it, in a process of its own, with a fetch replaced by a refusal.
    ISOLATED_INSTALL = ("import importlib.util, sys\n"
                        "spec = importlib.util.spec_from_file_location('ci_tools', sys.argv[1])\n"
                        "tools = importlib.util.module_from_spec(spec)\n"
                        "spec.loader.exec_module(tools)\n"
                        "def refuse(*_, **__):\n"
                        "    raise SystemExit('a request was made')\n"
                        "tools.download = refuse\n"
                        "sys.exit(tools.main(sys.argv[2:]))\n")
    # Seconds the whole install may take before it counts as blocked; it needs well under one.
    FIFO_DEADLINE = 30

    def test_a_fifo_under_the_cached_archives_name_fails_by_name_and_never_blocks_the_step(self):
        # Opened for reading without O_NONBLOCK, a FIFO that nothing writes to blocks until the job's time limit.
        # The install therefore runs in a process of its own under a deadline: an open that blocks fails this test
        # when the deadline passes and the process is killed, and can never hang the suite.
        name = tools.NEXTEST_ARCHIVES[("Linux", "X64")][0]
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            base = Path(directory)
            cache = base / "cargo/registry/archives"
            cache.mkdir(parents=True)
            os.mkfifo(cache / name)
            before = self.tree(base)
            command = [sys.executable, "-I", "-B", "-c", self.ISOLATED_INSTALL, str(ROOT / "scripts/ci/tools.py"), "install-nextest",
                       "--directory", str(base / "bin"), "--path-file", str(base / "github-path"), "--os", "Linux", "--arch", "X64",
                       "--archive-cache", str(cache)]
            try:
                result = subprocess.run(command, stdin=subprocess.DEVNULL, capture_output=True, text=True, timeout=self.FIFO_DEADLINE)
            except subprocess.TimeoutExpired:
                self.fail(f"the install was still running after {self.FIFO_DEADLINE} s: opening the FIFO blocked")
            self.assertEqual((result.returncode, result.stdout, result.stderr),
                             (1, "", f"error: cached archive {name} is not a regular file\n"))
            # Left as it is: still the FIFO, with nothing written beside it and no executable unpacked.
            self.assertTrue(stat.S_ISFIFO(os.lstat(cache / name).st_mode))
            self.assertEqual(self.tree(base), before)

    def test_the_archive_cache_must_be_a_named_directory_of_its_own(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            base = Path(directory)
            (base / "real").mkdir()
            (base / "real" / self.ARCHIVE).write_bytes(self.archive_bytes())
            (base / "alias").symlink_to(base / "real")
            result = self.install(directory, self.VERSION_LINE + "\n", cache=base / "alias")
            # Linux answers ENOTDIR for a link opened as a directory without following it, macOS ELOOP.
            self.assertEqual(result.status, 1)
            self.assertRegex(result.errors, r"^error: archive cache is not a directory of its own: (ENOTDIR|ELOOP)\n$")
            result.download.assert_not_called()
            # An empty value is a setup that exported no directory: it never means "fetch every time".
            result = self.install(directory, self.VERSION_LINE + "\n", cache="")
            self.assertEqual(result.status, 1)
            self.assertIn("archive cache directory is empty", result.errors)
            result.download.assert_not_called()

    def test_install_adds_the_directory_to_path_only_after_cargo_resolves_the_pin(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            result = self.install(directory, f"cargo-nextest {tools.NEXTEST_VERSION} (abc 2026-09-21)\n")
            self.assertEqual(result.status, 0)
            binary = Path(directory) / "bin/cargo-nextest"
            self.assertEqual(binary.read_bytes(), b"#!/bin/sh\n")
            self.assertTrue(binary.stat().st_mode & 0o111)
            self.assertEqual(result.path_file.read_text(), f"{binary.parent.resolve()}\n")
            self.assertEqual(result.run.call_args.args[0], ["cargo", "nextest", "--version"])
            self.assertTrue(result.run.call_args.kwargs["env"]["PATH"].startswith(str(binary.parent.resolve())))

    def test_a_different_resolved_version_or_platform_fails_without_touching_path(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            result = self.install(directory, "cargo-nextest 0.9.100 (old)\n")
            self.assertEqual(result.status, 1)
            self.assertFalse(result.path_file.exists())
            result = self.install(directory, "", returncode=101)
            self.assertEqual(result.status, 1)
            result = self.install(directory, "", platform=("Linux", "ARM64"))
            self.assertEqual(result.status, 1)
            self.assertFalse(result.path_file.exists())

    def test_offline_direct_and_copy_archive_modes_enforce_pin_without_cargo_or_network(self):
        with tempfile.TemporaryDirectory(dir=ROOT / "scripts/ci/tests") as directory:
            base = Path(directory)
            cache = base / "cache"
            bundle = base / "bundle"
            data = self.archive_bytes()
            pins = {("Linux", "X64"): (self.ARCHIVE, hashlib.sha256(data).hexdigest())}
            completed = subprocess.CompletedProcess([], 0, self.VERSION_LINE + "\n", "")
            path_file = base / "github-path"
            # --copy-archive stages the verified archive into bundle alongside cache.
            with mock.patch.dict(tools.NEXTEST_ARCHIVES, pins, clear=True), \
                    mock.patch.object(tools, "download", return_value=data) as download, \
                    mock.patch.object(tools.subprocess, "run", return_value=completed) as run, \
                    contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()):
                status = tools.main(["install-nextest", "--directory", str(base / "bin1"),
                                     "--path-file", str(path_file), "--archive-cache", str(cache),
                                     "--copy-archive", str(bundle), "--os", "Linux", "--arch", "X64"])
            self.assertEqual(status, 0)
            download.assert_called_once()
            self.assertEqual(run.call_args.args[0], ["cargo", "nextest", "--version"])
            self.assertEqual((bundle / self.ARCHIVE).read_bytes(), data)
            # --offline --direct installs from bundle with zero network fetch and verifies binary directly.
            with mock.patch.dict(tools.NEXTEST_ARCHIVES, pins, clear=True), \
                    mock.patch.object(tools, "download", side_effect=AssertionError("offline must not fetch")), \
                    mock.patch.object(tools.subprocess, "run", return_value=completed) as run, \
                    contextlib.redirect_stdout(io.StringIO()) as out, contextlib.redirect_stderr(io.StringIO()):
                status = tools.main(["install-nextest", "--directory", str(base / "bin2"),
                                     "--archive-cache", str(bundle), "--offline", "--direct",
                                     "--os", "Linux", "--arch", "X64"])
            self.assertEqual(status, 0)
            self.assertIn("archive from: cache", out.getvalue())
            self.assertEqual(run.call_args.args[0], [str((base / "bin2/cargo-nextest").resolve()), "nextest", "--version"])
            # --offline fails closed when archive is absent.
            empty = base / "empty"
            empty.mkdir()
            with mock.patch.dict(tools.NEXTEST_ARCHIVES, pins, clear=True), \
                    mock.patch.object(tools, "download", side_effect=AssertionError("offline must not fetch")), \
                    contextlib.redirect_stdout(io.StringIO()), contextlib.redirect_stderr(io.StringIO()) as err:
                status = tools.main(["install-nextest", "--directory", str(base / "bin3"),
                                     "--archive-cache", str(empty), "--offline", "--direct",
                                     "--os", "Linux", "--arch", "X64"])
            self.assertEqual(status, 1)
            self.assertIn("--offline refuses network fetch", err.getvalue())


class WorkflowPolicyTests(unittest.TestCase):
    def test_build_jobs_archive_once_run_doctests_upload_ephemeral_bundle_and_finish(self):
        for name in BUILD_JOBS:
            with self.subTest(job=name):
                job, steps = quality_job_steps(name)
                markers = {
                    "refs": "git pack-refs --all --no-prune",
                    "setup": "uses: ./.github/actions/setup-rust\n        with:\n          profile: debug",
                    "install": "scripts/ci/tools.py install-nextest",
                    "archive": "cargo nextest archive",
                    "doctests": "--name doctests ",
                    "upload": "name: nextest-bundle-",
                    "finish": "phase: finish",
                }
                if name in ("rust-build-ubuntu", "rust-build-arch"):
                    markers["elf"] = "scripts/ci/libdav1d_elf.py"
                    markers["cargo"] = "nextest-bundle/cargo.gz"
                index = step_index(steps, markers)
                expected_order = (
                    ["refs", "setup", "install", "archive", "elf", "doctests", "cargo", "upload", "finish"]
                    if name in ("rust-build-ubuntu", "rust-build-arch")
                    else ["refs", "setup", "install", "archive", "doctests", "upload", "finish"]
                )
                self.assertEqual(sorted(index, key=index.get), expected_order)
                self.assertNotIn("cargo clippy", job)
                self.assertNotIn("cargo nextest run", job)
                if name == "rust-build-macos":
                    archive_step = uncommented(steps[index["archive"]])
                    self.assertIn(
                        'python3 scripts/ci/nextest_targets.py --target-os macos --args-file "$RUNNER_TEMP/nextest-targets.txt"',
                        archive_step,
                    )
                    self.assertIn('while IFS= read -r arg || [ -n "$arg" ]; do', archive_step)
                    self.assertIn('if [ -n "$arg" ]; then', archive_step)
                    self.assertNotIn('[ -n "$arg" ] &&', archive_step)
                    self.assertIn(ARCHIVE_BUILD_MACOS_CMD, archive_step)
                else:
                    self.assertEqual(
                        re.findall(r"^        run: (.*)$", steps[index["archive"]], re.M),
                        [ARCHIVE_BUILD_LINUX],
                    )
                self.assertTrue(steps[index["doctests"]].rstrip().endswith(
                    '-- cargo test --locked --workspace --doc --timings'))
                self.assertEqual(job.count("cargo test "), 1)
                self.assertIn("retention-days: 1", steps[index["upload"]])
                self.assertIn("compression-level: 0", steps[index["upload"]])
                self.assertIn(f"\n        if: {NOT_SEED}\n", steps[index["upload"]])
                for gated in ("install", "archive", "doctests", "finish"):
                    self.assertIn(f"\n        if: {WARM_SEED_SKIP}\n", steps[index[gated]])
                self.assertEqual((job.count("phase: finish"), job.count("uses: ./.github/actions/setup-rust")), (1, 2))
                self.assertNotIn("permissions:", uncommented(job))

    def test_clippy_runs_beside_the_builds_and_only_restores_their_debug_cache(self):
        job, steps = quality_job_steps("rust-clippy")
        macos_build, _ = quality_job_steps("rust-build-macos")
        ubuntu_build, _ = quality_job_steps("rust-build-ubuntu")
        # Exact same env as rust-build-macos and rust-build-ubuntu so Clippy restores
        # the exact debug cache written on main.
        self.assertEqual(
            job_header(job, "if"),
            "    if: needs.changes.outputs.product == 'true' && needs.changes.outputs.seed-only != 'true'\n",
        )
        self.assertEqual(job_header(job, "env"), job_header(macos_build, "env"), "macos env")
        self.assertEqual(job_header(job, "env"), job_header(ubuntu_build, "env"), "ubuntu env")
        arch_build, _ = quality_job_steps("rust-build-arch")
        for env_name, env_block in (
            ("rust-clippy", job_header(job, "env")),
            ("rust-build-macos", job_header(macos_build, "env")),
            ("rust-build-ubuntu", job_header(ubuntu_build, "env")),
            ("rust-build-arch", job_header(arch_build, "env")),
        ):
            with self.subTest(env_job=env_name):
                self.assertIn("CARGO_PROFILE_TEST_DEBUG: '0'", env_block)
                self.assertIn("CARGO_PROFILE_TEST_CODEGEN_UNITS: '64'", env_block)
        self.assertEqual(job_header(job, "strategy"),
                         "    strategy:\n      fail-fast: false\n      max-parallel: 2\n      matrix:\n"
                         "        os: [macos-15, ubuntu-24.04]\n")
        self.assertEqual({use.split("@")[0] for use in re.findall(r"\buses: (\S+)", job)},
                         {"actions/checkout", "actions/upload-artifact", "./.github/actions/setup-rust"})
        setup = [step for step in steps if "uses: ./.github/actions/setup-rust" in step]
        self.assertEqual(len(setup), 1)
        self.assertEqual({line.strip() for line in setup[0].split("\n        with:\n", 1)[1].splitlines()},
                         {"profile: debug", "vendor-reuse: true", "install-tool-packages: false"})
        self.assertNotIn("phase: finish", job)
        self.assertNotIn("Swatinem/rust-cache", job)
        index = step_index(steps, {
            "checkout": "uses: actions/checkout@",
            "setup": "uses: ./.github/actions/setup-rust",
            "clippy": "cargo clippy",
            "summary": "metrics.py summary",
        })
        self.assertEqual(sorted(index, key=index.get), list(index))
        self.assertTrue(steps[index["clippy"]].rstrip().endswith(
            '--name clippy --directory "$RUNNER_TEMP/ci-metrics" -- '
            'cargo clippy --locked --workspace --all-targets --timings -- -D warnings'))
        self.assertNotIn("\n        if:", steps[index["clippy"]])
        self.assertEqual(job.count("cargo "), 1)
        self.assertNotIn("permissions:", job)
        self.assertRegex(job, r"\n    timeout-minutes: \d+\n")

    def test_build_and_test_jobs_have_bounded_timeouts(self):
        for name in BUILD_JOBS:
            job, _ = quality_job_steps(name)
            self.assertEqual(re.findall(r"^    timeout-minutes: (.*)$", job, re.M), ["45"], name)
            self.assertEqual(len(re.findall(r"^ *timeout-minutes:", job, re.M)), 1, name)
        for name in TEST_LEGS:
            job, _ = quality_job_steps(name)
            self.assertEqual(re.findall(r"^    timeout-minutes: (.*)$", job, re.M), ["30"], name)
            self.assertEqual(len(re.findall(r"^ *timeout-minutes:", job, re.M)), 1, name)

    def test_each_test_matrix_runs_4_archive_shards_without_rustup_or_cache_restore(self):
        for name, legs in TEST_LEGS.items():
            with self.subTest(job=name):
                job, steps = quality_job_steps(name)
                self.assertEqual(leg_names(job), legs)
                self.assertEqual(len(legs), 4)
                strategy = job_header(job, "strategy")
                self.assertIn("\n      fail-fast: false\n", strategy)
                self.assertIn("\n      max-parallel: 4\n", strategy)
                self.assertEqual(matrix_axis(job, "shard"), ["1", "2", "3", "4"])
                self.assertIn(f"\n    needs: [changes, {TEST_BUILD_PARENT[name]}]\n", "\n" + job)
                self.assertEqual(
                    re.findall(r"^    if: (.*)$", job, re.M),
                    ["needs.changes.outputs.product == 'true' && needs.changes.outputs.seed-only != 'true'"],
                )
                # Zero rustup, zero Cargo cache restore, zero compilation on test shards.
                job_code = uncommented(job)
                for forbidden in ("./.github/actions/setup-rust", "Swatinem/rust-cache", "actions/cache",
                                  "rustup", "cargo nextest archive", "cargo test ", "continue-on-error", "exclude:"):
                    self.assertNotIn(forbidden, job_code, forbidden)
                (download,) = [step for step in steps if "actions/download-artifact@" in step]
                self.assertIn("digest-mismatch: error", download)
                (tests,) = [step for step in steps if "cargo-nextest nextest run" in step]
                self.assertEqual(re.findall(r"^        run: (.*)$", tests, re.M), [PARTITIONED_TESTS])
                self.assertIn("\n        env:\n          SHARD: ${{ matrix.shard }}\n        run: ", tests)
                self.assertEqual(re.findall(r"^          name: (ci-diagnostics-.*)$", job, re.M), [SHARD_ARTIFACT])

    def test_no_shard_value_reaches_the_rust_cache_key(self):
        for name in BUILD_JOBS:
            with self.subTest(job=name):
                job, steps = quality_job_steps(name)
                self.assertNotRegex(job_header(job, "env"), r"matrix\.|strategy\.|SHARD")
                setup = [step.split("\n      #")[0] for step in steps if "uses: ./.github/actions/setup-rust" in step]
                self.assertEqual(len(setup), 2)
                for step in setup:
                    self.assertNotIn("${{", step)
                    self.assertNotIn("env:", step)

    def test_a_failed_or_dropped_build_or_shard_cannot_leave_quality_gate_successful(self):
        gate, _ = quality_job_steps("quality")
        self.assertIn("\n    if: always()\n", gate)
        needs = re.search(r"^    needs: \[(.*)\]$", gate, re.M).group(1).split(", ")
        self.assertLessEqual(set(BUILD_JOBS) | set(TEST_LEGS), set(needs))
        self.assertIn("          NEEDS_JSON: ${{ toJSON(needs) }}\n        run: python3 scripts/ci/changes.py gate\n", gate)

    def test_arch_build_and_offline_test_shards_enforce_pinned_image_strict_siglevel_and_unprivileged_execution(self):
        build_job, build_steps = quality_job_steps("rust-build-arch")
        test_job, test_steps = quality_job_steps("rust-test-arch")
        build_img = re.search(r"\n    container:\n      image: (archlinux:base-devel@sha256:[0-9a-f]{64})\n", build_job)
        test_img = re.search(r"\n    container:\n      image: (archlinux:base-devel@sha256:[0-9a-f]{64})\n", test_job)
        self.assertIsNotNone(build_img)
        self.assertIsNotNone(test_img)
        self.assertEqual(build_img.group(1), test_img.group(1))
        # Build job uses setup-rust + unprivileged builder via setpriv.
        self.assertIn("\n        shell: setpriv --reuid=builder --regid=builder --init-groups -- bash ", build_job)
        self.assertIn("\n        shell: setpriv --reuid=builder --regid=builder --init-groups -- bash ", test_job)
        build_root = [step for step in build_steps if "\n        shell: " in step]
        self.assertEqual(len(build_root), 3)
        test_root = [step for step in test_steps if "\n        shell: " in step]
        self.assertEqual(len(test_root), 3)
        # Build job initializes pacman-key for future keyring rotations and checks per-package .sig files.
        build_upgrade = build_root[0]
        self.assertIn("pacman-key --init", build_upgrade)
        self.assertIn("pacman-key --populate archlinux", build_upgrade)
        self.assertIn('if [ ! -f "${pkg}.sig" ]; then', build_upgrade)
        self.assertIn("arch-pkgs.tar", build_upgrade)
        # Arch toolchain setup relies on `rustup toolchain install` without deprecated `rustup show active-toolchain`.
        self.assertIn("rustup toolchain install", uncommented(build_job))
        self.assertNotIn("rustup show active-toolchain", uncommented(build_job))
        # Offline Arch test shards MUST enforce LocalFileSigLevel = PackageRequired PackageTrustedOnly,
        # verify it via pacman-conf, verify 1:1 .pkg.tar.zst/.sig pairing, initialize pacman-key and
        # populate archlinux when installing archlinux-keyring first, install offline via pacman -U
        # (never -Sy/-Su), and verify exact pacman -Q parity.
        offline_step = test_root[0]
        self.assertIn("arch-pkgs.tar", offline_step)
        self.assertIn("tar --no-same-owner --no-same-permissions -xf", offline_step)
        self.assertIn("LocalFileSigLevel = PackageRequired PackageTrustedOnly", offline_step)
        self.assertIn("pacman-conf --config", offline_step)
        self.assertIn(".pkg.tar.zst.sig", offline_step)
        self.assertIn("archlinux-keyring-*.pkg.tar.zst", offline_step)
        self.assertIn("pacman-key --init", offline_step)
        self.assertIn("pacman-key --populate archlinux", offline_step)
        self.assertIn("pacman --config \"$strict_conf\" -U --noconfirm", offline_step)
        self.assertIn('diff -u "$bundle/runtime-packages.txt" <(pacman -Q)', offline_step)
        self.assertNotRegex(test_job, r"\bpacman\b[^\n]*-(?:Sy|Su|S\b)")

    def test_rust_jobs_use_safe_sparse_checkout_and_changes_never_does(self):
        changes_job, _ = quality_job_steps("changes")
        self.assertNotIn("sparse-checkout", changes_job)
        expected_excludes = ("!/docs/evidence/", "!/docs/benchmarks/", "!/docs/screenshots/", "!/website/")
        for name in ("rust-format", *BUILD_JOBS, *TEST_LEGS, "rust-clippy", "rust-release-linux", "rust-release-macos"):
            with self.subTest(job=name):
                job, steps = quality_job_steps(name)
                (checkout,) = [step for step in steps if "uses: actions/checkout@" in step]
                self.assertIn("sparse-checkout-cone-mode: false", checkout)
                self.assertIn("filter: blob:none", checkout)
                for pattern in expected_excludes:
                    self.assertIn(pattern, checkout)

    def test_quality_keeps_read_only_permissions_and_no_third_party_installer(self):
        text = (ROOT / ".github/workflows/quality.yml").read_text(encoding="utf-8")
        blocks = re.findall(r"\n( *)permissions:\n((?:\1  .*\n)+)", text)
        self.assertTrue(blocks)
        for _, grants in blocks:
            self.assertEqual(grants.split(), ["contents:", "read"])
        self.assertNotRegex(text, r"uses: (?!actions/|\./)\S+")

    def test_ci_profile_reports_every_test_and_never_retries_or_stops_early(self):
        config = tomllib.loads((ROOT / ".config/nextest.toml").read_text(encoding="utf-8"))["profile"]["ci"]
        self.assertEqual((config["fail-fast"], config["retries"]), (False, 0))
        self.assertEqual((config["failure-output"], config["status-level"]), ("immediate", "skip"))


if __name__ == "__main__":
    unittest.main()
