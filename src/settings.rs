//! Persisted appearance, preferences, and system font listing for Markview.
use serde::{Deserialize, Serialize};
use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
#[cfg(unix)]
use std::process::Command;

pub const PREFERRED_MONO: &[&str] = &[
    "JetBrains Mono",
    "Fira Code",
    "Cascadia Code",
    "Cascadia Mono",
    "Hack",
    "Source Code Pro",
    "IBM Plex Mono",
    "Adwaita Mono",
    "Ubuntu Mono",
    "DejaVu Sans Mono",
    "Liberation Mono",
    "Consolas",
    "Courier New",
];

pub const PREFERRED_PREVIEW: &[&str] = &[
    "Inter",
    "Adwaita Sans",
    "Cantarell",
    "Segoe UI",
    "Roboto",
    "Noto Sans",
    "Source Sans 3",
    "IBM Plex Sans",
    "DejaVu Sans",
    "Liberation Sans",
    "Georgia",
    "Merriweather",
    "Noto Serif",
    "DejaVu Serif",
    "JetBrains Mono",
];

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct AppPreferences {
    pub theme: String,
    pub suggestions_enabled: bool,
    pub markdown_suggestions: bool,
    pub word_suggestions: bool,
    pub spelling_mode: String, // "dropdown" | "right_click" | "off"
    pub auto_correct: bool,
    pub editor_font_family: String,
    pub editor_font_size: u32,
    pub preview_font_family: String,
    pub preview_font_size: u32,
    pub custom_words: Vec<String>,
    pub last_dir: String,
}

impl Default for AppPreferences {
    fn default() -> Self {
        Self {
            theme: "dark".to_string(),
            suggestions_enabled: true,
            markdown_suggestions: true,
            word_suggestions: true,
            spelling_mode: "dropdown".to_string(),
            auto_correct: true,
            editor_font_family: String::new(),
            editor_font_size: 12,
            preview_font_family: String::new(),
            preview_font_size: 12,
            custom_words: Vec::new(),
            last_dir: String::new(),
        }
    }
}

impl AppPreferences {
    pub fn sanitize(&mut self) {
        if self.theme != "light" && self.theme != "dark" {
            self.theme = "dark".to_string();
        }
        if !matches!(self.spelling_mode.as_str(), "dropdown" | "right_click" | "off") {
            self.spelling_mode = "dropdown".to_string();
        }
        self.editor_font_size = self.editor_font_size.clamp(9, 28);
        self.preview_font_size = self.preview_font_size.clamp(9, 28);
    }
}

#[cfg(windows)]
pub fn windows_data_dir() -> PathBuf {
    std::env::var_os("LOCALAPPDATA").map(PathBuf::from)
        .unwrap_or_else(std::env::temp_dir).join("Markview")
}

#[cfg(windows)]
pub fn config_path() -> PathBuf {
    windows_data_dir().join("settings.json")
}

#[cfg(unix)]
pub fn config_path() -> PathBuf {
    if let Ok(xdg) = std::env::var("XDG_CONFIG_HOME") {
        if !xdg.trim().is_empty() {
            return PathBuf::from(xdg).join("Markview").join("settings.json");
        }
    }
    let home = std::env::var("HOME").unwrap_or_else(|_| ".".to_string());
    PathBuf::from(home)
        .join(".config")
        .join("Markview")
        .join("settings.json")
}

pub fn load_preferences_from(path: &Path) -> AppPreferences {
    let Ok(raw) = fs::read_to_string(path) else {
        return AppPreferences::default();
    };
    let mut prefs: AppPreferences = serde_json::from_str(&raw).unwrap_or_default();
    prefs.sanitize();
    prefs
}

pub fn save_preferences_to(path: &Path, prefs: &AppPreferences) {
    if let Some(parent) = path.parent() {
        let _ = fs::create_dir_all(parent);
    }
    if let Ok(json) = serde_json::to_string_pretty(prefs) {
        let _ = crate::state::atomic_write(path, json.as_bytes(), true);
    }
}

pub fn load_preferences() -> AppPreferences {
    // Cargo tests exercise file operations without accessing desktop preferences.
    if cfg!(test) { return AppPreferences::default(); }
    load_preferences_from(&config_path())
}

pub fn save_preferences(prefs: &AppPreferences) {
    if cfg!(test) { return; }
    save_preferences_to(&config_path(), prefs);
}

#[derive(Debug, Clone, Serialize)]
pub struct FontEntry {
    pub label: String,
    pub value: String,
}

#[derive(Debug, Clone, Serialize)]
pub struct FontLists {
    pub editor: Vec<FontEntry>,
    pub preview: Vec<FontEntry>,
}

#[cfg(windows)]
fn installed_font_families() -> (Vec<String>, HashSet<String>) {
    use windows_sys::Win32::Graphics::Gdi::*;
    type Fonts = (Vec<String>, HashSet<String>);
    unsafe extern "system" fn collect(font: *const LOGFONTW, metrics: *const TEXTMETRICW,
                                      _: u32, data: isize) -> i32 {
        // GDI calls synchronously with the context passed below.
        let fonts = &mut *(data as *mut Fonts);
        let face = &(*font).lfFaceName;
        let end = face.iter().position(|&c| c == 0).unwrap_or(face.len());
        let name = String::from_utf16_lossy(&face[..end]);
        if !name.is_empty() && !name.starts_with('@') {
            if (*metrics).tmPitchAndFamily & TMPF_FIXED_PITCH == 0 { fonts.1.insert(name.clone()); }
            fonts.0.push(name);
        }
        1
    }
    let mut fonts = Fonts::default();
    unsafe {
        let dc = GetDC(std::ptr::null_mut());
        if !dc.is_null() {
            EnumFontFamiliesW(dc, std::ptr::null(), Some(collect), &mut fonts as *mut Fonts as isize);
            ReleaseDC(std::ptr::null_mut(), dc);
        }
    }
    fonts.0.sort_by_key(|s| s.to_ascii_lowercase());
    fonts.0.dedup();
    fonts
}

#[cfg(unix)]
fn installed_font_families() -> (Vec<String>, HashSet<String>) {
    let mut all = Vec::new();
    let mut mono = HashSet::new();

    if let Ok(out) = Command::new("fc-list").args([":", "family", "spacing"]).output() {
        if out.status.success() {
            let stdout = String::from_utf8_lossy(&out.stdout);
            let mut seen = HashSet::new();
            for line in stdout.lines() {
                let mut parts = line.splitn(2, ':');
                let fam_part = parts.next().unwrap_or("").trim();
                let spacing_part = parts.next().unwrap_or("");
                let is_mono = spacing_part.contains("spacing=100")
                    || spacing_part.contains("spacing=110")
                    || fam_part.to_ascii_lowercase().contains("mono")
                    || fam_part.to_ascii_lowercase().contains("code");
                for raw in fam_part.split(',') {
                    let name = raw.trim();
                    if name.is_empty() || name.starts_with('.') {
                        continue;
                    }
                    if is_mono {
                        mono.insert(name.to_string());
                    }
                    if seen.insert(name.to_string()) {
                        all.push(name.to_string());
                    }
                }
            }
        }
    }
    all.sort_by_key(|s| s.to_ascii_lowercase());
    (all, mono)
}

pub fn list_fonts() -> FontLists {
    let (families, mono_set) = installed_font_families();
    let fam_set: HashSet<&str> = families.iter().map(|s| s.as_str()).collect();

    let mut editor = vec![FontEntry {
        label: "System Monospace (Default)".to_string(),
        value: String::new(),
    }];
    let mut seen_e = HashSet::new();
    for &name in PREFERRED_MONO {
        if fam_set.contains(name) && seen_e.insert(name.to_string()) {
            editor.push(FontEntry {
                label: name.to_string(),
                value: name.to_string(),
            });
        }
    }
    for name in &families {
        if mono_set.contains(name) && seen_e.insert(name.clone()) {
            editor.push(FontEntry {
                label: name.clone(),
                value: name.clone(),
            });
        }
    }
    for name in &families {
        if seen_e.insert(name.clone()) {
            editor.push(FontEntry {
                label: name.clone(),
                value: name.clone(),
            });
        }
    }

    let mut preview = vec![FontEntry {
        label: "System Default".to_string(),
        value: String::new(),
    }];
    let mut seen_p = HashSet::new();
    for &name in PREFERRED_PREVIEW {
        if fam_set.contains(name) && seen_p.insert(name.to_string()) {
            preview.push(FontEntry {
                label: name.to_string(),
                value: name.to_string(),
            });
        }
    }
    for name in &families {
        if seen_p.insert(name.clone()) {
            preview.push(FontEntry {
                label: name.clone(),
                value: name.clone(),
            });
        }
    }

    FontLists { editor, preview }
}

/// Locate the shared `markview-files` directory relative to the running executable.
pub fn resolve_support_dir() -> PathBuf {
    if let Ok(exe) = std::env::current_exe() {
        let canonical = crate::state::canonicalize(&exe).unwrap_or(exe);
        let mut dir = canonical.parent();
        for _ in 0..4 {
            if let Some(d) = dir {
                let candidate = d.join("markview-files");
                if candidate.is_dir() {
                    return candidate;
                }
                dir = d.parent();
            }
        }
    }
    // Cargo sets this at runtime for cargo run with a custom target directory.
    // Never compile the developer's checkout path into a distributed executable.
    std::env::var_os("CARGO_MANIFEST_DIR")
        .map(|dir| PathBuf::from(dir).join("markview-files"))
        .filter(|dir| dir.is_dir())
        .unwrap_or_else(|| PathBuf::from("markview-files"))
}
