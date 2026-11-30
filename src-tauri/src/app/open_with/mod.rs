//! "Open with" targets for the paper-folder control in the path bar.
//!
//! Mirrors the DSH `open-in-app` design: a fixed catalog (file manager,
//! editors, terminal) resolved against verified launchers, plus the **real**
//! application icon extracted from the installed bundle, so the menu never
//! ships hand-drawn brand marks. A platform or bundle without an extractable
//! icon falls back to a generic glyph in the UI.
//!
//! Detection is deliberately narrow. macOS checks the known application
//! folders only (no Launch Services query, no disk scan); Windows asks the
//! shell for an app's icon and falls back to the curated install paths plus
//! `PATH`; Linux uses `PATH` alone.

use crate::core::error::AppError;
use crate::core::process::SanitizeAppImageEnv;
#[cfg(any(target_os = "macos", windows))]
use base64::engine::general_purpose::STANDARD as BASE64;
#[cfg(any(target_os = "macos", windows))]
use base64::Engine as _;
use serde::Serialize;
use std::path::{Path, PathBuf};
use std::process::Command;

pub mod commands;

/// Stable id of the default file manager entry (Finder / Explorer / Files).
pub const FILE_MANAGER_ID: &str = "finder";
/// Stable id of the terminal entry; launches the Settings-preferred terminal.
pub const TERMINAL_ID: &str = "terminal";

/// Menu grouping/fallback-glyph hint for one entry.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub enum OpenWithKind {
    FileManager,
    Editor,
    Terminal,
}

#[derive(Debug, Clone, Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct OpenWithApp {
    /// Stable id used by `path_open_with`.
    pub id: String,
    /// Brand name shown verbatim.
    pub name: String,
    /// Grouping/fallback-glyph hint for the menu.
    pub kind: OpenWithKind,
    /// Real application icon as a PNG data URL; `None` when this platform has
    /// no extractable icon and the menu renders a generic glyph instead.
    pub icon: Option<String>,
}

struct EditorSpec {
    id: &'static str,
    name: &'static str,
    /// macOS `.app` base names (no extension), in probe order.
    #[cfg_attr(not(target_os = "macos"), allow(dead_code))]
    mac_names: &'static [&'static str],
    /// CLI commands on PATH (Windows/Linux; macOS fallback for CLI installs).
    cli: &'static [&'static str],
    /// Windows executables probed in the curated install folders.
    #[cfg_attr(not(windows), allow(dead_code))]
    win_exe: &'static [&'static str],
}

/// Curated editor order. Xcode is deliberately absent: this menu is for
/// opening a paper folder, and the list stays to editors people actually use.
const EDITORS: &[EditorSpec] = &[
    EditorSpec {
        id: "cursor",
        name: "Cursor",
        mac_names: &["Cursor"],
        cli: &["cursor"],
        win_exe: &["Cursor.exe"],
    },
    EditorSpec {
        id: "vscode",
        name: "VS Code",
        mac_names: &["Visual Studio Code"],
        cli: &["code", "code-insiders"],
        win_exe: &["Code.exe", "Code - Insiders.exe"],
    },
    EditorSpec {
        id: "zed",
        name: "Zed",
        mac_names: &["Zed"],
        cli: &["zed"],
        win_exe: &["Zed.exe"],
    },
    EditorSpec {
        id: "sublime",
        name: "Sublime Text",
        mac_names: &["Sublime Text"],
        cli: &["subl", "sublime_text"],
        win_exe: &["sublime_text.exe"],
    },
];

/// Where an editor id resolves to on this machine.
struct Target {
    path: PathBuf,
    kind: LaunchKind,
}

enum LaunchKind {
    /// A macOS `.app` bundle; launching goes through Launch Services.
    #[cfg(target_os = "macos")]
    MacApp,
    /// A CLI launcher found on `PATH`.
    Cli,
    /// A Windows executable found in a curated install folder.
    #[cfg(windows)]
    WindowsExe,
}

/// Menu entries in display order: file manager, installed editors, terminal.
/// `terminal_preference` is the Settings `terminalApp` id (empty = system
/// default) and only names/illustrates the terminal row.
pub fn probe(terminal_preference: &str) -> Vec<OpenWithApp> {
    let mut apps = vec![file_manager_entry()];
    apps.extend(EDITORS.iter().filter_map(editor_entry));
    apps.push(terminal_entry(terminal_preference));
    apps
}

/// Open `path` with `app_id`: the file manager, the terminal, or a probed
/// editor. Directories open as themselves; files open their parent directory.
pub fn open(app_id: &str, path: &Path, terminal_preference: &str) -> Result<(), AppError> {
    let dir = folder_for_path(path)?;
    let app_id = app_id.trim();
    if app_id == FILE_MANAGER_ID {
        return open_in_file_manager(&dir);
    }
    if app_id == TERMINAL_ID {
        crate::app::terminal::open_in_terminal(&dir, terminal_preference)?;
        return Ok(());
    }
    let spec = EDITORS
        .iter()
        .find(|spec| spec.id == app_id)
        .ok_or_else(|| AppError::message(format!("unknown open-with app: {app_id}")))?;
    let target = resolve(spec)
        .ok_or_else(|| AppError::message(format!("{} is not installed", spec.name)))?;
    log::debug!(
        target: "agentero::open_with",
        "opening {} with {} ({})",
        dir.display(),
        spec.name,
        target.path.display()
    );
    match target.kind {
        #[cfg(target_os = "macos")]
        LaunchKind::MacApp => launch_mac_app(&target.path, &dir),
        #[cfg(windows)]
        LaunchKind::WindowsExe => launch_cli(&target.path, &dir),
        LaunchKind::Cli => launch_cli(&target.path, &dir),
    }
}

fn file_manager_entry() -> OpenWithApp {
    #[cfg(target_os = "macos")]
    let (name, icon) = (
        "Finder",
        bundle_icon_data_url(Path::new("/System/Library/CoreServices/Finder.app")),
    );
    #[cfg(windows)]
    let (name, icon) = (
        "File Explorer",
        // A bare name has no file for the shell to resolve; use the absolute
        // system path so Explorer's own icon comes back.
        windows_icon_data_url(&std::env::var_os("WINDIR").map_or_else(
            || PathBuf::from(r"C:\Windows\explorer.exe"),
            |windir| PathBuf::from(windir).join("explorer.exe"),
        )),
    );
    #[cfg(all(unix, not(target_os = "macos")))]
    let (name, icon) = ("File Manager", None);
    OpenWithApp {
        id: FILE_MANAGER_ID.to_string(),
        name: name.to_string(),
        kind: OpenWithKind::FileManager,
        icon,
    }
}

/// The terminal row follows the Settings preference so its name and icon match
/// the app that `path_open_with` actually launches.
fn terminal_entry(terminal_preference: &str) -> OpenWithApp {
    // The preference picker is macOS-only, so the row is generic elsewhere.
    #[cfg(not(target_os = "macos"))]
    let _ = terminal_preference;
    #[cfg(target_os = "macos")]
    let (name, icon) = {
        let preferred = match terminal_preference.trim() {
            "iterm" => mac_bundle(&["iTerm2", "iTerm"]).map(|bundle| ("iTerm2", bundle)),
            "otty" => mac_bundle(&["Otty"]).map(|bundle| ("Otty", bundle)),
            _ => None,
        };
        let (name, bundle) = preferred
            .or_else(|| terminal_bundle().map(|bundle| ("Terminal", bundle)))
            .unwrap_or_else(|| ("Terminal", PathBuf::new()));
        let icon = if bundle.as_os_str().is_empty() {
            None
        } else {
            bundle_icon_data_url(&bundle)
        };
        (name, icon)
    };
    #[cfg(not(target_os = "macos"))]
    let (name, icon) = ("Terminal", None);
    OpenWithApp {
        id: TERMINAL_ID.to_string(),
        name: name.to_string(),
        kind: OpenWithKind::Terminal,
        icon,
    }
}

fn editor_entry(spec: &EditorSpec) -> Option<OpenWithApp> {
    let target = resolve(spec)?;
    let icon = match target.kind {
        #[cfg(target_os = "macos")]
        LaunchKind::MacApp => bundle_icon_data_url(&target.path),
        #[cfg(windows)]
        LaunchKind::WindowsExe => windows_icon_data_url(&target.path),
        #[cfg(windows)]
        LaunchKind::Cli => windows_icon_data_url(&windows_icon_exe(spec, &target.path)?),
        #[cfg(not(windows))]
        LaunchKind::Cli => None,
    };
    Some(OpenWithApp {
        id: spec.id.to_string(),
        name: spec.name.to_string(),
        kind: OpenWithKind::Editor,
        icon,
    })
}

/// Validate the target and return the directory to open.
fn folder_for_path(path: &Path) -> Result<PathBuf, AppError> {
    if path.as_os_str().is_empty() {
        return Err(AppError::message("path is required"));
    }
    let meta = std::fs::metadata(path)
        .map_err(|e| AppError::message(format!("path not found ({}): {e}", path.display())))?;
    if meta.is_dir() {
        return Ok(path.to_path_buf());
    }
    path.parent()
        .filter(|p| !p.as_os_str().is_empty())
        .map(Path::to_path_buf)
        .ok_or_else(|| AppError::message("cannot resolve parent directory"))
}

fn resolve(spec: &EditorSpec) -> Option<Target> {
    #[cfg(target_os = "macos")]
    if let Some(app) = mac_bundle(spec.mac_names) {
        return Some(Target {
            path: app,
            kind: LaunchKind::MacApp,
        });
    }
    #[cfg(windows)]
    if let Some(exe) = windows_editor_exe(spec) {
        return Some(Target {
            path: exe,
            kind: LaunchKind::WindowsExe,
        });
    }
    for bin in spec.cli {
        if let Ok(path) = which::which(bin) {
            return Some(Target {
                path,
                kind: LaunchKind::Cli,
            });
        }
    }
    None
}

/// Locate a macOS `.app` in the standard application folders.
///
/// Known paths only, deliberately: DSH's catalog does the same and avoids
/// Spotlight/Launch Services work on every probe. A bundle moved outside these
/// folders simply does not appear; reinstalling brings it back.
#[cfg(target_os = "macos")]
fn mac_bundle(names: &[&str]) -> Option<PathBuf> {
    let mut dirs = vec![PathBuf::from("/Applications")];
    if let Some(home) = std::env::var_os("HOME") {
        dirs.push(PathBuf::from(home).join("Applications"));
    }
    for dir in dirs {
        for name in names {
            let candidate = dir.join(format!("{name}.app"));
            if candidate.is_dir() {
                return Some(candidate);
            }
        }
    }
    None
}

#[cfg(target_os = "macos")]
fn terminal_bundle() -> Option<PathBuf> {
    [
        "/System/Applications/Utilities/Terminal.app",
        "/Applications/Utilities/Terminal.app",
    ]
    .into_iter()
    .map(PathBuf::from)
    .find(|path| path.is_dir())
}

/// Find an editor executable in the places its installer uses on Windows.
///
/// The per-user `%LOCALAPPDATA%\Programs` location is where the VS Code, Cursor
/// and Zed installers put the app by default; `%ProgramFiles%` covers
/// machine-wide installs (Sublime Text). Only these folders are probed — no
/// registry walk, no recursive disk scan.
#[cfg(windows)]
fn windows_editor_exe(spec: &EditorSpec) -> Option<PathBuf> {
    let mut roots: Vec<PathBuf> = Vec::new();
    if let Some(local) = std::env::var_os("LOCALAPPDATA") {
        roots.push(PathBuf::from(local).join("Programs"));
    }
    if let Some(program_files) = std::env::var_os("ProgramFiles") {
        roots.push(PathBuf::from(program_files));
    }
    if let Some(program_files_x86) = std::env::var_os("ProgramFiles(x86)") {
        roots.push(PathBuf::from(program_files_x86));
    }
    // Installer folder names differ from the product name for some editors.
    let dirs: &[&str] = match spec.id {
        "cursor" => &["cursor"],
        "vscode" => &["Microsoft VS Code", "VSCode"],
        "zed" => &["Zed"],
        "sublime" => &["Sublime Text", "Sublime Text 3"],
        _ => &[],
    };
    for root in roots {
        for dir in dirs {
            for exe in spec.win_exe {
                let candidate = root.join(dir).join(exe);
                if candidate.is_file() {
                    return Some(candidate);
                }
            }
        }
    }
    None
}

/// The real executable behind an editor, for icon extraction.
///
/// A CLI launcher on `PATH` is often a shell wrapper (`code.cmd`, `cursor.cmd`)
/// or a `bin/` shim, and the app may sit outside the curated install folders —
/// `D:\\VS_Code` and `D:\\Zed` are common on Windows. Walk from the launcher
/// toward its root and take the first known executable name.
#[cfg(windows)]
fn windows_icon_exe(spec: &EditorSpec, launcher: &Path) -> Option<PathBuf> {
    let is_exe = |path: &Path| {
        path.extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    };
    if is_exe(launcher) {
        return Some(launcher.to_path_buf());
    }
    let mut dir = launcher.parent()?;
    // `<root>\bin\code.cmd` → `<root>`; `<root>\code.cmd` → `<root>`.
    for _ in 0..3 {
        for exe in spec.win_exe {
            let candidate = dir.join(exe);
            if candidate.is_file() {
                return Some(candidate);
            }
        }
        dir = dir.parent()?;
    }
    None
}

/// Real application icon as a PNG data URL.
///
/// macOS: `plutil` reads `CFBundleIconFile` from the bundle, then `sips`
/// converts the `.icns` to a 128px PNG. Windows: the shell resolves the file's
/// icon and GDI hands back its pixels. Any failure yields `None` and the UI
/// draws a generic glyph.
#[cfg(target_os = "macos")]
fn bundle_icon_data_url(bundle: &Path) -> Option<String> {
    let resources = bundle.join("Contents").join("Resources");
    // A plist may name an icon that is not on disk; only then scan Resources.
    let icon_file = plist_icon_file(bundle)
        .filter(|name| resources.join(name).is_file())
        .or_else(|| first_icns(&resources))?;
    let icns = resources.join(icon_file);
    let work = tempfile::tempdir().ok()?;
    let out = work.path().join("icon.png");
    let status = command("sips")
        .args(["-s", "format", "png", "-Z", "128"])
        .arg(&icns)
        .arg("--out")
        .arg(&out)
        .status()
        .ok()?;
    if !status.success() {
        log::debug!(target: "agentero::open_with", "sips failed for {}", icns.display());
        return None;
    }
    let bytes = std::fs::read(&out).ok()?;
    Some(format!("data:image/png;base64,{}", BASE64.encode(bytes)))
}

/// `CFBundleIconFile` may omit the `.icns` extension.
#[cfg(target_os = "macos")]
fn plist_icon_file(bundle: &Path) -> Option<String> {
    let info = bundle.join("Contents").join("Info.plist");
    let output = command("plutil")
        .args(["-convert", "json", "-o", "-"])
        .arg(info)
        .output()
        .ok()?;
    if !output.status.success() {
        return None;
    }
    let value: serde_json::Value = serde_json::from_slice(&output.stdout).ok()?;
    let declared = value.get("CFBundleIconFile")?.as_str()?.trim();
    if declared.is_empty() {
        return None;
    }
    Some(if declared.ends_with(".icns") {
        declared.to_string()
    } else {
        format!("{declared}.icns")
    })
}

#[cfg(target_os = "macos")]
fn first_icns(resources: &Path) -> Option<String> {
    let mut names: Vec<String> = std::fs::read_dir(resources)
        .ok()?
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| name.ends_with(".icns"))
        .collect();
    names.sort();
    names.into_iter().next()
}

fn open_in_file_manager(dir: &Path) -> Result<(), AppError> {
    #[cfg(target_os = "macos")]
    let mut command = command("open");
    #[cfg(windows)]
    let mut command = command("explorer");
    #[cfg(all(unix, not(target_os = "macos")))]
    let mut command = command("xdg-open");
    command.arg(dir);
    spawn(command)
}

/// Launch a `.app` bundle so macOS resolves it exactly like Finder's Open With.
#[cfg(target_os = "macos")]
fn launch_mac_app(app: &Path, dir: &Path) -> Result<(), AppError> {
    let status = command("open")
        .arg("-a")
        .arg(app)
        .arg(dir)
        .status()
        .map_err(|e| AppError::message(format!("failed to open {}: {e}", app.display())))?;
    if !status.success() {
        return Err(AppError::message(format!(
            "failed to open {} (exit {status})",
            app.display()
        )));
    }
    Ok(())
}

/// Run an editor's CLI launcher with the folder as its argument.
fn launch_cli(bin: &Path, dir: &Path) -> Result<(), AppError> {
    #[cfg(windows)]
    let mut command = {
        let wrapper = bin
            .extension()
            .and_then(|ext| ext.to_str())
            .is_some_and(|ext| ext.eq_ignore_ascii_case("cmd") || ext.eq_ignore_ascii_case("bat"));
        if wrapper {
            // `.cmd`/`.bat` installers cannot be spawned directly on Windows.
            let mut command = command("cmd.exe");
            command.args(["/D", "/C"]).arg(bin);
            command
        } else {
            command(bin)
        }
    };
    #[cfg(not(windows))]
    let mut command = command(bin);
    command.arg(dir);
    #[cfg(windows)]
    crate::core::process::hide_console_window(&mut command);
    spawn(command)
}

fn command(program: impl AsRef<std::ffi::OsStr>) -> Command {
    let mut command = Command::new(program);
    command.sanitize_appimage_env();
    command
}

/// Detach the child; the in-app action only needs the launch to be accepted.
fn spawn(mut command: Command) -> Result<(), AppError> {
    command
        .spawn()
        .map(|_| ())
        .map_err(|e| AppError::message(format!("failed to launch: {e}")))
}

/// Real icon of a Windows executable as a PNG data URL.
///
/// `SHGetFileInfoW` returns the same large icon Explorer shows; its colour
/// bitmap is read back with `GetDIBits`, composited over white (icons are
/// authored for a light background, and the UI slot sits on either theme), and
/// encoded as PNG.
#[cfg(windows)]
fn windows_icon_data_url(exe: &Path) -> Option<String> {
    use std::os::windows::ffi::OsStrExt;
    use windows_sys::Win32::UI::Shell::{SHGetFileInfoW, SHFILEINFOW, SHGFI_ICON, SHGFI_LARGEICON};
    use windows_sys::Win32::UI::WindowsAndMessaging::DestroyIcon;

    let wide: Vec<u16> = exe
        .as_os_str()
        .encode_wide()
        .chain(std::iter::once(0))
        .collect();
    let mut info: SHFILEINFOW = unsafe { std::mem::zeroed() };
    // SAFETY: `wide` is NUL-terminated, and `info` is a zeroed SHFILEINFOW of
    // exactly the size passed below. The returned icon handle is destroyed
    // before this function returns.
    unsafe {
        let ok = SHGetFileInfoW(
            wide.as_ptr(),
            0,
            &mut info,
            std::mem::size_of::<SHFILEINFOW>() as u32,
            SHGFI_ICON | SHGFI_LARGEICON,
        );
        if ok == 0 || info.hIcon.is_null() {
            return None;
        }
        let png = icon_bitmap_png(info.hIcon);
        DestroyIcon(info.hIcon);
        png
    }
}

/// Read an icon handle's colour bitmap and encode it as a PNG data URL.
#[cfg(windows)]
unsafe fn icon_bitmap_png(
    icon: windows_sys::Win32::UI::WindowsAndMessaging::HICON,
) -> Option<String> {
    use windows_sys::Win32::Graphics::Gdi::{
        DeleteObject, GetDC, GetDIBits, GetObjectW, ReleaseDC, BITMAP, BITMAPINFO,
        BITMAPINFOHEADER, BI_RGB, DIB_RGB_COLORS,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{GetIconInfo, ICONINFO};

    /// Bigger than the 16px UI slot: the webview downscales the bitmap.
    const MAX_SIDE: i32 = 32;

    let mut icon_info: ICONINFO = std::mem::zeroed();
    if GetIconInfo(icon, &mut icon_info) == 0 {
        return None;
    }
    let colour = icon_info.hbmColor;
    let mask = icon_info.hbmMask;
    // The mask is only needed to free it; the colour bitmap carries alpha.
    if !mask.is_null() {
        DeleteObject(mask as _);
    }
    if colour.is_null() {
        return None;
    }

    let mut bitmap: BITMAP = std::mem::zeroed();
    let read = GetObjectW(
        colour as _,
        std::mem::size_of::<BITMAP>() as i32,
        (&mut bitmap as *mut BITMAP).cast(),
    );
    if read == 0 {
        DeleteObject(colour as _);
        return None;
    }
    let width = bitmap.bmWidth.clamp(1, MAX_SIDE) as u32;
    let height = bitmap.bmHeight.clamp(1, MAX_SIDE) as u32;

    let screen = GetDC(std::ptr::null_mut());
    let mut header: BITMAPINFO = std::mem::zeroed();
    header.bmiHeader = BITMAPINFOHEADER {
        biSize: std::mem::size_of::<BITMAPINFOHEADER>() as u32,
        biWidth: width as i32,
        // Negative height: rows top-down.
        biHeight: -(height as i32),
        biPlanes: 1,
        biBitCount: 32,
        biCompression: BI_RGB,
        ..std::mem::zeroed()
    };
    let mut bgra = vec![0u8; (width * height * 4) as usize];
    let rows = GetDIBits(
        screen,
        colour,
        0,
        height,
        bgra.as_mut_ptr().cast(),
        &mut header,
        DIB_RGB_COLORS,
    );
    ReleaseDC(std::ptr::null_mut(), screen);
    DeleteObject(colour as _);
    if rows != height as i32 {
        return None;
    }

    // Icons carry straight (non-premultiplied) BGRA. Legacy 32-bit icons can
    // leave alpha at zero for every pixel, which means fully opaque.
    let pixels = bgra.as_chunks::<4>().0;
    let opaque = pixels.iter().all(|px| px[3] == 0);
    let mut rgb = Vec::with_capacity((width * height * 3) as usize);
    for px in pixels {
        let alpha = if opaque {
            1.0
        } else {
            f32::from(px[3]) / 255.0
        };
        let over_white =
            |channel: u8| (f32::from(channel) * alpha + 255.0 * (1.0 - alpha)).round() as u8;
        rgb.push(over_white(px[2]));
        rgb.push(over_white(px[1]));
        rgb.push(over_white(px[0]));
    }

    let mut out = Vec::new();
    {
        let mut encoder = png::Encoder::new(std::io::Cursor::new(&mut out), width, height);
        encoder.set_color(png::ColorType::Rgb);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().ok()?;
        writer.write_image_data(&rgb).ok()?;
    }
    Some(format!("data:image/png;base64,{}", BASE64.encode(out)))
}
