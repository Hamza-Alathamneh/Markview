//! Fast Markdown rendering via a persistent Crossnote Node.js worker (embedded adapter)
//! and native `pulldown-cmark` (`--basic`).
use crate::html_preview::{preview_bridge_script, rewrite_crossnote_html};
use crate::syntax::{escape_html, normalize_double_backtick_fences};
use pulldown_cmark::{html as cmark_html, Options, Parser};
use serde::{Deserialize, Serialize};
use std::io::{BufRead, BufReader, Read, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, ChildStdout, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{mpsc, Mutex, OnceLock};
use std::time::Duration;

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct RenderRequest<'a> {
    id: u64,
    markdown: &'a str,
    filename: String,
    theme: &'a str,
}

#[derive(Deserialize)]
struct RenderResponse {
    #[serde(default)]
    id: u64,
    html: Option<String>,
    error: Option<String>,
}

pub fn find_node_executable() -> Result<PathBuf, String> {
    #[cfg(windows)]
    if let Ok(exe) = std::env::current_exe() {
        let private = exe.with_file_name("markview-files").join("runtime/node.exe");
        if private.is_file() { return Ok(private); }
    }
    if let Ok(path_var) = std::env::var("PATH") {
        for dir in std::env::split_paths(&path_var) {
            let candidate = dir.join(format!("node{}", std::env::consts::EXE_SUFFIX));
            if candidate.is_file() {
                return Ok(candidate);
            }
        }
    }
    #[cfg(windows)]
    {
        for base in ["ProgramW6432", "ProgramFiles", "LOCALAPPDATA"] {
            if let Some(root) = std::env::var_os(base) {
                let candidate = PathBuf::from(root).join("nodejs/node.exe");
                if candidate.is_file() { return Ok(candidate); }
            }
        }
        Err("Node.js is required for enhanced preview. Run install.ps1 again or use --basic.".into())
    }
    #[cfg(unix)]
    {
        let home = std::env::var("HOME").unwrap_or_default();
        if !home.is_empty() {
            let nvm_root = PathBuf::from(&home).join(".nvm/versions/node");
            if let Ok(entries) = std::fs::read_dir(&nvm_root) {
                let mut versions: Vec<PathBuf> = entries
                    .flatten()
                    .map(|e| e.path().join("bin/node"))
                    .filter(|p| p.is_file())
                    .collect();
                versions.sort();
                if let Some(latest) = versions.pop() {
                    return Ok(latest);
                }
            }
            let volta = PathBuf::from(&home).join(".volta/bin/node");
            if volta.is_file() {
                return Ok(volta);
            }
        }
        for direct in ["/usr/bin/node", "/usr/local/bin/node", "/opt/homebrew/bin/node"] {
            let p = PathBuf::from(direct);
            if p.is_file() {
                return Ok(p);
            }
        }
        Err("Node.js is required for enhanced preview. Install it with: sudo dnf install nodejs (or run with --basic).".to_string())
    }
}

struct CrossnoteWorker {
    support_dir: PathBuf,
    child: Child,
    stdin: ChildStdin,
    rx: mpsc::Receiver<Result<String, String>>,
}

impl CrossnoteWorker {
    fn spawn(support_dir: &Path) -> Result<Self, String> {
        let node = find_node_executable()?;
        let bundle = crate::state::canonicalize(support_dir.join("vendor/crossnote"))
            .map_err(|e| format!("Cannot locate bundled Crossnote engine: {e}"))?;
        let mut cmd = Command::new(node);
        #[cfg(windows)]
        {
            use std::os::windows::process::CommandExt;
            cmd.creation_flags(0x08000000); // CREATE_NO_WINDOW
        }
        let mut child = cmd
            .args(["--max-old-space-size=384", "--input-type=commonjs", "-e", include_str!("crossnote.cjs")])
            .arg(bundle)
            .stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null())
            .spawn()
            .map_err(|e| format!("Failed to start Node.js renderer: {e}"))?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| "Failed to capture renderer stdin".to_string())?;
        let stdout: ChildStdout = child
            .stdout
            .take()
            .ok_or_else(|| "Failed to capture renderer stdout".to_string())?;

        let (tx, rx) = mpsc::channel();
        std::thread::spawn(move || {
            let mut reader = BufReader::new(stdout);
            loop {
                let mut line = String::new();
                match (&mut reader).take(32 * 1024 * 1024 + 1).read_line(&mut line) {
                    Ok(n) if n > 32 * 1024 * 1024 => {
                        let _ = tx.send(Err("Renderer output exceeds 32 MiB.".into()));
                        break;
                    }
                    Ok(0) => {
                        let _ = tx.send(Err("Renderer worker closed unexpectedly".to_string()));
                        break;
                    }
                    Ok(_) => {
                        if tx.send(Ok(line)).is_err() {
                            break;
                        }
                    }
                    Err(e) => {
                        let _ = tx.send(Err(format!("Renderer read error: {e}")));
                        break;
                    }
                }
            }
        });

        Ok(Self {
            support_dir: support_dir.to_path_buf(),
            child,
            stdin,
            rx,
        })
    }

    fn is_alive(&mut self) -> bool {
        matches!(self.child.try_wait(), Ok(None))
    }

    fn render_raw(&mut self, req: &RenderRequest<'_>) -> Result<String, String> {
        let mut line = serde_json::to_string(req).map_err(|e| e.to_string())?;
        line.push('\n');
        self.stdin
            .write_all(line.as_bytes())
            .and_then(|_| self.stdin.flush())
            .map_err(|e| format!("Failed writing to renderer worker: {e}"))?;

        loop {
            let raw = self
                .rx
                .recv_timeout(Duration::from_secs(30))
                .map_err(|_| {
                    "Rendering exceeded 30 seconds. Check imported files and diagrams, then retry.".to_string()
                })??;
            let parsed: RenderResponse =
                serde_json::from_str(&raw).map_err(|e| format!("Invalid renderer JSON: {e}"))?;
            if parsed.id != req.id {
                continue;
            }
            if let Some(err) = parsed.error {
                return Err(err);
            }
            return parsed.html.ok_or_else(|| "Renderer returned no HTML".to_string());
        }
    }
}

impl Drop for CrossnoteWorker {
    fn drop(&mut self) {
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

fn worker_slot() -> &'static Mutex<Option<CrossnoteWorker>> {
    static WORKER: OnceLock<Mutex<Option<CrossnoteWorker>>> = OnceLock::new();
    WORKER.get_or_init(|| Mutex::new(None))
}

fn next_req_id() -> u64 {
    static SEQ: AtomicU64 = AtomicU64::new(1);
    SEQ.fetch_add(1, Ordering::Relaxed)
}

/// Pre-warm the persistent Node.js Crossnote worker in the background on app startup
/// for the initial document directory and theme so the first Preview toggle is nearly instant.
pub fn prewarm_crossnote_worker(support_dir: PathBuf, doc_dir: PathBuf, theme: String) {
    std::thread::spawn(move || {
        let mut guard = worker_slot().lock().unwrap();
        if guard.is_none() {
            if let Ok(mut w) = CrossnoteWorker::spawn(&support_dir) {
                let warmup_file = doc_dir.join("Untitled.md");
                let req = RenderRequest {
                    id: next_req_id(),
                    markdown: "",
                    filename: warmup_file.to_string_lossy().into_owned(),
                    theme: &theme,
                };
                if w.render_raw(&req).is_ok() {
                    *guard = Some(w);
                }
            }
        }
    });
}

/// Cleanly terminate the background Crossnote worker on app shutdown.
pub fn shutdown_crossnote_worker() {
    if let Ok(mut guard) = worker_slot().lock() {
        *guard = None;
    }
}

pub fn render_crossnote(
    support_dir: &Path,
    markdown: &str,
    filename: &Path,
    theme: &str,
    font_family: &str,
    font_size: u32,
    asset_prefix: &str,
    doc_base_href: &str,
    doc_prefix: &str,
    scroll_y: i64,
    nonce: &str,
) -> Result<String, String> {
    let prepared = crate::markdown::prepare(markdown);
    let req = RenderRequest {
        id: next_req_id(),
        markdown: &prepared,
        filename: filename.to_string_lossy().into_owned(),
        theme,
    };

    let raw_html = {
        let mut guard = worker_slot().lock().unwrap();
        let needs_spawn = match guard.as_mut() {
            Some(w) => w.support_dir != support_dir || !w.is_alive(),
            None => true,
        };
        if needs_spawn {
            *guard = Some(CrossnoteWorker::spawn(support_dir)?);
        }
        let first_try = guard.as_mut().unwrap().render_raw(&req);
        match first_try {
            Ok(html) => html,
            Err(err) => {
                if err.contains("Renderer output exceeds") || err.contains("Renderer read error") {
                    *guard = None;
                    return Err(err);
                }
                // If the worker crashed mid-request, restart once and retry
                let died = guard.as_mut().map(|w| !w.is_alive()).unwrap_or(true);
                if died || err.contains("closed") || err.contains("exceeded 30 seconds") {
                    *guard = None;
                    if !err.contains("exceeded 30 seconds") {
                        *guard = Some(CrossnoteWorker::spawn(support_dir)?);
                        guard.as_mut().unwrap().render_raw(&req)?
                    } else {
                        return Err(err);
                    }
                } else {
                    return Err(err);
                }
            }
        }
    };

    let style = reader_style(theme, font_family, font_size);
    Ok(rewrite_crossnote_html(&raw_html, asset_prefix, doc_base_href, doc_prefix,
                              scroll_y, nonce, theme, &style))
}

fn font_name(family: &str) -> String {
    family.chars().filter(|c| !matches!(c, '"' | '\'' | '\\' | '<' | '>' | '{' | '}' | ';')
        && !c.is_control()).collect::<String>().trim().to_owned()
}

fn palette(theme: &str) -> [&'static str; 8] {
    if theme == "light" {
        ["#fcfcfd", "#232332", "#4f46cc", "#f3eff8", "#864323", "#e4deed", "#63567e", "#18181b"]
    } else {
        ["#101827", "#f1f5f9", "#67d8ee", "#1b2840", "#f7c19c", "#2b394f", "#ccc4ea", "#f6f3ff"]
    }
}

fn reader_style(theme: &str, family: &str, size: u32) -> String {
    let [bg, fg, accent, tint, code, border, _, title] = palette(theme);
    let mut rules = String::new();
    let font = font_name(family);
    if !font.is_empty() { rules.push_str(&format!(r#"font-family: "{font}", sans-serif;"#)); }
    if (9..=28).contains(&size) && size != 12 { rules.push_str(&format!("font-size: {size}pt;")); }
    let mut css = format!("<style>html body[for=html-export]:not([data-presentation-mode]) {{
        --paper:{bg}; --ink:{fg}; --title:{title}; --violet:{accent}; --tint:{tint};
        --line:{border}; --code-ink:{code}; }}\n{}", include_str!("reader.css"));
    if !rules.is_empty() {
        css.push_str(&format!(".markdown-preview, .markdown-preview :is(p,li,td,th) {{{rules}}}"));
    }
    css.push_str("</style>");
    css
}

/// Fast, offline native Rust Markdown rendering for `--basic` mode using `pulldown-cmark`.
pub fn render_basic_markdown(
    markdown: &str,
    theme: &str,
    font_family: &str,
    font_size: u32,
    doc_base_href: &str,
    doc_prefix: &str,
    nonce: &str,
    scroll_y: i64,
) -> String {
    let normalized = normalize_double_backtick_fences(markdown);
    let mut opts = Options::empty();
    opts.insert(Options::ENABLE_TABLES);
    opts.insert(Options::ENABLE_FOOTNOTES);
    opts.insert(Options::ENABLE_STRIKETHROUGH);
    opts.insert(Options::ENABLE_TASKLISTS);
    opts.insert(Options::ENABLE_HEADING_ATTRIBUTES);

    // Permit only the text picker's fixed inline markup in basic mode.
    let mut color_depth = 0;
    let parser = Parser::new_ext(&normalized, opts).map(|event| {
        use pulldown_cmark::Event;
        match event {
            Event::InlineHtml(text) if text.strip_prefix(r##"<span style="color: #"##)
                .and_then(|s| s.strip_suffix(r#"">"#))
                .is_some_and(|hex| hex.len() == 6 && hex.bytes().all(|b| b.is_ascii_hexdigit())) => {
                color_depth += 1;
                Event::InlineHtml(text)
            }
            Event::InlineHtml(text) if color_depth > 0 && &*text == "</span>" => {
                color_depth -= 1;
                Event::InlineHtml(text)
            }
            Event::Html(text) | Event::InlineHtml(text) => Event::Text(text),
            other => other,
        }
    });
    let mut body = String::new();
    cmark_html::push_html(&mut body, parser);

    let [bg, fg, accent, code_bg, code_fg, border, quote, _] = palette(theme);
    let safe_family = font_name(font_family);
    let font_stack = if safe_family.trim().is_empty() {
        "system-ui, -apple-system, sans-serif".to_string()
    } else {
        format!("\"{}\", sans-serif", safe_family.trim())
    };
    let size_pt = font_size.clamp(9, 28);
    let bridge = preview_bridge_script(Some(nonce), doc_prefix, scroll_y);
    let escaped_base = escape_html(doc_base_href);

    format!(
        "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
         <meta name=\"color-scheme\" content=\"{theme}\">\n\
         <base href=\"{escaped_base}\">\n\
         <style>\n\
         body {{ background:{bg}; color:{fg}; font-family:{font_stack}; font-size:{size_pt}pt; line-height:1.65; max-width:920px; margin:0 auto; padding:28px 36px; }}\n\
         h1 {{ font-family: Newsreader, 'Noto Serif', Georgia, serif; }} h1,h2,h3 {{ letter-spacing:-.025em; line-height:1.25; }} h2 {{ color:{accent}; }} a {{ color:{accent}; text-underline-offset:3px; }}\n\
         pre {{ background:{code_bg}; border:1px solid {border}; border-radius:8px; padding:14px; overflow-x:auto; }}\n\
         code {{ color:{code_fg}; font-family:monospace; }}\n\
         pre code {{ color:{fg}; }}\n\
         blockquote {{ border-left:3px solid {accent}; background:{code_bg}; border-radius:0 8px 8px 0; margin-left:0; padding:1px 16px; color:{quote}; }}\n\
         table {{ border-collapse:collapse; width:100%; margin:16px 0; }}\n\
         th, td {{ border:1px solid {border}; padding:8px 12px; text-align:left; }}\n\
         th {{ background:{code_bg}; }}\n\
         hr {{ border:none; border-top:1px solid {border}; margin:24px 0; }}\n\
         img {{ max-width:100%; height:auto; }}\n\
         </style>\n\
         </head>\n<body>\n{body}\n{bridge}\n</body>\n</html>\n"
    )
}
