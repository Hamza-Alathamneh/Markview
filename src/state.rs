//! Shared document state, BOM/CRLF-preserving file I/O, and atomic saves.
use crate::complete::{HTML_EXTENSIONS, IMAGE_EXTENSIONS, MARKDOWN_EXTENSIONS};
use crate::settings::{load_preferences, save_preferences, AppPreferences};
use crate::spell::SpellChecker;
use serde::Serialize;
use std::fs;
use std::io::{Read, Write};
#[cfg(windows)]
pub use dunce::canonicalize;
#[cfg(unix)]
pub use std::fs::canonicalize;
#[cfg(unix)]
use std::os::unix::fs::{OpenOptionsExt, PermissionsExt};

pub const MAX_DOCUMENT: usize = 5 * 1024 * 1024;
const HISTORY_BYTES: usize = 64 * 1024 * 1024;

pub fn read_bounded(path: &Path, limit: usize) -> Result<Vec<u8>, String> {
    let meta = fs::metadata(path).map_err(|e| e.to_string())?;
    if !meta.is_file() { return Err("Only regular files can be opened.".into()); }
    let too_large = || format!("File exceeds the {} MiB limit.", limit / 1048576);
    if meta.len() > limit as u64 { return Err(too_large()); }
    let mut data = Vec::new();
    fs::File::open(path).map_err(|e| e.to_string())?.take(limit as u64 + 1)
        .read_to_end(&mut data).map_err(|e| e.to_string())?;
    if data.len() > limit { return Err(too_large()); }
    Ok(data)
}

pub fn atomic_write(path: &Path, bytes: &[u8], private: bool) -> std::io::Result<()> {
    let parent = path.parent().ok_or(std::io::ErrorKind::InvalidInput)?;
    let existing = match fs::symlink_metadata(path) {
        Ok(meta) if !meta.is_file() => return Err(std::io::ErrorKind::InvalidInput.into()),
        Ok(meta) => Some(meta),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => None,
        Err(e) => return Err(e),
    };
    let temp = parent.join(format!(".markview-{}.tmp", generate_token()?));
    let mut options = fs::OpenOptions::new();
    options.write(true).create_new(true);
    #[cfg(unix)]
    options.mode(0o600);
    #[cfg(windows)]
    let _ = (existing, private); // New files inherit the containing directory's ACL.
    let mut file = options.open(&temp)?;
    let result = (|| {
        file.write_all(bytes)?;
        #[cfg(unix)]
        if let Some(meta) = existing.filter(|_| !private) {
            file.set_permissions(fs::Permissions::from_mode(meta.permissions().mode() & 0o777))?;
        }
        file.sync_all()?;
        drop(file);
        fs::rename(&temp, path)
    })();
    if result.is_err() { let _ = fs::remove_file(temp); }
    result
}

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

const UTF8_BOM: &[u8] = &[0xEF, 0xBB, 0xBF];

#[derive(Debug, Clone, Serialize)]
pub struct DocumentSnapshot {
    pub structure: crate::structure::Structure,
    pub bom: bool,
    pub crlf: bool,
    pub document_id: u64,
    pub revision: u64,
    pub path: Option<String>,
    pub name: String,
    pub is_html: bool,
    pub content: String,
    pub saved_content: String,
    pub modified: bool,
    pub enhanced: bool,
    pub prefs: AppPreferences,
    pub read_only: bool,
    pub can_go_back: bool,
    pub can_go_forward: bool,
    pub scroll_y: i64,
}

/// Documents in link history retain unsaved text and their original save format.
#[derive(Clone)]
pub struct HistoryEntry {
    pub path: Option<PathBuf>,
    pub original_bytes: Vec<u8>,
    pub newline: String,
    pub bom: bool,
    pub content: String,
    pub saved_content: String,
    pub modified: bool,
    pub read_only: bool,
    pub scroll_y: i64,
}

pub struct AppState {
    pub read_only: bool,
    pub back: Vec<HistoryEntry>,
    pub forward: Vec<HistoryEntry>,
    pub scroll_y: i64,
    pub api_gate: std::sync::Arc<std::sync::Mutex<()>>,
    pub document_id: u64,
    pub revision: u64,
    pub saved_content: String,
    pub highlights: crate::syntax::HighlightCache,
    pub words: crate::complete::WordIndex,
    pub support_dir: PathBuf,
    pub enhanced: bool,
    pub path: Option<PathBuf>,
    pub original_bytes: Vec<u8>,
    pub newline: String,
    pub bom: bool,
    pub content: String,
    pub modified: bool,
    pub prefs: AppPreferences,
    pub spell: SpellChecker,
    pub preview_html: String,
    pub preview_is_html: bool,
    pub preview_cache_key: Option<u64>,
    pub preview_last_url: String,
    pub preview_last_status: String,
    pub preview_last_styled: bool,
    pub preview_gen: AtomicU64,
    pub token: String,
    pub preview_port: u16,
    pub grant: String,
    pub preview_policy: String,
    pub interactive: bool,
}

impl AppState {
    pub fn new(support_dir: PathBuf, enhanced: bool, token: String) -> Self {
        let prefs = load_preferences();
        let spell_enabled = prefs.spelling_mode != "off";
        let spell = SpellChecker::load(
            &support_dir,
            &prefs.custom_words,
            spell_enabled,
            prefs.auto_correct && spell_enabled,
        );
        Self {
            read_only: false,
            back: Vec::new(),
            forward: Vec::new(),
            scroll_y: 0,
            api_gate: std::sync::Arc::new(std::sync::Mutex::new(())),
            document_id: 1,
            revision: 0,
            saved_content: String::new(),
            highlights: crate::syntax::HighlightCache::default(),
            words: crate::complete::WordIndex::default(),
            support_dir,
            enhanced,
            path: None,
            original_bytes: Vec::new(),
            newline: "\n".to_string(),
            bom: false,
            content: String::new(),
            modified: false,
            prefs,
            spell,
            preview_html: String::new(),
            preview_is_html: false,
            preview_cache_key: None,
            preview_last_url: String::new(),
            preview_last_status: String::new(),
            preview_last_styled: false,
            preview_gen: AtomicU64::new(0),
            token,
            preview_port: 0,
            grant: String::new(),
            preview_policy: String::new(),
            interactive: false,
        }
    }

    pub fn is_html_document(&self) -> bool {
        self.path
            .as_deref()
            .and_then(|p| p.extension())
            .and_then(|e| e.to_str())
            .map(|e| HTML_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
    }

    pub fn is_linkable_path(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| {
                let low = e.to_ascii_lowercase();
                MARKDOWN_EXTENSIONS.contains(&low.as_str()) || HTML_EXTENSIONS.contains(&low.as_str())
            })
            .unwrap_or(false)
    }

    pub fn is_image_path(path: &Path) -> bool {
        path.extension()
            .and_then(|e| e.to_str())
            .map(|e| IMAGE_EXTENSIONS.contains(&e.to_ascii_lowercase().as_str()))
            .unwrap_or(false)
    }

    pub fn doc_dir(&self) -> PathBuf {
        if let Some(p) = &self.path {
            if let Some(parent) = p.parent() {
                return parent.to_path_buf();
            }
        }
        std::env::current_dir().unwrap_or_else(|_| PathBuf::from("."))
    }

    pub fn dialog_dir(&self) -> PathBuf {
        if let Some(p) = &self.path {
            if let Some(parent) = p.parent() {
                if parent.is_dir() {
                    return parent.to_path_buf();
                }
            }
        }
        if !self.prefs.last_dir.is_empty() {
            let p = PathBuf::from(&self.prefs.last_dir);
            if p.is_dir() {
                return p;
            }
        }
        std::env::home_dir().unwrap_or_else(|| PathBuf::from("."))
    }

    pub fn display_name(&self) -> String {
        self.path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(String::from)
            .unwrap_or_else(|| "Untitled.md".to_string())
    }

    pub fn window_title(&self) -> String {
        let dot = if self.modified { "● " } else { "" };
        format!("{dot}{} — Markview", self.display_name())
    }

    pub fn snapshot(&self) -> DocumentSnapshot {
        DocumentSnapshot {
            structure: crate::structure::analyze(&self.content, self.is_html_document()),
            bom: self.bom,
            crlf: self.newline == "\r\n",
            document_id: self.document_id,
            revision: self.revision,
            path: self.path.as_ref().map(|p| p.display().to_string()),
            name: self.display_name(),
            is_html: self.is_html_document(),
            content: self.content.clone(),
            saved_content: self.saved_content.clone(),
            modified: self.modified,
            enhanced: self.enhanced,
            prefs: self.prefs.clone(),
            read_only: self.read_only,
            can_go_back: !self.back.is_empty(),
            can_go_forward: !self.forward.is_empty(),
            scroll_y: self.scroll_y,
        }
    }

    pub fn history_entry(&self) -> HistoryEntry {
        HistoryEntry {
            path: self.path.clone(), original_bytes: self.original_bytes.clone(),
            newline: self.newline.clone(), bom: self.bom, content: self.content.clone(),
            saved_content: self.saved_content.clone(), modified: self.modified,
            read_only: self.read_only, scroll_y: self.scroll_y,
        }
    }

    pub fn restore_entry(&mut self, entry: HistoryEntry) {
        self.path = entry.path;
        self.original_bytes = entry.original_bytes;
        self.newline = entry.newline;
        self.bom = entry.bom;
        self.content = entry.content;
        self.saved_content = entry.saved_content;
        self.modified = entry.modified;
        self.read_only = entry.read_only;
        self.scroll_y = entry.scroll_y;
        self.document_id += 1;
        self.revision = 0;
        self.highlights.clear();
        self.words.update(&self.content);
        self.invalidate_preview_cache();
    }

    pub fn follow_link(&mut self, path: &Path) -> Result<(), String> {
        let entry = self.history_entry();
        // load_file resets navigation only on success.
        let mut back = std::mem::take(&mut self.back);
        let forward = std::mem::take(&mut self.forward);
        if let Err(error) = self.load_file(path) {
            self.back = back;
            self.forward = forward;
            return Err(error);
        }
        back.push(entry);
        // Keep the editable origin even when browsing a long chain of links.
        while back.len() > 1 && (back.len() > 100 || back.iter().map(|e|
            e.original_bytes.len() + e.content.len() + e.saved_content.len()
        ).sum::<usize>() > HISTORY_BYTES) { back.remove(1); }
        self.back = back;
        self.read_only = true;
        Ok(())
    }

    pub fn navigate_history(&mut self, forward: bool) -> bool {
        let destination = if forward { self.forward.pop() } else { self.back.pop() };
        let Some(destination) = destination else { return false };
        let current = self.history_entry();
        if forward { self.back.push(current); } else { self.forward.push(current); }
        self.restore_entry(destination);
        true
    }

    pub fn invalidate_preview_cache(&mut self) {
        self.preview_cache_key = None;
        self.preview_last_url.clear();
        self.preview_html.clear();
        self.grant.clear();
        self.interactive = false;
    }

    pub fn update_content(&mut self, text: String) {
        if self.read_only { return; }
        if text != self.content {
            self.words.update(&text);
            self.modified = text != self.saved_content;
            self.content = text;
        }
    }

    pub fn new_document(&mut self) {
        self.read_only = false;
        self.back.clear();
        self.forward.clear();
        self.scroll_y = 0;
        self.document_id += 1;
        self.revision = 0;
        self.saved_content.clear();
        self.highlights.clear();
        self.words.update("");
        self.path = None;
        self.original_bytes.clear();
        self.newline = "\n".to_string();
        self.bom = false;
        self.content.clear();
        self.modified = false;
        self.invalidate_preview_cache();
    }

    pub fn load_file(&mut self, path: &Path) -> Result<(), String> {
        let expanded = expand_tilde(path);
        let canonical = canonicalize(&expanded).unwrap_or(expanded);
        let data = read_bounded(&canonical, MAX_DOCUMENT)?;
        let has_bom = data.starts_with(UTF8_BOM);
        let body = if has_bom { &data[3..] } else { &data[..] };
        let decoded = std::str::from_utf8(body)
            .map_err(|e| format!("Could not read this UTF-8 file: {e}"))?;
        let newline = if body.windows(2).any(|w| w == b"\r\n") {
            "\r\n"
        } else if body.contains(&b'\r') {
            "\r"
        } else {
            "\n"
        };
        let normalized = decoded.replace("\r\n", "\n").replace('\r', "\n");

        if let Some(parent) = canonical.parent() {
            if parent.is_dir() {
                self.prefs.last_dir = parent.display().to_string();
                save_preferences(&self.prefs);
            }
        }
        self.read_only = false;
        self.back.clear();
        self.forward.clear();
        self.scroll_y = 0;
        self.path = Some(canonical);
        self.original_bytes = data;
        self.bom = has_bom;
        self.newline = newline.to_string();
        self.document_id += 1;
        self.revision = 0;
        self.highlights.clear();
        self.words.update(&normalized);
        self.saved_content = normalized.clone();
        self.content = normalized;
        self.modified = false;
        self.invalidate_preview_cache();
        Ok(())
    }

    pub fn has_external_change(&self, target: &Path) -> Result<bool, String> {
        let Some(current) = self.path.as_deref() else { return Ok(false) };
        if current != target {
            // Save As can return a different spelling (e.g. a Windows short path)
            // for the open file. Resolve the parent alone if the file was deleted.
            let resolved = match canonicalize(target) {
                Ok(path) => path,
                Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
                    let (Some(parent), Some(name)) = (target.parent(), target.file_name()) else {
                        return Ok(false);
                    };
                    let Ok(dir) = canonicalize(parent) else { return Ok(false) };
                    dir.join(name)
                }
                Err(e) => return Err(format!("Cannot check file: {e}")),
            };
            if current != resolved { return Ok(false); }
        }
        if fs::metadata(target).is_ok_and(|m| !m.is_file() || m.len() != self.original_bytes.len() as u64) {
            return Ok(true);
        }
        match fs::read(target) {
            Ok(disk_bytes) => Ok(disk_bytes != self.original_bytes),
            Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(true),
            Err(e) => Err(format!("Cannot check file: {e}")),
        }
    }

    pub fn encode_for_save(&self) -> Vec<u8> {
        if !self.modified {
            return self.original_bytes.clone();
        }
        let converted = if self.newline == "\n" {
            self.content.clone()
        } else {
            self.content.replace('\n', &self.newline)
        };
        let mut out = Vec::with_capacity(converted.len() + 3);
        if self.bom {
            out.extend_from_slice(UTF8_BOM);
        }
        out.extend_from_slice(converted.as_bytes());
        out
    }

    /// Atomic save: writes to a temporary sibling file in the same directory then renames.
    pub fn save_to_path(&mut self, target: &Path) -> Result<(), String> {
        if self.read_only { return Err("Linked documents are read-only. Use Open to edit this file.".into()); }
        let expanded = expand_tilde(target);
        let parent = expanded
            .parent()
            .ok_or_else(|| "Invalid save path".to_string())?;
        if !parent.is_dir() {
            return Err(format!("Directory does not exist: {}", parent.display()));
        }
        let data = self.encode_for_save();
        if data.len() > MAX_DOCUMENT { return Err("Document exceeds 5 MiB.".into()); }
        atomic_write(&expanded, &data, false).map_err(|e| format!("Cannot save file: {e}"))?;
        let canonical = canonicalize(&expanded).unwrap_or(expanded);
        self.path = Some(canonical.clone());
        self.original_bytes = data;
        self.saved_content = self.content.clone();
        self.modified = false;
        self.invalidate_preview_cache();
        if let Some(dir) = canonical.parent() {
            if dir.is_dir() {
                self.prefs.last_dir = dir.display().to_string();
                save_preferences(&self.prefs);
            }
        }
        Ok(())
    }

    pub fn apply_preferences(&mut self, mut prefs: AppPreferences) {
        prefs.sanitize();
        let mut custom: Vec<String> = self.spell.custom_words.iter().cloned().collect();
        custom.sort();
        prefs.custom_words = custom;
        prefs.last_dir = self.prefs.last_dir.clone();
        self.highlights.clear();
        self.spell.enabled = prefs.spelling_mode != "off";
        self.spell.auto_correct_enabled = prefs.auto_correct && self.spell.enabled;
        self.prefs = prefs;
        self.invalidate_preview_cache();
        save_preferences(&self.prefs);
    }

    pub fn add_dictionary_word(&mut self, word: &str) {
        self.spell.add_word(word);
        let mut custom: Vec<String> = self.spell.custom_words.iter().cloned().collect();
        custom.sort();
        self.prefs.custom_words = custom;
        save_preferences(&self.prefs);
    }

    pub fn next_preview_gen(&self) -> u64 {
        self.preview_gen.fetch_add(1, Ordering::SeqCst) + 1
    }

    pub fn format_image_insertion(&self, image_path: &Path) -> String {
        let target = canonicalize(image_path).unwrap_or_else(|_| image_path.to_path_buf());
        let base = canonicalize(self.doc_dir()).unwrap_or_else(|_| self.doc_dir());
        let rel = target
            .strip_prefix(&base)
            .map(|p| p.to_string_lossy().replace('\\', "/"))
            .unwrap_or_else(|_| target.to_string_lossy().replace('\\', "/"));
        let stem = target
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or("image");
        if self.is_html_document() {
            format!(
                r#"<img src="{}" alt="{}">"#,
                crate::syntax::escape_html(&rel),
                crate::syntax::escape_html(stem)
            )
        } else if rel.contains(' ') {
            format!("![{stem}](<{rel}>)")
        } else {
            format!("![{stem}]({rel})")
        }
    }
}

pub fn expand_tilde(path: &Path) -> PathBuf {
    if let Some(s) = path.to_str() {
        if let Some(rest) = s.strip_prefix("~/") {
            if let Some(home) = std::env::home_dir() {
                return home.join(rest);
            }
        }
    }
    path.to_path_buf()
}

pub fn generate_token() -> std::io::Result<String> {
    let mut bytes = [0u8; 16];
    getrandom::getrandom(&mut bytes).map_err(std::io::Error::other)?;
    Ok(bytes.iter().map(|b| format!("{b:02x}")).collect())
}
