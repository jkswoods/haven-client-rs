use crate::{
    configuration, protocol, s,
    theme::{metadata, presets, Palette},
};
use serde_json::Value;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Layout {
    #[default]
    Standard,
    Compact,
    Tabs,
    Focus,
    Slate,
    Braid,
    Chrome,
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Theme,
    Script,
    Layout(Layout),
    Wheel,
}
#[derive(Clone, Copy, PartialEq)]
pub enum Origin {
    BuiltIn,
    Local,
    Server,
}
#[derive(Clone)]
pub struct Item {
    pub key: String,
    pub file: String,
    pub name: String,
    pub detail: String,
    pub author: String,
    pub kind: Kind,
    pub origin: Origin,
    pub source: Option<String>,
    pub preview: Palette,
    pub blocked: bool,
}
pub fn valid(file: &str) -> bool {
    file.len() <= 180
        && !file.starts_with('.')
        && !file.contains("..")
        && file
            .bytes()
            .all(|c| c.is_ascii_alphanumeric() || b"_. -".contains(&c))
        && (file.ends_with(".plugin.js") || file.ends_with(".theme.css"))
}
fn classify(file: &str) -> Kind {
    if file.ends_with(".theme.css") {
        return Kind::Theme;
    }
    match file.trim_end_matches(".plugin.js") {
        "CompactLayout" => Kind::Layout(Layout::Compact),
        "BraidLayout" => Kind::Layout(Layout::Braid),
        "ChromeLayout" => Kind::Layout(Layout::Chrome),
        "FocusClassicLayout" => Kind::Layout(Layout::Focus),
        "ChannelTabsLayout" => Kind::Layout(Layout::Tabs),
        "HavenSoundboardWheel" => Kind::Wheel,
        x if x.ends_with("SlateLayout") => Kind::Layout(Layout::Slate),
        _ => Kind::Script,
    }
}
impl Item {
    pub fn local(file: &str, source: String, origin: Origin) -> Self {
        let kind = classify(file);
        let name = metadata(&source, "name")
            .unwrap_or_else(|| file.split('.').next().unwrap_or(file))
            .chars()
            .take(70)
            .collect();
        let detail = metadata(&source, "description")
            .unwrap_or("")
            .chars()
            .take(190)
            .collect();
        let author = metadata(&source, "author")
            .unwrap_or("")
            .chars()
            .take(48)
            .collect();
        let parsed = Palette::from_css(&source);
        let blocked = kind == Kind::Theme && !source.is_empty() && parsed.is_err();
        let key = format!(
            "{}:{file}",
            if origin == Origin::BuiltIn {
                "builtin"
            } else {
                "local"
            }
        );
        Self {
            key,
            file: file.into(),
            name,
            detail,
            author,
            kind,
            origin,
            preview: parsed.unwrap_or_default(),
            blocked,
            source: Some(source),
        }
    }
    fn server(v: &Value) -> Option<Self> {
        let file = s(v, "file");
        if !valid(file) {
            return None;
        }
        let kind = classify(file);
        let name = if s(v, "name").is_empty() {
            file.to_owned()
        } else {
            s(v, "name").chars().take(70).collect()
        };
        let detail = s(v, "description").chars().take(190).collect();
        let author = s(v, "author").chars().take(48).collect();
        let blocked =
            v["compatible"] == false || matches!(s(v, "compatibility"), "unsupported" | "invalid");
        let swatch = &v["swatch"];
        let preview = Palette::from_css(&format!(
            ":root{{--bg-primary:{};--bg-secondary:{};--accent:{};--text-primary:{};}}",
            s(swatch, "bg"),
            s(swatch, "panel"),
            s(swatch, "accent"),
            s(swatch, "text")
        ))
        .unwrap_or_default();
        Some(Self {
            key: format!("server:{file}"),
            file: file.to_string(),
            name,
            detail,
            author,
            kind,
            origin: Origin::Server,
            source: None,
            preview,
            blocked,
        })
    }
}
pub fn folder(is_theme: bool) -> PathBuf {
    configuration().join(if is_theme { "themes" } else { "plugins" })
}
pub(super) fn builtins() -> Vec<Item> {
    presets()
        .map(|(name, css)| {
            Item::local(
                &format!("{name}.theme.css"),
                css.to_string(),
                Origin::BuiltIn,
            )
        })
        .collect()
}
pub fn local_items() -> Vec<Item> {
    let mut all = builtins();
    all.push(Item::local(
        "ChannelNote.plugin.js",
        include_str!("../../examples/ChannelNote.plugin.js").into(),
        Origin::BuiltIn,
    ));
    for theme in [true, false] {
        let dir = folder(theme);
        let _ = fs::create_dir_all(&dir);
        if let Ok(items) = fs::read_dir(dir) {
            let mut files: Vec<_> = items
                .flatten()
                .filter(|item| item.file_type().is_ok_and(|t| t.is_file()))
                .take(150)
                .collect();
            files.sort_by_key(|i| i.file_name());
            for file in files {
                let name = file.file_name();
                let Some(name) = name.to_str() else { continue };
                if !valid(name)
                    || theme != name.ends_with(".theme.css")
                    || file.metadata().map_or(true, |m| m.len() > 1_048_576)
                {
                    continue;
                }
                if let Ok(content) = fs::read_to_string(file.path()) {
                    all.push(Item::local(name, content, Origin::Local))
                }
            }
        }
    }
    all
}
pub fn install(path: &Path) -> Result<Item, String> {
    let file = path
        .file_name()
        .and_then(|f| f.to_str())
        .filter(|s| valid(s))
        .ok_or("Choose a .theme.css or .plugin.js file with a simple filename.")?;
    let info = path.metadata().map_err(|_| "Cannot read this file.")?;
    if !info.is_file() || info.len() > 1_048_576 {
        return Err("Choose a file up to 1 MiB.".into());
    }
    let text = fs::read_to_string(path).map_err(|_| "The extension must be UTF-8 text.")?;
    let item = Item::local(file, text.clone(), Origin::Local);
    if item.blocked {
        return Err("This file does not contain a compatible Haven palette.".into());
    }
    let dir = folder(item.kind == Kind::Theme);
    fs::create_dir_all(&dir).map_err(|_| "Cannot access local extensions.")?;
    let dest = dir.join(file);
    if dest.exists() {
        if fs::read_to_string(&dest).ok().as_deref() == Some(&text) {
            return Ok(item);
        }
        return Err(
            "That name is already installed. Remove the existing copy or rename the new file."
                .into(),
        );
    }
    use std::io::Write;
    fs::File::create_new(dest)
        .and_then(|mut f| f.write_all(text.as_bytes()))
        .map_err(|_| "Cannot install the file.")?;
    Ok(item)
}
pub fn server_items(host: &str, themes: bool) -> Result<Vec<Item>, String> {
    let data = protocol::get_json(
        host,
        if themes {
            "/api/themes"
        } else {
            "/api/plugins"
        },
        None,
    )?;
    let list = data
        .as_array()
        .ok_or("This server does not publish an extension list.")?;
    Ok(list
        .iter()
        .take(400)
        .filter_map(Item::server)
        .filter(|x| (x.kind == Kind::Theme) == themes)
        .collect())
}
pub fn download(host: &str, file: &str) -> Result<String, String> {
    if !valid(file) {
        return Err("Invalid extension name.".into());
    }
    let mut url = url::Url::parse(host).map_err(|_| "Invalid server.")?;
    url.path_segments_mut()
        .map_err(|_| "Invalid server.")?
        .push(if file.ends_with(".theme.css") {
            "themes"
        } else {
            "plugins"
        })
        .push(file);
    let mut res = protocol::http()
        .get(url.as_str())
        .call()
        .map_err(|_| "Could not retrieve the extension.")?;
    if !res.status().is_success() {
        return Err("The server did not provide that file.".into());
    }
    let source = res
        .body_mut()
        .with_config()
        .limit(1_048_576)
        .read_to_string()
        .map_err(|_| "The extension is too large or invalid.")?;
    if source.trim_start().starts_with('<') || source.is_empty() {
        return Err("Invalid extension content.".into());
    }
    Ok(source)
}
#[test]
fn path_safety() {
    for bad in [
        "../a.plugin.js",
        "https://other.invalid/a.plugin.js",
        "x%2f.plugin.js",
        "test.js",
        "a?b.theme.css",
        "bad\\x.plugin.js",
    ] {
        assert!(!valid(bad))
    }
    assert!(valid("Forest v3.theme.css"));
}
