//! Normalize author input before it reaches the Crossnote worker. The editor
//! keeps the exact original bytes, including in code examples.
use crate::structure::Fences;
use crate::syntax::normalize_double_backtick_fences;
use regex::{Captures, Regex};
use std::sync::LazyLock;

static IMAGE: LazyLock<Regex> = LazyLock::new(||
    Regex::new(r"!\[([^\]\n]*)\]\(([^)\n]+)\)").unwrap());
static EXT: LazyLock<Regex> = LazyLock::new(||
    Regex::new(r"(?i)\.(?:png|jpe?g|gif|svg|webp|bmp|ico|avif)(?:[?#].*)?$").unwrap());
static TOKENS: LazyLock<Regex> = LazyLock::new(||
    Regex::new(r"(?i)`+|</?svg(?:[\s/][^<>]*)?>").unwrap());

fn image_path(dest: &str) -> Option<String> {
    let dest = dest.trim();
    if dest.starts_with('<') || dest.is_empty() { return None; }
    let scheme = dest.split_once(':').map(|(s,_)| s.to_ascii_lowercase());
    match scheme.as_deref() {
        Some("file") => {
            let url = url::Url::parse(dest).ok()?;
            let path = url.to_file_path().ok()?;
            let mut path = path.to_str()?.replace('\\', "/");
            if path.starts_with('/') && path.as_bytes().get(2) == Some(&b':') {
                path.remove(0);
            }
            if path.contains(['<','>','\n','\r','\0']) { return None; }
            Some(format!("<{path}>"))
        }
        Some("http" | "https" | "blob" | "data") => None,
        _ if dest.contains(['"', '\'']) => None,
        _ => {
            let posix = dest.replace('\\', "/");
            if posix.contains(char::is_whitespace) && (posix != dest || EXT.is_match(&posix)) {
                Some(format!("<{posix}>"))
            } else {
                (posix != dest).then_some(posix)
            }
        }
    }
}

fn images(out: &mut String, text: &str) {
    if !text.contains("![") { out.push_str(text); return; }
    out.push_str(&IMAGE.replace_all(text, |m: &Captures| match image_path(&m[2]) {
        Some(path) => format!("![{}]({path})", &m[1]),
        None => m[0].to_owned(),
    }));
}

// Crossnote's math parser otherwise pairs dollars across distinct SVG labels.
// Only encode complete diagrams, never an unmatched opening tag or literal code.
fn prose(out: &mut String, block: &str) {
    let mut depth = 0;
    let mut ticks = 0;
    let mut cursor = 0;
    let mut line_start = 0;
    let mut last = 0;
    for token in TOKENS.find_iter(block) {
        if let Some(pos) = block[last..token.start()].rfind('\n') {
            line_start = last + pos + 1;
            ticks = 0;
        }
        let tag = token.as_str();
        if tag.starts_with('`') {
            if depth == 0 && ticks == 0 {
                images(out, &block[cursor..token.start()]);
                cursor = token.start();
                ticks = tag.len();
            } else if ticks == tag.len() {
                out.push_str(&block[cursor..token.end()]);
                cursor = token.end();
                ticks = 0;
            }
        } else if ticks == 0 {
            if tag.starts_with("</") {
                if depth > 0 {
                    depth -= 1;
                    if depth == 0 {
                        out.push_str(&block[cursor..token.end()].replace('$', "&#36;"));
                        cursor = token.end();
                    }
                }
            } else if !tag.ends_with("/>") {
                if depth == 0 {
                    let line = &block[line_start..];
                    if line.starts_with("    ") || line.starts_with('\t') { continue; }
                    images(out, &block[cursor..token.start()]);
                    cursor = token.start();
                }
                depth += 1;
            }
        }
        last = token.end();
    }
    images(out, &block[cursor..]);
}

pub fn prepare(markdown: &str) -> String {
    let text = normalize_double_backtick_fences(markdown);
    if !text.contains("![") && !text.contains('$') { return text; }
    let mut out = String::with_capacity(text.len());
    let mut fences = Fences::default();
    let mut start = 0;
    let mut offset = 0;
    for row in text.split_inclusive('\n') {
        if fences.contains(row.trim_end_matches('\n')) {
            prose(&mut out, &text[start..offset]);
            out.push_str(row);
            start = offset + row.len();
        }
        offset += row.len();
    }
    prose(&mut out, &text[start..]);
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn images_and_examples() {
        #[cfg(unix)]
        let input = "![a](my file.png) ![b](file:///tmp/name%20here.jpg) ![c](dir\\a.png)";
        #[cfg(windows)]
        let input = "![a](my file.png) ![b](file:///C:/tmp/name%20here.jpg) ![c](dir\\a.png)";
        #[cfg(windows)]
        assert_eq!(prepare(input), "![a](<my file.png>) ![b](<C:/tmp/name here.jpg>) ![c](dir/a.png)");
        #[cfg(unix)]
        assert_eq!(prepare(input), "![a](<my file.png>) ![b](</tmp/name here.jpg>) ![c](dir/a.png)");
        let code = format!("`{input}`\n~~~markdown\n{input}\n~~~\n");
        assert_eq!(prepare(&code), code);
    }
    #[test]
    fn literal_dollars_only_in_complete_diagrams() {
        let input = "    <svg>$a$</svg>\n$x$ <svg><svg>$5</svg></svg>\n<svg>$unfinished";
        assert_eq!(prepare(input), input.replace("$5", "&#36;5"));
    }
}
