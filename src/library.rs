use serde::{Deserialize, Serialize};
use std::{
    fs, io,
    path::{Path, PathBuf},
};

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub enum Desk {
    #[default]
    Work,
    Gaming,
    Presentation,
}

impl Desk {
    pub const ALL: [Self; 3] = [Self::Work, Self::Gaming, Self::Presentation];

    pub fn name(self) -> &'static str {
        match self {
            Self::Work => "Work",
            Self::Gaming => "Gaming",
            Self::Presentation => "Presentation",
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq, Serialize, Deserialize)]
pub struct Tool {
    pub name: String,
    pub path: PathBuf,
    pub desks: [bool; 3],
}

pub fn check_path(path: &Path) -> Result<(), &'static str> {
    let Some(text) = path.to_str() else {
        return Err("The file name must be valid Unicode.");
    };
    if !text.as_bytes().first().is_some_and(u8::is_ascii_alphabetic)
        || text.get(1..3) != Some(":\\")
        || text[3..].contains([':', '"', '/', '?', '*', '<', '>', '|'])
        || text.chars().any(char::is_control)
        || text[3..]
            .split('\\')
            .any(|s| s.is_empty() || s.ends_with([' ', '.']))
        || !path
            .extension()
            .is_some_and(|ext| ext.eq_ignore_ascii_case("exe"))
    {
        return Err("Choose a local .exe file, not a shortcut, network path or command line.");
    }
    Ok(())
}

pub fn key(path: &Path) -> String {
    path.to_string_lossy().to_lowercase()
}

impl Tool {
    pub fn new(path: PathBuf, desk: Desk) -> Self {
        let name = path
            .file_stem()
            .unwrap_or_default()
            .to_string_lossy()
            .into_owned();
        Self {
            name,
            path,
            desks: Desk::ALL.map(|d| d == desk),
        }
    }

    pub fn contains(&self, desk: Desk) -> bool {
        self.desks[desk as usize]
    }

    pub fn labels(&self) -> String {
        Desk::ALL
            .into_iter()
            .filter(|&d| self.contains(d))
            .map(Desk::name)
            .collect::<Vec<_>>()
            .join("  ·  ")
    }

    pub fn matches(&self, query: &str) -> bool {
        if query.is_empty() {
            return true;
        }
        let index =
            format!("{} {} {}", self.name, self.path.display(), self.labels()).to_lowercase();
        query
            .split_whitespace()
            .all(|word| index.contains(&word.to_lowercase()))
    }

    fn validate(&self) -> Result<(), &'static str> {
        check_path(&self.path)?;
        if self.name.trim().is_empty()
            || self.name.trim() != self.name
            || self.name.chars().count() > 56
            || self.name.chars().any(char::is_control)
        {
            return Err("Use a display name of 1 to 56 characters.");
        }
        if !self.desks.contains(&true) {
            return Err("Choose at least one context.");
        }
        Ok(())
    }
}

#[derive(Clone, Debug, Default, PartialEq, Eq, Serialize, Deserialize)]
pub struct Library {
    pub active: Desk,
    pub tools: Vec<Tool>,
}

impl Library {
    pub fn index(&self, path: &Path) -> Option<usize> {
        let id = key(path);
        self.tools.iter().position(|tool| key(&tool.path) == id)
    }

    pub fn visible(&self, all: bool, query: &str) -> impl Iterator<Item = &Tool> {
        self.tools
            .iter()
            .filter(move |tool| (all || tool.contains(self.active)) && tool.matches(query))
    }

    pub fn with_tool(&self, editing: Option<usize>, tool: Tool) -> Result<Self, &'static str> {
        tool.validate()?;
        if self.index(&tool.path).is_some_and(|i| Some(i) != editing) {
            return Err("That executable is already saved. Edit its contexts instead.");
        }
        if self.tools.iter().enumerate().any(|(i, existing)| {
            Some(i) != editing && existing.name.to_lowercase() == tool.name.to_lowercase()
        }) {
            return Err("Use a different display name to keep quick actions distinct.");
        }
        let mut next = self.clone();
        if let Some(i) = editing {
            next.tools[i] = tool;
        } else {
            next.tools.push(tool);
        }
        next.tools
            .sort_by_cached_key(|tool| tool.name.to_lowercase());
        Ok(next)
    }

    fn decode(data: &[u8]) -> Result<Self, String> {
        let mut saved: Library = serde_json::from_slice(data).map_err(|e| e.to_string())?;
        let mut paths = std::collections::HashSet::new();
        let mut names = std::collections::HashSet::new();
        for tool in &saved.tools {
            tool.validate()?;
            if !paths.insert(key(&tool.path)) || !names.insert(tool.name.to_lowercase()) {
                return Err("Duplicate executable or display name in tools.json.".into());
            }
        }
        saved
            .tools
            .sort_by_cached_key(|tool| tool.name.to_lowercase());
        Ok(saved)
    }

    pub fn load(file: &Path) -> Result<Self, String> {
        match fs::read(file) {
            Ok(data) => Self::decode(&data),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Ok(Self::default()),
            Err(e) => Err(e.to_string()),
        }
    }

    pub fn save(&self, file: &Path) -> io::Result<()> {
        pulse_ui::save(file, serde_json::to_vec_pretty(self)?)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tool() -> Tool {
        Tool::new(r"C:\Tools\Focus Pad.exe".into(), Desk::Work)
    }

    #[test]
    fn membership_survives_context_switch_and_round_trip() {
        let saved = Library::default().with_tool(None, tool()).unwrap();
        let mut edited = saved.tools[0].clone();
        edited.desks[Desk::Presentation as usize] = true;
        let mut next = saved.with_tool(Some(0), edited).unwrap();
        next.active = Desk::Gaming;
        assert_eq!(next.visible(false, "").count(), 0);
        assert_eq!(next.visible(true, "WORK pad.exe").count(), 1);
        next.active = Desk::Presentation;
        let restored = Library::decode(&serde_json::to_vec(&next).unwrap()).unwrap();
        assert_eq!(restored, next);
        assert_eq!(restored.visible(false, "FoCus tools").count(), 1);
        assert_eq!(restored.visible(false, "gaming").count(), 0);
    }

    #[test]
    fn duplicate_paths_and_names_or_unassigned_tools_are_rejected() {
        let saved = Library::default().with_tool(None, tool()).unwrap();
        let mut other = Tool::new(r"c:\TOOLS\focus pad.EXE".into(), Desk::Gaming);
        other.name = "Different".to_string();
        assert!(saved.with_tool(None, other.clone()).is_err());
        other.path = r"C:\Second.exe".into();
        other.name = "focus pad".to_string();
        assert!(saved.with_tool(None, other.clone()).is_err());
        other.desks = [false; 3];
        assert!(saved.with_tool(Some(0), other).is_err());
    }

    #[test]
    fn invalid_saved_paths_are_never_offered_to_launch() {
        for path in [
            r"Tool.exe",
            r"\\server\share\tool.exe",
            r"C:\file.lnk",
            r"C:\x.exe:alt.exe",
            r"C:\folder\..\x.exe",
            r#"C:\x.exe" "bad.exe"#,
            "C:\\x\0.exe",
        ] {
            let mut invalid = tool();
            invalid.path = path.into();
            let saved = Library {
                active: Desk::Work,
                tools: vec![invalid],
            };
            assert!(
                Library::decode(&serde_json::to_vec(&saved).unwrap()).is_err(),
                "{path}"
            );
        }
    }
}
