# Flatpak Packaging (`com.gitturtle.GitTurtle`)

This directory holds GitTurtle's Flathub-compliant offline **source-build** Flatpak manifest, offline Cargo vendor source list, and AppStream MetaInfo for `org.freedesktop.Platform//26.08`.

**Not submitted to Flathub yet.** The `gitturtle` module in [`com.gitturtle.GitTurtle.yml`](com.gitturtle.GitTurtle.yml) intentionally holds `tag: v0.1.5` and `commit: '0000000000000000000000000000000000000000'` until `v0.1.5` is tagged and Flathub's `org.freedesktop.Sdk.Extension.rust-stable//26.08` extension is updated to Rust `>= 1.100.0` (GitTurtle's workspace MSRV and pinned toolchain is Rust `1.100.0`; on 2026-12-10 Flathub's `branch/26.08` still published `1.98.0`). No custom Rust compiler binary is bundled and MSRV is never relaxed.

## Build architecture

- **Runtime & SDK:** `org.freedesktop.Platform//26.08` and `org.freedesktop.Sdk//26.08` with `sdk-extensions: [org.freedesktop.Sdk.Extension.rust-stable]`.
- **Runtime-provided tools & codecs (not compiled here):** `org.freedesktop.Platform//26.08` already provides `libdav1d.so.7` (loaded dynamically via `dlopen` inside GitTurtle's confined Linux preview helper for AVIF), `/usr/bin/curl`, `/usr/bin/ssh`, `fc-match`, `xdg-open`, Wayland/X11/Vulkan/EGL libraries, and fontconfig.
- **Bundled `git` module:** `org.freedesktop.Platform//26.08` omits `git`, so the manifest compiles pinned upstream `git-2.56.1.tar.xz` offline with `NO_TCLTK=1 NO_PERL=1 NO_PYTHON=1 NO_RUST=1 INSTALL_SYMLINKS=1 prefix=/app`, linking `/app/bin/git` and `/app/libexec/git-core/git-remote-https` against the runtime's `libcurl`, `openssl`, `expat`, and `zlib` (using `INSTALL_SYMLINKS=1` so `flatpak-builder` debuginfo splitting does not duplicate 150 hardlinked builtins) and installing `/app/share/licenses/git/COPYING`.
- **Offline Rust build (`cargo-sources.json`):** Generated deterministically with zero network access from `Cargo.toml` and `Cargo.lock` by [`scripts/release/generate-flatpak-cargo-sources.py`](../../scripts/release/generate-flatpak-cargo-sources.py). Workspace crates and `[patch.crates-io]` `vendor/` crates are resolved directly from the repository tree; all crates.io dependencies are unpacked into `cargo/vendor/` with pinned SHA-256 checksums and compiled via `cargo build --release --locked --offline -p gitturtle` (`CARGO_NET_OFFLINE=true`). Complete third-party notices are collected offline with `scripts/collect-third-party-licenses.py --require-complete`, and hicolor icons (`16`–`512` px) are generated from `assets/app-icon.png` with the SDK's `ffmpeg`.
- **Updater deference:** Inside Flatpak (`/.flatpak-info` / `FLATPAK_ID`), GitTurtle classifies the installation as Tier-1 `Flatpak` (notify-only, displaying `flatpak update com.gitturtle.GitTurtle` with auto-install-on-quit disabled) and verifies `/usr/bin/curl` against `--user` UID-owned `ST_RDONLY` runtime mounts before explicit or consented release-feed checks.

## Sandbox permissions (`finish-args`) rationale

| Permission | Reason |
| --- | --- |
| `--socket=wayland`, `--socket=fallback-x11`, `--share=ipc` | Native Wayland rendering with X11 fallback when `WAYLAND_DISPLAY` is unavailable; IPC shared memory for X11 fallback. |
| `--device=dri` | Hardware Vulkan and OpenGL (`WGPU_BACKEND=gl`) GPU rendering. |
| `--share=network` | Explicit user-triggered Git network actions (`fetch`, `pull`, `push`), explicit GitHub PR review, and consented update-feed checks. |
| `--socket=ssh-auth` | Host SSH agent forwarding for explicit SSH Git remotes without copying private keys into the sandbox. |
| `--talk-name=org.freedesktop.secrets` | Desktop Secret Service (`gnome-keyring` / KWallet / KeePassXC) storage for GitHub authorization tokens (lowercase `s` per D-Bus spec). |
| `--filesystem=home` | Developer Git client requirement: repositories commonly span multiple project directories, sibling linked worktrees (where `.git` files point across directories to parent `.git/worktrees/<name>` metadata), submodules, user hooks, `~/.gitconfig` / `~/.config/git/*`, and `~/.ssh/config` / `known_hosts`. Document-portal single-folder grants cannot preserve cross-directory `.git` worktree pointers or user Git/SSH configuration cleanly across arbitrary developer trees. |

## Validation & release-time submission

1. **Keep `cargo-sources.json` synchronized with `Cargo.lock`:**

   ```sh
   python3 scripts/release/generate-flatpak-cargo-sources.py
   python3 scripts/release/generate-flatpak-cargo-sources.py --check
   python3 -B -m unittest -v scripts/ci/tests/test_flatpak_manifest.py
   ```

2. **Run AppStream & Flathub linters:**

   ```sh
   appstreamcli validate --pedantic packaging/flatpak/com.gitturtle.GitTurtle.metainfo.xml
   flatpak run --command=flatpak-builder-lint org.flatpak.Builder appstream packaging/flatpak/com.gitturtle.GitTurtle.metainfo.xml
   flatpak run --command=flatpak-builder-lint org.flatpak.Builder manifest packaging/flatpak/com.gitturtle.GitTurtle.yml
   ```

   When exporting a local OSTree repo for `flatpak-builder-lint repo`, pass `--mirror-screenshots-url=https://dl.flathub.org/media/ --compose-url-policy=full` to `org.flatpak.Builder`.

3. **Before submitting to Flathub (after tagging `v0.1.5` and once `rust-stable//26.08 >= 1.100.0` is live):**
   - Pin the released `tag` and exact 40-character `commit` in `com.gitturtle.GitTurtle.yml`, update `<releases>` in `com.gitturtle.GitTurtle.metainfo.xml`, and refresh `cargo-sources.json` if `Cargo.lock` changed.
   - Run a full `org.flatpak.Builder` offline source build (`x86_64` and `aarch64` via Flathub test build) and confirm zero errors/warnings across `appstream`, `manifest`, and `repo` linter checks.

## Verification status

- **Verified live on Pop!_OS 26.04 LTS COSMIC Wayland (`x86_64`, `--user` Flatpak on `org.freedesktop.Platform//26.08`):**
  - Network-isolated (`--unshare=network`) offline `cargo build --release --locked --offline -p gitturtle` and `scripts/collect-third-party-licenses.py --require-complete` inside `org.freedesktop.Sdk//26.08` using `cargo-sources.json`.
  - Pinned `git-2.56.1` module compiled inside `org.freedesktop.Sdk//26.08`, runtime `git-remote-https` TLS check, and forwarded `SSH_AUTH_SOCK` (`ssh-add -l`).
  - Nested seccomp-bpf confinement inside Bubblewrap across all six confined helper formats (PDF, AVIF via runtime `libdav1d.so.7`, JPEG 2000, OBJ, FBX, and meshopt GLB) via both direct protocol probes and live GUI Compare previews (`rc=0`, zero `SIGSYS`/`EPERM`/`exit::SETUP`/`exit::CONFINEMENT`).
  - Tier-1 `--user` UID `1000` updater classification (`Flatpak`, `flatpak update com.gitturtle.GitTurtle`, notify-only) and live `Check Now` proving `verify_system_tool("/usr/bin/curl", true)` succeeds over `ST_RDONLY` `/usr` without `TransportUnavailable`.
  - Wayland/Vulkan presentation, fractional scaling (`150%`/`200%`), `WGPU_BACKEND=gl` Mesa/EGL fallback, XDG Settings & FileChooser portals, and `org.freedesktop.secrets`.
  - `appstreamcli validate --pedantic` and `flatpak-builder-lint` (`appstream`, `manifest`, `builddir`, `repo`): zero errors, zero warnings.
- **Open follow-up & unexercised platforms:**
  - `vendor/accesskit_unix` checks `org.a11y.Bus` on the session bus (`/run/flatpak/bus`), which Flatpak does not forward by default even though Flatpak proxies `/run/flatpak/at-spi-bus`; update `vendor/accesskit_unix` in a separate follow-up to honor portal/a11y-bus signals cleanly without widening `finish-args`.
  - `aarch64` Flatpak builds have not been exercised locally yet.
