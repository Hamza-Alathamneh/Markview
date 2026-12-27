//! One pass over Markdown or HTML for the source outline and fold gutter.
//! All offsets sent to WebKit count UTF-16 code units, including newlines.
use crate::syntax::{is_fence_close, parse_fence_open};
use serde::Serialize;
use std::collections::HashMap;

#[derive(Clone, Debug, Default, Serialize)]
pub struct Structure {
    folds: Vec<Fold>,
    headings: Vec<Heading>,
}

#[derive(Clone, Debug, Serialize)]
struct Heading {
    start: usize,
    level: usize,
    label: String,
}

#[derive(Clone, Debug, Serialize)]
struct Fold {
    start: usize,
    from: usize,
    to: usize,
    end: usize,
    line: usize,
    last: usize,
    label: String,
}

#[derive(Clone, Copy)]
struct Open<'a> {
    start: usize,
    line: usize,
    token: &'a str,
}

impl Structure {
    fn finish(&mut self, open: Open, last: usize, end: usize, suffix: usize) {
        if last == open.line { return; }
        let label = match open.token {
            "<!--" | "<![CDATA[" => open.token.to_owned(),
            t if t.starts_with('`') => "inline code".into(),
            t => format!("{t}>"),
        };
        self.folds.push(Fold {
            start: open.start, from: open.start + open.token.len(),
            end, to: end - suffix, line: open.line, last, label,
        });
    }

    fn heading(&mut self, row: &str, offset: usize) {
        let text = row.trim_start_matches(' ');
        if self.headings.len() >= 500 || row.len() - text.len() > 3 { return; }
        let rest = text.trim_start_matches('#');
        let level = text.len() - rest.len();
        if !(1..=6).contains(&level) || !rest.starts_with([' ', '\t']) { return; }
        let title: String = rest.chars().take(250).collect();
        let title = title.trim();
        let trimmed = title.trim_end_matches('#');
        let label = if trimmed.ends_with([' ', '\t']) { trimmed.trim_end() } else { title };
        if !label.is_empty() {
            self.headings.push(Heading { start: offset, level, label: label.to_owned() });
        }
    }
}

#[derive(Default)]
pub struct Fences(Option<(char, usize)>);

impl Fences {
    /// Opening and closing lines belong to the example as well.
    pub fn contains(&mut self, row: &str) -> bool {
        let mut text = row.trim_start_matches([' ', '\t']);
        while let Some(inner) = text.strip_prefix('>') {
            text = inner.trim_start_matches([' ', '\t']);
        }
        if let Some((ch, len)) = self.0 {
            if text.starts_with(ch) && is_fence_close(text, ch, len) { self.0 = None; }
            return true;
        }
        if text.starts_with(['`', '~']) {
            if let Some(marker) = parse_fence_open(text) {
                self.0 = Some((marker.fence_char, marker.fence_len));
            }
        }
        self.0.is_some()
    }
}

fn tag_name(token: &str) -> &str {
    token.trim_start_matches('<').trim_start_matches('/')
}

fn is_void(name: &str) -> bool {
    matches!(name, "area" | "base" | "br" | "col" | "embed" | "hr" | "img" |
        "input" | "link" | "meta" | "param" | "source" | "track" | "wbr")
}

pub fn analyze(source: &str, html: bool) -> Structure {
    let mut result = Structure::default();
    let mut fences = Fences::default();
    let mut stack: Vec<Open> = Vec::new();
    // Track the nearest opening of each name. Unmatched closing tags must
    // not repeatedly walk a long stack of unrelated open tags.
    let mut indices: HashMap<String, Vec<usize>> = HashMap::new();
    let mut raw = None::<String>;
    let mut comment = None::<(Open, &str)>;
    let mut tag = None::<Open>;
    let mut quote = 0;
    let mut ticks = None::<Open>;
    let mut offset = 0;

    for (line, row) in source.split('\n').enumerate() {
        let base = offset;
        offset += row.encode_utf16().count() + 1;
        if !html && comment.is_none() && tag.is_none() && raw.is_none() {
            if fences.contains(row) {
                ticks = None;
                continue;
            }
            if row.trim().is_empty() { ticks = None; }
            if ticks.is_none() { result.heading(row, base); }
        }
        let bytes = row.as_bytes();
        let mut i = 0;
        let (mut prev, mut units) = (0, base);
        // Count each UTF-8 segment once even on very long, densely tagged rows.
        let mut position = |at: usize| {
            units += row[prev..at].encode_utf16().count();
            prev = at;
            units
        };
        while i < bytes.len() {
            if let Some((open, close)) = comment {
                let Some(end) = row[i..].find(close) else { break };
                i += end + close.len();
                result.finish(open, line, position(i), close.len());
                comment = None;
                continue;
            }
            if let Some(open) = tag {
                let ch = bytes[i];
                i += 1;
                if quote != 0 {
                    if ch == quote { quote = 0; }
                } else if matches!(ch, b'"' | b'\'') {
                    quote = ch;
                } else if ch == b'>' {
                    tag = None;
                    let name = tag_name(open.token).to_ascii_lowercase();
                    let short = i >= 2 && bytes[i-2] == b'/';
                    if open.token.starts_with("</") {
                        raw = None;
                        if let Some(&index) = indices.get(&name).and_then(|v| v.last()) {
                            result.finish(stack[index], line, position(i), 1);
                            for entry in stack.drain(index..) {
                                let key = tag_name(entry.token).to_ascii_lowercase();
                                let entries = indices.get_mut(&key).unwrap();
                                entries.pop();
                                if entries.is_empty() { indices.remove(&key); }
                            }
                        }
                    } else if short || is_void(&name) {
                        result.finish(open, line, position(i), if short { 2 } else { 1 });
                    } else {
                        if matches!(name.as_str(), "script" | "style" | "textarea" | "title") {
                            raw = Some(name.clone());
                        }
                        indices.entry(name).or_default().push(stack.len());
                        stack.push(open);
                    }
                }
                continue;
            }
            let Some(next) = row[i..].find(['<', '`']) else { break };
            i += next;
            let start = i;
            let tail = &row[i..];
            i += 1;
            if !html && ticks.is_none() && row[..start].bytes().rev().take_while(|&b| b == b'\\').count() % 2 == 1 {
                continue;
            }
            if tail.starts_with('`') {
                while bytes.get(i) == Some(&b'`') { i += 1; }
                if !html && raw.is_none() {
                    if let Some(open) = ticks {
                        if open.token.len() == i-start {
                            result.finish(open, line, position(i), i-start);
                            ticks = None;
                        }
                    } else {
                        ticks = Some(Open { start: position(start), line, token: &row[start..i] });
                    }
                }
                continue;
            }
            if ticks.is_some() { continue; }
            if raw.is_none() && (tail.starts_with("<!--") || tail.starts_with("<![CDATA[")) {
                let (len, close) = if tail.starts_with("<!--") { (4,"-->") } else { (9,"]]>") };
                i = start+len;
                comment = Some((Open { start: position(start), line, token: &row[start..i] }, close));
                continue;
            }
            let closing = bytes.get(i) == Some(&b'/');
            if closing { i += 1; }
            if !bytes.get(i).is_some_and(u8::is_ascii_alphabetic) { continue; }
            while bytes.get(i).is_some_and(|b| b.is_ascii_alphanumeric() || b"_:.-".contains(b)) { i += 1; }
            if bytes.get(i).is_some_and(|b| !b.is_ascii_whitespace() && !b"/>".contains(b)) { continue; }
            let token = &row[start..i];
            if raw.as_ref().is_some_and(|name| !closing || !tag_name(token).eq_ignore_ascii_case(name)) {
                continue;
            }
            tag = Some(Open { start: position(start), line, token });
        }
    }
    result.folds.sort_unstable_by_key(|r| r.start);
    result
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn nested_folds_use_webkit_offsets() {
        let text = "🌿 <svg title='a > b'>\n<g>\n<g>\n<path\nd='✓'/>\n</g>\n</g>\n</svg>\n## End ###";
        let data = analyze(text, false);
        assert_eq!(data.folds.len(), 4);
        assert_eq!(data.folds[0].start, 3);
        assert_eq!(data.folds[3].label, "<path>");
        assert_eq!(data.headings[0].label, "End");
        assert_eq!(data.headings[0].start, text.split("## End").next().unwrap().encode_utf16().count());
        for r in data.folds {
            let units: Vec<_> = text.encode_utf16().collect();
            let label = String::from_utf16(&[&units[r.start..r.from], &units[r.to..r.end]].concat()).unwrap();
            assert_eq!(label.replace("/>", ">"), r.label);
        }
    }

    #[test]
    fn examples_are_opaque() {
        for marker in ["``", "```", "````", "~~~", "> ```"] {
            let text = format!("{marker}html\n<svg>\n# ignored\n</svg>\n{marker}\n# Kept\n`a\nb`");
            let data = analyze(&text, false);
            assert_eq!(data.headings.len(), 1);
            assert_eq!(data.folds.len(), 1);
            assert_eq!(data.folds[0].label, "inline code");
        }
    }

    #[test]
    fn ignore_tag_like_text() {
        let data = analyze("<SCRIPT>\n'<svg>\n</svg>'\n</script>\n<!--\n<x>\n</x>-->\n<p>one line</p>\n<div", true);
        assert_eq!(data.folds.len(), 2);
        assert_eq!(data.folds[0].label, "<SCRIPT>");
        assert_eq!(data.folds[1].label, "<!--");
    }
}
