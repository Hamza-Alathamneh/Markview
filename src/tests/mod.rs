use super::*;
use crate::complete::{quick_fix, suggest};
use crate::html_preview::{prepare_html_document, rewrite_crossnote_html};
use crate::renderer::{render_basic_markdown, render_crossnote};
use crate::settings::{load_preferences_from, save_preferences_to, AppPreferences};
use crate::spell::SpellChecker;
use crate::syntax::{
    highlight_document_html, is_cursor_in_non_prose, normalize_double_backtick_fences,
    resolve_lang_id, tokenize_code_line, TokKind, SUBSTATE_BLOCK_COMMENT, SUBSTATE_NORMAL,
};
use std::io::{Read, Write};
use std::net::TcpStream;

fn support_dir() -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR"))
        .ancestors()
        .map(|dir| dir.join("markview-files"))
        .find(|dir| dir.is_dir())
        .expect("Markview support directory")
}

pub(crate) struct TestDir(PathBuf);

impl std::ops::Deref for TestDir {
    type Target = Path;
    fn deref(&self) -> &Path { &self.0 }
}

impl Drop for TestDir {
    fn drop(&mut self) { let _ = std::fs::remove_dir_all(&self.0); }
}

pub(crate) fn temp_dir(name: &str) -> TestDir {
    #[cfg(unix)]
    use std::os::unix::fs::DirBuilderExt;
    let id = generate_token().unwrap();
    let path = std::env::temp_dir().join(format!("markview-{name}-{id}"));
    #[cfg(unix)]
    std::fs::DirBuilder::new().mode(0o700).create(&path).unwrap();
    #[cfg(windows)]
    std::fs::create_dir(&path).unwrap();
    // Windows TEMP may contain an 8.3 alias while opened documents use long paths.
    TestDir(crate::state::canonicalize(path).unwrap())
}

#[cfg(target_os = "linux")]
mod browser;
mod enhanced;

#[test]
fn syntax_double_and_triple_backticks_python_and_c() {
    let src = concat!(
        "Use ``inline `code` `` normally.\n",
        "``python\n",
        "@app.route('/')\n",
        "def greet(name):\n",
        "    return f\"hi {name}\"  # note\n",
        "``\n",
        "``c\n",
        "#include <stdio.h>\n",
        "int main(void) {\n",
        "    /* multi\n",
        "       comment */\n",
        "    printf(\"%d\", 42);\n",
        "    return 0;\n",
        "}\n",
        "``\n",
    );
    let html = highlight_document_html(src, false, None);
    assert!(html.contains(r#"<span class="tok-flang">python</span>"#));
    assert!(html.contains(r#"<span class="tok-pre">@app.route</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">def</span>"#));
    assert!(html.contains(r#"<span class="tok-fn">greet</span>"#));
    assert!(html.contains(r#"<span class="tok-cmt"># note</span>"#));
    assert!(html.contains(r#"<span class="tok-flang">c</span>"#));
    assert!(html.contains(r#"<span class="tok-pre">#include</span>"#));
    assert!(html.contains(r#"<span class="tok-str">&lt;stdio.h&gt;</span>"#));
    assert!(html.contains(r#"<span class="tok-ty">int</span>"#));
    assert!(html.contains(r#"<span class="tok-fn">main</span>"#));
    assert!(html.contains(r#"<span class="tok-bi">printf</span>"#));
    assert!(html.contains(r#"<span class="tok-num">42</span>"#));

    let (toks, next) = tokenize_code_line("/* start", resolve_lang_id("c"), SUBSTATE_NORMAL);
    assert_eq!(next, SUBSTATE_BLOCK_COMMENT);
    assert_eq!(toks[0].2, TokKind::Comment);

    // Inline double-backtick line stays prose; lines inside ``python are non-prose
    assert!(!is_cursor_in_non_prose(src, 5));
    assert!(is_cursor_in_non_prose(src, src.find("def greet").unwrap()));
}

#[test]
fn normalize_double_backticks_preserves_inline_and_outer_fences() {
    let md = "Use ``a ` b`` inline.\n\n``python\ndef f():\n    return 1\n``\n";
    let norm = normalize_double_backtick_fences(md);
    assert!(norm.contains("Use ``a ` b`` inline."));
    assert!(norm.contains("```python\ndef f():\n    return 1\n```"));
    let nested = "``md\n```js\nx\n```\n``\n";
    assert_eq!(normalize_double_backtick_fences(nested), "````md\n```js\nx\n```\n````\n");
    for outer in ["~~~", "````"] {
        let example = format!("{outer}md\n{nested}{outer}\n``unfinished\n");
        assert_eq!(normalize_double_backtick_fences(&example), example);
    }
}

#[test]
fn spellchecker_dictionary_suggestions_and_autocorrect() {
    let sp = SpellChecker::load(&support_dir(), &[], true, true);
    assert!(sp.is_correct("document"));
    assert!(sp.is_correct("Markview"));
    assert!(sp.is_correct("JSON"));
    assert!(!sp.is_correct("docuemnt"));
    assert_eq!(sp.auto_correct("teh").as_deref(), Some("the"));
    assert_eq!(sp.auto_correct("Teh").as_deref(), Some("The"));
    assert_eq!(sp.auto_correct("docuemnt").as_deref(), Some("document"));
    let sugs = sp.suggestions("recieve", 5);
    assert!(sugs.contains(&"receive".to_string()));
    let errs = sp.find_misspelled("Check `docuemnt` and docuemnt here");
    assert_eq!(errs.len(), 1);
    assert_eq!(errs[0].2, "docuemnt");
}

#[test]
fn completions_cover_double_backtick_c_python_and_html_mode() {
    let dir = temp_dir("comp");
    std::fs::write(dir.join("styles.css"), "body{color:red}").unwrap();
    let prefs = AppPreferences::default();
    let sp = SpellChecker::load(&support_dir(), &[], true, true);

    let r1 = suggest("``py", 4, Some(&dir), true, false, &prefs, &sp);
    assert!(r1.items.iter().any(|i| i.label == "python"));

    let c_src = "``c\nstr";
    let r2 = suggest(c_src, c_src.len(), Some(&dir), true, false, &prefs, &sp);
    assert!(r2.items.iter().any(|i| i.label == "struct"));

    let html_src = r#"<link rel="stylesheet" href="st"><but"#;
    let href_pos = html_src.find("st\"").unwrap() + 2;
    let r3 = suggest(html_src, href_pos, Some(&dir), true, true, &prefs, &sp);
    assert!(r3.items.iter().any(|i| i.label == "styles.css"));

    let r4 = suggest(html_src, html_src.len(), Some(&dir), true, true, &prefs, &sp);
    assert!(r4.items.iter().any(|i| i.label == "<button>"));

    // Quick fix suppressed in HTML mode, active in Markdown prose
    let q_html = quick_fix("docuemnt", 4, true, &prefs, &sp);
    assert!(q_html.items.is_empty());
    let q_md = quick_fix("docuemnt", 4, false, &prefs, &sp);
    assert!(q_md.items.iter().any(|i| i.label == "document"));
}

#[test]
fn private_save_and_document_limits() {
    #[cfg(unix)]
    use std::os::unix::fs::PermissionsExt;
    let dir = temp_dir("private-save");
    let file = dir.join("private.md");
    std::fs::write(&file, "old").unwrap();
    #[cfg(unix)]
    std::fs::set_permissions(&file, std::fs::Permissions::from_mode(0o600)).unwrap();
    crate::state::atomic_write(&file, b"new", false).unwrap();
    #[cfg(unix)]
    {
        assert_eq!(std::fs::metadata(&file).unwrap().permissions().mode() & 0o777, 0o600);
        let link = dir.join("alias");
        std::os::unix::fs::symlink(&file, &link).unwrap();
        assert!(crate::state::atomic_write(&link, b"other", false).is_err());
    }
    assert_eq!(std::fs::read(&file).unwrap(), b"new");
    assert!(crate::state::read_bounded(&file, 2).is_err());
    assert_eq!(crate::state::read_bounded(&file, 3).unwrap(), b"new");
}

#[test]
fn file_io_preserves_bom_crlf_and_detects_external_changes() {
    let dir = temp_dir("io");
    let file = dir.join("notes.md");
    let original = b"\xEF\xBB\xBF# Hi\r\n\r\n**text**  \r\n";
    std::fs::write(&file, original).unwrap();

    let mut st = AppState::new(support_dir(), true, "tok".into());
    st.load_file(&file).unwrap();
    assert!(!st.modified);
    assert!(st.bom);
    assert_eq!(st.newline, "\r\n");

    // Untouched save preserves exact bytes
    st.save_to_path(&file).unwrap();
    assert_eq!(std::fs::read(&file).unwrap(), original);

    // Edited save preserves BOM + CRLF + Unicode
    st.content.push_str("مرحبا\n");
    st.modified = true;
    st.save_to_path(&file).unwrap();
    let saved = std::fs::read(&file).unwrap();
    assert!(saved.starts_with(b"\xEF\xBB\xBF"));
    assert_eq!(
        String::from_utf8(saved[3..].to_vec()).unwrap(),
        "# Hi\r\n\r\n**text**  \r\nمرحبا\r\n"
    );

    // Check both the canonical path and an alternate spelling from a save dialog.
    std::fs::create_dir(dir.join("sub")).unwrap();
    let alias = dir.join("sub/../notes.md");
    assert!(!st.has_external_change(&alias).unwrap());
    std::fs::write(&file, b"changed externally").unwrap();
    assert!(st.has_external_change(&file).unwrap());
    assert!(st.has_external_change(&alias).unwrap());
    assert!(!st.has_external_change(&dir.join("other.md")).unwrap());
    std::fs::remove_file(&file).unwrap();
    assert!(st.has_external_change(&alias).unwrap());

    // HTML detection & image insertion
    let html_file = dir.join("demo.html");
    std::fs::write(&html_file, "<h1>Hi</h1>").unwrap();
    st.load_file(&html_file).unwrap();
    assert!(st.is_html_document());
    let img = dir.join("pic.png");
    std::fs::write(&img, b"x").unwrap();
    assert_eq!(st.format_image_insertion(&img), r#"<img src="pic.png" alt="pic">"#);
}

#[test]
fn html_preview_and_crossnote_rendering_work_end_to_end() {
    let dir = temp_dir("render");
    let (out, has_styles) = prepare_html_document(
        "<!DOCTYPE html><html><head><style>body{color:#222}</style></head><body><button onclick=\"go()\">Go</button><script src=\"app.js\"></script></body></html>",
        "http://127.0.0.1:9999/doc/tok/",
        "/doc/tok/",
        "dark",
        "",
        12,
        "test-nonce",
        0,
    );
    assert!(has_styles);
    assert!(out.contains(r#"<head><base href="http://127.0.0.1:9999/doc/tok/">"#));
    assert!(out.contains(r#"onclick="go()""#));
    assert!(out.contains(r#"<script src="app.js"></script>"#));

    // Basic Rust Markdown renderer handles double backticks
    let basic = render_basic_markdown(
        "# Title\n\n<span style=\"color: #FF5566\">Color</span> <span style=\"color: #FF5566\" onclick=\"bad()\">Unsafe</span>\n\n<script>testMarker()</script>\n\n``python\ndef f(): return 1\n``\n",
        "dark",
        "",
        12,
        "http://127.0.0.1:9999/doc/tok/",
        "/doc/tok/",
        "test-nonce",
        0,
    );
    assert!(basic.contains("<h1>Title</h1>"));
    assert!(basic.contains(r#"<span style="color: #FF5566">Color</span>"#));
    assert!(!basic.contains(r#"<span style="color: #FF5566" onclick"#));
    assert!(basic.contains("&lt;script&gt;testMarker()"));
    assert!(basic.contains(r#"<script nonce="test-nonce">"#));
    assert!(basic.contains("<code class=\"language-python\">"));

    // Live Crossnote render via persistent Node.js worker with double-backtick C + KaTeX + script blocking
    let md_path = dir.join("note.md");
    let t_cold = std::time::Instant::now();
    let rendered = render_crossnote(
        &support_dir(),
        "# Math $x^2$\n\n``c\n#include <stdio.h>\nint main(){return 0;}\n``\n\n<script>window.BAD=1;</script>\n",
        &md_path,
        "dark",
        "",
        12,
        "/asset/tok",
        "http://127.0.0.1:9999/doc/tok/",
        "/doc/tok/",
        0,
        "ABC",
    )
    .expect("Crossnote cold render failed");
    let cold_ms = t_cold.elapsed().as_millis();
    assert!(rendered.contains("class=\"katex\""));
    assert!(rendered.contains("language-c"));
    assert!(rendered.contains("/asset/tok/"));
    assert!(!rendered.contains("window.BAD"));

    // Second render reuses warm persistent worker + cached Notebook
    let t_warm = std::time::Instant::now();
    let rendered_warm = render_crossnote(
        &support_dir(),
        "# Updated $y^3$\n\n``python\ndef hello(): return 42\n``\n",
        &md_path,
        "dark",
        "",
        12,
        "/asset/tok",
        "http://127.0.0.1:9999/doc/tok/",
        "/doc/tok/",
        0,
        "ABC",
    )
    .expect("Crossnote warm render failed");
    let warm_ms = t_warm.elapsed().as_millis();
    eprintln!("Crossnote render timing: cold={cold_ms}ms, warm={warm_ms}ms");
    assert!(rendered_warm.contains("class=\"katex\""));
    assert!(rendered_warm.contains("language-python"));

    // Shutdown cleans up worker cleanly and a subsequent render auto-respawns it
    renderer::shutdown_crossnote_worker();
    let rendered_after = render_crossnote(
        &support_dir(),
        "# Respawned",
        &md_path,
        "light",
        "",
        12,
        "/asset/tok",
        "http://127.0.0.1:9999/doc/tok/",
        "/doc/tok/",
        0,
        "ABC",
    )
    .expect("Crossnote respawn render failed");
    assert!(rendered_after.contains("Respawned"));
    renderer::shutdown_crossnote_worker();

    // The engine emits an unstyled export. Rust supplies policy, base URL and nonce.
    let rewritten = rewrite_crossnote_html(
        r#"<html><head><link href="file:///opt/katex/katex.min.css"></head><body>Hi</body></html>"#,
        "/asset/tok", "http://127.0.0.1:9999/doc/tok/", "/doc/tok/", 0, "ABC", "dark", "",
    );
    assert!(rewritten.contains(r#"href="/asset/tok/opt/katex/katex.min.css""#));
    assert!(rewritten.contains("script-src 'nonce-ABC'"));
    assert!(rewritten.contains(r#"<script nonce="ABC">"#));
}

#[test]
fn settings_roundtrip_and_loopback_http_server_serve_html_and_assets() {
    let dir = temp_dir("srv");
    let cfg = dir.join("settings.json");
    let mut p = AppPreferences::default();
    p.theme = "light".into();
    p.editor_font_size = 15;
    save_preferences_to(&cfg, &p);
    let loaded = load_preferences_from(&cfg);
    assert_eq!(loaded.theme, "light");
    assert_eq!(loaded.editor_font_size, 15);

    std::fs::write(dir.join("app.css"), "body { color: teal; }").unwrap();
    let html_file = dir.join("index.html");
    std::fs::write(
        &html_file,
        r#"<!DOCTYPE html><html><head><link rel="stylesheet" href="app.css"></head><body><button id="b">Go</button><script>window.x=1;</script></body></html>"#,
    )
    .unwrap();

    let token = "testtoken123".to_string();
    let state = Arc::new(Mutex::new(AppState::new(support_dir(), true, token.clone())));
    state.lock().unwrap().load_file(&html_file).unwrap();
    let port = start_server(Arc::clone(&state), None, false).unwrap();

    let preview_port = state.lock().unwrap().preview_port;
    assert_ne!(port, preview_port);
    let raw_call = |target: u16, method: &str, path: &str, body: &str, origin: u16| -> String {
        let mut stream = TcpStream::connect(("127.0.0.1", target)).unwrap();
        let req = format!(
            "{method} {path} HTTP/1.1\r\nHost: 127.0.0.1:{target}\r\nOrigin: http://127.0.0.1:{origin}\r\nX-Markview-Editor: 1\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
            body.len()
        );
        stream.write_all(req.as_bytes()).unwrap();
        let mut resp = String::new();
        stream.read_to_string(&mut resp).unwrap();
        resp
    };

    let http_call = |method: &str, path: &str, body: &str| {
        let target = if path.starts_with("/doc/") || path.starts_with("/preview/") || path.starts_with("/asset/") { preview_port } else { port };
        raw_call(target, method, path, body, port)
    };
    assert!(raw_call(port, "POST", "/api/testtoken123/new", "{}", preview_port).starts_with("HTTP/1.1 403"));
    assert!(raw_call(preview_port, "POST", "/api/testtoken123/new", "{}", preview_port).starts_with("HTTP/1.1 403"));
    assert!(raw_call(preview_port, "GET", "/app/testtoken123/", "", port).starts_with("HTTP/1.1 403"));
    assert!(http_call("GET", "/app/testtoken123/", "").contains("frame-ancestors 'none'"));
    assert!(http_call("GET", "/doc/testtoken123/%2e%2e/", "").starts_with("HTTP/1.1 403"));
    #[cfg(unix)]
    std::os::unix::fs::symlink("/etc/passwd", dir.join("escape.txt")).unwrap();
    assert!(http_call("GET", "/doc/testtoken123/escape.txt", "").starts_with("HTTP/1.1 403"));
    assert!(http_call("GET", "/asset/testtoken123/etc/passwd", "").starts_with("HTTP/1.1 403"));

    // Unauthenticated request blocked with 403
    let forbidden = http_call("GET", "/app/wrong/", "");
    assert!(forbidden.starts_with("HTTP/1.1 403"));

    // Preview endpoint renders interactive HTML and preserves script
    let body = serde_json::json!({
        "content": std::fs::read_to_string(&html_file).unwrap(),
        "scroll_y": 0
    })
    .to_string();
    let prev_api = http_call("POST", "/api/testtoken123/preview", &body);
    assert!(prev_api.starts_with("HTTP/1.1 200"));
    assert!(prev_api.contains("HTML preview"));
    let grant = state.lock().unwrap().grant.clone();
    let prev_html = http_call("GET", &format!("/preview/{grant}/1/index.html"), "");
    assert!(prev_html.contains("script-src 'nonce-"));
    assert!(prev_html.contains("connect-src 'none'"));
    assert!(prev_html.contains(&format!("/doc/{grant}/")));
    assert!(http_call("GET", &format!("/doc/{grant}/app.css"), "").contains("color: teal"));
    for file in ["escape.txt", "index.html", "%2e%2e/", "settings.json"] {
        assert!(http_call("GET", &format!("/doc/{grant}/{file}"), "").starts_with("HTTP/1.1 403"));
    }
    let trusted = serde_json::json!({"content":std::fs::read_to_string(&html_file).unwrap(),"interactive":true});
    assert!(http_call("POST", "/api/testtoken123/preview", &trusted.to_string()).contains("Scripts enabled"));
    assert!(http_call("GET", &format!("/doc/{grant}/app.css"), "").starts_with("HTTP/1.1 403"));
    let current = state.lock().unwrap().grant.clone();
    assert!(http_call("GET", &format!("/doc/{current}/settings.json"), "").starts_with("HTTP/1.1 200"));
    assert!(http_call("POST", "/api/testtoken123/open_external", "{}").starts_with("HTTP/1.1 403"));

    // Drag window endpoint responds cleanly
    let drag_resp = http_call("POST", "/api/testtoken123/drag_window", "{}");
    assert!(drag_resp.starts_with("HTTP/1.1 200"));

    // Markdown preview cache reuses URL when content is unchanged and invalidates on edit
    let md_file = dir.join("cache_test.md");
    std::fs::write(&md_file, "# Cached Heading").unwrap();
    {
        let mut st = state.lock().unwrap();
        st.enhanced = false;
        st.load_file(&md_file).unwrap();
    }
    let md_body = serde_json::json!({ "content": "# Cached Heading", "scroll_y": 0 }).to_string();
    let md_p1 = http_call("POST", "/api/testtoken123/preview", &md_body);
    let md_p2 = http_call("POST", "/api/testtoken123/preview", &md_body);
    let extract_url = |resp: &str| -> String {
        let body_part = resp.split("\r\n\r\n").nth(1).unwrap_or("");
        let v: serde_json::Value = serde_json::from_str(body_part).unwrap();
        v["url"].as_str().unwrap().to_string()
    };
    assert_eq!(extract_url(&md_p1), extract_url(&md_p2));
    let md_body_edited = serde_json::json!({ "content": "# Changed Heading", "scroll_y": 0 }).to_string();
    let md_p3 = http_call("POST", "/api/testtoken123/preview", &md_body_edited);
    assert_ne!(extract_url(&md_p2), extract_url(&md_p3));
}

#[test]
fn expanded_languages_highlighting_completion_and_zoom_bridge() {
    let specs = crate::syntax::lang_specs();
    // Exclude plaintext (index 0) and generic (last)
    let dedicated_count = specs.len() - 2;
    assert!(
        dedicated_count >= 85,
        "expected at least 85 dedicated languages, got {dedicated_count}"
    );

    let sample = concat!(
        "``kotlin\nfun greet(x: Int) = x // kt\n``\n",
        "``swift\nguard let v: String = nil else { return }\n``\n",
        "``zig\nconst std = @import(\"std\");\npub fn main() void {}\n``\n",
        "``haskell\n{- block\ncomment -}\nmain :: IO ()\n``\n",
        "``lua\n--[[ multi\nline ]]\nlocal function f() return nil end\n``\n",
        "``asm\nmov rax, 42 ; answer\n``\n",
        "``vb\nDim x As Integer ' vb comment\n``\n",
        "``fortran\nprogram demo\ninteger :: n ! note\n``\n",
        "``solidity\ncontract Vault { uint256 public total; }\n``\n",
        "``julia\n#= block =#\nfunction calc(x::Float64) return pi end\n``\n",
        "``ocaml\n(* doc *) let rec f x = match x with | 0 -> true\n``\n",
        "``diff\n@@ -1,2 +1,2 @@\n-old line\n+new line\n``\n",
        "``dockerfile\nFROM rust:1.85\nRUN echo $HOME\n``\n",
        "``makefile\nbuild:\n\t$(CC) main.c\n``\n",
        "``latex\n\\section{Intro} % comment\n``\n",
        "``http\nGET /api/status HTTP/1.1\nContent-Type: application/json\n``\n",
    );
    let html = highlight_document_html(sample, false, None);
    assert!(html.contains(r#"<span class="tok-flang">kotlin</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">fun</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">guard</span>"#));
    assert!(html.contains(r#"<span class="tok-pre">@import</span>"#));
    assert!(html.contains(r#"<span class="tok-cmt">{- block</span>"#));
    assert!(html.contains(r#"<span class="tok-cmt">--[[ multi</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">mov</span>"#));
    assert!(html.contains(r#"<span class="tok-ty">rax</span>"#));
    assert!(html.contains(r#"<span class="tok-cmt">' vb comment</span>"#));
    assert!(html.contains(r#"<span class="tok-cmt">! note</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">contract</span>"#));
    assert!(html.contains(r#"<span class="tok-ty">uint256</span>"#));
    assert!(html.contains(r#"<span class="tok-cmt">#= block =#</span>"#));
    assert!(html.contains(r#"<span class="tok-cmt">(* doc *)</span>"#));
    assert!(html.contains(r#"<span class="tok-str">+new line</span>"#));
    assert!(html.contains(r#"<span class="tok-pre">-old line</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">FROM</span>"#));
    assert!(html.contains(r#"<span class="tok-var">$(CC)</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">\section</span>"#));
    assert!(html.contains(r#"<span class="tok-kw">GET</span>"#));

    // Fence language & inside-fence keyword completions work for newly added languages
    let prefs = AppPreferences::default();
    let sp = SpellChecker::load(&support_dir(), &[], true, true);
    let r_kt = suggest("``kt", 4, None, true, false, &prefs, &sp);
    assert!(r_kt.items.iter().any(|i| i.label == "kotlin"));
    let r_zig = suggest("``zig\ncomp", 10, None, true, false, &prefs, &sp);
    assert!(r_zig.items.iter().any(|i| i.label == "comptime"));
    let r_tf = suggest("``terr", 6, None, true, false, &prefs, &sp);
    assert!(r_tf.items.iter().any(|i| i.label == "terraform" || i.label == "hcl"));

    // Preview bridge script includes zoom message handling and shortcut forwarding
    let bridge = crate::html_preview::preview_bridge_script(None, "/doc/tok/", 0);
    assert!(bridge.contains("markview-zoom"));
    assert!(bridge.contains("markview-wheel-zoom"));
    assert!(bridge.contains("markview-preview-ready"));
    assert!(bridge.contains("NumpadAdd"));
}
