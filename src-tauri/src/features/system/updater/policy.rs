use base64::{engine::general_purpose::STANDARD, Engine as _};
use semver::Version;
use url::Url;

pub(super) const STABLE: &str =
    "https://github.com/Sonder4/Agentero-ci/releases/latest/download/latest.json";
pub(super) const BETA: &str =
    "https://github.com/Sonder4/Agentero-ci/releases/download/updater-beta/latest.json";

pub(super) fn newer(current: &Version, candidate: &Version, stable: bool) -> bool {
    (!stable || candidate.pre.is_empty()) && candidate.cmp_precedence(current).is_gt()
}

fn https(url: &Url) -> bool {
    url.scheme() == "https"
        && url.port_or_known_default() == Some(443)
        && url.username().is_empty()
        && url.password().is_none()
        && url.fragment().is_none()
}

fn release_path(url: &Url) -> Option<Vec<&str>> {
    if !https(url) || url.host_str() != Some("github.com") || url.query().is_some() {
        return None;
    }
    let parts = url.path_segments()?.collect::<Vec<_>>();
    match parts.as_slice() {
        ["Sonder4", "Agentero-ci", "releases", ..] => Some(parts),
        _ => None,
    }
}

pub(super) fn allowed_redirect(url: &Url) -> bool {
    if !https(url) {
        return false;
    }
    match url.host_str() {
        Some("release-assets.githubusercontent.com" | "objects.githubusercontent.com") => true,
        Some("github.com") => release_path(url).is_some_and(|parts| match parts.as_slice() {
            [_, _, _, "latest", "download", "latest.json"] => true,
            [_, _, _, "download", "updater-beta", "latest.json"] => true,
            [_, _, _, "download", tag, filename] => {
                urlencoding::decode(tag).ok().is_some_and(|tag| {
                    tag.strip_prefix('v')
                        .is_some_and(|v| v.parse::<Version>().is_ok())
                }) && !filename.is_empty()
            }
            _ => false,
        }),
        _ => false,
    }
}

pub(super) fn asset_name(url: &Url, version: &str) -> Option<String> {
    let parts = release_path(url)?;
    let [_, _, _, "download", tag, name] = parts.as_slice() else {
        return None;
    };
    if urlencoding::decode(tag).ok()?.strip_prefix('v')? != version {
        return None;
    }
    let name = urlencoding::decode(name).ok()?;
    if name.is_empty() || name.contains(['/', '\\']) || name.chars().any(char::is_control) {
        return None;
    }
    Some(name.into_owned())
}

pub(super) fn fork_key(key: &str) -> bool {
    let Some(record) = STANDARD.decode(key.trim()).ok().and_then(|bytes| {
        let text = String::from_utf8(bytes).ok()?;
        STANDARD.decode(text.lines().nth(1)?).ok()
    }) else {
        return false;
    };
    // Minisign's binary record is algorithm + little-endian key id + public key.
    // Reject the old upstream key by id even if its outer comment is changed.
    record.len() == 42
        && record.starts_with(b"Ed")
        && record[2..10] != 0x78ce_fdb1_b979_0cbdu64.to_le_bytes()
}

/// Call only after the plugin has authenticated payload and trusted comment.
pub(super) fn signed_name(
    signature: &str,
    asset: &str,
    version: &str,
    os: &str,
    arch: &str,
) -> bool {
    let Some(signature) = STANDARD
        .decode(signature)
        .ok()
        .and_then(|bytes| String::from_utf8(bytes).ok())
    else {
        return false;
    };
    let Some(comment) = signature
        .lines()
        .nth(2)
        .and_then(|line| line.strip_prefix("trusted comment: "))
    else {
        return false;
    };
    let mut versions = comment
        .split('\t')
        .filter_map(|part| part.strip_prefix("version:"));
    let Some(signed_version) = versions.next() else {
        return false;
    };
    let Ok(signed_version) = signed_version.trim_start_matches('v').parse::<Version>() else {
        return false;
    };
    let Ok(announced) = version.parse::<Version>() else {
        return false;
    };
    if versions.next().is_some() || signed_version != announced {
        return false;
    }
    let mut files = comment
        .split('\t')
        .filter_map(|part| part.strip_prefix("file:"));
    let Some(file) = files.next() else {
        return false;
    };
    if files.next().is_some() || file.contains(['/', '\\']) {
        return false;
    }
    let versioned = format!("Agentero_{version}_");
    match os {
        "windows" => {
            let windows_arch = match arch {
                "x86_64" => "x64",
                "aarch64" => "arm64",
                _ => return false,
            };
            file == asset && file == format!("{versioned}{windows_arch}-setup.exe")
        }
        "linux" => file == asset && file.starts_with(&versioned) && file.ends_with(".AppImage"),
        "macos" => {
            file == "Agentero.app.tar.gz"
                && (asset == file
                    || asset == format!("Agentero_{arch}.app.tar.gz")
                    || asset == format!("{versioned}{arch}.app.tar.gz"))
        }
        _ => false,
    }
}
