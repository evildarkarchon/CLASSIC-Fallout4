//! Build-time extractor for `CLASSIC_APP_VERSION` and Windows `.ico` / `VERSIONINFO` embedding.
//!
//! Reads `CLASSIC Data/databases/CLASSIC Main.yaml` at build time, enforces parity with
//! `CARGO_PKG_VERSION`, emits `CLASSIC_APP_VERSION`, and on Windows targets embeds
//! `CLASSIC Data/graphics/CLASSIC.ico` and Win32 `VERSIONINFO` metadata via `winresource`
//! so Explorer, taskbar, and Alt+Tab display the application icon (`ICON_BIG`).

mod build_version;

use std::path::PathBuf;

fn main() {
    let manifest_dir = PathBuf::from(
        std::env::var("CARGO_MANIFEST_DIR").expect("CARGO_MANIFEST_DIR must be set by Cargo"),
    );
    let repo_root = manifest_dir.join("..").join("..");
    let yaml_path = repo_root
        .join("CLASSIC Data")
        .join("databases")
        .join("CLASSIC Main.yaml");
    let icon_path = repo_root
        .join("CLASSIC Data")
        .join("graphics")
        .join("CLASSIC.ico");

    let yaml_path_display = yaml_path.display().to_string();
    println!("cargo::rerun-if-changed={yaml_path_display}");
    println!("cargo::rerun-if-changed={}", icon_path.display());
    println!("cargo::rerun-if-changed=Cargo.toml");
    println!("cargo::rerun-if-changed=build.rs");
    println!("cargo::rerun-if-changed=build_version.rs");

    let yaml_text = std::fs::read_to_string(&yaml_path).unwrap_or_else(|e| {
        panic!(
            "classic-iced build.rs: failed to read `{yaml_path_display}`: {e}; \
             this file is the documented single source of truth for the application version"
        )
    });

    let (version, parsed) =
        build_version::extract_classic_info_version(&yaml_text).unwrap_or_else(|reason| {
            panic!(
                "classic-iced build.rs: could not extract `CLASSIC_Info.version` \
                 from `{yaml_path_display}`: {reason}"
            )
        });

    let cargo_pkg_version =
        std::env::var("CARGO_PKG_VERSION").expect("CARGO_PKG_VERSION must be set by Cargo");
    if version != cargo_pkg_version {
        panic!(
            "classic-iced build.rs: CLASSIC_Info.version `{version}` in \
             `{yaml_path_display}` disagrees with Cargo.toml \
             `version = \"{cargo_pkg_version}\"`. Update Cargo.toml's \
             `version` to match the YAML, or fix the YAML if Cargo.toml \
             is correct."
        );
    }

    println!("cargo::rustc-env=CLASSIC_APP_VERSION={version}");

    #[cfg(target_os = "windows")]
    embed_windows_resources(&icon_path, &version, parsed);

    #[cfg(not(target_os = "windows"))]
    let _ = (&icon_path, parsed);
}

#[cfg(target_os = "windows")]
fn embed_windows_resources(
    icon_path: &std::path::Path,
    version: &str,
    parsed: build_version::ParsedSemver,
) {
    if std::env::var("CARGO_CFG_TARGET_OS").as_deref() != Ok("windows") {
        return;
    }

    let icon_str = icon_path
        .to_str()
        .expect("CLASSIC.ico path must be valid UTF-8 for winresource");
    let packed = parsed.to_win32_version_u64();

    let mut res = winresource::WindowsResource::new();
    res.set_icon(icon_str)
        .set("ProductName", "CLASSIC")
        .set(
            "FileDescription",
            "CLASSIC — Crash Log Auto Scanner & Setup Integrity Checker",
        )
        .set("InternalName", "classic-iced.exe")
        .set("OriginalFilename", "classic-iced.exe")
        .set("ProductVersion", version)
        .set("FileVersion", version)
        .set_version_info(winresource::VersionInfo::PRODUCTVERSION, packed)
        .set_version_info(winresource::VersionInfo::FILEVERSION, packed);

    res.compile().unwrap_or_else(|err| {
        panic!("classic-iced build.rs: failed to compile Windows resources: {err}")
    });
}
