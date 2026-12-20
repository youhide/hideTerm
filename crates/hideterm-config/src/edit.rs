//! Changing `config.toml` from the settings window, keeping the user's
//! comments, order and formatting.

use std::path::{Path, PathBuf};

use anyhow::{Context, Result};
use toml_edit::{DocumentMut, InlineTable, Item, Table, TableLike, Value};

use crate::{CONFIG_FILE, DEFAULT_PROFILE, TEMPLATE};

/// The config file as text that can be changed key by key.
pub struct ConfigFile {
    path: PathBuf,
    doc: DocumentMut,
}

/// A value to write.
#[derive(Clone, Debug, PartialEq)]
pub enum Setting {
    Bool(bool),
    Integer(i64),
    Float(f64),
    String(String),
    /// A list of strings, such as a command and its arguments.
    Strings(Vec<String>),
    /// A theme for light mode and one for dark mode.
    ThemePair {
        light: String,
        dark: String,
    },
}

impl From<Setting> for Value {
    fn from(setting: Setting) -> Self {
        match setting {
            Setting::Bool(value) => value.into(),
            Setting::Integer(value) => value.into(),
            // Rounded, so 1.3 is not written as 1.2999999523162842, and
            // whole numbers written as 14 rather than 14.0.
            Setting::Float(value) => {
                let value = (value * 1000.).round() / 1000.;
                if value.fract() == 0. && value.abs() < 1e15 {
                    (value as i64).into()
                } else {
                    value.into()
                }
            }
            Setting::String(value) => value.into(),
            Setting::Strings(values) => Value::Array(values.into_iter().collect()),
            Setting::ThemePair { light, dark } => {
                let mut table = InlineTable::new();
                table.insert("light", light.into());
                table.insert("dark", dark.into());
                Value::InlineTable(table)
            }
        }
    }
}

impl ConfigFile {
    /// Reads `config.toml` in `dir`, or starts from the template if there
    /// is none yet.
    pub fn open(dir: &Path) -> Result<Self> {
        let path = dir.join(CONFIG_FILE);
        let text = match std::fs::read_to_string(&path) {
            Ok(text) => text,
            Err(error) if error.kind() == std::io::ErrorKind::NotFound => TEMPLATE.to_owned(),
            Err(error) => return Err(error).with_context(|| format!("reading {}", path.display())),
        };
        let doc = text
            .parse()
            .with_context(|| format!("in {}", path.display()))?;
        Ok(Self { path, doc })
    }

    /// Sets `key` (e.g. `["font", "size"]`) for `profile`: the top level
    /// for the default profile, `[profiles.<name>]` for the others.
    pub fn set(&mut self, profile: &str, key: &[&str], value: Setting) {
        let (last, parents) = key.split_last().expect("a key has a name");
        let path = profile_path(profile, parents);
        let new_table = path
            .first()
            .filter(|first| !self.doc.contains_key(first))
            .cloned();
        let table = table_at(self.doc.as_table_mut(), &path, false);
        set_value(table, last, value.into());
        if let Some(name) = new_table {
            self.place_before_profiles(&name);
        }
    }

    /// Removes `key` from `profile`, so it goes back to its default (or, in
    /// another profile, to the default profile's value).
    pub fn remove(&mut self, profile: &str, key: &[&str]) {
        let (last, parents) = key.split_last().expect("a key has a name");
        if let Some(table) =
            existing_table(self.doc.as_table_mut(), &profile_path(profile, parents))
        {
            table.remove(last);
        }
    }

    /// Adds an empty `[profiles.<name>]`, if there is no such profile.
    pub fn add_profile(&mut self, name: &str) {
        let inline = self.doc.get("profiles").is_some_and(Item::is_inline_table);
        let profiles = table_at(self.doc.as_table_mut(), &["profiles".to_owned()], false);
        if profiles.get(name).is_none() {
            let item = if inline {
                Item::Value(Value::InlineTable(InlineTable::new()))
            } else {
                Item::Table(Table::new())
            };
            profiles.insert(name, item);
        }
    }

    /// Removes `[profiles.<name>]`, and `default_profile` if it named it.
    pub fn remove_profile(&mut self, name: &str) {
        if let Some(profiles) = existing_table(self.doc.as_table_mut(), &["profiles".to_owned()]) {
            profiles.remove(name);
        }
        if self.doc.get("default_profile").and_then(Item::as_str) == Some(name) {
            self.doc.remove("default_profile");
        }
    }

    /// Binds `keys` to `command` (`"none"` to unbind) in `[keys]`.
    pub fn bind(&mut self, keys: &str, command: &str) {
        let new_table = !self.doc.contains_key("keys");
        let table = table_at(self.doc.as_table_mut(), &["keys".to_owned()], false);
        set_value(table, keys, command.into());
        if new_table {
            self.place_before_profiles("keys");
        }
    }

    /// Moves a new top-level table above the profiles and themes, so the
    /// default profile's settings stay together at the top of the file.
    fn place_before_profiles(&mut self, name: &str) {
        let first = ["profiles", "themes"]
            .into_iter()
            .filter_map(|key| first_position(self.doc.get(key)?))
            .min();
        if let (Some(first), Some(Item::Table(table))) = (first, self.doc.get_mut(name)) {
            table.set_position(Some(first - 1));
        }
    }

    /// Removes the binding of `keys` from `[keys]`.
    pub fn unbind(&mut self, keys: &str) {
        if let Some(table) = existing_table(self.doc.as_table_mut(), &["keys".to_owned()]) {
            table.remove(keys);
        }
    }

    /// The `[keys]` entries.
    pub fn bindings(&self) -> Vec<(String, String)> {
        self.doc
            .get("keys")
            .and_then(Item::as_table_like)
            .map(|table| {
                table
                    .iter()
                    .filter_map(|(keys, item)| Some((keys.to_owned(), item.as_str()?.to_owned())))
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Writes the file, replacing it in one step so the watcher never sees
    /// half of it. A symlinked file (dotfiles) is written where it points, so
    /// the link stays a link.
    pub fn save(&self) -> Result<()> {
        let path = std::fs::canonicalize(&self.path).unwrap_or_else(|_| self.path.clone());
        if let Some(dir) = path.parent() {
            std::fs::create_dir_all(dir).with_context(|| format!("creating {}", dir.display()))?;
        }
        let temporary = path.with_extension("toml.saving");
        std::fs::write(&temporary, self.doc.to_string())
            .with_context(|| format!("writing {}", temporary.display()))?;
        std::fs::rename(&temporary, &path).with_context(|| format!("replacing {}", path.display()))
    }
}

impl std::fmt::Display for ConfigFile {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.doc.fmt(f)
    }
}

fn profile_path(profile: &str, parents: &[&str]) -> Vec<String> {
    let mut path = Vec::new();
    if profile != DEFAULT_PROFILE {
        path.extend(["profiles".to_owned(), profile.to_owned()]);
    }
    path.extend(parents.iter().map(|&p| p.to_owned()));
    path
}

/// The table at `path`, created (or turned into a table) as needed.
/// `inline` says whether `table` is written inline, `{ ... }`: its child
/// tables must be too.
fn table_at<'a>(
    table: &'a mut dyn TableLike,
    path: &[String],
    inline: bool,
) -> &'a mut dyn TableLike {
    let Some((first, rest)) = path.split_first() else {
        return table;
    };
    if !table.get(first).is_some_and(Item::is_table_like) {
        let child = if inline {
            Item::Value(Value::InlineTable(InlineTable::new()))
        } else {
            let mut child = Table::new();
            // `[profiles]` alone is noise: only `[profiles.Name]` is written.
            child.set_implicit(true);
            Item::Table(child)
        };
        table.insert(first, child);
    }
    let child = table.get_mut(first).expect("just inserted");
    let child_inline = inline || child.is_inline_table();
    let child = child.as_table_like_mut().expect("just made it a table");
    table_at(child, rest, child_inline)
}

/// Where the first table in `item`, or in a table inside it, is in the file.
fn first_position(item: &Item) -> Option<isize> {
    let Item::Table(table) = item else {
        return None;
    };
    table
        .position()
        .into_iter()
        .chain(table.iter().filter_map(|(_, item)| first_position(item)))
        .min()
}

/// The table at `path`, if it exists.
fn existing_table<'a>(
    table: &'a mut dyn TableLike,
    path: &[String],
) -> Option<&'a mut dyn TableLike> {
    match path.split_first() {
        None => Some(table),
        Some((first, rest)) => existing_table(table.get_mut(first)?.as_table_like_mut()?, rest),
    }
}

fn set_value(table: &mut dyn TableLike, key: &str, value: Value) {
    match table.get_mut(key) {
        // Keep the comment after the old value, if any.
        Some(Item::Value(old)) => {
            let decor = old.decor().clone();
            *old = value;
            *old.decor_mut() = decor;
        }
        _ => {
            table.insert(key, Item::Value(value));
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Config;

    fn file(text: &str) -> ConfigFile {
        ConfigFile {
            path: PathBuf::from("config.toml"),
            doc: text.parse().unwrap(),
        }
    }

    #[test]
    fn changes_keep_comments_and_order() {
        let mut config =
            file("# My settings\n[font]\nsize = 14 # big enough\nfamily = \"Menlo\"\n");
        config.set("Default", &["font", "size"], Setting::Integer(16));
        config.set("Default", &["cursor", "blink"], Setting::Bool(false));
        assert_eq!(
            config.to_string(),
            "# My settings\n[font]\nsize = 16 # big enough\nfamily = \"Menlo\"\n\n[cursor]\nblink = false\n"
        );
    }

    #[test]
    fn profiles_get_their_own_tables() {
        let mut config = file("");
        config.set("Work", &["font", "size"], Setting::Float(15.5));
        config.set("Work", &["theme"], Setting::String("Nord".into()));
        let parsed = Config::parse(&config.to_string()).unwrap();
        assert_eq!(parsed.profile("Work").font.size, 15.5);
        assert!(!config.to_string().contains("[profiles]\n"));
        config.remove("Work", &["font", "size"]);
        let parsed = Config::parse(&config.to_string()).unwrap();
        assert_eq!(parsed.profile("Work").font.size, 14.);
    }

    #[test]
    fn inline_tables_stay_inline() {
        let mut config = file("[profiles.Work]\nfont = { size = 16 }\n");
        config.set(
            "Work",
            &["font", "family"],
            Setting::String("Fira Code".into()),
        );
        assert_eq!(
            config.to_string(),
            "[profiles.Work]\nfont = { size = 16 , family = \"Fira Code\" }\n"
        );
    }

    #[test]
    fn themes_and_lists() {
        let mut config = file("theme = \"Nord\"\n");
        config.set(
            "Default",
            &["theme"],
            Setting::ThemePair {
                light: "Alucard".into(),
                dark: "Dracula".into(),
            },
        );
        config.set(
            "Default",
            &["terminal", "command"],
            Setting::Strings(vec!["zsh".into(), "-l".into()]),
        );
        let parsed = Config::parse(&config.to_string()).unwrap();
        assert_eq!(parsed.settings().theme.name(false), "Alucard");
        assert_eq!(
            parsed.settings().terminal.command.as_deref(),
            Some(&["zsh".to_owned(), "-l".to_owned()][..])
        );
    }

    #[test]
    fn key_bindings() {
        let mut config = file("");
        config.bind("ctrl-shift-d", "split_right");
        config.bind("ctrl-shift-e", "none");
        assert_eq!(
            config.bindings(),
            [
                ("ctrl-shift-d".to_owned(), "split_right".to_owned()),
                ("ctrl-shift-e".to_owned(), "none".to_owned())
            ]
        );
        config.unbind("ctrl-shift-e");
        let parsed = Config::parse(&config.to_string()).unwrap();
        assert_eq!(parsed.keys.len(), 1);
    }

    #[test]
    fn new_tables_go_above_the_profiles() {
        let mut config = file("[font]\nsize = 14\n\n[profiles.Work]\nfont.size = 9\n");
        config.set(DEFAULT_PROFILE, &["window", "padding"], Setting::Float(12.));
        config.bind("ctrl-y", "new_tab");
        let text = config.to_string();
        let position = |needle: &str| {
            text.find(needle)
                .unwrap_or_else(|| panic!("{needle} in {text}"))
        };
        assert!(position("[window]") < position("[profiles.Work]"), "{text}");
        assert!(position("[keys]") < position("[profiles.Work]"), "{text}");
        assert!(position("[font]") < position("[window]"), "{text}");
        assert!(text.contains("padding = 12\n"), "{text}");
        let parsed = Config::parse(&text).unwrap();
        assert_eq!(parsed.profile("Work").window.padding, 12.);
        assert_eq!(parsed.profile("Work").font.size, 9.);
    }

    #[test]
    fn profiles_can_be_added_and_removed() {
        let mut config = file("default_profile = \"Work\"\n\n[profiles.Work]\nfont.size = 9\n");
        config.add_profile("Home");
        config.add_profile("Work");
        let text = config.to_string();
        assert!(text.contains("[profiles.Home]"), "{text}");
        assert_eq!(Config::parse(&text).unwrap().profile("Work").font.size, 9.);

        config.remove_profile("Work");
        let text = config.to_string();
        assert!(!text.contains("Work"), "{text}");
        assert_eq!(
            Config::parse(&text).unwrap().profile_names(),
            ["Default", "Home"]
        );
    }

    #[test]
    fn the_template_takes_changes() {
        let mut config = file(TEMPLATE);
        config.set("Default", &["font", "size"], Setting::Integer(18));
        config.set("Default", &["theme"], Setting::String("Nord".into()));
        config.bind("ctrl-alt-t", "new_tab");
        let parsed = Config::parse(&config.to_string()).unwrap();
        assert_eq!(parsed.settings().font.size, 18.);
        assert_eq!(parsed.settings().theme.name(true), "Nord");
        assert_eq!(parsed.keys["ctrl-alt-t"], "new_tab");
    }

    #[cfg(unix)]
    #[test]
    fn saving_keeps_a_symlinked_file_a_link() {
        let root = std::env::temp_dir().join(format!("hideterm-save-link-{}", std::process::id()));
        let dotfiles = root.join("dotfiles");
        let dir = root.join("config");
        std::fs::create_dir_all(&dotfiles).unwrap();
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dotfiles.join(CONFIG_FILE), "# mine\nfont.size = 12\n").unwrap();
        std::os::unix::fs::symlink(dotfiles.join(CONFIG_FILE), dir.join(CONFIG_FILE)).unwrap();

        let mut file = ConfigFile::open(&dir).unwrap();
        file.set(
            crate::DEFAULT_PROFILE,
            &["font", "size"],
            Setting::Integer(14),
        );
        file.save().unwrap();

        let link = std::fs::symlink_metadata(dir.join(CONFIG_FILE)).unwrap();
        assert!(link.file_type().is_symlink());
        let text = std::fs::read_to_string(dotfiles.join(CONFIG_FILE)).unwrap();
        assert!(
            text.contains("# mine") && text.contains("size = 14"),
            "{text}"
        );

        std::fs::remove_dir_all(&root).unwrap();
    }
}
