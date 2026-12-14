use std::{env, path::Path, process::Command, time::SystemTime};

fn git(root: &Path, args: &[&str]) -> Option<String> {
    let output = Command::new("git")
        .arg("--no-optional-locks")
        .args(args)
        .current_dir(root)
        .env("GIT_NO_LAZY_FETCH", "1")
        .output()
        .ok()?;
    output
        .status
        .success()
        .then(|| String::from_utf8_lossy(&output.stdout).trim().to_owned())
}

fn emit(name: &str, value: &str) {
    // Build metadata contains no paths, account names or arbitrary Git text.
    println!("cargo:rustc-env={name}={value}");
}

fn read_build_number(root: &Path) -> u64 {
    let config_path = root.join("scripts/release/updater-config.json");
    let raw = std::fs::read_to_string(&config_path)
        .unwrap_or_else(|err| panic!("failed to read {}: {err}", config_path.display()));
    let mut found: Option<u64> = None;
    for line in raw.lines() {
        let trimmed = line.trim();
        let Some(rest) = trimmed.strip_prefix("\"build_number\"") else {
            continue;
        };
        let rest = rest.trim_start();
        let Some(rest) = rest.strip_prefix(':') else {
            continue;
        };
        let value = rest.trim().trim_end_matches(',').trim();
        assert!(
            !value.is_empty()
                && value.bytes().all(|b| b.is_ascii_digit())
                && !value.starts_with('0'),
            "updater-config.json build_number must be a positive decimal integer without leading zeros, got {value:?}"
        );
        let parsed: u64 = value
            .parse()
            .expect("updater-config.json build_number must fit in u64");
        assert!(parsed >= 1, "updater-config.json build_number must be >= 1");
        assert!(
            found.is_none(),
            "duplicate build_number in updater-config.json"
        );
        found = Some(parsed);
    }
    found.expect("missing build_number in scripts/release/updater-config.json")
}

fn main() {
    let manifest = env::var("CARGO_MANIFEST_DIR").expect("Cargo manifest directory");
    let root = Path::new(&manifest).join("../..");
    // Include native dependencies/assets, not only this package's Rust files.
    // Watching .git itself would rebuild after unrelated object/lock activity.
    for path in [
        "src",
        "build.rs",
        "Cargo.toml",
        "../diff-model/src",
        "../diff-model/Cargo.toml",
        "../diff-ui/src",
        "../diff-ui/Cargo.toml",
        "../git-core/src",
        "../git-core/Cargo.toml",
        "../github/src",
        "../github/Cargo.toml",
        "../github-ui/src",
        "../github-ui/Cargo.toml",
        "../helper/src",
        "../helper/Cargo.toml",
        "../history-ui/src",
        "../history-ui/Cargo.toml",
        "../prefs/src",
        "../prefs/Cargo.toml",
        "../preview/src",
        "../preview/Cargo.toml",
        "../preview-ui/src",
        "../preview-ui/Cargo.toml",
        "../projects-ui/src",
        "../projects-ui/Cargo.toml",
        "../recovery-ui/src",
        "../recovery-ui/Cargo.toml",
        "../settings-ui/src",
        "../settings-ui/Cargo.toml",
        "../theme/src",
        "../theme/Cargo.toml",
        "../ui/src",
        "../ui/Cargo.toml",
        "../updater/src",
        "../updater/Cargo.toml",
        "../updater-ui/src",
        "../updater-ui/Cargo.toml",
        "../worker/src",
        "../worker/Cargo.toml",
        "../../Cargo.toml",
        "../../Cargo.lock",
        "../../scripts/release/updater-config.json",
        "../../assets",
        "../../vendor/accesskit_atspi_common",
        "../../vendor/accesskit_unix",
        "../../vendor/gpui-base",
        "../../vendor/gpui-component",
        "../../vendor/gpui-pre-linux",
        "../../vendor/gpui-pre-macos",
        "../../vendor/gpui-pre-macros",
        "../../vendor/mermaid-rs-renderer",
    ] {
        println!("cargo:rerun-if-changed={path}");
    }
    for name in ["HEAD", "index", "packed-refs"] {
        if let Some(path) = git(&root, &["rev-parse", "--git-path", name]) {
            println!("cargo:rerun-if-changed={}", root.join(path).display());
        }
    }
    if let Some(reference) = git(&root, &["symbolic-ref", "-q", "HEAD"])
        && let Some(path) = git(&root, &["rev-parse", "--git-path", &reference])
    {
        println!("cargo:rerun-if-changed={}", root.join(path).display());
    }
    let revision = git(&root, &["rev-parse", "--verify", "HEAD"])
        .filter(|value| value.len() >= 40 && value.bytes().all(|byte| byte.is_ascii_hexdigit()))
        .unwrap_or_else(|| "unknown".into());
    let tree = match git(
        &root,
        &["status", "--porcelain", "--untracked-files=normal"],
    ) {
        Some(status) if status.is_empty() => "clean",
        Some(_) => "modified",
        None => "unknown",
    };
    let rustc = Command::new(env::var_os("RUSTC").expect("Cargo Rust compiler"))
        .arg("--version")
        .output()
        .ok()
        .filter(|output| output.status.success())
        .map(|output| String::from_utf8_lossy(&output.stdout).trim().to_owned())
        .unwrap_or_else(|| "unknown".into());
    println!("cargo:rerun-if-env-changed=SOURCE_DATE_EPOCH");
    let built_at = env::var("SOURCE_DATE_EPOCH")
        .ok()
        .and_then(|value| value.parse::<u64>().ok())
        .unwrap_or_else(|| {
            SystemTime::now()
                .duration_since(SystemTime::UNIX_EPOCH)
                .unwrap_or_default()
                .as_secs()
        });
    let profile = env::var("PROFILE").expect("Cargo profile");
    let target_os = env::var("CARGO_CFG_TARGET_OS").unwrap_or_default();
    if profile == "release" && matches!(target_os.as_str(), "linux" | "macos") {
        // Strip input local (`STB_LOCAL`) symbols on ELF (including AArch64
        // `$d`/`$x` mapping symbols, `GCC_except_table*`, and `static` helpers)
        // and non-global symbols on Mach-O while keeping `.symtab` and all
        // global/weak symbols intact for `scripts/package-linux.sh`'s
        // static-dav1d audit and release crash diagnostics.
        println!("cargo:rustc-link-arg-bin=gitturtle=-Wl,-x");
    }
    if profile == "release" && target_os == "macos" {
        // Internalize cross-crate Rust symbols from extracted workspace `.rlib`s
        // on Mach-O and dead-strip unreferenced code so `__LINKEDIT` stays compact.
        println!("cargo:rustc-link-arg-bin=gitturtle=-Wl,-exported_symbol,_main");
        println!("cargo:rustc-link-arg-bin=gitturtle=-Wl,-dead_strip");
    }
    if target_os == "macos" {
        // Resolve embedded Contents/Frameworks/Sparkle.framework cleanly on macOS
        // without adding DT_RPATH/DT_RUNPATH to Linux ELF binaries.
        println!("cargo:rustc-link-arg-bin=gitturtle=-Wl,-rpath,@executable_path/../Frameworks");
    }
    let build_number = read_build_number(&root);
    emit("GITTURTLE_BUILD_NUMBER", &build_number.to_string());
    emit("GITTURTLE_BUILD_REVISION", &revision);
    emit("GITTURTLE_BUILD_TREE", tree);
    emit(
        "GITTURTLE_BUILD_TARGET",
        &env::var("TARGET").expect("Cargo target"),
    );
    emit("GITTURTLE_BUILD_PROFILE", &profile);
    emit("GITTURTLE_BUILD_RUSTC", &rustc);
    emit("GITTURTLE_BUILD_TIME", &built_at.to_string());
}
