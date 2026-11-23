use super::Servers;
use crate::error::AppError;
use crate::features::managed_skills::checked_directory;
use crate::fs::{atomic_write, json_store};
use jsonc_parser::{ast, common::Ranged, parse_to_ast, CollectOptions, ParseOptions};
use serde_json::{Map, Value};
use sha2::{Digest, Sha256};
use std::collections::{BTreeMap, BTreeSet};
use std::fs;
use std::io::ErrorKind;
use std::path::{Path, PathBuf};
use toml_edit::{DocumentMut, Item, Table};

#[derive(Clone, Copy)]
pub(super) enum Format {
    Json,
    Toml,
}

// Two digests during a write make interruption between the index and config
// recoverable. Values unknown to both generations remain user-owned.
type Ownership = BTreeMap<String, Vec<String>>;
type Changes = BTreeMap<String, Option<Value>>;

fn hash(bytes: impl AsRef<[u8]>) -> String {
    hex::encode(Sha256::digest(bytes))
}

fn digest(value: &Value) -> Result<String, AppError> {
    let mut value = value.clone();
    value.sort_all_objects();
    Ok(hash(serde_json::to_vec(&value)?))
}

fn paths(root: &Path, rel: &str, create: bool) -> Result<Option<(PathBuf, PathBuf)>, AppError> {
    let rel = Path::new(rel);
    let dir = rel
        .parent()
        .filter(|path| !path.as_os_str().is_empty())
        .unwrap_or(Path::new(""));
    let Some(parent) = checked_directory(root, dir, create)? else {
        if create && root.join(dir).symlink_metadata().is_ok() {
            return Err(AppError::message(
                "MCP directory is linked or not a directory",
            ));
        }
        return Ok(None);
    };
    let name = rel
        .file_name()
        .ok_or_else(|| AppError::message("Invalid MCP path"))?;
    let target = parent.join(name);
    let index = parent.join(format!("{}.agentero-managed.json", name.to_string_lossy()));
    Ok(Some((target, index)))
}

fn read_text(path: &Path) -> Result<Option<String>, AppError> {
    match path.symlink_metadata() {
        Ok(meta) => {
            #[cfg(windows)]
            {
                use std::os::windows::fs::MetadataExt;
                if meta.file_attributes() & 0x400 != 0 {
                    return Err(AppError::message("MCP file is linked"));
                }
            }
            if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 1024 * 1024 {
                return Err(AppError::message(
                    "MCP file is linked, special or larger than 1 MiB",
                ));
            }
            Ok(Some(fs::read_to_string(path)?))
        }
        Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
        Err(error) => Err(error.into()),
    }
}

fn parse_index(text: Option<&str>) -> Result<Ownership, AppError> {
    text.map(serde_json::from_str)
        .transpose()
        .map(Option::unwrap_or_default)
        .map_err(|_| AppError::message("Malformed MCP ownership index"))
}

fn plan(
    existing: &Map<String, Value>,
    desired: &Servers,
    index: &Ownership,
) -> Result<(Changes, Ownership, Ownership, Vec<String>), AppError> {
    let mut changes = Changes::new();
    let mut result = Ownership::new();
    let mut pending = Ownership::new();
    let mut conflicts = Vec::new();
    let keys = index.keys().chain(desired.keys()).collect::<BTreeSet<_>>();
    for name in keys.into_iter().filter(|key| key.starts_with("agentero-")) {
        let current = existing.get(name).map(digest).transpose()?;
        let known = index.get(name);
        let next = desired.get(name);
        if current
            .as_ref()
            .is_some_and(|hash| !known.is_some_and(|owned| owned.contains(hash)))
        {
            if next.is_some() || known.is_some() {
                conflicts.push(name.clone());
            }
            continue;
        }
        let proposed = next.map(digest).transpose()?;
        if let Some(hash) = &proposed {
            result.insert(name.clone(), vec![hash.clone()]);
        }
        if current != proposed {
            pending.insert(name.clone(), current.into_iter().chain(proposed).collect());
            changes.insert(name.clone(), next.cloned());
        } else if let Some(hash) = current {
            pending.insert(name.clone(), vec![hash]);
        }
    }
    Ok((changes, pending, result, conflicts))
}

pub(super) fn sync(
    root: &Path,
    rel: &str,
    desired: &Servers,
    format: Format,
) -> Result<(), AppError> {
    let Some((target, index)) = paths(root, rel, !desired.is_empty())? else {
        return Ok(());
    };
    let old_index = read_text(&index)?;
    if old_index.is_none() && desired.is_empty() {
        return Ok(());
    }
    let old = read_text(&target)?;
    let source = old.as_deref().unwrap_or(match format {
        Format::Json => "{}\n",
        Format::Toml => "",
    });
    let (key, value) = match format {
        Format::Json => {
            let value = serde_json::from_str::<Value>(source)
                .map_err(|_| AppError::message("Malformed JSON"))?;
            json_tree(source)?;
            ("mcpServers", value)
        }
        Format::Toml => (
            "mcp_servers",
            toml_edit::de::from_str::<Value>(source)
                .map_err(|_| AppError::message("Malformed TOML"))?,
        ),
    };
    let root_object = value
        .as_object()
        .ok_or_else(|| AppError::message("MCP document must be a mapping"))?;
    let empty = Map::new();
    let existing = match root_object.get(key) {
        Some(value) => value
            .as_object()
            .ok_or_else(|| AppError::message("MCP server section must be a mapping"))?,
        None => &empty,
    };
    let ownership = parse_index(old_index.as_deref())?;
    let (changes, pending, settled, conflicts) = plan(existing, desired, &ownership)?;
    if !changes.is_empty() {
        let next = match format {
            Format::Json => edit_json(source.to_owned(), key, &changes)?,
            Format::Toml => edit_toml(source, key, &changes)?,
        };
        // Stage ownership first and update the config with an atomic replace.
        json_store(&index, &pending)?;
        atomic_write(&target, next.as_bytes())?;
    }
    if (!changes.is_empty() || old_index.is_some()) && settled != ownership {
        json_store(&index, &settled)?;
    }
    if conflicts.is_empty() {
        Ok(())
    } else {
        Err(AppError::message(format!(
            "Preserved local MCP entries: {}",
            conflicts.join(", ")
        )))
    }
}

fn json_tree(source: &str) -> Result<ast::Value<'_>, AppError> {
    // serde_json rejects JSON5/JSONC. The AST retains byte offsets for editing
    // while the validator rejects duplicate keys that would obscure ownership.
    let tree = parse_to_ast(source, &CollectOptions::default(), &ParseOptions::default())
        .ok()
        .and_then(|result| result.value)
        .ok_or_else(|| AppError::message("Malformed JSON"))?;
    fn unique(node: &ast::Value<'_>) -> bool {
        match node {
            ast::Value::Object(object) => {
                let mut names = BTreeSet::new();
                object
                    .properties
                    .iter()
                    .all(|p| names.insert(p.name.as_str()) && unique(&p.value))
            }
            ast::Value::Array(array) => array.elements.iter().all(unique),
            _ => true,
        }
    }
    if !unique(&tree) {
        return Err(AppError::message("Duplicate keys in JSON"));
    }
    Ok(tree)
}

fn json_object(node: &ast::Value<'_>) -> Result<(), AppError> {
    if node.as_object().is_some() {
        Ok(())
    } else {
        Err(AppError::message("MCP document must be a JSON object"))
    }
}

fn edit_json(mut source: String, section: &str, changes: &Changes) -> Result<String, AppError> {
    let ast = json_tree(&source)?;
    json_object(&ast)?;
    if let Some(root) = ast.as_object() {
        if !root
            .properties
            .iter()
            .any(|property| property.name.as_str() == section)
        {
            let empty = insert_json(&source, root, section, "{}");
            source.replace_range(empty.0..empty.0, &empty.1);
        }
    }
    for (key, value) in changes {
        let ast = json_tree(&source)?;
        let object = ast
            .as_object()
            .and_then(|root| {
                root.properties
                    .iter()
                    .find(|property| property.name.as_str() == section)
            })
            .and_then(|property| property.value.as_object())
            .ok_or_else(|| AppError::message("Invalid MCP server section"))?;
        let found = object
            .properties
            .iter()
            .position(|p| p.name.as_str() == key);
        match (found, value) {
            (Some(position), Some(value)) => {
                let range = object.properties[position].value.range();
                source.replace_range(range.start..range.end, &serde_json::to_string(value)?);
            }
            (None, Some(value)) => {
                let (at, text) = insert_json(&source, object, key, &serde_json::to_string(value)?);
                source.insert_str(at, &text);
            }
            (Some(position), None) => {
                let property = &object.properties[position];
                let range = property.range;
                let gap = if let Some(following) = object.properties.get(position + 1) {
                    Some(range.end..following.range.start)
                } else if position > 0 {
                    Some(object.properties[position - 1].range.end..range.start)
                } else {
                    None
                };
                let comma = gap.and_then(|gap| {
                    source[gap.clone()]
                        .find(',')
                        .map(|offset| gap.start + offset)
                });
                if let Some(comma) = comma.filter(|comma| *comma >= range.end) {
                    source.remove(comma);
                }
                source.replace_range(range.start..range.end, "");
                if let Some(comma) = comma.filter(|comma| *comma < range.start) {
                    source.remove(comma);
                }
            }
            (None, None) => {}
        }
    }
    serde_json::from_str::<Value>(&source)
        .map_err(|_| AppError::message("MCP JSON edit did not round trip"))?;
    Ok(source)
}

fn insert_json(text: &str, object: &ast::Object<'_>, key: &str, value: &str) -> (usize, String) {
    let name = Value::String(key.to_owned());
    if let Some(last) = object.properties.last() {
        let line = &text[..last.range.start];
        let whitespace = line
            .rsplit_once('\n')
            .map(|(_, padding)| padding)
            .filter(|padding| padding.trim().is_empty());
        let prefix = whitespace.map_or_else(
            || " ".to_owned(),
            |padding| {
                format!(
                    "{}{padding}",
                    if text.contains("\r\n") { "\r\n" } else { "\n" }
                )
            },
        );
        (last.range.end, format!(",{prefix}{name}: {value}"))
    } else {
        (object.range.start + 1, format!("{name}: {value}"))
    }
}

fn edit_toml(source: &str, section: &str, changes: &Changes) -> Result<String, AppError> {
    let mut doc = source
        .parse::<DocumentMut>()
        .map_err(|_| AppError::message("Malformed TOML"))?;
    if !doc.contains_key(section) {
        let mut table = Table::new();
        table.set_implicit(true);
        doc.insert(section, Item::Table(table));
    }
    let table = doc
        .get_mut(section)
        .and_then(Item::as_table_like_mut)
        .ok_or_else(|| AppError::message("MCP server section must be a table"))?;
    for (name, change) in changes {
        if let Some(value) = change {
            let entry = toml_edit::ser::to_document(value)
                .map_err(|_| AppError::message("Cannot serialize MCP server TOML"))?;
            table.insert(name, entry.into_item());
        } else {
            table.remove(name);
        }
    }
    let output = doc.to_string();
    if source.contains("\r\n") {
        Ok(output.replace("\r\n", "\n").replace('\n', "\r\n"))
    } else {
        Ok(output)
    }
}

pub(super) fn sync_patch(root: &Path, desired: Option<&str>) -> Result<(), AppError> {
    let Some((target, index)) = paths(root, ".dsh/agentero-mcp.patch.yml", desired.is_some())?
    else {
        return Ok(());
    };
    let previous_index = read_text(&index)?;
    if desired.is_none() && previous_index.is_none() {
        return Ok(());
    }
    let previous = read_text(&target)?;
    let ownership = parse_index(previous_index.as_deref())?;
    let key = "agentero-patch";
    let before = previous.as_deref().map(hash);
    if before.as_ref().is_some_and(|value| {
        !ownership
            .get(key)
            .is_some_and(|hashes| hashes.contains(value))
    }) {
        return Err(AppError::message("Preserved local DSH overlay"));
    }
    let next = desired.map(hash);
    let settled = next
        .clone()
        .map(|hash| BTreeMap::from([(key.to_owned(), vec![hash])]))
        .unwrap_or_default();
    if before != next {
        json_store(
            &index,
            &BTreeMap::from([(
                key.to_owned(),
                before.into_iter().chain(next).collect::<Vec<_>>(),
            )]),
        )?;
        if let Some(content) = desired {
            atomic_write(&target, content.as_bytes())?;
        } else {
            fs::remove_file(&target)?;
        }
    }
    if ownership != settled {
        json_store(&index, &settled)?;
    }
    Ok(())
}
