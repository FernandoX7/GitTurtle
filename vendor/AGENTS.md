# Vendored dependencies

Vendored crates under `vendor/` are pinned via root [Cargo.toml](../Cargo.toml) `[patch.crates-io]` and audited by `scripts/dev/vendor_patch_audit.py`. Never copy GPL Zed editor code; test a vendored crate via `scripts/vendor-crate-test.sh vendor/<crate> [filter...]`.

| Dependency | Patch note |
| --- | --- |
| `accesskit_atspi_common` | [GITTURTLE-PATCH.md](accesskit_atspi_common/GITTURTLE-PATCH.md) |
| `accesskit_macos` | [GITTURTLE-PATCH.md](accesskit_macos/GITTURTLE-PATCH.md) |
| `accesskit_unix` | [GITTURTLE-PATCH.md](accesskit_unix/GITTURTLE-PATCH.md) |
| `gpui-base` | [GITTURTLE-PATCH.md](gpui-base/GITTURTLE-PATCH.md) |
| `gpui-component` | [GITTURTLE-PATCH.md](gpui-component/GITTURTLE-PATCH.md) |
| `gpui-pre-linux` | [GITTURTLE-PATCH.md](gpui-pre-linux/GITTURTLE-PATCH.md) |
| `gpui-pre-macos` | [GITTURTLE-PATCH.md](gpui-pre-macos/GITTURTLE-PATCH.md) |
| `gpui-pre-macros` | [GITTURTLE-PATCH.md](gpui-pre-macros/GITTURTLE-PATCH.md) |
| `gpui-pre-wgpu` | [GITTURTLE-PATCH.md](gpui-pre-wgpu/GITTURTLE-PATCH.md) |
| `mermaid-rs-renderer` | [GITTURTLE-PATCH.md](mermaid-rs-renderer/GITTURTLE-PATCH.md) |
