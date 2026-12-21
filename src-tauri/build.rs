use std::collections::BTreeSet;
use std::path::PathBuf;
use std::process::Command;

fn push_if_exists(dirs: &mut BTreeSet<PathBuf>, candidate: PathBuf) {
    if candidate.is_dir() {
        dirs.insert(candidate);
    }
}

/// Ensures Xcode Command Line Tools-only macOS builds resolve `libswiftCompatibility*.a`
/// required by `screencapturekit` (`swift-rs`) without requiring full Xcode.app or manual RUSTFLAGS.
fn configure_macos_swift_link_search() {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("macos") {
        return;
    }
    println!("cargo:rerun-if-env-changed=DEVELOPER_DIR");

    let mut search_dirs = BTreeSet::new();
    if let Ok(output) = Command::new("xcode-select").arg("-p").output()
        && output.status.success()
    {
        let dev_dir = PathBuf::from(String::from_utf8_lossy(&output.stdout).trim());
        push_if_exists(&mut search_dirs, dev_dir.join("usr/lib/swift/macosx"));
        push_if_exists(
            &mut search_dirs,
            dev_dir.join("Toolchains/XcodeDefault.xctoolchain/usr/lib/swift/macosx"),
        );
    }
    push_if_exists(
        &mut search_dirs,
        PathBuf::from("/Library/Developer/CommandLineTools/usr/lib/swift/macosx"),
    );
    push_if_exists(
        &mut search_dirs,
        PathBuf::from(
            "/Applications/Xcode.app/Contents/Developer/Toolchains/XcodeDefault.xctoolchain/usr/lib/swift/macosx",
        ),
    );

    for dir in search_dirs {
        println!("cargo:rustc-link-search=native={}", dir.display());
    }
}

fn main() {
    configure_macos_swift_link_search();
    tauri_build::build();
}
