//! Syntax highlighting for Markdown, HTML/CSS/JS, and 95+ fenced code block languages.
//!
//! Supports triple-backtick (```lang), tilde (~~~lang), and double-backtick (``lang)
//! fenced code blocks without misclassifying inline double-backtick code spans.
pub use crate::langs::{lang_specs, resolve_lang_id, LangMode, LangSpec};
use crate::spell::SpellChecker;
use regex::Regex;
use std::sync::OnceLock;

pub const SUBSTATE_NORMAL: u8 = 0;
pub const SUBSTATE_BLOCK_COMMENT: u8 = 1;
pub const SUBSTATE_PY_TRIPLE_DOUBLE: u8 = 2;
pub const SUBSTATE_PY_TRIPLE_SINGLE: u8 = 3;

#[derive(Debug, Clone)]
pub struct FenceOpen {
    pub fence_char: char,
    pub fence_len: usize,
    pub raw_lang: String,
    pub marker_span: (usize, usize),
    pub lang_span: Option<(usize, usize)>,
}

fn triple_fence_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)(`{3,}|~{3,})([ \t]*)(.*)$").unwrap())
}

fn double_fence_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)(``)([ \t]*)([A-Za-z0-9_+#.-]*(?:[ \t]+\{[^`\n]*\})?)[ \t]*$").unwrap())
}

fn fence_close_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^(\s*)(`{2,}|~{3,})[ \t]*$").unwrap())
}

fn lang_token_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^([A-Za-z0-9_+#.-]+)").unwrap())
}

pub fn parse_fence_open(line: &str) -> Option<FenceOpen> {
    if let Some(caps) = triple_fence_re().captures(line) {
        let marker = caps.get(2)?;
        let rest = caps.get(4)?;
        let fence_char = marker.as_str().chars().next()?;
        if fence_char == '`' && rest.as_str().contains('`') {
            return None;
        }
        let (raw_lang, lang_span) = if let Some(lm) = lang_token_re().find(rest.as_str()) {
            (
                lm.as_str().to_string(),
                Some((rest.start() + lm.start(), rest.start() + lm.end())),
            )
        } else {
            (String::new(), None)
        };
        return Some(FenceOpen {
            fence_char,
            fence_len: marker.as_str().len(),
            raw_lang,
            marker_span: (marker.start(), marker.end()),
            lang_span,
        });
    }
    if let Some(caps) = double_fence_re().captures(line) {
        let marker = caps.get(2)?;
        let rest = caps.get(4)?;
        let (raw_lang, lang_span) = if let Some(lm) = lang_token_re().find(rest.as_str()) {
            (
                lm.as_str().to_string(),
                Some((rest.start() + lm.start(), rest.start() + lm.end())),
            )
        } else {
            (String::new(), None)
        };
        return Some(FenceOpen {
            fence_char: '`',
            fence_len: 2,
            raw_lang,
            marker_span: (marker.start(), marker.end()),
            lang_span,
        });
    }
    None
}

pub fn is_fence_close(line: &str, fence_char: char, fence_len: usize) -> bool {
    let Some(caps) = fence_close_re().captures(line) else {
        return false;
    };
    let marker = caps.get(2).unwrap().as_str();
    marker.starts_with(fence_char) && marker.len() >= fence_len
}

pub fn normalize_double_backtick_fences(markdown: &str) -> String {
    if !markdown.contains("``") { return markdown.to_owned(); }
    let mut out = String::with_capacity(markdown.len());
    let mut outer = None;
    let mut pending = None;
    let mut longest = 0;
    let mut cursor = 0;
    let mut offset = 0;
    for line in markdown.split_inclusive('\n') {
        let start = offset;
        offset += line.len();
        let row = line.trim_end_matches('\n');
        if let Some((ch, width)) = outer {
            if is_fence_close(row, ch, width) { outer = None; }
        } else if let Some(open) = pending {
            if row.trim() == "``" {
                // Choose a delimiter longer than any run in the example.
                let ticks = "`".repeat(3.max(longest + 1));
                let close = start + row.find("``").unwrap();
                out.push_str(&markdown[cursor..open]);
                out.push_str(&ticks);
                out.push_str(&markdown[open+2..close]);
                out.push_str(&ticks);
                cursor = close + 2;
                pending = None;
            } else {
                let mut run = 0;
                for byte in row.bytes() {
                    run = if byte == b'`' { run+1 } else { 0 };
                    longest = longest.max(run);
                }
            }
        } else if let Some(marker) = parse_fence_open(row) {
            if marker.fence_len == 2 {
                pending = Some(start + marker.marker_span.0);
                longest = 0;
            } else {
                outer = Some((marker.fence_char, marker.fence_len));
            }
        }
    }
    out.push_str(&markdown[cursor..]);
    out
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TokKind {
    Keyword,
    Type,
    Builtin,
    Function,
    String,
    Number,
    Comment,
    Preproc,
    Constant,
    Variable,
    Fence,
    FenceLang,
    Plain,
}

impl TokKind {
    pub fn css_class(self) -> &'static str {
        match self {
            TokKind::Keyword => "tok-kw",
            TokKind::Type => "tok-ty",
            TokKind::Builtin => "tok-bi",
            TokKind::Function => "tok-fn",
            TokKind::String => "tok-str",
            TokKind::Number => "tok-num",
            TokKind::Comment => "tok-cmt",
            TokKind::Preproc => "tok-pre",
            TokKind::Constant => "tok-con",
            TokKind::Variable => "tok-var",
            TokKind::Fence => "tok-fence",
            TokKind::FenceLang => "tok-flang",
            TokKind::Plain => "tok-plain",
        }
    }
}

fn scan_quoted(text: &str, pos: usize, quote: u8) -> usize {
    let bytes = text.as_bytes();
    let mut i = pos + 1;
    while i < bytes.len() {
        if bytes[i] == b'\\' && i + 1 < bytes.len() {
            i += 2;
            continue;
        }
        if bytes[i] == quote {
            return i + 1;
        }
        i += 1;
    }
    bytes.len()
}

fn html_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<!DOCTYPE[^>]*>|<!--[\s\S]*?(?:-->|$)|</?[A-Za-z][^>]*>").unwrap())
}

fn html_tag_name_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"^</?([A-Za-z0-9:-]+)").unwrap())
}

fn html_attr_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"([A-Za-z_:][\w:.-]*)\s*=\s*("[^"]*"|'[^']*'|[^\s>]+)"#).unwrap())
}

fn tokenize_html(text: &str, prev_substate: u8) -> (Vec<(usize, usize, TokKind)>, u8) {
    let mut tokens = Vec::new();
    let mut i = 0;
    let mut substate = prev_substate;
    if substate == SUBSTATE_BLOCK_COMMENT {
        if let Some(end) = text.find("-->") {
            tokens.push((0, end + 3, TokKind::Comment));
            i = end + 3;
            substate = SUBSTATE_NORMAL;
        } else {
            return (if text.is_empty() { vec![] } else { vec![(0, text.len(), TokKind::Comment)] }, SUBSTATE_BLOCK_COMMENT);
        }
    }
    for m in html_tag_re().find_iter(&text[i..]) {
        let m_start = i + m.start();
        let tok = m.as_str();
        if tok.starts_with("<!--") {
            tokens.push((m_start, tok.len(), TokKind::Comment));
            if !tok.ends_with("-->") {
                return (tokens, SUBSTATE_BLOCK_COMMENT);
            }
        } else if tok.len() >= 9 && tok[..9].eq_ignore_ascii_case("<!doctype") {
            tokens.push((m_start, tok.len(), TokKind::Preproc));
        } else {
            // Break tag into non-overlapping pieces for clean span rendering
            let mut cursor = 0usize;
            if let Some(tn) = html_tag_name_re().find(tok) {
                tokens.push((m_start, tn.end(), TokKind::Keyword));
                cursor = tn.end();
            }
            for attr in html_attr_re().captures_iter(tok) {
                let name = attr.get(1).unwrap();
                let val = attr.get(2).unwrap();
                if name.start() > cursor {
                    tokens.push((m_start + cursor, name.start() - cursor, TokKind::Type));
                }
                tokens.push((m_start + name.start(), name.as_str().len(), TokKind::Variable));
                if val.start() > name.end() {
                    tokens.push((m_start + name.end(), val.start() - name.end(), TokKind::Type));
                }
                tokens.push((m_start + val.start(), val.as_str().len(), TokKind::String));
                cursor = val.end();
            }
            if cursor < tok.len() {
                tokens.push((m_start + cursor, tok.len() - cursor, TokKind::Type));
            }
        }
    }
    (tokens, substate)
}

fn tokenize_css(text: &str, prev_substate: u8) -> (Vec<(usize, usize, TokKind)>, u8) {
    static AT_RE: OnceLock<Regex> = OnceLock::new();
    static HEX_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    static PROP_RE: OnceLock<Regex> = OnceLock::new();
    static SEL_RE: OnceLock<Regex> = OnceLock::new();
    let at_re = AT_RE.get_or_init(|| Regex::new(r"^@[A-Za-z-]+").unwrap());
    let hex_re = HEX_RE.get_or_init(|| Regex::new(r"^#[0-9A-Fa-f]{3,8}\b").unwrap());
    let num_re = NUM_RE.get_or_init(|| Regex::new(r"^\d*(?:\.\d+)?(?:px|em|rem|%|vh|vw|vmin|vmax|ch|s|ms|deg|fr)?\b").unwrap());
    let prop_re = PROP_RE.get_or_init(|| Regex::new(r"^([A-Za-z_-][A-Za-z0-9_-]*)\s*:").unwrap());
    let sel_re = SEL_RE.get_or_init(|| Regex::new(r"^[.#][A-Za-z_-][A-Za-z0-9_-]*").unwrap());

    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut substate = prev_substate;
    if substate == SUBSTATE_BLOCK_COMMENT {
        if let Some(end) = text.find("*/") {
            tokens.push((0, end + 2, TokKind::Comment));
            i = end + 2;
            substate = SUBSTATE_NORMAL;
        } else {
            return (if n == 0 { vec![] } else { vec![(0, n, TokKind::Comment)] }, SUBSTATE_BLOCK_COMMENT);
        }
    }
    while i < n {
        if text[i..].starts_with("/*") {
            if let Some(end) = text[i + 2..].find("*/") {
                let len = end + 4;
                tokens.push((i, len, TokKind::Comment));
                i += len;
                continue;
            }
            tokens.push((i, n - i, TokKind::Comment));
            return (tokens, SUBSTATE_BLOCK_COMMENT);
        }
        let ch = bytes[i];
        if ch == b'"' || ch == b'\'' {
            let end = scan_quoted(text, i, ch);
            tokens.push((i, end - i, TokKind::String));
            i = end;
            continue;
        }
        if ch == b'@' {
            if let Some(m) = at_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Keyword));
                i += m.end();
                continue;
            }
        }
        if ch == b'#' {
            if let Some(m) = hex_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Number));
                i += m.end();
                continue;
            }
        }
        if ch.is_ascii_digit() || (ch == b'.' && i + 1 < n && bytes[i + 1].is_ascii_digit()) {
            if let Some(m) = num_re.find(&text[i..]) {
                if m.end() > 0 {
                    tokens.push((i, m.end(), TokKind::Number));
                    i += m.end();
                    continue;
                }
            }
        }
        if ch.is_ascii_alphabetic() || ch == b'-' || ch == b'_' || ch == b'.' || ch == b'#' {
            if let Some(caps) = prop_re.captures(&text[i..]) {
                let p = caps.get(1).unwrap();
                tokens.push((i, p.end(), TokKind::Variable));
                i += p.end();
                continue;
            }
            if let Some(m) = sel_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Type));
                i += m.end();
                continue;
            }
        }
        i += next_char_len(text, i);
    }
    (tokens, substate)
}

fn tokenize_json(text: &str, prev_substate: u8) -> (Vec<(usize, usize, TokKind)>, u8) {
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    static CONST_RE: OnceLock<Regex> = OnceLock::new();
    let num_re = NUM_RE.get_or_init(|| Regex::new(r"^-?\d+(?:\.\d+)?(?:[eE][+-]?\d+)?\b").unwrap());
    let const_re = CONST_RE.get_or_init(|| Regex::new(r"^(?:true|false|null)\b").unwrap());

    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    let mut substate = prev_substate;
    if substate == SUBSTATE_BLOCK_COMMENT {
        if let Some(end) = text.find("*/") {
            tokens.push((0, end + 2, TokKind::Comment));
            i = end + 2;
            substate = SUBSTATE_NORMAL;
        } else {
            return (if n == 0 { vec![] } else { vec![(0, n, TokKind::Comment)] }, SUBSTATE_BLOCK_COMMENT);
        }
    }
    while i < n {
        if text[i..].starts_with("//") {
            tokens.push((i, n - i, TokKind::Comment));
            break;
        }
        if text[i..].starts_with("/*") {
            if let Some(end) = text[i + 2..].find("*/") {
                tokens.push((i, end + 4, TokKind::Comment));
                i += end + 4;
                continue;
            }
            tokens.push((i, n - i, TokKind::Comment));
            return (tokens, SUBSTATE_BLOCK_COMMENT);
        }
        let ch = bytes[i];
        if ch == b'"' {
            let end = scan_quoted(text, i, b'"');
            let kind = if text[end..].trim_start().starts_with(':') {
                TokKind::Variable
            } else {
                TokKind::String
            };
            tokens.push((i, end - i, kind));
            i = end;
            continue;
        }
        if ch == b'-' || ch.is_ascii_digit() {
            if let Some(m) = num_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Number));
                i += m.end();
                continue;
            }
        }
        if ch.is_ascii_alphabetic() {
            if let Some(m) = const_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Constant));
                i += m.end();
                continue;
            }
        }
        i += next_char_len(text, i);
    }
    (tokens, substate)
}

fn tokenize_yaml_or_toml(text: &str, mode: LangMode) -> (Vec<(usize, usize, TokKind)>, u8) {
    static SEC_RE: OnceLock<Regex> = OnceLock::new();
    static KEY_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    static CONST_RE: OnceLock<Regex> = OnceLock::new();
    let sec_re = SEC_RE.get_or_init(|| Regex::new(r"^(\s*)(\[\[?[^\]\n]+\]?\]?)").unwrap());
    let key_re = KEY_RE.get_or_init(|| Regex::new(r"^(\s*(?:-\s+)?)([A-Za-z0-9_.-]+)(\s*[:=])").unwrap());
    let num_re = NUM_RE.get_or_init(|| Regex::new(r"^-?\d+(?:\.\d+)?\b").unwrap());
    let const_re = CONST_RE.get_or_init(|| Regex::new(r"(?i)^(?:true|false|null|yes|no|on|off)\b").unwrap());

    let mut tokens = Vec::new();
    let stripped = text.trim_start();
    if stripped.starts_with('#') || (mode == LangMode::Toml && stripped.starts_with(';')) {
        return (vec![(text.len() - stripped.len(), stripped.len(), TokKind::Comment)], SUBSTATE_NORMAL);
    }
    if mode == LangMode::Toml {
        if let Some(caps) = sec_re.captures(text) {
            let s = caps.get(2).unwrap();
            tokens.push((s.start(), s.as_str().len(), TokKind::Keyword));
            return (tokens, SUBSTATE_NORMAL);
        }
    }
    let mut i = 0;
    if let Some(caps) = key_re.captures(text) {
        let k = caps.get(2).unwrap();
        tokens.push((k.start(), k.as_str().len(), TokKind::Variable));
        i = caps.get(3).unwrap().end();
    }
    let bytes = text.as_bytes();
    let n = bytes.len();
    while i < n {
        let ch = bytes[i];
        if (ch == b'#' || (mode == LangMode::Toml && ch == b';')) && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            tokens.push((i, n - i, TokKind::Comment));
            break;
        }
        if ch == b'"' || ch == b'\'' {
            let end = scan_quoted(text, i, ch);
            tokens.push((i, end - i, TokKind::String));
            i = end;
            continue;
        }
        if ch.is_ascii_digit() || (ch == b'-' && i + 1 < n && bytes[i + 1].is_ascii_digit()) {
            if let Some(m) = num_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Number));
                i += m.end();
                continue;
            }
        }
        if ch.is_ascii_alphabetic() {
            if let Some(m) = const_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Constant));
                i += m.end();
                continue;
            }
        }
        i += next_char_len(text, i);
    }
    (tokens, SUBSTATE_NORMAL)
}

fn tokenize_diff(text: &str) -> (Vec<(usize, usize, TokKind)>, u8) {
    if text.is_empty() {
        return (vec![], SUBSTATE_NORMAL);
    }
    if text.starts_with("+++") || text.starts_with("---") || text.starts_with("diff ") || text.starts_with("index ") {
        return (vec![(0, text.len(), TokKind::Function)], SUBSTATE_NORMAL);
    }
    if text.starts_with("@@") {
        return (vec![(0, text.len(), TokKind::Keyword)], SUBSTATE_NORMAL);
    }
    if text.starts_with('+') {
        return (vec![(0, text.len(), TokKind::String)], SUBSTATE_NORMAL);
    }
    if text.starts_with('-') {
        return (vec![(0, text.len(), TokKind::Preproc)], SUBSTATE_NORMAL);
    }
    (vec![], SUBSTATE_NORMAL)
}

fn tokenize_dockerfile(text: &str, spec: &LangSpec) -> (Vec<(usize, usize, TokKind)>, u8) {
    static INST_RE: OnceLock<Regex> = OnceLock::new();
    static VAR_RE: OnceLock<Regex> = OnceLock::new();
    let inst_re = INST_RE.get_or_init(|| Regex::new(r"^(\s*)([A-Za-z]+)\b").unwrap());
    let var_re = VAR_RE.get_or_init(|| Regex::new(r"^\$(?:\{[^}\n]+\}|[A-Za-z_]\w*)").unwrap());

    let stripped = text.trim_start();
    if stripped.starts_with('#') {
        return (vec![(text.len() - stripped.len(), stripped.len(), TokKind::Comment)], SUBSTATE_NORMAL);
    }
    let mut tokens = Vec::new();
    let mut i = 0;
    if let Some(caps) = inst_re.captures(text) {
        let w = caps.get(2).unwrap();
        let low = w.as_str().to_ascii_lowercase();
        if spec.keywords.contains(low.as_str()) {
            tokens.push((w.start(), w.as_str().len(), TokKind::Keyword));
            i = w.end();
        }
    }
    let bytes = text.as_bytes();
    let n = bytes.len();
    while i < n {
        let ch = bytes[i];
        if ch == b'#' && (i == 0 || bytes[i - 1].is_ascii_whitespace()) {
            tokens.push((i, n - i, TokKind::Comment));
            break;
        }
        if ch == b'"' || ch == b'\'' {
            let end = scan_quoted(text, i, ch);
            tokens.push((i, end - i, TokKind::String));
            i = end;
            continue;
        }
        if ch == b'$' {
            if let Some(m) = var_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Variable));
                i += m.end();
                continue;
            }
        }
        i += next_char_len(text, i);
    }
    (tokens, SUBSTATE_NORMAL)
}

fn tokenize_makefile(text: &str, spec: &LangSpec) -> (Vec<(usize, usize, TokKind)>, u8) {
    static TARGET_RE: OnceLock<Regex> = OnceLock::new();
    static ASSIGN_RE: OnceLock<Regex> = OnceLock::new();
    static DIR_RE: OnceLock<Regex> = OnceLock::new();
    static VAR_RE: OnceLock<Regex> = OnceLock::new();
    let target_re = TARGET_RE.get_or_init(|| Regex::new(r"^([A-Za-z0-9_./-]+)\s*:").unwrap());
    let assign_re = ASSIGN_RE.get_or_init(|| Regex::new(r"^(\s*)([A-Za-z_][A-Za-z0-9_]*)\s*(?:[:+?]?=)").unwrap());
    let dir_re = DIR_RE.get_or_init(|| Regex::new(r"^(\s*)([A-Za-z_]+)\b").unwrap());
    let var_re = VAR_RE.get_or_init(|| Regex::new(r"^\$(?:\([^)\n]+\)|\{[^}\n]+\}|[@<^*+?])").unwrap());

    let stripped = text.trim_start();
    if stripped.starts_with('#') {
        return (vec![(text.len() - stripped.len(), stripped.len(), TokKind::Comment)], SUBSTATE_NORMAL);
    }
    let mut tokens = Vec::new();
    let mut i = 0;
    if !text.starts_with('\t') {
        if let Some(caps) = assign_re.captures(text) {
            let v = caps.get(2).unwrap();
            tokens.push((v.start(), v.as_str().len(), TokKind::Variable));
            i = caps.get(0).unwrap().end();
        } else if let Some(caps) = target_re.captures(text) {
            let full = caps.get(0).unwrap();
            if !text[full.end()..].starts_with('=') {
                let t = caps.get(1).unwrap();
                let kind = if t.as_str().starts_with('.') { TokKind::Preproc } else { TokKind::Function };
                tokens.push((t.start(), t.as_str().len(), kind));
                i = t.end();
            }
        } else if let Some(caps) = dir_re.captures(text) {
            let w = caps.get(2).unwrap();
            if spec.keywords.contains(w.as_str()) {
                tokens.push((w.start(), w.as_str().len(), TokKind::Keyword));
                i = w.end();
            }
        }
    }
    let bytes = text.as_bytes();
    let n = bytes.len();
    while i < n {
        let ch = bytes[i];
        if ch == b'#' {
            tokens.push((i, n - i, TokKind::Comment));
            break;
        }
        if ch == b'$' {
            if let Some(m) = var_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Variable));
                i += m.end();
                continue;
            }
        }
        if ch == b'"' || ch == b'\'' {
            let end = scan_quoted(text, i, ch);
            tokens.push((i, end - i, TokKind::String));
            i = end;
            continue;
        }
        i += next_char_len(text, i);
    }
    (tokens, SUBSTATE_NORMAL)
}

fn tokenize_latex(text: &str) -> (Vec<(usize, usize, TokKind)>, u8) {
    static CMD_RE: OnceLock<Regex> = OnceLock::new();
    let cmd_re = CMD_RE.get_or_init(|| Regex::new(r"^\\(?:[A-Za-z@]+\*?|[^A-Za-z\s])").unwrap());

    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        let ch = bytes[i];
        if ch == b'%' {
            tokens.push((i, n - i, TokKind::Comment));
            break;
        }
        if ch == b'\\' {
            if let Some(m) = cmd_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Keyword));
                i += m.end();
                continue;
            }
        }
        if ch == b'$' {
            let mut j = i + 1;
            if j < n && bytes[j] == b'$' {
                j += 1;
            }
            tokens.push((i, j - i, TokKind::Preproc));
            i = j;
            continue;
        }
        if ch == b'{' || ch == b'}' || ch == b'[' || ch == b']' {
            tokens.push((i, 1, TokKind::Type));
            i += 1;
            continue;
        }
        i += next_char_len(text, i);
    }
    (tokens, SUBSTATE_NORMAL)
}

fn tokenize_http(text: &str) -> (Vec<(usize, usize, TokKind)>, u8) {
    static REQ_RE: OnceLock<Regex> = OnceLock::new();
    static RESP_RE: OnceLock<Regex> = OnceLock::new();
    static HDR_RE: OnceLock<Regex> = OnceLock::new();
    let req_re = REQ_RE.get_or_init(|| {
        Regex::new(r"^(GET|POST|PUT|PATCH|DELETE|HEAD|OPTIONS|CONNECT|TRACE)\s+(\S+)(?:\s+(HTTP/[\d.]+))?").unwrap()
    });
    let resp_re = RESP_RE.get_or_init(|| Regex::new(r"^(HTTP/[\d.]+)\s+(\d{3})(.*)$").unwrap());
    let hdr_re = HDR_RE.get_or_init(|| Regex::new(r"^([A-Za-z0-9_-]+)(:)(.*)$").unwrap());

    if let Some(caps) = req_re.captures(text) {
        let mut toks = Vec::new();
        let m = caps.get(1).unwrap();
        let u = caps.get(2).unwrap();
        toks.push((m.start(), m.as_str().len(), TokKind::Keyword));
        toks.push((u.start(), u.as_str().len(), TokKind::String));
        if let Some(v) = caps.get(3) {
            toks.push((v.start(), v.as_str().len(), TokKind::Type));
        }
        return (toks, SUBSTATE_NORMAL);
    }
    if let Some(caps) = resp_re.captures(text) {
        let v = caps.get(1).unwrap();
        let code = caps.get(2).unwrap();
        let mut toks = vec![
            (v.start(), v.as_str().len(), TokKind::Type),
            (code.start(), code.as_str().len(), TokKind::Number),
        ];
        if let Some(r) = caps.get(3) {
            if !r.as_str().is_empty() {
                toks.push((r.start(), r.as_str().len(), TokKind::Constant));
            }
        }
        return (toks, SUBSTATE_NORMAL);
    }
    if let Some(caps) = hdr_re.captures(text) {
        let k = caps.get(1).unwrap();
        let v = caps.get(3).unwrap();
        let mut toks = vec![(k.start(), k.as_str().len(), TokKind::Variable)];
        if !v.as_str().is_empty() {
            toks.push((v.start(), v.as_str().len(), TokKind::String));
        }
        return (toks, SUBSTATE_NORMAL);
    }
    (vec![], SUBSTATE_NORMAL)
}

fn tokenize_markdown_snippet(text: &str) -> (Vec<(usize, usize, TokKind)>, u8) {
    let trimmed = text.trim_start();
    if trimmed.starts_with('#') {
        return (vec![(0, text.len(), TokKind::Keyword)], SUBSTATE_NORMAL);
    }
    if trimmed.starts_with('>') || trimmed.starts_with("- ") || trimmed.starts_with("* ") {
        return (vec![(0, text.len() - trimmed.len() + 2.min(trimmed.len()), TokKind::Type)], SUBSTATE_NORMAL);
    }
    let mut toks = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0;
    while i < n {
        if bytes[i] == b'`' {
            let end = scan_quoted(text, i, b'`');
            toks.push((i, end - i, TokKind::String));
            i = end;
            continue;
        }
        i += next_char_len(text, i);
    }
    (toks, SUBSTATE_NORMAL)
}

#[inline]
fn next_char_len(text: &str, i: usize) -> usize {
    text[i..].chars().next().map(|c| c.len_utf8()).unwrap_or(1)
}

fn matches_line_comment(text: &str, i: usize, pat: &str, case_insensitive: bool) -> bool {
    if pat.is_empty() {
        return false;
    }
    let rest = &text[i..];
    if rest.len() < pat.len() {
        return false;
    }
    if pat.as_bytes()[0].is_ascii_alphabetic() && i > 0 {
        let prev = text.as_bytes()[i - 1];
        if prev.is_ascii_alphanumeric() || prev == b'_' {
            return false;
        }
    }
    if case_insensitive {
        rest.is_char_boundary(pat.len()) && rest[..pat.len()].eq_ignore_ascii_case(pat)
    } else {
        rest.starts_with(pat)
    }
}

pub fn tokenize_code_line(text: &str, lang_id: usize, prev_substate: u8) -> (Vec<(usize, usize, TokKind)>, u8) {
    let specs = lang_specs();
    if lang_id == 0 || lang_id >= specs.len() {
        return (
            if text.is_empty() { vec![] } else { vec![(0, text.len(), TokKind::Plain)] },
            SUBSTATE_NORMAL,
        );
    }
    let spec = &specs[lang_id];
    match spec.mode {
        LangMode::Html => return tokenize_html(text, prev_substate),
        LangMode::Css => return tokenize_css(text, prev_substate),
        LangMode::Json => return tokenize_json(text, prev_substate),
        LangMode::Yaml | LangMode::Toml => return tokenize_yaml_or_toml(text, spec.mode),
        LangMode::Diff => return tokenize_diff(text),
        LangMode::Dockerfile => return tokenize_dockerfile(text, spec),
        LangMode::Makefile => return tokenize_makefile(text, spec),
        LangMode::Latex => return tokenize_latex(text),
        LangMode::Http => return tokenize_http(text),
        LangMode::Markdown => return tokenize_markdown_snippet(text),
        LangMode::Code => {}
    }

    static PREPROC_RE: OnceLock<Regex> = OnceLock::new();
    static INCLUDE_HDR_RE: OnceLock<Regex> = OnceLock::new();
    static DEC_RE: OnceLock<Regex> = OnceLock::new();
    static PY_PREF_RE: OnceLock<Regex> = OnceLock::new();
    static VAR_RE: OnceLock<Regex> = OnceLock::new();
    static NUM_RE: OnceLock<Regex> = OnceLock::new();
    static IDENT_RE: OnceLock<Regex> = OnceLock::new();
    static HYPHEN_IDENT_RE: OnceLock<Regex> = OnceLock::new();

    let preproc_re = PREPROC_RE.get_or_init(|| Regex::new(r"^(\s*)(#[ \t]*[A-Za-z_]\w*)").unwrap());
    let include_hdr_re = INCLUDE_HDR_RE.get_or_init(|| Regex::new(r#"^[ \t]*(<[^>\n]+>|"[^"\n]+")"#).unwrap());
    let dec_re = DEC_RE.get_or_init(|| Regex::new(r"^(\s*)(@[A-Za-z_][\w.]*)").unwrap());
    let py_pref_re = PY_PREF_RE.get_or_init(|| Regex::new(r#"^[fFrRbBuU]{1,2}["']"#).unwrap());
    let var_re = VAR_RE.get_or_init(|| Regex::new(r"^\$(?:\{[^}\n]+\}|[A-Za-z_]\w*|[0-9@#?*!$-])").unwrap());
    let num_re = NUM_RE.get_or_init(|| {
        Regex::new(r"^(?:0[xX][0-9a-fA-F_]+|0[bB][01_]+|0[oO][0-7_]+|\d[\d_]*(?:\.[\d_]*)?(?:[eE][+-]?\d+)?|\.\d+(?:[eE][+-]?\d+)?)[uUlLfF]*").unwrap()
    });
    let ident_re = IDENT_RE.get_or_init(|| Regex::new(r"^[A-Za-z_]\w*[!?]?").unwrap());
    let hyphen_ident_re = HYPHEN_IDENT_RE.get_or_init(|| Regex::new(r"^[A-Za-z_][A-Za-z0-9_-]*[!?]?").unwrap());

    let has_block = !spec.block_comment_open.is_empty() && !spec.block_comment_close.is_empty();

    let mut tokens = Vec::new();
    let bytes = text.as_bytes();
    let n = bytes.len();
    let mut i = 0usize;
    let mut substate = prev_substate;

    if substate == SUBSTATE_BLOCK_COMMENT && has_block {
        if let Some(end) = text.find(spec.block_comment_close) {
            let total = end + spec.block_comment_close.len();
            tokens.push((0, total, TokKind::Comment));
            i = total;
            substate = SUBSTATE_NORMAL;
        } else {
            return (if n == 0 { vec![] } else { vec![(0, n, TokKind::Comment)] }, SUBSTATE_BLOCK_COMMENT);
        }
    } else if (substate == SUBSTATE_PY_TRIPLE_DOUBLE || substate == SUBSTATE_PY_TRIPLE_SINGLE) && spec.triple_strings {
        let delim = if substate == SUBSTATE_PY_TRIPLE_DOUBLE { "\"\"\"" } else { "'''" };
        if let Some(end) = text.find(delim) {
            tokens.push((0, end + 3, TokKind::String));
            i = end + 3;
            substate = SUBSTATE_NORMAL;
        } else {
            return (if n == 0 { vec![] } else { vec![(0, n, TokKind::String)] }, substate);
        }
    }

    if i == 0 && spec.c_preproc {
        if let Some(caps) = preproc_re.captures(text) {
            let p = caps.get(2).unwrap();
            tokens.push((p.start(), p.as_str().len(), TokKind::Preproc));
            i = p.end();
            let dir_clean: String = p.as_str().chars().filter(|c| !c.is_whitespace()).collect();
            if dir_clean.eq_ignore_ascii_case("#include") || dir_clean.eq_ignore_ascii_case("#import") {
                if let Some(hcaps) = include_hdr_re.captures(&text[i..]) {
                    let h = hcaps.get(1).unwrap();
                    tokens.push((i + h.start(), h.as_str().len(), TokKind::String));
                    i += h.end();
                }
            }
        }
    }

    if i == 0 && spec.decorators {
        if let Some(caps) = dec_re.captures(text) {
            let d = caps.get(2).unwrap();
            tokens.push((d.start(), d.as_str().len(), TokKind::Preproc));
            i = d.end();
        }
    }

    while i < n {
        let ch = bytes[i];

        // Check block comment BEFORE line comment so --[[, #=, #[, #[[, ### take priority
        if has_block && text[i..].starts_with(spec.block_comment_open) {
            let open_len = spec.block_comment_open.len();
            if let Some(end) = text[i + open_len..].find(spec.block_comment_close) {
                let total = open_len + end + spec.block_comment_close.len();
                tokens.push((i, total, TokKind::Comment));
                i += total;
                continue;
            }
            tokens.push((i, n - i, TokKind::Comment));
            return (tokens, SUBSTATE_BLOCK_COMMENT);
        }
        if matches_line_comment(text, i, spec.line_comment, spec.case_insensitive)
            || matches_line_comment(text, i, spec.line_comment_alt, spec.case_insensitive)
        {
            tokens.push((i, n - i, TokKind::Comment));
            break;
        }
        if spec.decorators && ch == b'@' {
            if let Some(m) = dec_re.find(&text[i..]) {
                tokens.push((i, m.end(), TokKind::Preproc));
                i += m.end();
                continue;
            }
        }
        if spec.triple_strings && matches!(ch, b'f' | b'F' | b'r' | b'R' | b'b' | b'B' | b'u' | b'U') {
            if let Some(pm) = py_pref_re.find(&text[i..]) {
                let q_pos = i + pm.end() - 1;
                if text[q_pos..].starts_with("\"\"\"") || text[q_pos..].starts_with("'''") {
                    let delim = &text[q_pos..q_pos + 3];
                    if let Some(end) = text[q_pos + 3..].find(delim) {
                        let total = (q_pos + 3 + end + 3) - i;
                        tokens.push((i, total, TokKind::String));
                        i += total;
                        continue;
                    }
                    tokens.push((i, n - i, TokKind::String));
                    return (
                        tokens,
                        if delim == "\"\"\"" { SUBSTATE_PY_TRIPLE_DOUBLE } else { SUBSTATE_PY_TRIPLE_SINGLE },
                    );
                }
                let end = scan_quoted(text, q_pos, bytes[q_pos]);
                tokens.push((i, end - i, TokKind::String));
                i = end;
                continue;
            }
        }
        if spec.triple_strings && (text[i..].starts_with("\"\"\"") || text[i..].starts_with("'''")) {
            let delim = &text[i..i + 3];
            if let Some(end) = text[i + 3..].find(delim) {
                let total = end + 6;
                tokens.push((i, total, TokKind::String));
                i += total;
                continue;
            }
            tokens.push((i, n - i, TokKind::String));
            return (
                tokens,
                if delim == "\"\"\"" { SUBSTATE_PY_TRIPLE_DOUBLE } else { SUBSTATE_PY_TRIPLE_SINGLE },
            );
        }
        if ch == b'"' || (ch == b'\'' && spec.single_strings) || (ch == b'`' && spec.backtick_strings) {
            let end = scan_quoted(text, i, ch);
            tokens.push((i, end - i, TokKind::String));
            i = end;
            continue;
        }
        if spec.dollar_vars && ch == b'$' {
            if let Some(vm) = var_re.find(&text[i..]) {
                let raw = vm.as_str();
                let low = raw.to_ascii_lowercase();
                let lookup = if spec.case_insensitive { low.as_str() } else { raw };
                let kind = if spec.constants.contains(lookup) { TokKind::Constant } else { TokKind::Variable };
                tokens.push((i, vm.end(), kind));
                i += vm.end();
                continue;
            }
        }
        if ch.is_ascii_digit() || (ch == b'.' && i + 1 < n && bytes[i + 1].is_ascii_digit()) {
            if let Some(nm) = num_re.find(&text[i..]) {
                if nm.end() > 0 {
                    tokens.push((i, nm.end(), TokKind::Number));
                    i += nm.end();
                    continue;
                }
            }
        }
        if ch.is_ascii_alphabetic() || ch == b'_' {
            let re = if spec.hyphen_idents { hyphen_ident_re } else { ident_re };
            if let Some(im) = re.find(&text[i..]) {
                let word = im.as_str();
                let end = i + im.end();
                let low = word.to_ascii_lowercase();
                let lookup = if spec.case_insensitive { low.as_str() } else { word };
                let kind = if spec.keywords.contains(lookup) {
                    Some(TokKind::Keyword)
                } else if spec.constants.contains(lookup) {
                    Some(TokKind::Constant)
                } else if spec.types.contains(lookup) {
                    Some(TokKind::Type)
                } else if spec.builtins.contains(lookup) {
                    Some(TokKind::Builtin)
                } else {
                    let mut j = end;
                    while j < n && (bytes[j] == b' ' || bytes[j] == b'\t') {
                        j += 1;
                    }
                    if j < n && bytes[j] == b'(' {
                        Some(TokKind::Function)
                    } else {
                        None
                    }
                };
                if let Some(k) = kind {
                    tokens.push((i, end - i, k));
                }
                i = end;
                continue;
            }
        }
        i += next_char_len(text, i);
    }

    (tokens, substate)
}

pub fn escape_html(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match ch {
            '&' => out.push_str("&amp;"),
            '<' => out.push_str("&lt;"),
            '>' => out.push_str("&gt;"),
            '"' => out.push_str("&quot;"),
            _ => out.push(ch),
        }
    }
    out
}

fn render_spans(line: &str, spans: &[(usize, usize, &'static str)]) -> String {
    let mut out = String::with_capacity(line.len() + spans.len() * 24);
    let mut pos = 0usize;
    for &(start, len, cls) in spans {
        if start < pos || start + len > line.len() || len == 0 {
            continue;
        }
        if start > pos {
            out.push_str(&escape_html(&line[pos..start]));
        }
        out.push_str("<span class=\"");
        out.push_str(cls);
        out.push_str("\">");
        out.push_str(&escape_html(&line[start..start + len]));
        out.push_str("</span>");
        pos = start + len;
    }
    if pos < line.len() {
        out.push_str(&escape_html(&line[pos..]));
    }
    out
}

fn render_line_with_classes(line: &str, mut classes: Vec<(usize, usize, &'static str)>, spell_spans: &[(usize, usize)]) -> String {
    // Build per-byte style lookup (safe because all token/spell boundaries are UTF-8 char boundaries)
    if classes.is_empty() && spell_spans.is_empty() {
        return escape_html(line);
    }
    classes.sort_by_key(|&(s, _, _)| s);
    let mut points: Vec<usize> = vec![0, line.len()];
    for &(s, l, _) in &classes {
        if s <= line.len() && s + l <= line.len() {
            points.push(s);
            points.push(s + l);
        }
    }
    for &(s, l) in spell_spans {
        if s <= line.len() && s + l <= line.len() {
            points.push(s);
            points.push(s + l);
        }
    }
    points.sort_unstable();
    points.dedup();

    let mut out = String::with_capacity(line.len() + 64);
    for w in points.windows(2) {
        let a = w[0];
        let b = w[1];
        if a >= b {
            continue;
        }
        let mut cls: Option<&'static str> = None;
        for &(s, l, c) in &classes {
            if s <= a && b <= s + l {
                cls = Some(c);
            }
        }
        let is_err = spell_spans.iter().any(|&(s, l)| s <= a && b <= s + l);
        let escaped = escape_html(&line[a..b]);
        match (cls, is_err) {
            (Some(c), true) => {
                out.push_str("<span class=\"");
                out.push_str(c);
                out.push_str(" spell-err\">");
                out.push_str(&escaped);
                out.push_str("</span>");
            }
            (Some(c), false) => {
                out.push_str("<span class=\"");
                out.push_str(c);
                out.push_str("\">");
                out.push_str(&escaped);
                out.push_str("</span>");
            }
            (None, true) => {
                out.push_str("<span class=\"spell-err\">");
                out.push_str(&escaped);
                out.push_str("</span>");
            }
            (None, false) => out.push_str(&escaped),
        }
    }
    out
}

/// Returns whether the line containing byte offset `cursor_pos` is inside a non-prose block
/// (fenced code block, display math `$$`, or YAML frontmatter `---`).
pub fn is_cursor_in_non_prose(text: &str, cursor_pos: usize) -> bool {
    let mut in_frontmatter = false;
    let mut in_math = false;
    let mut fence: Option<(char, usize)> = None;
    let mut offset = 0usize;

    for (line_idx, raw_line) in text.split('\n').enumerate() {
        let line_end = offset + raw_line.len();
        let line = raw_line.trim_end_matches('\r');
        let stripped = line.trim();

        let non_prose = if line_idx == 0 && stripped == "---" {
            in_frontmatter = true;
            true
        } else if in_frontmatter {
            if stripped == "---" || stripped == "..." {
                in_frontmatter = false;
            }
            true
        } else if let Some((fc, fl)) = fence {
            if is_fence_close(line, fc, fl) {
                fence = None;
            }
            true
        } else if in_math {
            if stripped == "$$" {
                in_math = false;
            }
            true
        } else if let Some(opened) = parse_fence_open(line) {
            fence = Some((opened.fence_char, opened.fence_len));
            true
        } else if stripped == "$$" {
            in_math = true;
            true
        } else {
            false
        };

        if cursor_pos <= line_end {
            return non_prose;
        }
        offset = line_end + 1;
    }
    false
}

/// Context at the end of a line; unchanged suffixes are reusable when context agrees.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum HtmlBlock { Normal(u8), Style(u8), Script(u8) }

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct LineState {
    in_frontmatter: bool,
    in_math: bool,
    fence: Option<(char, usize, usize, u8)>,
    html: HtmlBlock,
}
impl Default for LineState {
    fn default() -> Self {
        Self { in_frontmatter: false, in_math: false, fence: None, html: HtmlBlock::Normal(SUBSTATE_NORMAL) }
    }
}
impl LineState {
    fn markdown_line(&mut self, raw_line: &str, line_idx: usize, spell: Option<&SpellChecker>) -> String {
    static MD_HEADING: OnceLock<Regex> = OnceLock::new();
    static MD_LIST: OnceLock<Regex> = OnceLock::new();
    static MD_BOLD: OnceLock<Regex> = OnceLock::new();
    static MD_CODE: OnceLock<Regex> = OnceLock::new();
    static MD_LINK: OnceLock<Regex> = OnceLock::new();
    static MD_TAG: OnceLock<Regex> = OnceLock::new();

    let md_heading = MD_HEADING.get_or_init(|| Regex::new(r"^#{1,6}\s+.*").unwrap());
    let md_list = MD_LIST.get_or_init(|| Regex::new(r"^\s*(?:[-*+] |\d+\. |>).*").unwrap());
    let md_bold = MD_BOLD.get_or_init(|| Regex::new(r"\*\*.+?\*\*|__.+?__").unwrap());
    let md_code = MD_CODE.get_or_init(|| Regex::new(r"``.+?``|`[^`]+`").unwrap());
    let md_link = MD_LINK.get_or_init(|| Regex::new(r"!?\[[^\]]*\]\([^)]*\)").unwrap());
    let md_tag = MD_TAG.get_or_init(|| Regex::new(r"</?[^>]+>").unwrap());

        let mut out = String::new();
        let line = raw_line.trim_end_matches('\r');
        let stripped = line.trim();

        if line_idx == 0 && stripped == "---" {
            self.in_frontmatter = true;
            out.push_str(&render_spans(line, &[(0, line.len(), "md-meta")]));
            return out;
        }
        if self.in_frontmatter {
            if stripped == "---" || stripped == "..." {
                self.in_frontmatter = false;
            }
            out.push_str(&render_spans(line, &[(0, line.len(), "md-meta")]));
            return out;
        }
        if let Some((fc, fl, lang_id, substate)) = self.fence {
            if is_fence_close(line, fc, fl) {
                self.fence = None;
                out.push_str(&render_spans(line, &[(0, line.len(), TokKind::Fence.css_class())]));
            } else {
                let (toks, next_sub) = tokenize_code_line(line, lang_id, substate);
                self.fence = Some((fc, fl, lang_id, next_sub));
                let spans: Vec<(usize, usize, &'static str)> =
                    toks.into_iter().map(|(s, l, k)| (s, l, k.css_class())).collect();
                out.push_str(&render_spans(line, &spans));
            }
            return out;
        }
        if self.in_math {
            if stripped == "$$" {
                self.in_math = false;
            }
            out.push_str(&render_spans(line, &[(0, line.len(), "md-meta")]));
            return out;
        }
        if let Some(opened) = parse_fence_open(line) {
            let lang_id = resolve_lang_id(&opened.raw_lang);
            self.fence = Some((opened.fence_char, opened.fence_len, lang_id, SUBSTATE_NORMAL));
            let mut spans = vec![(
                opened.marker_span.0,
                opened.marker_span.1 - opened.marker_span.0,
                TokKind::Fence.css_class(),
            )];
            if let Some((ls, le)) = opened.lang_span {
                spans.push((ls, le - ls, TokKind::FenceLang.css_class()));
                if le < line.len() {
                    spans.push((le, line.len() - le, TokKind::Fence.css_class()));
                }
            }
            out.push_str(&render_spans(line, &spans));
            return out;
        }
        if stripped == "$$" {
            self.in_math = true;
            out.push_str(&render_spans(line, &[(0, line.len(), "md-meta")]));
            return out;
        }

        // Normal Markdown prose line
        let mut classes: Vec<(usize, usize, &'static str)> = Vec::new();
        for (re, cls) in [
            (md_heading, "md-h"),
            (md_list, "md-list"),
            (md_bold, "md-bold"),
            (md_code, "md-code"),
            (md_link, "md-link"),
            (md_tag, "md-tag"),
        ] {
            for m in re.find_iter(line) {
                classes.push((m.start(), m.end() - m.start(), cls));
            }
        }
        let spell_spans: Vec<(usize, usize)> = spell
            .map(|sp| sp.find_misspelled(line).into_iter().map(|(s, l, _)| (s, l)).collect())
            .unwrap_or_default();
        out.push_str(&render_line_with_classes(line, classes, &spell_spans));
        out
    }
    fn html_line(&mut self, raw_line: &str) -> String {
    static CLOSE_STYLE: OnceLock<Regex> = OnceLock::new();
    static CLOSE_SCRIPT: OnceLock<Regex> = OnceLock::new();
    static SRC_ATTR: OnceLock<Regex> = OnceLock::new();
    let close_style = CLOSE_STYLE.get_or_init(|| Regex::new(r"(?i)</style\s*>").unwrap());
    let close_script = CLOSE_SCRIPT.get_or_init(|| Regex::new(r"(?i)</script\s*>").unwrap());
    let src_attr = SRC_ATTR.get_or_init(|| Regex::new(r"(?i)\bsrc\s*=").unwrap());

        let mut out = String::new();
        let css_id = resolve_lang_id("css");
        let js_id = resolve_lang_id("javascript");
        let line = raw_line.trim_end_matches('\r');
        match self.html {
            HtmlBlock::Style(sub) => {
                if let Some(m) = close_style.find(line) {
                    let (toks, _) = tokenize_code_line(&line[..m.start()], css_id, sub);
                    let mut spans: Vec<(usize, usize, &'static str)> =
                        toks.into_iter().map(|(s, l, k)| (s, l, k.css_class())).collect();
                    spans.push((m.start(), m.end() - m.start(), TokKind::Keyword.css_class()));
                    out.push_str(&render_spans(line, &spans));
                    self.html = HtmlBlock::Normal(SUBSTATE_NORMAL);
                } else {
                    let (toks, next_sub) = tokenize_code_line(line, css_id, sub);
                    let spans: Vec<(usize, usize, &'static str)> =
                        toks.into_iter().map(|(s, l, k)| (s, l, k.css_class())).collect();
                    out.push_str(&render_spans(line, &spans));
                    self.html = HtmlBlock::Style(next_sub);
                }
            }
            HtmlBlock::Script(sub) => {
                if let Some(m) = close_script.find(line) {
                    let (toks, _) = tokenize_code_line(&line[..m.start()], js_id, sub);
                    let mut spans: Vec<(usize, usize, &'static str)> =
                        toks.into_iter().map(|(s, l, k)| (s, l, k.css_class())).collect();
                    spans.push((m.start(), m.end() - m.start(), TokKind::Keyword.css_class()));
                    out.push_str(&render_spans(line, &spans));
                    self.html = HtmlBlock::Normal(SUBSTATE_NORMAL);
                } else {
                    let (toks, next_sub) = tokenize_code_line(line, js_id, sub);
                    let spans: Vec<(usize, usize, &'static str)> =
                        toks.into_iter().map(|(s, l, k)| (s, l, k.css_class())).collect();
                    out.push_str(&render_spans(line, &spans));
                    self.html = HtmlBlock::Script(next_sub);
                }
            }
            HtmlBlock::Normal(sub) => {
                let (toks, next_sub) = tokenize_html(line, sub);
                let spans: Vec<(usize, usize, &'static str)> =
                    toks.into_iter().map(|(s, l, k)| (s, l, k.css_class())).collect();
                out.push_str(&render_spans(line, &spans));
                self.html = HtmlBlock::Normal(next_sub);
                if next_sub == SUBSTATE_NORMAL {
                    for m in html_tag_re().find_iter(line) {
                        let tok = m.as_str();
                        if tok.starts_with("</") || tok.ends_with("/>") || tok.starts_with("<!") {
                            continue;
                        }
                        if let Some(tn) = html_tag_name_re().captures(tok).and_then(|c| c.get(1)) {
                            let tag = tn.as_str().to_ascii_lowercase();
                            if tag == "style" && close_style.find(&line[m.end()..]).is_none() {
                                self.html = HtmlBlock::Style(SUBSTATE_NORMAL);
                            } else if tag == "script"
                                && !src_attr.is_match(tok)
                                && close_script.find(&line[m.end()..]).is_none()
                            {
                                self.html = HtmlBlock::Script(SUBSTATE_NORMAL);
                            }
                        }
                    }
                }
            }
        }
        out
    }
}

#[derive(Clone)]
struct CachedLine { source: String, rendered: String, after: LineState }

#[derive(Default)]
pub struct HighlightCache {
    lines: Vec<CachedLine>,
    html_mode: bool,
    pub generation: u64,
    pub tokenized_lines: usize,
}

#[derive(serde::Serialize)]
pub struct HighlightPatch {
    pub start: usize,
    pub delete: usize,
    pub lines: Vec<String>,
    pub total: usize,
}

impl HighlightCache {
    pub fn clear(&mut self) { self.lines.clear(); self.generation += 1; }

    pub fn update(&mut self, source: &str, html_mode: bool, spell: Option<&SpellChecker>) -> HighlightPatch {
        if self.html_mode != html_mode { self.clear(); self.html_mode = html_mode; }
        let new: Vec<&str> = source.split('\n').collect();
        let old_len = self.lines.len();
        let mut prefix = 0;
        while prefix < new.len().min(old_len) && self.lines[prefix].source == new[prefix] { prefix += 1; }
        let mut suffix = 0;
        while suffix < (new.len() - prefix).min(old_len - prefix)
            && self.lines[old_len-1-suffix].source == new[new.len()-1-suffix] { suffix += 1; }
        let mut context = if prefix == 0 { LineState::default() } else { self.lines[prefix-1].after };
        let mut replacement = Vec::new();
        let mut idx = prefix;
        self.tokenized_lines = 0;
        while idx < new.len() {
            if suffix > 0 && idx >= new.len()-suffix {
                let old_idx = old_len - (new.len()-idx);
                let before = if old_idx == 0 { LineState::default() } else { self.lines[old_idx-1].after };
                // First-line front matter has special semantics.
                if context == before && (idx == 0) == (old_idx == 0) { break; }
            }
            let rendered = if html_mode { context.html_line(new[idx]) }
                           else { context.markdown_line(new[idx], idx, spell) };
            replacement.push(CachedLine { source: new[idx].to_string(), rendered, after: context });
            self.tokenized_lines += 1;
            idx += 1;
        }
        let delete_end = old_len - (new.len()-idx);
        let patch_lines = replacement.iter().map(|l| l.rendered.clone()).collect();
        self.lines.splice(prefix..delete_end, replacement);
        self.generation += 1;
        HighlightPatch { start: prefix, delete: delete_end-prefix, lines: patch_lines, total: new.len() }
    }

    pub fn full_html(&self) -> String {
        let mut out = self.lines.iter().map(|l| l.rendered.as_str()).collect::<Vec<_>>().join("\n");
        if self.lines.len() > 1 && self.lines.last().is_some_and(|l| l.source.is_empty()) { out.push(' '); }
        out
    }
}

/// Fresh rendering remains available for tests, snapshots, and non-editor callers.
#[cfg(test)]
pub fn highlight_document_html(source: &str, is_html_mode: bool, spell: Option<&SpellChecker>) -> String {
    let mut cache = HighlightCache::default();
    cache.update(source, is_html_mode, spell);
    cache.full_html()
}

#[cfg(test)]
mod incremental_tests {
    use super::*;
    #[test]
    fn incremental_matches_fresh_across_context_and_line_changes() {
        let cases = ["", "\n", "# Title\n\ntext", "---\ntitle: test\n---\ntext", "intro\n---\ntitle: test\n---\ntext", "```python\nvalue = 1\n```\ntail", "```python\nvalue = 2\n```\ntail", "```python\nvalue = 2\ntail", "<script>\n/* comment\nend */\nlet x = 1;\n</script>\n<p>end</p>", "<script>\nlet x = 1;\n</script>\n<p>end</p>", "$$\nx^2\n$$\ntail", "one\n\n", "one\n", "one", ""];
        for mode in [false, true] {
            for first in cases {
                for next in cases {
                    let mut cache = HighlightCache::default();
                    cache.update(first, mode, None);
                    cache.update(next, mode, None);
                    assert_eq!(cache.full_html(), highlight_document_html(next, mode, None), "{first:?} -> {next:?}, html={mode}");
                }
            }
        }
    }
    #[test]
    fn a_local_edit_only_tokenizes_the_changed_line() {
        let text = "ordinary text\n".repeat(20000);
        let mut cache = HighlightCache::default();
        cache.update(&text, false, None);
        let mut changed = text.clone();
        changed.replace_range(140000..140008, "modified");
        let patch = cache.update(&changed, false, None);
        assert_eq!(cache.tokenized_lines, 1);
        assert_eq!(patch.lines.len(), 1);
        assert_eq!(cache.full_html(), highlight_document_html(&changed, false, None));
    }
}
