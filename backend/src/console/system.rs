// SPDX-License-Identifier: MPL-2.0
// Copyright (c) 2023–2026 BluInk

//! The operating system as a problem report should name it.

/// For example `Windows 11 (build 26300.7019) · x86_64`.
pub(super) fn describe() -> String {
    format!(
        "{} · {}",
        name().unwrap_or_else(|| std::env::consts::OS.to_owned()),
        std::env::consts::ARCH
    )
}

#[cfg(windows)]
fn name() -> Option<String> {
    let output = std::process::Command::new("cmd")
        .args(["/d", "/c", "ver"])
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    windows(&String::from_utf8_lossy(&output.stdout))
}

/// `ver` prints "Microsoft Windows [Version 10.0.26300.7019]", with the word
/// "Version" translated. Windows 11 still reports itself as 10.0.
#[cfg(any(windows, test))]
fn windows(ver: &str) -> Option<String> {
    let inside = ver.split_once('[')?.1.split_once(']')?.0;
    let version = inside.split_whitespace().last()?;
    let build = version.split('.').skip(2).collect::<Vec<_>>().join(".");
    let major: u32 = build.split('.').next()?.parse().ok()?;
    let release = if major >= 22_000 { 11 } else { 10 };
    Some(format!("Windows {release} (build {build})"))
}

#[cfg(target_os = "macos")]
fn name() -> Option<String> {
    let output = std::process::Command::new("sw_vers")
        .arg("-productVersion")
        .stdin(std::process::Stdio::null())
        .stderr(std::process::Stdio::null())
        .output()
        .ok()?;
    let version = String::from_utf8_lossy(&output.stdout).trim().to_owned();
    (!version.is_empty()).then(|| format!("macOS {version}"))
}

#[cfg(not(any(windows, target_os = "macos")))]
fn name() -> Option<String> {
    os_release(&std::fs::read_to_string("/etc/os-release").ok()?)
}

#[cfg(any(not(any(windows, target_os = "macos")), test))]
fn os_release(text: &str) -> Option<String> {
    let name = text
        .lines()
        .find_map(|line| line.strip_prefix("PRETTY_NAME="))?
        .trim()
        .trim_matches(|c| c == '"' || c == '\'');
    (!name.is_empty()).then(|| super::model::text(name))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn windows_names_its_release_and_build_in_any_language() {
        assert_eq!(
            windows("\r\nMicrosoft Windows [Version 10.0.26300.7019]\r\n").as_deref(),
            Some("Windows 11 (build 26300.7019)")
        );
        assert_eq!(
            windows("Microsoft Windows [Versión 10.0.19045.5131]").as_deref(),
            Some("Windows 10 (build 19045.5131)")
        );
        assert_eq!(windows("unexpected"), None);
    }

    #[test]
    fn linux_uses_the_distribution_pretty_name() {
        let release = "NAME=\"Fedora Linux\"\nPRETTY_NAME=\"Fedora Linux Asahi Remix 40\"\n";
        assert_eq!(
            os_release(release).as_deref(),
            Some("Fedora Linux Asahi Remix 40")
        );
        assert_eq!(os_release("NAME=x"), None);
    }

    #[test]
    fn description_always_names_the_architecture() {
        assert!(describe().ends_with(std::env::consts::ARCH));
    }
}
