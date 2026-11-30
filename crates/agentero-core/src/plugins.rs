//! `plugins.json` beside [`crate::paths::settings_path`].
//!
//! The document is a JSON object. `schemaVersion` is `1` or `2` and `plugins`
//! must be an array. Entries are not interpreted; they stay JSON values so a
//! later object shape round-trips, including unknown fields. Unknown top-level
//! keys are kept. A missing file is the empty document. The desktop plugin
//! manager interprets installed entries. See `docs/backend/plugins.md`.

pub mod broker;
pub mod net;

use std::fs;
use std::path::Path;

use serde_json::{Map, Value};

use crate::fs::json_store;

/// Schema for a new, initially empty registry. A v2 package upgrades it to 2.
pub const PLUGINS_SCHEMA_VERSION: u64 = 1;

/// Loaded `plugins.json`. Always an object with a supported `schemaVersion` and a
/// `plugins` array. Other keys are preserved on [`store_plugins`].
#[derive(Debug, Clone, PartialEq)]
pub struct PluginsDocument {
    value: Value,
}

/// Why `plugins.json` could not be loaded or stored.
///
/// Invalid documents return one of the schema variants. They do not panic.
#[derive(Debug, thiserror::Error)]
pub enum PluginsError {
    #[error("plugins.json is not a JSON object")]
    NotObject,
    #[error("plugins.json schemaVersion must be 1 or 2")]
    BadSchemaVersion,
    #[error("plugins.json plugins must be an array")]
    PluginsNotArray,
    #[error("plugins.json is not valid JSON: {0}")]
    InvalidJson(String),
    #[error("io: {0}")]
    Io(#[from] std::io::Error),
    #[error("{0}")]
    Store(String),
}

impl PluginsDocument {
    /// `{ "schemaVersion": 1, "plugins": [] }`.
    pub fn empty() -> Self {
        let mut root = Map::new();
        root.insert(
            "schemaVersion".to_string(),
            Value::Number(PLUGINS_SCHEMA_VERSION.into()),
        );
        root.insert("plugins".to_string(), Value::Array(Vec::new()));
        Self {
            value: Value::Object(root),
        }
    }

    pub fn schema_version(&self) -> u64 {
        self.value["schemaVersion"]
            .as_u64()
            .expect("validated schemaVersion")
    }

    pub fn plugins(&self) -> &[Value] {
        self.value["plugins"]
            .as_array()
            .expect("plugins.json plugins is an array")
    }

    /// Full object, including unknown keys.
    pub fn as_value(&self) -> &Value {
        &self.value
    }

    pub fn from_value(value: Value) -> Result<Self, PluginsError> {
        let Some(root) = value.as_object() else {
            return Err(PluginsError::NotObject);
        };
        match root.get("schemaVersion") {
            Some(Value::Number(number)) if matches!(number.as_u64(), Some(1 | 2)) => {}
            _ => return Err(PluginsError::BadSchemaVersion),
        }
        match root.get("plugins") {
            Some(Value::Array(_)) => {}
            _ => return Err(PluginsError::PluginsNotArray),
        }
        Ok(Self { value })
    }
}

/// Read `path`. A missing file is [`PluginsDocument::empty`] and does not
/// create the file. Any other failure is a [`PluginsError`].
pub fn load_plugins(path: &Path) -> Result<PluginsDocument, PluginsError> {
    let raw = match fs::read_to_string(path) {
        Ok(raw) => raw,
        Err(error) if error.kind() == std::io::ErrorKind::NotFound => {
            return Ok(PluginsDocument::empty());
        }
        Err(error) => return Err(PluginsError::Io(error)),
    };
    let mut value =
        serde_json::from_str(&raw).map_err(|error| PluginsError::InvalidJson(error.to_string()))?;
    normalize_scope_keys(&mut value);
    PluginsDocument::from_value(value)
}

/// Registry key for a Vault's plugin scope (`enabled` / `grants` / `settings`).
///
/// `vault` must already be canonical. The key drops the Windows `\\?\`
/// verbatim prefix that `std::fs::canonicalize` adds (same result as
/// `dunce::canonicalize`), so the desktop app, the CLI and the plugin service
/// look up the same entry. Elsewhere this is the canonical path unchanged.
pub fn scope_key(vault: &Path) -> String {
    dunce::simplified(vault).to_string_lossy().into_owned()
}

/// Rewrite scope keys stored before [`scope_key`] existed. Older builds keyed
/// scopes by the verbatim `\\?\E:\...` form; reading through here keeps those
/// grants, and the next write persists the plain key. When both spellings
/// exist the plain one wins.
fn normalize_scope_keys(value: &mut Value) {
    let Some(plugins) = value.get_mut("plugins").and_then(Value::as_array_mut) else {
        return;
    };
    for entry in plugins {
        let Some(scopes) = entry.get_mut("scopes").and_then(Value::as_object_mut) else {
            continue;
        };
        let legacy: Vec<String> = scopes
            .keys()
            .filter(|stored| scope_key(Path::new(stored.as_str())) != **stored)
            .cloned()
            .collect();
        for stored in legacy {
            let plain = scope_key(Path::new(&stored));
            if let Some(scope) = scopes.remove(&stored) {
                scopes.entry(plain).or_insert(scope);
            }
        }
    }
}

/// Pretty-print `document` to `path`, creating parent directories.
/// Unknown keys already on the document are written back.
pub fn store_plugins(path: &Path, document: &PluginsDocument) -> Result<(), PluginsError> {
    if let Some(parent) = path
        .parent()
        .filter(|parent| !parent.as_os_str().is_empty())
    {
        fs::create_dir_all(parent)?;
    }
    json_store(path, document.as_value()).map_err(|error| PluginsError::Store(error.to_string()))
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn write_raw(raw: &str) -> (tempfile::TempDir, std::path::PathBuf) {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("plugins.json");
        fs::write(&path, raw).expect("write");
        (dir, path)
    }

    #[test]
    fn missing_file_is_empty_document_and_is_not_created() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("plugins.json");

        let doc = load_plugins(&path).expect("load");

        assert_eq!(doc.schema_version(), 1);
        assert!(doc.plugins().is_empty());
        assert_eq!(
            doc.as_value(),
            &json!({ "schemaVersion": 1, "plugins": [] })
        );
        assert!(!path.exists());
    }

    #[test]
    fn invalid_documents_return_structured_errors() {
        #[derive(Clone, Copy)]
        enum Expect {
            NotObject,
            BadSchemaVersion,
            PluginsNotArray,
            InvalidJson,
        }
        let cases = [
            ("[]", Expect::NotObject),
            ("null", Expect::NotObject),
            (r#"{ "plugins": [] }"#, Expect::BadSchemaVersion),
            (
                r#"{ "schemaVersion": 3, "plugins": [] }"#,
                Expect::BadSchemaVersion,
            ),
            (
                r#"{ "schemaVersion": "1", "plugins": [] }"#,
                Expect::BadSchemaVersion,
            ),
            (
                r#"{ "schemaVersion": 1, "plugins": {} }"#,
                Expect::PluginsNotArray,
            ),
            (r#"{ "schemaVersion": 1 }"#, Expect::PluginsNotArray),
            ("{", Expect::InvalidJson),
        ];
        for (raw, expect) in cases {
            let (_dir, path) = write_raw(raw);
            let err = load_plugins(&path).expect_err(raw);
            let ok = match expect {
                Expect::NotObject => matches!(err, PluginsError::NotObject),
                Expect::BadSchemaVersion => matches!(err, PluginsError::BadSchemaVersion),
                Expect::PluginsNotArray => matches!(err, PluginsError::PluginsNotArray),
                Expect::InvalidJson => matches!(err, PluginsError::InvalidJson(_)),
            };
            assert!(ok, "{raw} => {err:?}");
        }
    }

    #[test]
    fn round_trip_keeps_unknown_keys_and_plugin_entry_fields() {
        let raw = r#"{ "schemaVersion": 1, "plugins": [{ "id": "demo", "enabled": false, "extra": true }], "future": { "a": 1 } }"#;
        let (_dir, path) = write_raw(raw);
        let loaded = load_plugins(&path).expect("load");

        store_plugins(&path, &loaded).expect("store");
        let stored_text = fs::read_to_string(&path).expect("read");
        let expected = serde_json::to_string_pretty(loaded.as_value()).expect("pretty");
        assert_eq!(stored_text, expected);

        let again = load_plugins(&path).expect("reload");
        assert_eq!(
            again.as_value(),
            &json!({
                "schemaVersion": 1,
                "plugins": [{ "id": "demo", "enabled": false, "extra": true }],
                "future": { "a": 1 }
            })
        );
        assert_eq!(again.plugins()[0]["extra"], json!(true));
        assert_eq!(again.as_value()["future"]["a"], json!(1));
    }

    #[test]
    fn store_creates_parent_directories() {
        let dir = tempfile::tempdir().expect("tempdir");
        let path = dir.path().join("nested").join("plugins.json");

        store_plugins(&path, &PluginsDocument::empty()).expect("store");

        let doc = load_plugins(&path).expect("load");
        assert_eq!(doc, PluginsDocument::empty());
    }

    #[test]
    fn scope_key_of_a_canonical_vault_has_no_verbatim_prefix() {
        let dir = tempfile::tempdir().expect("tempdir");
        let canonical = dir.path().canonicalize().expect("canonicalize");
        let key = scope_key(&canonical);
        assert!(!key.starts_with(r"\\?\"), "{key}");
        // Same answer as `dunce::canonicalize`, which the CLI and desktop agree on.
        assert_eq!(
            key,
            dunce::canonicalize(dir.path())
                .expect("dunce")
                .to_string_lossy()
        );
    }

    #[test]
    fn plain_scope_keys_load_unchanged() {
        let raw = r#"{"schemaVersion":1,"plugins":[{"id":"a","scopes":{"/vault":{"enabled":true,"grants":["vault:read"],"settings":{}}}}]}"#;
        let (_dir, path) = write_raw(raw);
        let doc = load_plugins(&path).expect("load");
        assert_eq!(doc.plugins()[0]["scopes"]["/vault"]["enabled"], json!(true));
    }

    #[cfg(windows)]
    #[test]
    fn verbatim_scope_keys_from_older_builds_are_migrated_on_load() {
        let raw = r#"{"schemaVersion":1,"plugins":[
            {"id":"old","scopes":{"\\\\?\\E:\\Vault":{"enabled":true,"grants":["vault:read"],"settings":{}}}},
            {"id":"both","scopes":{
                "\\\\?\\E:\\Vault":{"enabled":false,"grants":[],"settings":{}},
                "E:\\Vault":{"enabled":true,"grants":["vault:write"],"settings":{}}}}
        ]}"#;
        let (_dir, path) = write_raw(raw);
        let doc = load_plugins(&path).expect("load");
        let old = doc.plugins()[0]["scopes"].as_object().unwrap();
        assert_eq!(old.keys().collect::<Vec<_>>(), vec![r"E:\Vault"]);
        assert_eq!(old[r"E:\Vault"]["grants"], json!(["vault:read"]));
        // The plain key written by the current build wins over a stale verbatim one.
        let both = doc.plugins()[1]["scopes"].as_object().unwrap();
        assert_eq!(both.len(), 1);
        assert_eq!(both[r"E:\Vault"]["grants"], json!(["vault:write"]));
        // Writing back persists the migrated key.
        store_plugins(&path, &doc).expect("store");
        let raw = fs::read_to_string(&path).expect("read");
        assert!(!raw.contains(r"\\\\?\\"), "{raw}");
    }
}
