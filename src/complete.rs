//! Context-aware JetBrains-style Markdown and HTML auto-completion for Markview.
use crate::settings::AppPreferences;
use crate::spell::SpellChecker;
use crate::syntax::{is_fence_close, lang_specs, parse_fence_open, resolve_lang_id};
use regex::Regex;
use serde::Serialize;
use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::OnceLock;

pub const IMAGE_EXTENSIONS: &[&str] = &[
    "png", "jpg", "jpeg", "gif", "svg", "webp", "bmp", "ico", "avif",
];
pub const HTML_EXTENSIONS: &[&str] = &["html", "htm"];
pub const MARKDOWN_EXTENSIONS: &[&str] = &["md", "markdown", "mdown", "mkd"];

const POPULAR_FENCE_LANGS: &[&str] = &[
    "python", "c", "cpp", "javascript", "typescript", "bash", "rust", "go", "java",
    "csharp", "html", "css", "json", "sql", "yaml", "toml", "mermaid", "dockerfile",
];

const EXTRA_FENCE_ALIASES: &[(&str, &str)] = &[
    ("sh", "Shell script"),
    ("zsh", "Zsh shell script"),
    ("c++", "C++ source"),
    ("c#", "C# source"),
    ("f#", "F# source"),
    ("jsx", "React JSX"),
    ("tsx", "React TSX"),
    ("xml", "XML markup"),
    ("svg", "SVG vector XML"),
    ("vue", "Vue SFC"),
    ("svelte", "Svelte component"),
    ("scss", "SCSS stylesheet"),
    ("ini", "INI config"),
    ("env", ".env configuration"),
    ("terraform", "Terraform / HCL"),
    ("asm", "Assembly (x86/ARM/RISC-V)"),
    ("nasm", "NASM x86 assembly"),
    ("arm64", "ARM64 assembly"),
    ("docker", "Dockerfile"),
    ("make", "Makefile"),
    ("tex", "LaTeX / TeX"),
    ("proto", "Protocol Buffers"),
    ("vim", "Vim script"),
    ("bat", "Windows Batch"),
    ("ps1", "PowerShell script"),
    ("objective-c", "Objective-C source"),
    ("graphviz", "Graphviz DOT diagram"),
    ("postgres", "PostgreSQL SQL"),
    ("mysql", "MySQL SQL"),
    ("sqlite", "SQLite SQL"),
    ("hlsl", "HLSL shader"),
    ("wgsl", "WGSL WebGPU shader"),
    ("systemverilog", "SystemVerilog HDL"),
    ("scheme", "Scheme / Lisp"),
    ("racket", "Racket / Lisp"),
    ("delphi", "Delphi / Pascal"),
    ("arduino", "Arduino C++"),
    ("bazel", "Bazel / Starlark"),
    ("gradle", "Gradle / Groovy"),
];

const MERMAID_ITEMS: &[(&str, &str, &str, Option<usize>)] = &[
    ("flowchart LR", "flowchart LR\n    A[Start] --> B[End]", "Left-to-right flowchart", None),
    ("flowchart TD", "flowchart TD\n    A[Start] --> B[End]", "Top-down flowchart", None),
    ("sequenceDiagram", "sequenceDiagram\n    Alice->>Bob: Hello", "Sequence diagram", None),
    ("classDiagram", "classDiagram\n    ClassA <|-- ClassB", "Class diagram", None),
    ("stateDiagram-v2", "stateDiagram-v2\n    [*] --> Active", "State diagram", None),
    ("erDiagram", "erDiagram\n    USER ||--o{ ORDER : places", "Entity-relationship diagram", None),
    ("pie", "pie title Distribution\n    \"A\" : 60\n    \"B\" : 40", "Pie chart", None),
    ("subgraph", "subgraph Title\n    \nend", "Mermaid subgraph", Some(9)),
    ("participant", "participant ", "Sequence participant", None),
    ("end", "end", "Close block", None),
];

const DOT_ITEMS: &[(&str, &str, &str, Option<usize>)] = &[
    ("digraph", "digraph G {\n    rankdir=LR;\n    A -> B;\n}", "Directed graph", Some(8)),
    ("graph", "graph G {\n    A -- B;\n}", "Undirected graph", Some(6)),
    ("rankdir=LR;", "rankdir=LR;", "Left-to-right layout", None),
    ("rankdir=TB;", "rankdir=TB;", "Top-to-bottom layout", None),
    ("node [shape=box];", "node [shape=box];", "Default node style", None),
];

const CALLOUT_ITEMS: &[(&str, &str)] = &[
    ("NOTE", "Informational callout"),
    ("TIP", "Helpful tip callout"),
    ("IMPORTANT", "Key information callout"),
    ("WARNING", "Warning callout"),
    ("CAUTION", "Caution callout"),
    ("INFO", "Info callout"),
    ("TODO", "Todo callout"),
    ("SUCCESS", "Success callout"),
    ("QUESTION", "Question callout"),
    ("BUG", "Bug callout"),
    ("EXAMPLE", "Example callout"),
    ("QUOTE", "Quote callout"),
];

const LATEX_ITEMS: &[(&str, &str, &str, Option<usize>)] = &[
    (r"\frac{}{}", r"\frac{}{}", "Fraction", Some(6)),
    (r"\sqrt{}", r"\sqrt{}", "Square root", Some(6)),
    (r"\sum_{i=1}^{n}", r"\sum_{i=1}^{n} ", "Summation", None),
    (r"\int_{a}^{b}", r"\int_{a}^{b} ", "Integral", None),
    (r"\lim_{x \to \infty}", r"\lim_{x \to \infty} ", "Limit", None),
    (r"\text{}", r"\text{}", "Text in math", Some(6)),
    (r"\mathbf{}", r"\mathbf{}", "Bold math", Some(8)),
    (r"\alpha", r"\alpha", "Greek alpha", None),
    (r"\beta", r"\beta", "Greek beta", None),
    (r"\gamma", r"\gamma", "Greek gamma", None),
    (r"\theta", r"\theta", "Greek theta", None),
    (r"\lambda", r"\lambda", "Greek lambda", None),
    (r"\pi", r"\pi", "Greek pi", None),
    (r"\infty", r"\infty", "Infinity", None),
    (r"\rightarrow", r"\rightarrow", "Right arrow", None),
    (r"\Rightarrow", r"\Rightarrow", "Implies arrow", None),
];

const SLASH_SNIPPETS: &[(&str, &str, &str, Option<usize>)] = &[
    ("/h1", "# ", "Heading 1", Some(2)),
    ("/h2", "## ", "Heading 2", Some(3)),
    ("/h3", "### ", "Heading 3", Some(4)),
    ("/h4", "#### ", "Heading 4", Some(5)),
    ("/code", "```\n\n```", "Fenced code block", Some(3)),
    ("/mermaid", "```mermaid\nflowchart LR\n    A[Start] --> B[End]\n```", "Mermaid flowchart", Some(28)),
    ("/dot", "```dot\ndigraph G {\n    rankdir=LR;\n    A -> B;\n}\n```", "Graphviz diagram", Some(38)),
    ("/math", "$$\n\n$$", "Display math block", Some(3)),
    ("/table", "| Column 1 | Column 2 |\n| --- | --- |\n|  |  |", "Markdown table", Some(2)),
    ("/task", "- [ ] ", "Task list item", Some(6)),
    ("/image", "![]()", "Insert image", Some(2)),
    ("/link", "[]()", "Insert link", Some(1)),
    ("/note", "> [!NOTE]\n> ", "Note callout", Some(12)),
    ("/tip", "> [!TIP]\n> ", "Tip callout", Some(11)),
    ("/warning", "> [!WARNING]\n> ", "Warning callout", Some(15)),
    ("/toc", "[TOC]", "Table of contents", None),
    ("/import", "@import \"\"", "Import local file", Some(9)),
    ("/footnote", "[^1]", "Footnote reference", Some(3)),
    ("/quote", "> ", "Blockquote", Some(2)),
    ("/hr", "---", "Horizontal rule", None),
    ("/bold", "****", "Bold text", Some(2)),
    ("/highlight", "====", "Highlighted text", Some(2)),
];

const HTML_TAGS: &[(&str, &str, &str, Option<usize>)] = &[
    ("div", "<div></div>", "Container block", Some(5)),
    ("span", "<span></span>", "Inline container", Some(6)),
    ("p", "<p></p>", "Paragraph", Some(3)),
    ("a", "<a href=\"\"></a>", "Hyperlink", Some(9)),
    ("img", "<img src=\"\" alt=\"\">", "Image", Some(10)),
    ("button", "<button type=\"button\"></button>", "Interactive button", Some(22)),
    ("input", "<input type=\"text\">", "Form input", Some(13)),
    ("form", "<form>\n    \n</form>", "Form", Some(11)),
    ("label", "<label></label>", "Form label", Some(7)),
    ("select", "<select>\n    <option></option>\n</select>", "Dropdown select", Some(21)),
    ("textarea", "<textarea></textarea>", "Multi-line input", Some(10)),
    ("section", "<section>\n    \n</section>", "Section", Some(14)),
    ("header", "<header></header>", "Header", Some(8)),
    ("main", "<main></main>", "Main content", Some(6)),
    ("footer", "<footer></footer>", "Footer", Some(8)),
    ("nav", "<nav></nav>", "Navigation", Some(5)),
    ("h1", "<h1></h1>", "Heading 1", Some(4)),
    ("h2", "<h2></h2>", "Heading 2", Some(4)),
    ("h3", "<h3></h3>", "Heading 3", Some(4)),
    ("ul", "<ul>\n    <li></li>\n</ul>", "Unordered list", Some(13)),
    ("ol", "<ol>\n    <li></li>\n</ol>", "Ordered list", Some(13)),
    ("li", "<li></li>", "List item", Some(4)),
    ("table", "<table>\n    <tr><th></th></tr>\n</table>", "Table", Some(20)),
    ("details", "<details>\n    <summary></summary>\n    \n</details>", "Collapsible section", Some(23)),
    ("summary", "<summary></summary>", "Details heading", Some(9)),
    ("style", "<style>\n    \n</style>", "Embedded CSS", Some(12)),
    ("script", "<script>\n    \n</script>", "Embedded JavaScript", Some(13)),
    ("link", "<link rel=\"stylesheet\" href=\"\">", "External stylesheet", Some(29)),
    ("canvas", "<canvas></canvas>", "Drawing canvas", Some(8)),
    ("svg", "<svg></svg>", "Vector graphic", Some(5)),
];

fn code_symbols_for_lang(lang: &str) -> Vec<(&'static str, &'static str)> {
    let trimmed = lang.trim();
    if trimmed.is_empty() {
        return vec![];
    }
    let specs = lang_specs();
    let id = resolve_lang_id(trimmed);
    if id == 0 || id >= specs.len() - 1 {
        return vec![];
    }
    let spec = &specs[id];
    let mut out = Vec::with_capacity(spec.keywords.len() + spec.types.len() + spec.builtins.len());
    for &k in &spec.keywords {
        out.push((k, "keyword"));
    }
    for &t in &spec.types {
        out.push((t, "type"));
    }
    for &b in &spec.builtins {
        out.push((b, "builtin"));
    }
    out
}

#[derive(Debug, Clone, Serialize)]
pub struct CompletionItem {
    pub label: String,
    pub insert_text: String,
    pub kind: String,
    pub detail: String,
    pub cursor_offset: Option<usize>,
    pub score: f64,
    pub action: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
pub struct CompletionResponse {
    pub start: usize, // UTF-16 code units for JS textarea selectionStart
    pub end: usize,   // UTF-16 code units for JS textarea selectionEnd
    pub items: Vec<CompletionItem>,
}

/// Convert a JS UTF-16 code-unit index into a Rust UTF-8 byte index safely.
pub fn utf16_to_byte(text: &str, utf16_idx: usize) -> usize {
    let mut u16_pos = 0usize;
    for (byte_idx, ch) in text.char_indices() {
        if u16_pos >= utf16_idx {
            return byte_idx;
        }
        u16_pos += ch.len_utf16();
    }
    text.len()
}

/// Convert a Rust UTF-8 byte index into a JS UTF-16 code-unit index.
pub fn byte_to_utf16(text: &str, byte_idx: usize) -> usize {
    text[..byte_idx.min(text.len())]
        .chars()
        .map(char::len_utf16)
        .sum()
}

pub fn fuzzy_score(query: &str, candidate: &str) -> Option<f64> {
    if query.is_empty() {
        return Some(10.0);
    }
    let q_low = query.to_lowercase();
    let c_low = candidate.to_lowercase();
    if candidate.starts_with(query) {
        let diff = candidate.len().saturating_sub(query.len()).min(30) as f64;
        return Some(120.0 - diff * 0.4);
    }
    if c_low.starts_with(&q_low) {
        let diff = candidate.len().saturating_sub(query.len()).min(30) as f64;
        return Some(105.0 - diff * 0.4);
    }
    let c_chars: Vec<char> = candidate.chars().collect();
    let mut boundaries = vec![0usize];
    for i in 1..c_chars.len() {
        let prev = c_chars[i - 1];
        let curr = c_chars[i];
        if matches!(prev, '_' | '-' | '/' | '.' | ' ') || (curr.is_uppercase() && prev.is_lowercase()) {
            boundaries.push(i);
        }
    }
    let initials: String = boundaries
        .iter()
        .filter_map(|&idx| c_chars.get(idx))
        .flat_map(|c| c.to_lowercase())
        .collect();
    if initials.starts_with(&q_low) {
        return Some(85.0 - (c_chars.len().min(40) as f64) * 0.2);
    }
    if let Some(pos) = c_low.find(&q_low) {
        let bonus = if boundaries.contains(&pos) { 12.0 } else { 0.0 };
        return Some(62.0 + bonus - (pos as f64) * 0.5 - (c_chars.len().min(40) as f64) * 0.15);
    }
    let q_chars: Vec<char> = q_low.chars().collect();
    let c_low_chars: Vec<char> = c_low.chars().collect();
    let bset: HashSet<usize> = boundaries.into_iter().collect();
    let mut qi = 0;
    let mut matched_b = 0usize;
    let mut span_start = None;
    let mut last_idx = 0usize;
    for (ci, &ch) in c_low_chars.iter().enumerate() {
        if ch == q_chars[qi] {
            if span_start.is_none() {
                span_start = Some(ci);
            }
            if bset.contains(&ci) {
                matched_b += 1;
            }
            last_idx = ci;
            qi += 1;
            if qi == q_chars.len() {
                break;
            }
        }
    }
    if qi < q_chars.len() {
        return None;
    }
    let ss = span_start.unwrap_or(0);
    let spread = (last_idx + 1 - ss).saturating_sub(q_chars.len());
    Some(35.0 + (matched_b as f64) * 4.0 - (spread as f64) * 0.8 - (ss as f64) * 0.3)
}

fn fence_context(text: &str, cursor_pos: usize) -> (bool, String, usize) {
    let mut in_fence = false;
    let mut fence_char = '\0';
    let mut fence_len = 0usize;
    let mut fence_lang = String::new();
    let mut body_start = 0usize;
    let mut offset = 0usize;

    let before = &text[..cursor_pos.min(text.len())];
    let lines: Vec<&str> = before.split_inclusive('\n').collect();
    for (idx, line) in lines.iter().enumerate() {
        if idx == lines.len() - 1 && !line.ends_with('\n') {
            break;
        }
        let raw = line.trim_end_matches(&['\r', '\n'][..]);
        if !in_fence {
            if let Some(opened) = parse_fence_open(raw) {
                in_fence = true;
                fence_char = opened.fence_char;
                fence_len = opened.fence_len;
                fence_lang = opened.raw_lang.to_ascii_lowercase();
                body_start = offset + line.len();
            }
        } else if is_fence_close(raw, fence_char, fence_len) {
            in_fence = false;
            fence_lang.clear();
        }
        offset += line.len();
    }
    (in_fence, fence_lang, body_start)
}

fn inside_math(text: &str, cursor_pos: usize) -> bool {
    let before = &text[..cursor_pos.min(text.len())];
    let display_count = before.matches("$$").count();
    if display_count % 2 == 1 {
        return true;
    }
    let line_start = before.rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_clean = before[line_start..].replace("$$", "");
    line_clean.matches('$').count() % 2 == 1
}

fn slugify_heading(title: &str) -> String {
    let mut out = String::new();
    for ch in title.trim().to_lowercase().chars() {
        if ch.is_alphanumeric() || ch == '_' || ch == '-' {
            out.push(ch);
        } else if ch.is_whitespace() && !out.ends_with('-') {
            out.push('-');
        }
    }
    out.trim_matches('-').to_string()
}

fn path_completions(
    typed: &str,
    base_dir: Option<&Path>,
    images_only: bool,
    include_anchors: bool,
    text: &str,
    strip_angle_brackets: bool,
) -> Vec<CompletionItem> {
    static HEADING_RE: OnceLock<Regex> = OnceLock::new();
    let heading_re = HEADING_RE.get_or_init(|| Regex::new(r"(?m)^(#{1,6})\s+(.+?)\s*#*$").unwrap());

    let mut items = Vec::new();
    let clean = typed.trim_start_matches('<');

    if include_anchors && (clean.starts_with('#') || clean.is_empty()) {
        let query = clean.strip_prefix('#').unwrap_or("");
        let mut seen = HashSet::new();
        for caps in heading_re.captures_iter(text) {
            let level = caps.get(1).unwrap().as_str().len();
            let title = caps.get(2).unwrap().as_str().trim();
            let slug = slugify_heading(title);
            if slug.is_empty() || !seen.insert(slug.clone()) {
                continue;
            }
            if let Some(score) = fuzzy_score(query, &slug) {
                let boost = if clean.starts_with('#') { 20.0 } else { 0.0 };
                items.push(CompletionItem {
                    label: format!("#{slug}"),
                    insert_text: format!("#{slug}"),
                    kind: "HEAD".to_string(),
                    detail: format!("H{level}: {title}"),
                    cursor_offset: None,
                    score: score + boost,
                    action: None,
                });
            }
        }
        if clean.starts_with('#') {
            items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
            items.truncate(14);
            return items;
        }
    }

    let (rel_dir, name_query) = if let Some(sep) = clean.rfind(['/', '\\']) {
        (&clean[..=sep], &clean[sep + 1..])
    } else {
        ("", clean)
    };

    let scan_dir: Option<PathBuf> = if !rel_dir.is_empty() {
        let expanded = if let Some(rest) = rel_dir.strip_prefix("~/") {
            let home = std::env::home_dir().unwrap_or_default();
            home.join(rest)
        } else {
            PathBuf::from(rel_dir)
        };
        if expanded.is_absolute() {
            Some(expanded)
        } else {
            base_dir.map(|b| b.join(rel_dir))
        }
    } else {
        base_dir.map(Path::to_path_buf)
    };

    if let Some(dir) = scan_dir.filter(|d| d.is_dir()) {
        let folder_hint = dir
            .file_name()
            .and_then(|s| s.to_str())
            .map(|s| format!("{s}/"))
            .unwrap_or_else(|| dir.display().to_string());
        if let Ok(read_dir) = fs::read_dir(&dir) {
            let mut entries: Vec<PathBuf> = read_dir.flatten().map(|e| e.path()).collect();
            entries.sort_by(|a, b| {
                (!a.is_dir()).cmp(&(!b.is_dir())).then_with(|| {
                    a.file_name()
                        .unwrap_or_default()
                        .to_string_lossy()
                        .to_lowercase()
                        .cmp(&b.file_name().unwrap_or_default().to_string_lossy().to_lowercase())
                })
            });
            for entry in entries {
                let Some(fname) = entry.file_name().and_then(|s| s.to_str()) else {
                    continue;
                };
                if fname.starts_with('.') && !name_query.starts_with('.') {
                    continue;
                }
                let is_dir = entry.is_dir();
                let ext = entry
                    .extension()
                    .and_then(|s| s.to_str())
                    .map(|s| s.to_ascii_lowercase())
                    .unwrap_or_default();
                if images_only && !is_dir && !IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                    continue;
                }
                let Some(score) = fuzzy_score(name_query, fname) else {
                    continue;
                };
                let label = if is_dir { format!("{fname}/") } else { fname.to_string() };
                let rel_path = format!("{rel_dir}{label}");
                let (insert, kind, tag, boost) = if is_dir {
                    let ins = if !strip_angle_brackets && typed.starts_with('<') {
                        format!("<{rel_path}")
                    } else {
                        rel_path.clone()
                    };
                    (ins, "FILE", "folder", 8.0)
                } else {
                    let ins = if !strip_angle_brackets && (rel_path.contains(' ') || typed.starts_with('<')) {
                        format!("<{rel_path}>")
                    } else {
                        rel_path.clone()
                    };
                    if ext == "gif" {
                        (ins, "IMG", "GIF", if images_only { 30.0 } else { 8.0 })
                    } else if IMAGE_EXTENSIONS.contains(&ext.as_str()) {
                        (ins, "IMG", "image", if images_only { 28.0 } else { 6.0 })
                    } else if HTML_EXTENSIONS.contains(&ext.as_str()) {
                        (ins, "FILE", "HTML", 20.0)
                    } else if ext == "css" {
                        (ins, "FILE", "CSS", 14.0)
                    } else if ext == "js" || ext == "mjs" {
                        (ins, "FILE", "JS", 14.0)
                    } else if MARKDOWN_EXTENSIONS.contains(&ext.as_str()) || ext == "txt" {
                        (ins, "FILE", "Markdown", 20.0)
                    } else {
                        (ins, "FILE", "file", 2.0)
                    }
                };
                let detail = if rel_dir.is_empty() {
                    tag.to_string()
                } else {
                    format!("{folder_hint} · {tag}")
                };
                items.push(CompletionItem {
                    label,
                    insert_text: insert,
                    kind: kind.to_string(),
                    detail,
                    cursor_offset: None,
                    score: score + boost,
                    action: None,
                });
            }
        }
    }

    items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
    items.truncate(14);
    items
}

pub fn quick_fix(
    text: &str,
    cursor_utf16: usize,
    is_html_mode: bool,
    prefs: &AppPreferences,
    spell: &SpellChecker,
) -> CompletionResponse {
    if is_html_mode || !spell.enabled || prefs.spelling_mode == "off" {
        return CompletionResponse { start: cursor_utf16, end: cursor_utf16, items: vec![] };
    }
    let cursor_pos = utf16_to_byte(text, cursor_utf16);
    let (in_fence, _, _) = fence_context(text, cursor_pos);
    if in_fence || inside_math(text, cursor_pos) {
        return CompletionResponse { start: cursor_utf16, end: cursor_utf16, items: vec![] };
    }
    let line_start = text[..cursor_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_end = text[cursor_pos..].find('\n').map(|i| cursor_pos + i).unwrap_or(text.len());
    let line = &text[line_start..line_end];
    let Some((ws, wl, word)) = spell.word_at_position(line, cursor_pos - line_start) else {
        return CompletionResponse { start: cursor_utf16, end: cursor_utf16, items: vec![] };
    };
    if spell.is_correct(&word) {
        return CompletionResponse { start: cursor_utf16, end: cursor_utf16, items: vec![] };
    }
    let mut items: Vec<CompletionItem> = spell
        .suggestions(&word, 6)
        .into_iter()
        .enumerate()
        .map(|(idx, sug)| CompletionItem {
            label: sug.clone(),
            insert_text: sug,
            kind: "FIX".to_string(),
            detail: "spelling fix".to_string(),
            cursor_offset: None,
            score: 100.0 - idx as f64,
            action: None,
        })
        .collect();
    items.push(CompletionItem {
        label: format!("Add \"{word}\" to dictionary"),
        insert_text: word.clone(),
        kind: "SNIP".to_string(),
        detail: "save word".to_string(),
        cursor_offset: None,
        score: -1.0,
        action: Some("add_dict".to_string()),
    });
    items.push(CompletionItem {
        label: format!("Ignore \"{word}\""),
        insert_text: word.clone(),
        kind: "SNIP".to_string(),
        detail: "this session".to_string(),
        cursor_offset: None,
        score: -2.0,
        action: Some("ignore_word".to_string()),
    });
    CompletionResponse {
        start: byte_to_utf16(text, line_start + ws),
        end: byte_to_utf16(text, line_start + ws + wl),
        items,
    }
}

/// Incrementally maintained word counts for prose completion.
#[derive(Default)]
pub struct WordIndex {
    lines: Vec<String>,
    counts: HashMap<String, (String, usize)>,
}
impl WordIndex {
    pub fn update(&mut self, text: &str) {
        static WORD: OnceLock<Regex> = OnceLock::new();
        let re = WORD.get_or_init(|| Regex::new(r"\b[A-Za-z0-9_][A-Za-z0-9_-]{1,}\b").unwrap());
        let lines: Vec<&str> = text.split('\n').collect();
        let mut prefix = 0;
        while prefix < lines.len().min(self.lines.len()) && lines[prefix] == self.lines[prefix] { prefix += 1; }
        let mut suffix = 0;
        while suffix < (lines.len()-prefix).min(self.lines.len()-prefix)
            && lines[lines.len()-1-suffix] == self.lines[self.lines.len()-1-suffix] { suffix += 1; }
        for line in &self.lines[prefix..self.lines.len()-suffix] {
            for m in re.find_iter(line) {
                let key = m.as_str().to_ascii_lowercase();
                if let Some(entry) = self.counts.get_mut(&key) {
                    entry.1 -= 1;
                    if entry.1 == 0 { self.counts.remove(&key); }
                }
            }
        }
        for line in &lines[prefix..lines.len()-suffix] {
            for m in re.find_iter(line) {
                let word = m.as_str();
                self.counts.entry(word.to_ascii_lowercase()).or_insert_with(|| (word.to_string(), 0)).1 += 1;
            }
        }
        self.lines.splice(prefix..self.lines.len()-suffix, lines[prefix..lines.len()-suffix].iter().map(|s| s.to_string()));
    }
}

#[cfg(test)]
pub fn suggest(
    text: &str,
    cursor_utf16: usize,
    base_dir: Option<&Path>,
    explicit: bool,
    is_html_mode: bool,
    prefs: &AppPreferences,
    spell: &SpellChecker,
) -> CompletionResponse {
    let mut index = WordIndex::default();
    index.update(text);
    suggest_indexed(text, cursor_utf16, base_dir, explicit, is_html_mode, prefs, spell, &index)
}

pub fn suggest_indexed(
    text: &str, cursor_utf16: usize, base_dir: Option<&Path>, explicit: bool,
    is_html_mode: bool, prefs: &AppPreferences, spell: &SpellChecker, index: &WordIndex,
) -> CompletionResponse {
    let cursor_pos = utf16_to_byte(text, cursor_utf16);
    if is_html_mode {
        let (s, e, items) = suggest_html(text, cursor_pos, base_dir, explicit, prefs);
        return CompletionResponse {
            start: byte_to_utf16(text, s),
            end: byte_to_utf16(text, e),
            items,
        };
    }
    let (s, e, items) = suggest_markdown(text, cursor_pos, base_dir, explicit, prefs, spell, index);
    CompletionResponse {
        start: byte_to_utf16(text, s),
        end: byte_to_utf16(text, e),
        items,
    }
}

fn suggest_html(
    text: &str,
    cursor_pos: usize,
    base_dir: Option<&Path>,
    explicit: bool,
    prefs: &AppPreferences,
) -> (usize, usize, Vec<CompletionItem>) {
    static ATTR_RE: OnceLock<Regex> = OnceLock::new();
    static IMG_CTX_RE: OnceLock<Regex> = OnceLock::new();
    static TAG_RE: OnceLock<Regex> = OnceLock::new();
    static IDENT_END_RE: OnceLock<Regex> = OnceLock::new();
    static IDENT_ALL_RE: OnceLock<Regex> = OnceLock::new();

    if !prefs.suggestions_enabled {
        return (cursor_pos, cursor_pos, vec![]);
    }
    let line_start = text[..cursor_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_before = &text[line_start..cursor_pos];

    let attr_re = ATTR_RE.get_or_init(|| Regex::new(r#"(?i)(src|href)\s*=\s*["']([^"'\n]*)$"#).unwrap());
    let img_ctx_re = IMG_CTX_RE.get_or_init(|| Regex::new(r"(?i)<img\b[^>]*$").unwrap());
    if let Some(caps) = attr_re.captures(line_before) {
        let attr_name = caps.get(1).unwrap().as_str().to_ascii_lowercase();
        let typed = caps.get(2).unwrap().as_str();
        let start = cursor_pos - typed.len();
        let is_img = attr_name == "src" && img_ctx_re.is_match(line_before);
        return (start, cursor_pos, path_completions(typed, base_dir, is_img, false, text, true));
    }

    let tag_re = TAG_RE.get_or_init(|| Regex::new(r"<([A-Za-z][A-Za-z0-9]*)$").unwrap());
    if let Some(caps) = tag_re.captures(line_before) {
        let prefix = caps.get(1).unwrap().as_str();
        let start = cursor_pos - prefix.len() - 1;
        let mut items = Vec::new();
        for &(tag, snippet, detail, offset) in HTML_TAGS {
            if let Some(score) = fuzzy_score(prefix, tag) {
                items.push(CompletionItem {
                    label: format!("<{tag}>"),
                    insert_text: snippet.to_string(),
                    kind: "TAG".to_string(),
                    detail: detail.to_string(),
                    cursor_offset: offset,
                    score,
                    action: None,
                });
            }
        }
        items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
        items.truncate(14);
        return (start, cursor_pos, items);
    }
    if explicit && line_before.ends_with('<') {
        let start = cursor_pos - 1;
        let items: Vec<CompletionItem> = HTML_TAGS
            .iter()
            .take(14)
            .map(|&(tag, snippet, detail, offset)| CompletionItem {
                label: format!("<{tag}>"),
                insert_text: snippet.to_string(),
                kind: "TAG".to_string(),
                detail: detail.to_string(),
                cursor_offset: offset,
                score: 10.0,
                action: None,
            })
            .collect();
        return (start, cursor_pos, items);
    }

    if !prefs.word_suggestions {
        return (cursor_pos, cursor_pos, vec![]);
    }
    let ident_end_re = IDENT_END_RE.get_or_init(|| Regex::new(r"([A-Za-z_$][A-Za-z0-9_$-]*)$").unwrap());
    let ident_all_re = IDENT_ALL_RE.get_or_init(|| Regex::new(r"\b[A-Za-z_$][A-Za-z0-9_$-]{1,}\b").unwrap());
    let prefix = ident_end_re.find(line_before).map(|m| m.as_str()).unwrap_or("");
    let start = cursor_pos - prefix.len();
    if !explicit && prefix.len() < 2 {
        return (start, cursor_pos, vec![]);
    }
    let masked = format!("{} {}", &text[..start], &text[cursor_pos..]);
    let mut counts: HashMap<&str, usize> = HashMap::new();
    for m in ident_all_re.find_iter(&masked) {
        *counts.entry(m.as_str()).or_insert(0) += 1;
    }
    let mut items = Vec::new();
    for (tok, count) in counts {
        if tok == prefix {
            continue;
        }
        if let Some(score) = fuzzy_score(prefix, tok) {
            items.push(CompletionItem {
                label: tok.to_string(),
                insert_text: tok.to_string(),
                kind: "CODE".to_string(),
                detail: if count > 1 { format!("{count}x in doc") } else { "in doc".to_string() },
                cursor_offset: None,
                score: score + ((count as f64) * 2.5).min(18.0),
                action: None,
            });
        }
    }
    items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase())));
    items.truncate(14);
    (start, cursor_pos, items)
}

fn suggest_markdown(
    text: &str,
    cursor_pos: usize,
    base_dir: Option<&Path>,
    explicit: bool,
    prefs: &AppPreferences,
    spell: &SpellChecker,
    index: &WordIndex,
) -> (usize, usize, Vec<CompletionItem>) {
    static OPEN_FENCE_RE: OnceLock<Regex> = OnceLock::new();
    static CALLOUT_RE: OnceLock<Regex> = OnceLock::new();
    static IMPORT_RE: OnceLock<Regex> = OnceLock::new();
    static LINK_RE: OnceLock<Regex> = OnceLock::new();
    static FN_RE: OnceLock<Regex> = OnceLock::new();
    static LATEX_RE: OnceLock<Regex> = OnceLock::new();
    static SLASH_RE: OnceLock<Regex> = OnceLock::new();
    static WORD_END_RE: OnceLock<Regex> = OnceLock::new();
    static CODE_END_RE: OnceLock<Regex> = OnceLock::new();
    static CODE_CLOSE_RE: OnceLock<Regex> = OnceLock::new();

    let md_allowed = prefs.suggestions_enabled && prefs.markdown_suggestions;
    let words_allowed = prefs.suggestions_enabled && prefs.word_suggestions;
    let spell_dropdown = spell.enabled && prefs.spelling_mode == "dropdown";
    if !md_allowed && !words_allowed && !spell_dropdown {
        return (cursor_pos, cursor_pos, vec![]);
    }

    let line_start = text[..cursor_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
    let line_before = &text[line_start..cursor_pos];
    let (in_fence, fence_lang, fence_body_start) = fence_context(text, cursor_pos);

    // 1. Opening fence language completion (```py or ``py)
    if !in_fence {
        let open_re = OPEN_FENCE_RE.get_or_init(|| Regex::new(r"^(\s*(?:`{2,}|~{3,})\s*)([A-Za-z0-9_+#.-]*)$").unwrap());
        if let Some(caps) = open_re.captures(line_before) {
            if !md_allowed {
                return (cursor_pos, cursor_pos, vec![]);
            }
            let prefix = caps.get(2).unwrap().as_str();
            let start = cursor_pos - prefix.len();
            let mut items = Vec::new();
            let mut seen_langs = HashSet::new();
            let specs = lang_specs();
            for spec in specs.iter().take(specs.len().saturating_sub(1)) {
                let mut best_score = fuzzy_score(prefix, spec.name);
                if !prefix.is_empty() {
                    for &alias in spec.aliases {
                        if let Some(s) = fuzzy_score(prefix, alias) {
                            let adj = s - 2.0;
                            if best_score.map(|cur| adj > cur).unwrap_or(true) {
                                best_score = Some(adj);
                            }
                        }
                    }
                }
                if let Some(mut score) = best_score {
                    if prefix.is_empty() && POPULAR_FENCE_LANGS.contains(&spec.name) {
                        score += 20.0;
                    }
                    seen_langs.insert(spec.name);
                    items.push(CompletionItem {
                        label: spec.name.to_string(),
                        insert_text: spec.name.to_string(),
                        kind: "LANG".to_string(),
                        detail: spec.description.to_string(),
                        cursor_offset: None,
                        score,
                        action: None,
                    });
                }
            }
            if !prefix.is_empty() {
                for &(alias, detail) in EXTRA_FENCE_ALIASES {
                    if !seen_langs.insert(alias) {
                        continue;
                    }
                    if let Some(score) = fuzzy_score(prefix, alias) {
                        items.push(CompletionItem {
                            label: alias.to_string(),
                            insert_text: alias.to_string(),
                            kind: "LANG".to_string(),
                            detail: detail.to_string(),
                            cursor_offset: None,
                            score: score - 1.0,
                            action: None,
                        });
                    }
                }
            }
            items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
            items.truncate(14);
            return (start, cursor_pos, items);
        }
    }

    // 2. Inside fenced code block
    if in_fence {
        if !md_allowed {
            return (cursor_pos, cursor_pos, vec![]);
        }
        let code_end_re = CODE_END_RE.get_or_init(|| Regex::new(r"([A-Za-z_][A-Za-z0-9_]*)$").unwrap());
        let prefix = code_end_re.find(line_before).map(|m| m.as_str()).unwrap_or("");
        let start = cursor_pos - prefix.len();
        if !explicit && prefix.len() < 2 {
            return (start, cursor_pos, vec![]);
        }
        let mut items = Vec::new();
        let mut seen = HashSet::new();
        if fence_lang == "mermaid" || fence_lang == "dot" || fence_lang == "graphviz" {
            let table = if fence_lang == "mermaid" { MERMAID_ITEMS } else { DOT_ITEMS };
            for &(label, insert, detail, offset) in table {
                if let Some(score) = fuzzy_score(prefix, label) {
                    seen.insert(label.to_lowercase());
                    items.push(CompletionItem {
                        label: label.to_string(),
                        insert_text: insert.to_string(),
                        kind: "DIAG".to_string(),
                        detail: detail.to_string(),
                        cursor_offset: offset,
                        score: score + 15.0,
                        action: None,
                    });
                }
            }
        }
        let close_re = CODE_CLOSE_RE.get_or_init(|| Regex::new(r"\n[ \t]*(?:`{2,}|~{3,})[ \t]*(?:\n|$)").unwrap());
        let block_end = close_re
            .find(&text[cursor_pos..])
            .map(|m| cursor_pos + m.start())
            .unwrap_or(text.len());
        let block_text = format!(
            "{} {}",
            &text[fence_body_start.min(start)..start],
            &text[cursor_pos..block_end]
        );
        let ident_re = Regex::new(r"\b[A-Za-z_][A-Za-z0-9_]{1,}\b").unwrap();
        let mut counts: HashMap<&str, usize> = HashMap::new();
        for m in ident_re.find_iter(&block_text) {
            *counts.entry(m.as_str()).or_insert(0) += 1;
        }
        for (ident, count) in counts {
            if ident == prefix || !seen.insert(ident.to_lowercase()) {
                continue;
            }
            if let Some(score) = fuzzy_score(prefix, ident) {
                items.push(CompletionItem {
                    label: ident.to_string(),
                    insert_text: ident.to_string(),
                    kind: "CODE".to_string(),
                    detail: format!("in block ({count}x)"),
                    cursor_offset: None,
                    score: score + 25.0 + ((count as f64) * 4.0).min(20.0),
                    action: None,
                });
            }
        }
        for (kw, role) in code_symbols_for_lang(&fence_lang) {
            if !seen.insert(kw.to_lowercase()) {
                continue;
            }
            if let Some(score) = fuzzy_score(prefix, kw) {
                let role_boost = if role == "keyword" { 10.0 } else if role == "type" { 7.0 } else { 5.0 };
                items.push(CompletionItem {
                    label: kw.to_string(),
                    insert_text: kw.to_string(),
                    kind: "LANG".to_string(),
                    detail: format!("{fence_lang} {role}"),
                    cursor_offset: None,
                    score: score + role_boost,
                    action: None,
                });
            }
        }
        items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
        items.truncate(14);
        return (start, cursor_pos, items);
    }

    // 3. Callouts: > [!NOTE]
    let callout_re = CALLOUT_RE.get_or_init(|| Regex::new(r"^(\s*>\s*)\[(!?)([A-Za-z]*)$").unwrap());
    if let Some(caps) = callout_re.captures(line_before) {
        if !md_allowed {
            return (cursor_pos, cursor_pos, vec![]);
        }
        let prefix = caps.get(3).unwrap().as_str();
        let start = line_start + caps.get(1).unwrap().as_str().len();
        let mut items = Vec::new();
        for &(name, detail) in CALLOUT_ITEMS {
            if let Some(score) = fuzzy_score(prefix, name) {
                let insert = format!("[!{name}]\n> ");
                let len = insert.len();
                items.push(CompletionItem {
                    label: format!("[!{name}]"),
                    insert_text: insert,
                    kind: "CALL".to_string(),
                    detail: detail.to_string(),
                    cursor_offset: Some(len),
                    score,
                    action: None,
                });
            }
        }
        items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
        return (start, cursor_pos, items);
    }

    // 4. @import "path..."
    let import_re = IMPORT_RE.get_or_init(|| Regex::new(r#"@import\s+"([^"\n]*)$"#).unwrap());
    if let Some(caps) = import_re.captures(line_before) {
        if !md_allowed {
            return (cursor_pos, cursor_pos, vec![]);
        }
        let typed = caps.get(1).unwrap().as_str();
        let start = cursor_pos - typed.len();
        return (start, cursor_pos, path_completions(typed, base_dir, false, false, text, true));
    }

    // 5. Image or link destination ![alt](path) / [label](path)
    let link_re = LINK_RE.get_or_init(|| Regex::new(r"(!?)\[[^\]\n]*\]\(([^)\n]*)$").unwrap());
    if let Some(caps) = link_re.captures(line_before) {
        if !md_allowed {
            return (cursor_pos, cursor_pos, vec![]);
        }
        let is_img = caps.get(1).unwrap().as_str() == "!";
        let typed = caps.get(2).unwrap().as_str();
        let start = cursor_pos - typed.len();
        return (start, cursor_pos, path_completions(typed, base_dir, is_img, !is_img, text, false));
    }

    // 6. Footnotes [^label
    let fn_re = FN_RE.get_or_init(|| Regex::new(r"\[\^([^\s\]\n]*)$").unwrap());
    if let Some(caps) = fn_re.captures(line_before) {
        if !md_allowed {
            return (cursor_pos, cursor_pos, vec![]);
        }
        let typed = caps.get(1).unwrap().as_str();
        let start = cursor_pos - typed.len() - 2;
        let mut labels = HashSet::new();
        let re_ref = Regex::new(r"\[\^([^\s\]]+)\]").unwrap();
        for c in re_ref.captures_iter(text) {
            labels.insert(c.get(1).unwrap().as_str().to_string());
        }
        let mut items = Vec::new();
        for label in labels {
            if let Some(score) = fuzzy_score(typed, &label) {
                items.push(CompletionItem {
                    label: format!("[^{label}]"),
                    insert_text: format!("[^{label}]"),
                    kind: "REF".to_string(),
                    detail: "footnote".to_string(),
                    cursor_offset: None,
                    score,
                    action: None,
                });
            }
        }
        if items.is_empty() && typed.is_empty() {
            items.push(CompletionItem {
                label: "[^note]".to_string(),
                insert_text: "[^note]".to_string(),
                kind: "REF".to_string(),
                detail: "new footnote".to_string(),
                cursor_offset: Some(6),
                score: 10.0,
                action: None,
            });
        }
        items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
        items.truncate(12);
        return (start, cursor_pos, items);
    }

    // 7. LaTeX commands
    let latex_re = LATEX_RE.get_or_init(|| Regex::new(r"(\\[A-Za-z]*)$").unwrap());
    if let Some(m) = latex_re.find(line_before) {
        if md_allowed && (inside_math(text, cursor_pos) || explicit) {
            let typed = m.as_str();
            let query = &typed[1..];
            let start = cursor_pos - typed.len();
            let mut items = Vec::new();
            for &(label, insert, detail, offset) in LATEX_ITEMS {
                let cmd: String = label[1..].chars().take_while(|c| c.is_ascii_alphabetic()).collect();
                if let Some(score) = fuzzy_score(query, &cmd) {
                    items.push(CompletionItem {
                        label: label.to_string(),
                        insert_text: insert.to_string(),
                        kind: "MATH".to_string(),
                        detail: detail.to_string(),
                        cursor_offset: offset,
                        score,
                        action: None,
                    });
                }
            }
            items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
            items.truncate(14);
            return (start, cursor_pos, items);
        }
    }

    // 8. Slash snippets (/table, /mermaid, /note)
    let slash_re = SLASH_RE.get_or_init(|| Regex::new(r"^(\s*)(/[A-Za-z0-9_-]*)$").unwrap());
    if let Some(caps) = slash_re.captures(line_before) {
        if !md_allowed {
            return (cursor_pos, cursor_pos, vec![]);
        }
        let typed = caps.get(2).unwrap().as_str();
        let query = &typed[1..];
        let start = cursor_pos - typed.len();
        let mut items = Vec::new();
        for &(cmd, insert, detail, offset) in SLASH_SNIPPETS {
            let score = fuzzy_score(query, &cmd[1..])
                .or_else(|| fuzzy_score(query, detail).map(|s| s - 15.0));
            if let Some(score) = score {
                items.push(CompletionItem {
                    label: cmd.to_string(),
                    insert_text: insert.to_string(),
                    kind: "SNIP".to_string(),
                    detail: detail.to_string(),
                    cursor_offset: offset,
                    score,
                    action: None,
                });
            }
        }
        items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.cmp(&b.label)));
        items.truncate(14);
        return (start, cursor_pos, items);
    }

    // 9. Document + dictionary + spelling fixes
    let word_end_re = WORD_END_RE.get_or_init(|| Regex::new(r"([A-Za-z0-9_][A-Za-z0-9_-]*)$").unwrap());
    let prefix = word_end_re.find(line_before).map(|m| m.as_str()).unwrap_or("");
    let start = cursor_pos - prefix.len();
    if !explicit && prefix.len() < 2 {
        return (start, cursor_pos, vec![]);
    }

    let mut items = Vec::new();
    let mut seen = HashSet::new();

    if words_allowed {
        for (low, (word, count)) in &index.counts {
            if word == prefix {
                continue;
            }
            if let Some(score) = fuzzy_score(prefix, &word) {
                seen.insert(low.clone());
                items.push(CompletionItem {
                    label: word.clone(),
                    insert_text: word.clone(),
                    kind: "WORD".to_string(),
                    detail: if *count > 1 { format!("{count}x in doc") } else { "in doc".to_string() },
                    cursor_offset: None,
                    score: score + ((*count as f64) * 3.5).min(22.0),
                    action: None,
                });
            }
        }
        if prefix.len() >= 3 || (explicit && prefix.len() >= 2) {
            for (idx, cand) in spell.complete_prefix(prefix, 6).into_iter().enumerate() {
                let low = cand.to_ascii_lowercase();
                if cand != prefix && seen.insert(low) {
                    items.push(CompletionItem {
                        label: cand.clone(),
                        insert_text: cand,
                        kind: "DICT".to_string(),
                        detail: "English word".to_string(),
                        cursor_offset: None,
                        score: 42.0 - (idx as f64) * 2.0,
                        action: None,
                    });
                }
            }
        }
    }

    if spell_dropdown
        && prefix.len() >= 3
        && prefix.bytes().all(|b| b.is_ascii_alphabetic())
        && !spell.is_correct(prefix)
    {
        for (idx, sug) in spell.suggestions(prefix, 4).into_iter().enumerate() {
            let low = sug.to_ascii_lowercase();
            if seen.insert(low) {
                items.push(CompletionItem {
                    label: sug.clone(),
                    insert_text: sug,
                    kind: "FIX".to_string(),
                    detail: "spelling fix".to_string(),
                    cursor_offset: None,
                    score: 170.0 - (idx as f64) * 6.0,
                    action: None,
                });
            }
        }
    }

    if explicit && md_allowed && line_before.trim().is_empty() {
        for &(cmd, insert, detail, offset) in SLASH_SNIPPETS.iter().take(12) {
            items.push(CompletionItem {
                label: cmd.to_string(),
                insert_text: insert.to_string(),
                kind: "SNIP".to_string(),
                detail: detail.to_string(),
                cursor_offset: offset,
                score: 20.0,
                action: None,
            });
        }
    }

    items.sort_by(|a, b| b.score.total_cmp(&a.score).then_with(|| a.label.to_lowercase().cmp(&b.label.to_lowercase())));
    items.truncate(14);
    (start, cursor_pos, items)
}

#[cfg(test)]
mod word_index_tests {
    use super::*;
    #[test]
    fn changed_and_removed_lines_update_word_counts() {
        let mut index = WordIndex::default();
        index.update("Apple banana\napple carrot");
        assert_eq!(index.counts["apple"].1, 2);
        index.update("Apple banana\nbanana delta");
        assert_eq!(index.counts["apple"].1, 1);
        assert_eq!(index.counts["banana"].1, 2);
        assert!(!index.counts.contains_key("carrot"));
        index.update("");
        assert!(index.counts.is_empty());
    }
}
