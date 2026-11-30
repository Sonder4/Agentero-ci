//! Output shaping for `agentero ui` control snapshots: `--include`, `--match`,
//! `--fields`, `--compact`. Pure functions over the desktop's JSON reply, so
//! the app is unchanged and the default output stays byte-for-byte identical.
//!
//! [`ControlShape`] and [`shape_controls`] apply to any reply carrying a
//! `controls[]` array (`actions`, `wait`, `assert`, later `fill` / `select`).

use clap::ValueEnum;
use serde_json::{Map, Value};

/// Sections of a `ui actions` reply.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Section {
    Controls,
    Commands,
    Shortcuts,
}

/// Keys of one entry in `controls[]`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, ValueEnum)]
pub enum Field {
    Id,
    Label,
    Role,
    State,
    Occurrence,
    Visible,
    Disabled,
}

impl Field {
    fn key(self) -> &'static str {
        match self {
            Self::Id => "id",
            Self::Label => "label",
            Self::Role => "role",
            Self::State => "state",
            Self::Occurrence => "occurrence",
            Self::Visible => "visible",
            Self::Disabled => "disabled",
        }
    }
}

/// `--fields` / `--compact`, shared by every subcommand returning `controls[]`.
#[derive(Debug, Clone, Default, PartialEq, Eq, clap::Args)]
pub struct ControlShape {
    /// Keep only these keys of each control (comma-separated).
    #[arg(long, value_enum, value_delimiter = ',')]
    pub fields: Option<Vec<Field>>,
    /// Drop `occurrence` 1, empty `state`, and the name when an id is present.
    #[arg(long)]
    pub compact: bool,
}

impl ControlShape {
    pub fn is_default(&self) -> bool {
        self.fields.is_none() && !self.compact
    }
}

/// Project each entry of `response.controls`; a no-op for the default shape.
pub fn shape_controls(response: &mut Value, shape: &ControlShape) {
    if let Some(controls) = response.get_mut("controls") {
        shape_list(controls, shape);
    }
}

/// Project every control of a JSON array, e.g. an assertion's `details.actual`.
pub fn shape_list(controls: &mut Value, shape: &ControlShape) {
    if shape.is_default() {
        return;
    }
    let Some(controls) = controls.as_array_mut() else {
        return;
    };
    for control in controls.iter_mut() {
        if let Some(object) = control.as_object_mut() {
            shape_control(object, shape);
        }
    }
}

fn shape_control(object: &mut Map<String, Value>, shape: &ControlShape) {
    if let Some(fields) = &shape.fields {
        object.retain(|key, _| fields.iter().any(|field| field.key() == key));
    }
    if !shape.compact {
        return;
    }
    if object.get("occurrence").and_then(Value::as_u64) == Some(1) {
        object.remove("occurrence");
    }
    if object
        .get("state")
        .is_some_and(|state| state.is_null() || state.as_object().is_some_and(Map::is_empty))
    {
        object.remove("state");
    }
    // An explicit `--fields label` wins over compaction.
    let label_requested = shape
        .fields
        .as_ref()
        .is_some_and(|fields| fields.contains(&Field::Label));
    let has_id = object
        .get("id")
        .and_then(Value::as_str)
        .is_some_and(|id| !id.is_empty());
    if has_id && !label_requested {
        object.remove("label");
    }
}

/// Shaping options of `ui actions`.
#[derive(Debug, Clone, Default)]
pub struct ActionsShape {
    pub include: Option<Vec<Section>>,
    pub patterns: Vec<String>,
    pub controls: ControlShape,
}

impl ActionsShape {
    pub fn is_default(&self) -> bool {
        self.include.is_none() && self.patterns.is_empty() && self.controls.is_default()
    }
}

/// Filter and project a `ui actions` reply. Without options the reply is
/// returned untouched; with any option the sections default to `controls`.
/// `lines` (text output) is rebuilt from the kept entries.
pub fn shape_actions(mut response: Value, shape: &ActionsShape) -> Value {
    if shape.is_default() {
        return response;
    }
    let Some(object) = response.as_object_mut() else {
        return response;
    };
    let include = shape
        .include
        .clone()
        .unwrap_or_else(|| vec![Section::Controls]);
    let matches = |text: &str| {
        shape.patterns.is_empty() || shape.patterns.iter().any(|p| glob_match(p, text))
    };
    filter_section(
        object,
        "shortcuts",
        include.contains(&Section::Shortcuts),
        |item| item.get("id").and_then(Value::as_str).is_some_and(matches),
    );
    filter_section(
        object,
        "commands",
        include.contains(&Section::Commands),
        |item| item.as_str().is_some_and(matches),
    );
    filter_section(
        object,
        "controls",
        include.contains(&Section::Controls),
        |item| {
            ["id", "label"]
                .iter()
                .any(|key| item.get(*key).and_then(Value::as_str).is_some_and(matches))
        },
    );
    let lines = action_lines(object);
    object.insert("lines".into(), Value::Array(lines));
    shape_controls(&mut response, &shape.controls);
    response
}

fn filter_section(
    object: &mut Map<String, Value>,
    key: &str,
    keep: bool,
    predicate: impl Fn(&Value) -> bool,
) {
    if !keep {
        object.remove(key);
        return;
    }
    if let Some(items) = object.get_mut(key).and_then(Value::as_array_mut) {
        items.retain(|item| predicate(item));
    }
}

fn items<'a>(object: &'a Map<String, Value>, key: &str) -> &'a [Value] {
    object
        .get(key)
        .and_then(Value::as_array)
        .map(Vec::as_slice)
        .unwrap_or_default()
}

fn text<'a>(item: &'a Value, key: &str) -> &'a str {
    item.get(key).and_then(Value::as_str).unwrap_or_default()
}

/// Same line format as the desktop's `ui actions` text output, with state
/// keys sorted independently of the JSON map's insertion order.
fn action_lines(object: &Map<String, Value>) -> Vec<Value> {
    let mut lines = Vec::new();
    for shortcut in items(object, "shortcuts") {
        let id = text(shortcut, "id");
        let enabled = shortcut.get("enabled").and_then(Value::as_bool) == Some(true);
        lines.push(if enabled {
            format!("shortcut {id} ({})", text(shortcut, "key"))
        } else {
            format!("shortcut {id} (unavailable)")
        });
    }
    for command in items(object, "commands") {
        if let Some(id) = command.as_str() {
            lines.push(format!("command  {id}"));
        }
    }
    for control in items(object, "controls") {
        let verb = if text(control, "role") == "slider" {
            "slide "
        } else {
            "click "
        };
        let id = text(control, "id");
        let prefix = if id.is_empty() {
            String::new()
        } else {
            format!("{id} · ")
        };
        let occurrence = control
            .get("occurrence")
            .and_then(Value::as_u64)
            .unwrap_or(1);
        lines.push(format!(
            "{verb}   {prefix}{} [{occurrence}]{}",
            text(control, "label"),
            describe_state(control.get("state"))
        ));
    }
    lines.into_iter().map(Value::String).collect()
}

fn describe_state(state: Option<&Value>) -> String {
    let Some(state) = state.and_then(Value::as_object).filter(|s| !s.is_empty()) else {
        return String::new();
    };
    let mut entries: Vec<_> = state.iter().collect();
    entries.sort_unstable_by_key(|(key, _)| *key);
    let parts: Vec<String> = entries
        .into_iter()
        .map(|(key, value)| match value {
            Value::Bool(true) => key.clone(),
            Value::Bool(false) => format!("not {key}"),
            other => format!("{key}={other}"),
        })
        .collect();
    format!(" ({})", parts.join(", "))
}

/// Case-sensitive match where `*` stands for any run of characters.
pub fn glob_match(pattern: &str, text: &str) -> bool {
    let Some((head, rest)) = pattern.split_once('*') else {
        return pattern == text;
    };
    let Some(mut remaining) = text.strip_prefix(head) else {
        return false;
    };
    let mut parts: Vec<&str> = rest.split('*').collect();
    let tail = parts.pop().unwrap_or_default();
    for part in parts.into_iter().filter(|part| !part.is_empty()) {
        match remaining.find(part) {
            Some(index) => remaining = &remaining[index + part.len()..],
            None => return false,
        }
    }
    remaining.ends_with(tail)
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn sample() -> Value {
        json!({
            "shortcuts": [
                { "id": "toggleSidebar", "key": "Ctrl+B", "enabled": true },
                { "id": "openSettings", "key": "Ctrl+,", "enabled": false }
            ],
            "commands": ["settings.open", "chatgpt.open"],
            "controls": [
                { "id": "settings.github.token", "label": "Token", "occurrence": 1, "role": "textbox", "state": { "value": "" } },
                { "id": "settings.github.test", "label": "Test", "occurrence": 1, "role": "button" },
                { "label": "Close", "occurrence": 2, "role": "button", "state": { "pressed": false } },
                { "label": "Zoom", "occurrence": 1, "role": "slider", "state": { "value": 3, "min": 1, "max": 5 } }
            ],
            "lines": ["desktop lines"],
            "actionId": "00000000-0000-4000-8000-000000000000"
        })
    }

    fn shape(
        include: Option<Vec<Section>>,
        patterns: &[&str],
        controls: ControlShape,
    ) -> ActionsShape {
        ActionsShape {
            include,
            patterns: patterns.iter().map(|p| p.to_string()).collect(),
            controls,
        }
    }

    #[test]
    fn default_shape_keeps_the_reply_byte_for_byte() {
        let original = sample();
        let shaped = shape_actions(original.clone(), &ActionsShape::default());
        assert_eq!(
            serde_json::to_string(&shaped).unwrap(),
            serde_json::to_string(&original).unwrap()
        );
        let mut controls = original.clone();
        shape_controls(&mut controls, &ControlShape::default());
        assert_eq!(controls, original);
    }

    #[test]
    fn any_option_defaults_to_controls_only() {
        let shaped = shape_actions(
            sample(),
            &shape(
                None,
                &[],
                ControlShape {
                    fields: None,
                    compact: true,
                },
            ),
        );
        assert!(shaped.get("shortcuts").is_none());
        assert!(shaped.get("commands").is_none());
        assert_eq!(shaped["controls"].as_array().unwrap().len(), 4);
        assert_eq!(shaped["actionId"], sample()["actionId"]);
    }

    #[test]
    fn match_filters_every_included_section_by_id_or_label() {
        let shaped = shape_actions(
            sample(),
            &shape(
                Some(vec![
                    Section::Controls,
                    Section::Commands,
                    Section::Shortcuts,
                ]),
                &["settings.*", "Close"],
                ControlShape::default(),
            ),
        );
        let ids: Vec<_> = shaped["controls"]
            .as_array()
            .unwrap()
            .iter()
            .map(|c| c.get("id").or(c.get("label")).unwrap().clone())
            .collect();
        assert_eq!(
            ids,
            [
                json!("settings.github.token"),
                json!("settings.github.test"),
                json!("Close")
            ]
        );
        assert_eq!(shaped["commands"], json!(["settings.open"]));
        assert_eq!(shaped["shortcuts"], json!([]));
    }

    #[test]
    fn fields_and_compact_project_each_control() {
        let shaped = shape_actions(
            sample(),
            &shape(
                None,
                &[],
                ControlShape {
                    fields: Some(vec![Field::Id, Field::State]),
                    compact: false,
                },
            ),
        );
        assert_eq!(
            shaped["controls"][0],
            json!({ "id": "settings.github.token", "state": { "value": "" } })
        );
        assert_eq!(
            shaped["controls"][1],
            json!({ "id": "settings.github.test" })
        );

        let compact = shape_actions(
            sample(),
            &shape(
                None,
                &[],
                ControlShape {
                    fields: None,
                    compact: true,
                },
            ),
        );
        assert_eq!(
            compact["controls"][1],
            json!({ "id": "settings.github.test", "role": "button" })
        );
        assert_eq!(
            compact["controls"][2],
            json!({ "label": "Close", "occurrence": 2, "role": "button", "state": { "pressed": false } })
        );

        let labelled = shape_actions(
            sample(),
            &shape(
                None,
                &[],
                ControlShape {
                    fields: Some(vec![Field::Id, Field::Label]),
                    compact: true,
                },
            ),
        );
        assert_eq!(
            labelled["controls"][1],
            json!({ "id": "settings.github.test", "label": "Test" })
        );
    }

    #[test]
    fn text_lines_follow_the_kept_entries() {
        let shaped = shape_actions(
            sample(),
            &shape(
                Some(vec![Section::Shortcuts, Section::Controls]),
                &["Zoom", "openSettings", "Close"],
                ControlShape::default(),
            ),
        );
        assert_eq!(
            shaped["lines"],
            json!([
                "shortcut openSettings (unavailable)",
                "click    Close [2] (not pressed)",
                "slide    Zoom [1] (max=5, min=1, value=3)"
            ])
        );
    }

    #[test]
    fn glob_matches_only_star_wildcards() {
        assert!(glob_match("settings.github.token", "settings.github.token"));
        assert!(!glob_match("settings.github", "settings.github.token"));
        assert!(glob_match("settings.*", "settings.github.token"));
        assert!(glob_match("*.token", "settings.github.token"));
        assert!(glob_match("*github*", "settings.github.token"));
        assert!(glob_match("a*b*b", "abxb"));
        assert!(!glob_match("a*b*b", "ab"));
        assert!(!glob_match("Settings.*", "settings.github"));
        assert!(glob_match("*", ""));
    }
}
