# Homebrew Cask: gitturtle

`gitturtle.rb` is the canonical Homebrew Cask definition for GitTurtle on Apple Silicon macOS, published in the [`FernandoX7/homebrew-tap`](https://github.com/FernandoX7/homebrew-tap) tap as `Casks/gitturtle.rb`.

## Install

```sh
brew install --cask fernandox7/tap/gitturtle
```

- **Target:** Apple Silicon Macs only (`depends_on arch: :arm64`), running macOS 12 Monterey or later (`depends_on macos: :monterey`, matching `LSMinimumSystemVersion = 12.0` in [ADR 0005](../../docs/decisions/0005-in-app-auto-updater.md)). Intel macOS is not supported.
- **Artifact:** Installs `GitTurtle.app` directly from the Developer ID–signed, dual-notarized, stapled `.dmg` published on [GitHub Releases](https://github.com/FernandoX7/GitTurtle/releases), verified by exact SHA-256 checksum.

## Cooperation with the built-in auto-updater

GitTurtle ships with an embedded Sparkle `2.10.1` updater backed by signed EdDSA feeds at `https://gitturtle.com/updates/macos/appcast.xml` ([docs/updater.md](../../docs/updater.md)).

- `auto_updates true` tells Homebrew that GitTurtle manages its own in-app updates, so routine `brew upgrade` runs do not overwrite a newer Sparkle-updated bundle (pass `brew upgrade --cask --greedy gitturtle` only when you explicitly want Homebrew to replace it).
- `livecheck` uses `strategy :sparkle` pointed at `https://gitturtle.com/updates/macos/appcast.xml`, extracting both the semantic version and the 12-character source commit (`<version>,<commit12>`) from the signed release enclosure.

## Uninstall vs. zap

- `brew uninstall --cask gitturtle` removes `/Applications/GitTurtle.app` and leaves your preferences, saved sessions, and repositories untouched.
- `brew uninstall --cask --zap gitturtle` additionally moves only these exact GitTurtle macOS support, preference, cache, and saved-state paths to Trash (no wildcards; never touches user Git repositories):
  - `~/Library/Application Support/GitTurtle`
  - `~/Library/Caches/com.gitturtle.GitTurtle`
  - `~/Library/HTTPStorages/com.gitturtle.GitTurtle`
  - `~/Library/Preferences/com.gitturtle.GitTurtle.plist`
  - `~/Library/Saved Application State/com.gitturtle.GitTurtle.savedState`
  - `~/Library/WebKit/com.gitturtle.GitTurtle`

## Release-time cask update

After publishing a new signed, notarized macOS GitHub Release `v<VERSION>` and deploying the signed `appcast.xml` ([docs/releases.md](../../docs/releases.md)), update the cask deterministically from the verified release artifacts — never from a floating or unverified download:

1. Download `release-manifest.json`, `SHA256SUMS`, and `appcast.xml` from the verified release assembly (or GitHub Release after checking their digests).
2. Regenerate the canonical record in this repository (and optionally check it with `--check`):

   ```sh
   python3 scripts/release/update-homebrew-cask.py \
     --manifest /path/to/release-manifest.json \
     --sha256sums /path/to/SHA256SUMS \
     --appcast /path/to/appcast.xml \
     --output packaging/homebrew/gitturtle.rb
   ```

3. Run the unit tests to verify parity with `scripts/release/updater-config.json` and `appcast.xml`:

   ```sh
   python3 -B -m unittest scripts/ci/tests/test_release_homebrew_cask.py
   ```

4. Copy `packaging/homebrew/gitturtle.rb` to `Casks/gitturtle.rb` in a clean checkout of [`FernandoX7/homebrew-tap`](https://github.com/FernandoX7/homebrew-tap) (or run `update-homebrew-cask.py --output /path/to/homebrew-tap/Casks/gitturtle.rb`), then verify with Homebrew's cask style, livecheck, and online strict audit (`brew style` applies Cask cops to files under `Casks/`):

   ```sh
   brew style /path/to/homebrew-tap/Casks/gitturtle.rb
   brew livecheck --cask --verbose fernandox7/tap/gitturtle
   brew audit --cask --strict --online fernandox7/tap/gitturtle
   ```

5. Commit and push the tap update to `FernandoX7/homebrew-tap` (owner action), and commit the matching `packaging/homebrew/gitturtle.rb` update in `FernandoX7/GitTurtle`.

## Future submission to official `homebrew/homebrew-cask`

Until public adoption thresholds are met, GitTurtle distributes through the official maintainer tap (`fernandox7/tap/gitturtle`). Eligibility criteria enforced by Homebrew's `brew audit --cask --new` (`SharedAudits`):

- **GitHub repository notability:** At least **75 stars**, **30 forks**, or **30 watchers** for a third-party contributor PR — or **3×** those thresholds (**225 stars**, **90 forks**, or **90 watchers**) when self-submitted by the repository owner (`FernandoX7`).
- **Repository & domain age:** Both the GitHub repository and the `gitturtle.com` homepage domain must be at least **30 days** old.
- **Technical requirements (already satisfied by `gitturtle.rb`):**
  - Developer ID–signed and Apple-notarized `.dmg` passing `gktool scan` / Gatekeeper checks.
  - Native Apple Silicon binary (no Rosetta 2 requirement).
  - Explicit `desc`, `livecheck`, `auto_updates true`, `depends_on arch: :arm64`, `depends_on macos: :monterey` matching `LSMinimumSystemVersion = 12.0`, and explicit `zap trash:`.
  - Passes `brew style`, `brew livecheck`, and `brew audit --cask --strict --online --signing` with zero warnings or offenses.
