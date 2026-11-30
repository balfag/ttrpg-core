//! The package format: `system.toml` plus Luau scripts and tests in one
//! folder. The authoring guide (`docs/systems/authoring.md`) describes it
//! for people and AI agents; keep the two in step.

use std::collections::{BTreeMap, HashSet};
use std::path::{Path, PathBuf};

use serde::{Deserialize, Serialize};

/// File name of the manifest inside a package folder.
pub const MANIFEST: &str = "system.toml";
/// Script with the actions, relative to the package folder.
pub const SCRIPT: &str = "scripts/main.luau";
/// Folder with `*.luau` test files.
pub const TESTS: &str = "tests";

/// A field value on a character sheet.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(untagged)]
pub enum Value {
    Bool(bool),
    Number(f64),
    Text(String),
}

impl Value {
    pub fn kind(&self) -> FieldType {
        match self {
            Value::Bool(_) => FieldType::Bool,
            Value::Number(_) => FieldType::Number,
            Value::Text(_) => FieldType::Text,
        }
    }

    /// Text for the sheet: whole numbers without a fraction.
    pub fn display(&self) -> String {
        match self {
            Value::Bool(b) => if *b { "✓" } else { "—" }.to_owned(),
            Value::Number(n) if n.fract() == 0.0 && n.abs() < 1e15 => format!("{}", *n as i64),
            Value::Number(n) => format!("{n}"),
            Value::Text(t) => t.clone(),
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FieldType {
    Number,
    Text,
    Bool,
}

impl FieldType {
    pub fn zero(self) -> Value {
        match self {
            FieldType::Number => Value::Number(0.0),
            FieldType::Text => Value::Text(String::new()),
            FieldType::Bool => Value::Bool(false),
        }
    }
}

/// `system.toml`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Manifest {
    /// Folder name and identifier: lowercase letters, digits, `-` and `_`.
    pub id: String,
    pub name: String,
    pub version: String,
    #[serde(default)]
    pub description: String,
    #[serde(default)]
    pub authors: Vec<String>,
    /// SPDX identifier of the package's license, e.g. `CC-BY-4.0`.
    #[serde(default)]
    pub license: String,
    /// Fields of a character, in sheet order unless `sheet` says otherwise.
    #[serde(default, rename = "field")]
    pub fields: Vec<Field>,
    /// Buttons on the sheet; each runs the Luau function of the same id.
    #[serde(default, rename = "action")]
    pub actions: Vec<Action>,
    /// Sections of the character sheet. Without any, all fields and
    /// actions go into one section.
    #[serde(default, rename = "section")]
    pub sections: Vec<Section>,
    /// Luau function that rolls a character's initiative and returns the
    /// number. Without it the core rolls 1d20.
    #[serde(default)]
    pub initiative: Option<String>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Field {
    pub id: String,
    pub label: String,
    #[serde(rename = "type")]
    pub kind: FieldType,
    /// Starting value of an editable field.
    #[serde(default)]
    pub default: Option<Value>,
    /// Luau expression over other fields; the field is then computed and
    /// read-only.
    #[serde(default)]
    pub formula: Option<String>,
    #[serde(default)]
    pub min: Option<f64>,
    #[serde(default)]
    pub max: Option<f64>,
    /// Short help shown on hover.
    #[serde(default)]
    pub hint: String,
}

impl Field {
    pub fn is_computed(&self) -> bool {
        self.formula.is_some()
    }

    pub fn default_value(&self) -> Value {
        self.default
            .clone()
            .unwrap_or_else(|| match (self.kind, self.min) {
                (FieldType::Number, Some(min)) if min > 0.0 => Value::Number(min),
                (kind, _) => kind.zero(),
            })
    }
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Action {
    pub id: String,
    pub label: String,
    #[serde(default)]
    pub hint: String,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
pub struct Section {
    pub title: String,
    #[serde(default = "one")]
    pub columns: u8,
    #[serde(default)]
    pub fields: Vec<String>,
    #[serde(default)]
    pub actions: Vec<String>,
}

fn one() -> u8 {
    1
}

impl Manifest {
    pub fn field(&self, id: &str) -> Option<&Field> {
        self.fields.iter().find(|f| f.id == id)
    }

    /// Sections to draw: the manifest's, or one with everything.
    pub fn sheet_sections(&self) -> Vec<Section> {
        if !self.sections.is_empty() {
            return self.sections.clone();
        }
        vec![Section {
            title: self.name.clone(),
            columns: 2,
            fields: self.fields.iter().map(|f| f.id.clone()).collect(),
            actions: self.actions.iter().map(|a| a.id.clone()).collect(),
        }]
    }

    /// The values a sheet shows without running any script: the editable
    /// fields from `inputs` or their defaults, the computed ones from
    /// `computed` as the GM's client last reported them.
    pub fn shown_values(
        &self,
        inputs: &BTreeMap<String, Value>,
        computed: &BTreeMap<String, Value>,
    ) -> BTreeMap<String, Value> {
        self.fields
            .iter()
            .map(|f| {
                let source = if f.is_computed() { computed } else { inputs };
                let value = source
                    .get(&f.id)
                    .filter(|v| v.kind() == f.kind)
                    .cloned()
                    .unwrap_or_else(|| f.default_value());
                (f.id.clone(), value)
            })
            .collect()
    }

    /// The computed fields among `values`.
    pub fn computed_of(&self, values: &BTreeMap<String, Value>) -> BTreeMap<String, Value> {
        self.fields
            .iter()
            .filter(|f| f.is_computed())
            .filter_map(|f| values.get(&f.id).map(|v| (f.id.clone(), v.clone())))
            .collect()
    }
}

/// A loaded package.
#[derive(Debug, Clone)]
pub struct Package {
    pub dir: PathBuf,
    pub manifest: Manifest,
    /// `scripts/main.luau`, empty if the package has no actions.
    pub script: String,
    /// Test files by name, sorted.
    pub tests: BTreeMap<String, String>,
}

/// A problem in a package, with where it is.
#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
pub struct Problem {
    /// File relative to the package folder.
    pub file: String,
    pub message: String,
}

impl std::fmt::Display for Problem {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}: {}", self.file, self.message)
    }
}

impl Package {
    /// Reads the package in `dir`. Problems that stop loading come back as
    /// errors; [`Package::structure_problems`] finds the rest.
    pub fn load(dir: &Path) -> Result<Self, Problem> {
        let manifest_path = dir.join(MANIFEST);
        let text = std::fs::read_to_string(&manifest_path).map_err(|e| Problem {
            file: MANIFEST.into(),
            message: format!("cannot read: {e}"),
        })?;
        let manifest: Manifest = toml::from_str(&text).map_err(|e| Problem {
            file: MANIFEST.into(),
            message: e.to_string(),
        })?;
        let script = match std::fs::read_to_string(dir.join(SCRIPT)) {
            Ok(s) => s,
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => String::new(),
            Err(e) => {
                return Err(Problem {
                    file: SCRIPT.into(),
                    message: format!("cannot read: {e}"),
                });
            }
        };
        let mut tests = BTreeMap::new();
        if let Ok(entries) = std::fs::read_dir(dir.join(TESTS)) {
            for entry in entries.flatten() {
                let name = entry.file_name().to_string_lossy().into_owned();
                if !name.ends_with(".luau") {
                    continue;
                }
                let file = format!("{TESTS}/{name}");
                let source = std::fs::read_to_string(entry.path()).map_err(|e| Problem {
                    file: file.clone(),
                    message: format!("cannot read: {e}"),
                })?;
                tests.insert(file, source);
            }
        }
        Ok(Self {
            dir: dir.to_owned(),
            manifest,
            script,
            tests,
        })
    }

    pub fn field(&self, id: &str) -> Option<&Field> {
        self.manifest.field(id)
    }

    /// Checks that need no scripts to run: names, references, defaults.
    pub fn structure_problems(&self) -> Vec<Problem> {
        let m = &self.manifest;
        let mut out = Vec::new();
        let mut problem = |message: String| {
            out.push(Problem {
                file: MANIFEST.into(),
                message,
            })
        };

        if !is_identifier(&m.id, true) {
            problem(format!(
                "id {:?}: use lowercase letters, digits, - and _ (start with a letter)",
                m.id
            ));
        }
        let folder = self
            .dir
            .file_name()
            .map(|n| n.to_string_lossy().into_owned());
        if folder.as_deref().is_some_and(|f| f != m.id) {
            problem(format!(
                "id {:?} differs from the folder name {:?}",
                m.id,
                folder.unwrap_or_default()
            ));
        }
        if m.name.trim().is_empty() {
            problem("name is empty".into());
        }

        let mut ids = HashSet::new();
        for f in &m.fields {
            if !is_identifier(&f.id, false) {
                problem(format!(
                    "field {:?}: ids are Luau names: letters, digits and _, starting with a letter",
                    f.id
                ));
            }
            if RESERVED.contains(&f.id.as_str()) {
                problem(format!("field {:?}: the name is reserved in Luau", f.id));
            }
            if !ids.insert(f.id.as_str()) {
                problem(format!("field {:?} is declared twice", f.id));
            }
            if f.label.trim().is_empty() {
                problem(format!("field {:?}: label is empty", f.id));
            }
            if f.is_computed() && f.default.is_some() {
                problem(format!(
                    "field {:?}: a computed field cannot have a default",
                    f.id
                ));
            }
            if let Some(d) = &f.default
                && d.kind() != f.kind
            {
                problem(format!(
                    "field {:?}: default is not a {}",
                    f.id,
                    type_name(f.kind)
                ));
            }
            if (f.min.is_some() || f.max.is_some()) && f.kind != FieldType::Number {
                problem(format!(
                    "field {:?}: min and max apply to numbers only",
                    f.id
                ));
            }
            if let (Some(min), Some(max)) = (f.min, f.max)
                && min > max
            {
                problem(format!("field {:?}: min is greater than max", f.id));
            }
            if let (Some(Value::Number(d)), false) = (&f.default, f.is_computed())
                && (f.min.is_some_and(|m| *d < m) || f.max.is_some_and(|m| *d > m))
            {
                problem(format!("field {:?}: default is outside min..max", f.id));
            }
        }

        let mut action_ids = HashSet::new();
        for a in &m.actions {
            if !is_identifier(&a.id, false) || RESERVED.contains(&a.id.as_str()) {
                problem(format!(
                    "action {:?}: ids are Luau names: letters, digits and _, starting with a letter",
                    a.id
                ));
            }
            if !action_ids.insert(a.id.as_str()) {
                problem(format!("action {:?} is declared twice", a.id));
            }
            if a.label.trim().is_empty() {
                problem(format!("action {:?}: label is empty", a.id));
            }
        }

        if let Some(f) = &m.initiative {
            if !is_identifier(f, false) || RESERVED.contains(&f.as_str()) {
                problem(format!(
                    "initiative {f:?}: a function name: letters, digits and _, starting with a letter"
                ));
            }
            if action_ids.contains(f.as_str()) {
                problem(format!(
                    "initiative {f:?} is also an action; give the initiative its own function"
                ));
            }
        }

        let mut placed = HashSet::new();
        for s in &m.sections {
            if !(1..=4).contains(&s.columns) {
                problem(format!("section {:?}: columns must be 1 to 4", s.title));
            }
            for f in &s.fields {
                if !ids.contains(f.as_str()) {
                    problem(format!("section {:?}: no field {f:?}", s.title));
                }
                placed.insert(f.as_str());
            }
            for a in &s.actions {
                if !action_ids.contains(a.as_str()) {
                    problem(format!("section {:?}: no action {a:?}", s.title));
                }
            }
        }
        if !m.sections.is_empty() {
            for f in &m.fields {
                if !placed.contains(f.id.as_str()) {
                    problem(format!("field {:?} is in no section", f.id));
                }
            }
        }

        if (!m.actions.is_empty() || m.initiative.is_some()) && self.script.trim().is_empty() {
            out.push(Problem {
                file: SCRIPT.into(),
                message: "actions are declared but the script is missing or empty".into(),
            });
        }
        out
    }
}

/// Luau keywords and globals a field may not shadow.
const RESERVED: &[&str] = &[
    "and", "break", "do", "else", "elseif", "end", "false", "for", "function", "if", "in", "local",
    "nil", "not", "or", "repeat", "return", "then", "true", "until", "while", "continue", "type",
    "export", "math", "string", "table", "utf8", "bit32", "select", "tostring", "tonumber",
    "pairs", "ipairs", "type", "typeof", "error", "assert",
];

fn is_identifier(s: &str, package_id: bool) -> bool {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return false;
    };
    let first_ok = if package_id {
        first.is_ascii_lowercase()
    } else {
        first.is_ascii_alphabetic()
    };
    first_ok
        && s.len() <= 64
        && chars.all(|c| {
            if package_id {
                c.is_ascii_lowercase() || c.is_ascii_digit() || c == '-' || c == '_'
            } else {
                c.is_ascii_alphanumeric() || c == '_'
            }
        })
}

pub fn type_name(kind: FieldType) -> &'static str {
    match kind {
        FieldType::Number => "number",
        FieldType::Text => "text",
        FieldType::Bool => "bool",
    }
}

/// Package folders under `root`, sorted by name.
pub fn list(root: &Path) -> Vec<PathBuf> {
    let mut dirs: Vec<PathBuf> = std::fs::read_dir(root)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.join(MANIFEST).is_file())
        .collect();
    dirs.sort();
    dirs
}

#[cfg(test)]
mod tests {
    use super::*;

    fn package(toml_text: &str) -> Package {
        Package {
            dir: PathBuf::from("demo"),
            manifest: toml::from_str(toml_text).expect("manifest parses"),
            script: "return {}".into(),
            tests: BTreeMap::new(),
        }
    }

    const GOOD: &str = r#"
id = "demo"
name = "Demo"
version = "0.1.0"

[[field]]
id = "str"
label = "Strength"
type = "number"
default = 10
min = 1
max = 20

[[field]]
id = "str_mod"
label = "Modifier"
type = "number"
formula = "math.floor((str - 10) / 2)"

[[action]]
id = "check"
label = "Check"

[[section]]
title = "Stats"
columns = 2
fields = ["str", "str_mod"]
actions = ["check"]
"#;

    #[test]
    fn a_good_manifest_has_no_problems() {
        let p = package(GOOD);
        assert_eq!(p.structure_problems(), vec![]);
        assert_eq!(p.manifest.fields[0].default_value(), Value::Number(10.0));
        assert!(p.field("str_mod").unwrap().is_computed());
    }

    #[test]
    fn finds_structural_problems() {
        let bad = GOOD
            .replace("id = \"str_mod\"", "id = \"str\"")
            .replace("fields = [\"str\", \"str_mod\"]", "fields = [\"dex\"]")
            .replace("default = 10", "default = \"ten\"")
            .replace("columns = 2", "columns = 9");
        let messages: Vec<String> = package(&bad)
            .structure_problems()
            .into_iter()
            .map(|p| p.message)
            .collect();
        for needle in [
            "declared twice",
            "no field \"dex\"",
            "default is not a number",
            "columns",
            "in no section",
        ] {
            assert!(
                messages.iter().any(|m| m.contains(needle)),
                "no {needle:?} in {messages:#?}"
            );
        }
    }

    #[test]
    fn unknown_keys_are_rejected() {
        assert!(toml::from_str::<Manifest>(&GOOD.replace("min = 1", "minimum = 1")).is_err());
    }

    #[test]
    fn values_display_for_the_sheet() {
        assert_eq!(Value::Number(3.0).display(), "3");
        assert_eq!(Value::Number(-1.5).display(), "-1.5");
        assert_eq!(Value::Text("x".into()).display(), "x");
    }
}
