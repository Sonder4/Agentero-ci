//! User skill storage and ownership-checked project projections.

use crate::error::AppError;
use crate::frontmatter::{frontmatter_block, scalar_field};
use crate::fs::{atomic_write, json_store, SidecarLock};
use serde::Serialize;
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};

const MARKER: &str = ".agentero-managed";
type Tree = BTreeMap<PathBuf, Option<SkillFile>>;

#[derive(PartialEq, Eq)]
struct SkillFile {
    bytes: Vec<u8>,
    executable: bool,
}

impl From<Vec<u8>> for SkillFile {
    fn from(bytes: Vec<u8>) -> Self {
        Self {
            bytes,
            executable: false,
        }
    }
}

fn executable(metadata: &fs::Metadata) -> bool {
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        metadata.permissions().mode() & 0o111 != 0
    }
    #[cfg(not(unix))]
    {
        let _ = metadata;
        false
    }
}

#[derive(Serialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct ManagedSkill {
    pub name: String,
    pub description: String,
    pub builtin: bool,
    pub enabled: bool,
    pub overrides_builtin: bool,
    pub content: Option<String>,
}

pub fn user_root() -> PathBuf {
    crate::paths::agentero_data_dir().join("skills")
}

fn real_dir(metadata: &fs::Metadata) -> bool {
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if metadata.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    metadata.is_dir() && !metadata.file_type().is_symlink()
}

fn valid_name(name: &str) -> bool {
    !name.is_empty()
        && name.len() <= 64
        && !name.starts_with('-')
        && !name.ends_with('-')
        && !name.contains("--")
        && name
            .bytes()
            .all(|b| b.is_ascii_lowercase() || b.is_ascii_digit() || b == b'-')
        && !matches!(name, "con" | "prn" | "aux" | "nul")
        && !(name.len() == 4
            && matches!(&name[..3], "com" | "lpt")
            && name.as_bytes()[3].is_ascii_digit())
}

fn metadata(name: &str, content: &str) -> Result<String, AppError> {
    let block =
        frontmatter_block(content).ok_or_else(|| AppError::message("Missing Skill frontmatter"))?;
    let description = scalar_field(block, "description").unwrap_or_default();
    if !valid_name(name)
        || scalar_field(block, "name").as_deref() != Some(name)
        || description.trim().is_empty()
        || description.chars().count() > 1024
    {
        return Err(AppError::message("Invalid Skill name or description"));
    }
    Ok(description)
}

fn builtins() -> BTreeMap<String, Tree> {
    let mut skills = BTreeMap::<String, Tree>::new();
    for (relative, body) in super::vault::bundled_skill_files() {
        let Some((name, file)) = relative
            .strip_prefix(".agents/skills/")
            .and_then(|rest| rest.split_once('/'))
        else {
            continue;
        };
        let tree = skills.entry(name.to_owned()).or_default();
        let path = PathBuf::from(file);
        for dir in path
            .ancestors()
            .skip(1)
            .filter(|dir| !dir.as_os_str().is_empty())
        {
            tree.entry(dir.to_owned()).or_insert(None);
        }
        tree.insert(path, Some(body.as_bytes().to_vec().into()));
    }
    skills.retain(|name, tree| body(tree).and_then(|text| metadata(name, text)).is_ok());
    skills
}

fn read_tree(dir: &Path) -> Result<Tree, AppError> {
    fn walk(root: &Path, dir: &Path, tree: &mut Tree, bytes: &mut u64) -> Result<(), AppError> {
        for entry in fs::read_dir(dir)? {
            let entry = entry?;
            if dir == root && entry.file_name() == MARKER {
                continue;
            }
            let path = entry.path();
            let metadata = fs::symlink_metadata(&path)?;
            let rel = path
                .strip_prefix(root)
                .map_err(|_| AppError::message("Invalid skill path"))?;
            if tree.len() >= 1024 || rel.to_str().is_none() {
                return Err(AppError::message(
                    "Skill contains too many files or an invalid path",
                ));
            }
            if real_dir(&metadata) {
                tree.insert(rel.to_owned(), None);
                walk(root, &path, tree, bytes)?;
            } else if metadata.is_file() && !metadata.file_type().is_symlink() {
                *bytes += metadata.len();
                if *bytes > 32 * 1024 * 1024 {
                    return Err(AppError::message("Skill exceeds 32 MiB"));
                }
                tree.insert(
                    rel.to_owned(),
                    Some(SkillFile {
                        bytes: fs::read(path)?,
                        executable: executable(&metadata),
                    }),
                );
            } else {
                return Err(AppError::message("Skill contains a link or special file"));
            }
        }
        Ok(())
    }
    if !real_dir(&fs::symlink_metadata(dir)?) {
        return Err(AppError::message(
            "Skill directory must be a regular directory",
        ));
    }
    let mut tree = BTreeMap::new();
    let mut bytes = 0;
    walk(dir, dir, &mut tree, &mut bytes)?;
    Ok(tree)
}

fn body(tree: &Tree) -> Result<&str, AppError> {
    tree.get(Path::new("SKILL.md"))
        .and_then(Option::as_ref)
        .and_then(|file| std::str::from_utf8(&file.bytes).ok())
        .filter(|text| text.len() <= 64 * 1024)
        .ok_or_else(|| AppError::message("Expected a UTF-8 SKILL.md of at most 64 KiB"))
}

fn user_trees(root: &Path) -> Result<BTreeMap<String, Tree>, AppError> {
    let entries = match fs::read_dir(root) {
        Ok(entries) => entries,
        Err(error) if error.kind() == ErrorKind::NotFound => return Ok(BTreeMap::new()),
        Err(error) => return Err(error.into()),
    };
    let mut skills = BTreeMap::new();
    for entry in entries {
        let entry = entry?;
        let Ok(name) = entry.file_name().into_string() else {
            continue;
        };
        if !valid_name(&name) || !real_dir(&fs::symlink_metadata(entry.path())?) {
            continue;
        }
        let tree = match read_tree(&entry.path()) {
            Ok(tree) => tree,
            Err(error @ AppError::Io(_)) => return Err(error),
            Err(_) => continue,
        };
        if body(&tree).and_then(|text| metadata(&name, text)).is_ok() {
            skills.insert(name, tree);
        }
    }
    Ok(skills)
}

fn disabled(root: &Path) -> Result<BTreeSet<String>, AppError> {
    match fs::read(root.join("disabled.json")) {
        Ok(bytes) => Ok(serde_json::from_slice(&bytes)?),
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(BTreeSet::new()),
        Err(error) => Err(error.into()),
    }
}

pub fn list(root: &Path) -> Result<Vec<ManagedSkill>, AppError> {
    let disabled = disabled(root)?;
    let builtin = builtins();
    let user = user_trees(root)?;
    Ok([(&builtin, true), (&user, false)]
        .into_iter()
        .flat_map(|(skills, is_builtin)| {
            let builtin = &builtin;
            let user = &user;
            let disabled = &disabled;
            skills.iter().filter_map(move |(name, tree)| {
                let content = body(tree).ok()?;
                Some(ManagedSkill {
                    name: name.clone(),
                    description: metadata(name, content).ok()?,
                    builtin: is_builtin,
                    enabled: !disabled.contains(name) && (!is_builtin || !user.contains_key(name)),
                    overrides_builtin: !is_builtin && builtin.contains_key(name),
                    content: (!is_builtin).then(|| content.to_owned()),
                })
            })
        })
        .collect())
}

fn write_tree(dir: &Path, tree: &Tree) -> Result<(), AppError> {
    fs::create_dir(dir)?;
    for (rel, file) in tree {
        let path = dir.join(rel);
        if let Some(file) = file {
            fs::write(&path, &file.bytes)?;
            #[cfg(unix)]
            {
                use std::os::unix::fs::PermissionsExt;
                let mode = if file.executable { 0o755 } else { 0o644 };
                fs::set_permissions(&path, fs::Permissions::from_mode(mode))?;
            }
        } else {
            fs::create_dir(path)?;
        }
    }
    Ok(())
}

fn install(root: &Path, name: &str, tree: &Tree) -> Result<(), AppError> {
    metadata(name, body(tree)?)?;
    fs::create_dir_all(root)?;
    let _guard = SidecarLock::acquire(&root.join("store"))?;
    let target = root.join(name);
    if target.symlink_metadata().is_ok() {
        return Err(AppError::message(
            "A user skill with this name already exists",
        ));
    }
    let temp = tempfile::tempdir_in(root)?;
    let staged = temp.path().join("skill");
    write_tree(&staged, tree)?;
    fs::rename(staged, target)?;
    Ok(())
}

pub fn add_folder(root: &Path, folder: &Path) -> Result<(), AppError> {
    let name = folder
        .file_name()
        .and_then(|value| value.to_str())
        .ok_or_else(|| AppError::message("Invalid skill folder"))?;
    install(root, name, &read_tree(folder)?)
}

pub fn create(root: &Path, name: &str, description: &str) -> Result<(), AppError> {
    if !valid_name(name) {
        return Err(AppError::message("Invalid Skill name"));
    }
    let description = description.trim().replace('\r', "");
    let description = description
        .lines()
        .map(|line| format!("  {line}\n"))
        .collect::<String>();
    let content = format!("---\nname: {name}\ndescription: >-\n{description}---\n\n# {name}\n");
    install(
        root,
        name,
        &BTreeMap::from([(PathBuf::from("SKILL.md"), Some(content.into_bytes().into()))]),
    )
}

pub fn change(root: &Path, name: &str, action: &str, content: &str) -> Result<(), AppError> {
    if !valid_name(name) {
        return Err(AppError::message("Invalid Skill name"));
    }
    fs::create_dir_all(root)?;
    let _guard = SidecarLock::acquire(&root.join("store"))?;
    let target = root.join(name);
    match action {
        "enable" | "disable" => {
            let mut names = disabled(root)?;
            if action == "enable" {
                names.remove(name);
            } else {
                names.insert(name.to_owned());
            }
            json_store(&root.join("disabled.json"), &names)
        }
        "edit" | "delete" => {
            let original = read_tree(&target)?;
            metadata(name, body(&original)?)?;
            if action == "delete" {
                let temp = tempfile::tempdir_in(root)?;
                fs::rename(target, temp.path().join("deleted"))?;
                return Ok(());
            }
            metadata(name, content)?;
            if content.len() > 64 * 1024 {
                return Err(AppError::message("SKILL.md exceeds 64 KiB"));
            }
            Ok(atomic_write(&target.join("SKILL.md"), content.as_bytes())?)
        }
        _ => Err(AppError::message("Unknown skill operation")),
    }
}

fn fingerprint(tree: &Tree) -> String {
    format!("agentero-skills-v1:{}", digest(tree, false))
}

fn digest(tree: &Tree, normalize: bool) -> String {
    // Keep the v1 bytes-only digest so existing markers and legacy adoption hashes
    // stay valid. Tree equality still includes executable flags for projection updates.
    let mut hash = Sha256::new();
    for (path, bytes) in tree {
        let path = path
            .components()
            .map(|part| part.as_os_str().to_string_lossy())
            .collect::<Vec<_>>()
            .join("/");
        hash.update((path.len() as u64).to_le_bytes());
        hash.update(path.as_bytes());
        hash.update([u8::from(bytes.is_some())]);
        if let Some(file) = bytes {
            let bytes = &file.bytes;
            if normalize {
                if let Ok(text) = std::str::from_utf8(bytes) {
                    let lf = text.replace("\r\n", "\n");
                    hash.update((lf.len() as u64).to_le_bytes());
                    hash.update(lf.as_bytes());
                    continue;
                }
            }
            hash.update((bytes.len() as u64).to_le_bytes());
            hash.update(bytes);
        }
    }
    hex::encode(hash.finalize())
}

const PROJECT_PLACEMENTS: [&str; 2] = [".agents/skills", ".claude/skills"];
const LEGACY_HASHES: &str = include_str!("legacy_skill_hashes.txt");

fn legacy(name: &str, tree: &Tree) -> bool {
    let hash = digest(tree, true);
    LEGACY_HASHES.lines().any(|line| {
        let mut columns = line.split_ascii_whitespace();
        columns.next() == Some(name) && columns.next() == Some(hash.as_str())
    })
}

#[derive(Serialize, serde::Deserialize, specta::Type)]
#[serde(rename_all = "camelCase")]
pub struct SkillConflict {
    pub name: String,
    pub placement: String,
    pub fingerprint: String,
}

enum Ownership {
    Managed,
    Legacy,
    Local,
}

fn ownership(target: &Path, name: &str, current: &Tree, adopt_legacy: bool) -> Ownership {
    let marker = target.join(MARKER);
    match marker.symlink_metadata() {
        Ok(metadata)
            if metadata.is_file()
                && !metadata.file_type().is_symlink()
                && metadata.len() < 128
                && fs::read_to_string(&marker).ok().as_deref() == Some(&fingerprint(current)) =>
        {
            Ownership::Managed
        }
        Err(error)
            if error.kind() == ErrorKind::NotFound && adopt_legacy && legacy(name, current) =>
        {
            Ownership::Legacy
        }
        _ => Ownership::Local,
    }
}

pub(crate) fn checked_directory(
    root: &Path,
    subdir: &Path,
    create: bool,
) -> Result<Option<PathBuf>, AppError> {
    let mut directory = root.to_owned();
    if !real_dir(&fs::symlink_metadata(&directory)?) {
        return Ok(None);
    }
    for part in subdir.components() {
        directory.push(part);
        match directory.symlink_metadata() {
            Ok(metadata) if !real_dir(&metadata) => return Ok(None),
            Ok(_) => {}
            Err(error) if error.kind() == ErrorKind::NotFound && create => {
                match fs::create_dir(&directory) {
                    Ok(()) => {}
                    Err(error)
                        if error.kind() == ErrorKind::AlreadyExists
                            && real_dir(&fs::symlink_metadata(&directory)?) => {}
                    Err(error) => return Err(error.into()),
                }
            }
            Err(error) if error.kind() == ErrorKind::NotFound => return Ok(None),
            Err(error) => return Err(error.into()),
        }
    }
    Ok(Some(directory))
}

pub fn conflicts(root: &Path) -> Result<Vec<SkillConflict>, AppError> {
    let builtin = builtins();
    let mut items = Vec::new();
    for placement in PROJECT_PLACEMENTS {
        let Some(directory) = checked_directory(root, Path::new(placement), false)? else {
            continue;
        };
        for name in builtin.keys() {
            let target = directory.join(name);
            let Ok(current) = read_tree(&target) else {
                continue;
            };
            if matches!(ownership(&target, name, &current, true), Ownership::Local) {
                items.push(SkillConflict {
                    name: name.clone(),
                    placement: placement.into(),
                    fingerprint: fingerprint(&current),
                });
            }
        }
    }
    Ok(items)
}

pub fn replace_local(
    root: &Path,
    users: &Path,
    conflict: &SkillConflict,
) -> Result<String, AppError> {
    let _guard = SidecarLock::acquire(&users.join("store"))?;
    if !PROJECT_PLACEMENTS.contains(&conflict.placement.as_str()) {
        return Err(AppError::message("Unknown skill placement"));
    }
    let builtin = builtins();
    let tree = builtin
        .get(&conflict.name)
        .ok_or_else(|| AppError::message("Unknown built-in skill"))?;
    let directory = checked_directory(root, Path::new(&conflict.placement), false)?
        .ok_or_else(|| AppError::message("Skill location is missing or linked"))?;
    let target = directory.join(&conflict.name);
    let current = read_tree(&target)?;
    if conflict.fingerprint != fingerprint(&current)
        || !matches!(
            ownership(&target, &conflict.name, &current, true),
            Ownership::Local
        )
    {
        return Err(AppError::message(
            "Local skill changed. Refresh before replacing it",
        ));
    }
    let backup_root = checked_directory(root, Path::new(".agentero/skill-backups"), true)?
        .ok_or_else(|| AppError::message("Skill backup location is linked"))?;
    let backup = tempfile::Builder::new()
        .prefix(&format!("{}-", conflict.name))
        .tempdir_in(backup_root)?;
    let stage = tempfile::tempdir_in(&directory)?;
    let staged = stage.path().join("next");
    write_tree(&staged, tree)?;
    fs::write(staged.join(MARKER), fingerprint(tree))?;
    let previous = backup.path().join(&conflict.name);
    fs::rename(&target, &previous)?;
    if let Err(error) = fs::rename(&staged, &target) {
        if fs::rename(&previous, &target).is_err() {
            let recovery = backup.keep();
            return Err(AppError::message(format!(
                "Restore the previous skill from {}: {error}",
                recovery.display()
            )));
        }
        return Err(error.into());
    }
    let location = backup.keep();
    log::info!(
        "replaced local skill {} and backed it up at {}",
        target.display(),
        location.display()
    );
    Ok(location.to_string_lossy().into_owned())
}

#[derive(Default)]
pub struct ProjectionChanges {
    pub created: Vec<String>,
    pub updated: Vec<String>,
}

fn project(
    root: &Path,
    destination: &Path,
    desired: &BTreeMap<String, Tree>,
    adopt_legacy: bool,
) -> Result<ProjectionChanges, AppError> {
    let mut changes = ProjectionChanges::default();
    let Some(directory) = checked_directory(root, destination, true)? else {
        return Ok(changes);
    };
    let builtin = adopt_legacy.then(builtins);
    let existing = fs::read_dir(&directory)?
        .filter_map(Result::ok)
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| valid_name(name))
        .collect::<BTreeSet<_>>();
    for name in existing
        .iter()
        .chain(desired.keys().filter(|name| !existing.contains(*name)))
    {
        let target = directory.join(name);
        let next = desired.get(name);
        let existed = target.symlink_metadata().is_ok();
        let mut adopted = false;
        if existed {
            if !target
                .symlink_metadata()
                .is_ok_and(|metadata| real_dir(&metadata))
            {
                continue;
            }
            let is_builtin = builtin
                .as_ref()
                .is_some_and(|skills| skills.contains_key(name));
            if !is_builtin && !target.join(MARKER).exists() {
                continue;
            }
            let Ok(current) = read_tree(&target) else {
                continue;
            };
            match ownership(&target, name, &current, is_builtin) {
                Ownership::Managed if next != Some(&current) => {}
                Ownership::Legacy => adopted = true,
                Ownership::Local if is_builtin => {
                    log::info!(
                        "preserved local skill overriding built-in at {}",
                        target.display()
                    );
                    continue;
                }
                _ => continue,
            }
        }
        let temp = tempfile::tempdir_in(&directory)?;
        let staged = temp.path().join("next");
        if let Some(tree) = next {
            write_tree(&staged, tree)?;
            fs::write(staged.join(MARKER), fingerprint(tree))?;
        }
        let previous = temp.path().join("previous");
        if existed {
            fs::rename(&target, &previous)?;
        }
        if let Some(tree) = next {
            if let Err(error) = fs::rename(&staged, &target) {
                if previous.is_dir() && fs::rename(&previous, &target).is_err() {
                    let recovery = temp.keep();
                    return Err(AppError::message(format!(
                        "Restore the previous skill from {}: {error}",
                        recovery.display()
                    )));
                }
                return Err(error.into());
            }
            let paths = if existed {
                &mut changes.updated
            } else {
                &mut changes.created
            };
            paths.extend(
                tree.iter()
                    .filter(|(_, bytes)| bytes.is_some())
                    .map(|(path, _)| {
                        destination
                            .join(name)
                            .join(path)
                            .to_string_lossy()
                            .replace('\\', "/")
                    }),
            );
        }
        if adopted {
            log::info!(
                "adopted historical bundled skill at {} enabled={}",
                target.display(),
                next.is_some()
            );
        }
    }
    Ok(changes)
}

fn desired(root: &Path) -> Result<BTreeMap<String, Tree>, AppError> {
    let disabled = disabled(root)?;
    let mut skills = builtins();
    skills.extend(user_trees(root)?);
    skills.retain(|name, _| !disabled.contains(name));
    Ok(skills)
}

pub fn sync_project(root: &Path, users: &Path) -> Result<ProjectionChanges, AppError> {
    let _guard = SidecarLock::acquire(&users.join("store"))?;
    let skills = desired(users)?;
    let mut changes = project(root, Path::new(PROJECT_PLACEMENTS[0]), &skills, true)?;
    let claude = project(root, Path::new(PROJECT_PLACEMENTS[1]), &skills, true)?;
    changes.created.extend(claude.created);
    changes.updated.extend(claude.updated);
    Ok(changes)
}

pub fn sync_pi_home(home: &Path, users: &Path) -> Result<(), AppError> {
    let _guard = SidecarLock::acquire(&users.join("store"))?;
    fs::create_dir_all(home)?;
    project(home, Path::new("skills"), &desired(users)?, false).map(|_| ())
}
