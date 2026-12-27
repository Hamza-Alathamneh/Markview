//! Run the actual embedded adapter and Rust preview pipeline end to end.
use super::{support_dir, temp_dir};
use crate::renderer::render_crossnote;
use std::{fs, path::Path};

fn render(file: &Path, text: &str, theme: &str) -> String {
    render_crossnote(&support_dir(), text, file, theme, "", 12, "/asset/test",
        "http://127.0.0.1:9999/doc/test/", "/doc/test/", 0, "ABC").unwrap()
}

#[test]
fn preview_bundle_matches_provenance() {
    use sha2::{Digest, Sha256};
    let root = support_dir().join("vendor/crossnote");
    let meta: serde_json::Value = serde_json::from_slice(&fs::read(root.join("PROVENANCE.json")).unwrap()).unwrap();
    let digest = Sha256::digest(fs::read(root.join("engine.cjs")).unwrap());
    assert_eq!(format!("{digest:x}"), meta["engine_sha256"]);
}

#[test]
fn markdown_features_and_unsaved_text() {
    let dir = temp_dir("features");
    let file = dir.join("notes.md");
    fs::write(&file, "ORIGINAL ON DISK").unwrap();
    let html = render(&file, include_str!("../../tests/enhanced-demo.md"), "dark");
    for needle in ["class=\"katex\"", "class=\"mermaid\"", "<svg", "class=\"md-toc\"",
                   "class=\"footnote-ref\"", "class=\"token keyword", "<mark>highlighted text</mark>",
                   "<sub>2</sub>", "<sup>2</sup>", "border-radius: 12px", "/asset/test/",
                   "mermaid.min.js", "<base href=\"http://127.0.0.1:9999/doc/test/\">",
                   "script-src 'nonce-ABC'", "nonce=\"ABC\"", "--paper:#101827"] {
        assert!(html.contains(needle), "missing {needle}");
    }
    assert_eq!(fs::read_to_string(&file).unwrap(), "ORIGINAL ON DISK");
    assert!(!render(&file, "", "light").contains("ORIGINAL ON DISK"));
    let new = dir.join("new.md");
    assert!(render(&new, "# Unsaved new file", "light").contains("Unsaved new file"));
    assert!(!new.exists());
    let fences = "Use ``inline `code` `` here.\n\n``python\ndef add(a,b): return a+b\n``\n\n``c\nint main() {}\n``";
    let html = render(&file, fences, "dark");
    for needle in ["language-python", "language-c", "class=\"token keyword", "<code>inline `code`"] {
        assert!(html.contains(needle), "missing {needle}");
    }
}

#[test]
fn diagrams_math_and_callouts() {
    let dir = temp_dir("diagrams");
    let file = dir.join("notes.md");
    let diagram = "<div>\n<svg viewBox=\"0 0 30 20\"><rect width=\"30\" height=\"20\"/></svg>\n</div>";
    let md = format!("{diagram}\n\n> [!IMPORTANT]\n> Use `inline code`\n\n{diagram}\n\n>[!important]\n> More `code`\n\n### After diagrams");
    for (theme, color) in [("dark","#363d45"), ("light","#f0f0f0")] {
        let html = render(&file, &md, theme);
        assert_eq!(html.matches("<rect ").count(), 2);
        assert!(regex::Regex::new(r"<h3[^>]*>After diagrams\s*</h3>").unwrap().is_match(&html));
        assert_eq!(html.matches("data-callout=\"important\"").count(), 2);
        for needle in ["<code>inline code</code>", "<code>code</code>",
                       ".callout[data-callout=important]", "html body code{", &format!("background-color:{color}")] {
            assert!(html.contains(needle), "missing {needle}");
        }
    }
    let labels = "<div>\n<svg viewBox=\"0 0 100 80\">\n  <text>First$T</text>\n  <text y=\"205\" fill=\"#ffffff\">Middle</text>\n  <text>Last$48K</text>\n</svg>\n</div>";
    let example = "<svg><text>$raw$</text></svg>";
    let md = format!("Before $x^2$\n\n{labels}\n\nAfter $$y^2$$\n\n`{example}`\n\n```\n{example}\n```");
    let html = render(&file, &md, "dark");
    assert!(!html.contains("KaTeX parse error"));
    assert_eq!(html.matches("class=\"katex\"").count(), 2);
    for needle in ["First$T</text>", "Middle</text>", "Last$48K</text>"] {
        assert!(html.contains(needle), "missing {needle}");
    }
    assert_eq!(html.matches("&lt;svg&gt;&lt;text&gt;$raw$&lt;/text&gt;&lt;/svg&gt;").count(), 2);
}

#[test]
fn imports_links_and_script_policy() {
    let dir = temp_dir("import notes");
    let file = dir.join("notes.md");
    let part = dir.join("part.md");
    fs::write(&part, "## Imported heading\n\nIncluded text.").unwrap();
    let first = render(&file, "@import \"part.md\"\n", "dark");
    assert!(first.contains("Imported heading") && first.contains("Included text"));
    fs::write(&part, "## Updated import\nFresh external text.").unwrap();
    let updated = render(&file, "@import \"part.md\"\n", "dark");
    assert!(updated.contains("Fresh external text") && !updated.contains("Included text"));

    let nested = dir.join("nested");
    fs::create_dir(&nested).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink(&part, nested.join("alias.md")).unwrap();
    for path in ["../part.md", "alias.md"] {
        let html = render(&nested.join("test.md"), &format!("@import \"{path}\""), "dark");
        assert!(!html.contains("Fresh external text"));
    }

    let report = dir.join("report & notes.docx");
    fs::write(&report, "test document").unwrap();
    let url = url::Url::from_file_path(&report).unwrap();
    let absolute = report.to_str().unwrap().replace('\\', "/");
    let md = format!("[File](<{url}>)\n\n[Absolute](<{}>)\n\n[Relative](report%20%26%20notes.docx)\n\n[Unsafe](javascript:alert%281%29)", absolute);
    let html = render(&file, &md, "dark");
    let href = format!("href=\"/asset/test/{}\"", crate::html_preview::percent_encode(absolute.trim_start_matches('/')));
    assert_eq!(html.matches(&href).count(), 3);
    assert!(!html.contains("href=\"javascript:"));

    let unsafe_md = "<script>window.BAD=true</script><img src=\"local.png\" onerror=\"window.BAD=true\">\n\n```python {cmd=true}\nraise Exception(\"EXECUTED\")\n```";
    let html = render(&file, unsafe_md, "dark");
    assert!(!html.contains("window.BAD"));
    assert!(html.contains("Content-Security-Policy"));
}
