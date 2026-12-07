# GitTurtle macOS platform patches

This is the Apache-2.0 `gpui-pre-macos` 0.3.12 package, kept at the matching GPUI Kit 0.10.0 dependency version. The original license is in [LICENSE-APACHE](LICENSE-APACHE). No editor code or framework migration is included.

Origin: [crates.io gpui-pre-macos 0.3.12](https://crates.io/crates/gpui-pre-macos/0.3.12), upstream Zed snapshot `d2a4fb6ded7c470be25d1541281da3882495b65b`, package checksum `2de7d3f4ad51ac387e822495db363fcc1188d349793365731d054444c4cb06ee`. `Cargo.toml` is the published normalized manifest; dependencies keep their original requirements and the workspace lock pins their versions. Cargo caches, the package's independent lock, and release artifacts are excluded. Apart from this note, `src/window.rs`, `src/platform.rs`, and `src/gpui_macos.rs` are the only files that differ from the published archive.

## Upstreamed in 0.3.12 (retired local patch)

Upstream `gpui-pre-macos` 0.3.12 migrated from deprecated `cocoa`/`objc`/`block` bindings to `objc2` and implemented `MacWindow::frame_waker` via `CAMetalDisplayLink` (`metal_frames.wake()`) on macOS 14+. The previous local frame-demand wake patch and standalone `frame_demand_probe` example are therefore retired.

## Accessibility responder alignment

`MacWindow` creates its rendering `native_view` as a child of `NSWindow.contentView` and makes that child the first responder. Upstream `a11y_init` in `0.3.12` still uses AccessKit's `SubclassingAdapter::for_window`, which subclasses the parent content view. As a result, the accessibility tree and `accessibilityFocusedUIElement` override attach to a different view than the keyboard responder.

The focused patch in `src/window.rs::a11y_init` uses the pinned `accesskit_macos` `SubclassingAdapter::new` API with the live rendering view pointer (`lock.native_view.as_ptr() as *mut c_void`). The adapter retains that view. It also seeds the adapter's host-focus state using `lock.native_window().isKeyWindow()`, because initial activation may precede callback installation. Subsequent activation continues through the original window-key handler. Any returned event batch is raised after releasing the window-state lock. No focus action, settings mutation, dependency update, Git operation, or Linux behavior is added.

Compilation and automated tests run on hosted macOS CI; native VoiceOver and descendant-focus behavior must be recorded against the integrated macOS binary when re-verifying native QA.

## `applicationShouldTerminate:` termination hook

Upstream `GPUIApplicationDelegate` registers `applicationWillTerminate:` but does not implement `applicationShouldTerminate:`. Without an `NSTerminateLater` reply path, Dock quits, AppleEvents, and Sparkle install-on-quit proceed straight into teardown without waiting for in-flight Git write executors and debounced draft saves to drain (`docs/updater.md`, Section 6.5).

The focused patch in `src/platform.rs` (re-exported from `src/gpui_macos.rs`) registers `sel!(applicationShouldTerminate:)` on `GPUIApplicationDelegate` returning `objc2_app_kit::NSApplicationTerminateReply` (using the existing `NSApplication` feature with no `Cargo.toml` changes) and exports:

- `TerminateDecision` (`Cancel`, `Now`, `Later`)
- `set_should_terminate_handler(handler: Option<Box<dyn Fn() -> TerminateDecision + Send + Sync>>)`
- `reply_to_application_should_terminate(should_terminate: bool)`

The delegate callback clones the `Arc` handler under `parking_lot::Mutex`, drops the lock before invoking (or dropping) the callback to prevent re-entrancy deadlocks, returns `TerminateNow` when no handler is installed, and wraps invocation in `std::panic::catch_unwind` (mapping panics to `TerminateNow`) so Rust panics never unwind across AppKit FFI. `reply_to_application_should_terminate` calls `-[NSApplication replyToApplicationShouldTerminate:]` directly when `MainThreadMarker::new()` succeeds, or dispatches asynchronously onto `DispatchQueue::main()`.

## Removal

Upstream target: `https://github.com/zed-industries/zed` (`crates/gpui_macos`, PR-ready 3-file fixes in `src/window.rs`, `src/platform.rs`, and `src/gpui_macos.rs`). Remove this vendored directory, its `[patch.crates-io]` entry, workspace exclusion, `THIRD_PARTY_NOTICES.md` row, and `vendor/AGENTS.md` row once upstream `gpui-pre-macos` both (1) attaches `SubclassingAdapter` directly to the first-responder rendering `native_view` with seeded initial key-window state and (2) exposes an `applicationShouldTerminate:` hook supporting deferred `NSTerminateLater` replies.
