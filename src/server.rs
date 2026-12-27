//! Local-only tokenized HTTP/1.1 loopback server bridging the WebView UI,
//! Rust backend engines, Crossnote preview, and interactive local HTML files.
use crate::complete::{byte_to_utf16, quick_fix, suggest_indexed, utf16_to_byte};
use crate::html_preview::{decode_html_attribute, percent_decode, prepare_html_document, tailwind_script};
use crate::renderer::{render_basic_markdown, render_crossnote};
use crate::settings::{list_fonts, AppPreferences};
use crate::syntax::{escape_html, is_cursor_in_non_prose};
use crate::state::{AppState, generate_token, read_bounded, MAX_DOCUMENT};
use serde::{Deserialize, Serialize};
use std::collections::hash_map::DefaultHasher;
#[cfg(test)]
use std::fs;
use std::io::Read;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::{mpsc, Arc, Mutex};
use std::thread;
use tao::event_loop::EventLoopProxy;
use tiny_http::{Header, Method, Request, Response, Server, StatusCode};

pub const UI_HTML: &str = include_str!("ui.html");

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiscardChoice {
    Save,
    Discard,
    Cancel,
}

pub enum UiCommand {
    SetTitle(String),
    OpenFileDialog {
        dir: PathBuf,
        reply: mpsc::Sender<Option<PathBuf>>,
    },
    SaveFileDialog {
        dir: PathBuf,
        default_name: String,
        is_html: bool,
        reply: mpsc::Sender<Option<PathBuf>>,
    },
    ConfirmDiscard {
        name: String,
        reply: mpsc::Sender<DiscardChoice>,
    },
    ConfirmOverwrite {
        reply: mpsc::Sender<bool>,
    },
    ShowError {
        title: String,
        message: String,
    },
    OpenExternal(String),
    OpenLocalFile(PathBuf),
    DragWindow,
    #[cfg(target_os = "linux")]
    Minimize,
    #[cfg(target_os = "linux")]
    ToggleMaximize,
    #[cfg(target_os = "linux")]
    SyncWindowControls,
    RequestQuit,
}

fn within_root(path: &Path, root: &Path) -> bool {
    match (path.canonicalize(), root.canonicalize()) {
        (Ok(path), Ok(root)) => path.starts_with(root),
        _ => false,
    }
}

pub fn mime_for_path(path: &Path) -> &'static str {
    match path
        .extension()
        .and_then(|e| e.to_str())
        .map(|s| s.to_ascii_lowercase())
        .as_deref()
    {
        Some("html" | "htm") => "text/html; charset=utf-8",
        Some("css") => "text/css; charset=utf-8",
        Some("js" | "mjs" | "cjs") => "application/javascript; charset=utf-8",
        Some("json") => "application/json; charset=utf-8",
        Some("svg") => "image/svg+xml",
        Some("png") => "image/png",
        Some("jpg" | "jpeg") => "image/jpeg",
        Some("gif") => "image/gif",
        Some("webp") => "image/webp",
        Some("ico") => "image/x-icon",
        Some("bmp") => "image/bmp",
        Some("avif") => "image/avif",
        Some("woff2") => "font/woff2",
        Some("woff") => "font/woff",
        Some("ttf") => "font/ttf",
        Some("otf") => "font/otf",
        Some("mp4") => "video/mp4",
        Some("webm") => "video/webm",
        Some("mp3") => "audio/mpeg",
        Some("wav") => "audio/wav",
        Some("ogg") => "audio/ogg",
        Some("wasm") => "application/wasm",
        Some("xml") => "application/xml; charset=utf-8",
        Some("txt" | "md" | "markdown") => "text/plain; charset=utf-8",
        _ => "application/octet-stream",
    }
}

fn json_response<T: Serialize>(value: &T, status: u16) -> Response<std::io::Cursor<Vec<u8>>> {
    let body = serde_json::to_vec(value).unwrap_or_else(|_| b"{}".to_vec());
    Response::from_data(body)
        .with_status_code(StatusCode(status))
        .with_header(Header::from_bytes("Content-Type", "application/json; charset=utf-8").unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
}

fn text_response(body: String, content_type: &str, status: u16) -> Response<std::io::Cursor<Vec<u8>>> {
    Response::from_data(body.into_bytes())
        .with_status_code(StatusCode(status))
        .with_header(Header::from_bytes("Content-Type", content_type).unwrap())
        .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap())
}

fn read_body(req: &mut Request) -> Vec<u8> {
    let mut buf = Vec::new();
    let _ = std::io::Read::take(req.as_reader(), 32 * 1024 * 1024 + 1).read_to_end(&mut buf);
    buf
}

fn send_ui(proxy: &Option<EventLoopProxy<UiCommand>>, cmd: UiCommand) {
    if let Some(p) = proxy {
        let _ = p.send_event(cmd);
    }
}

fn ask_discard(proxy: &Option<EventLoopProxy<UiCommand>>, name: String) -> DiscardChoice {
    let Some(p) = proxy else {
        return DiscardChoice::Cancel;
    };
    let (tx, rx) = mpsc::channel();
    if p.send_event(UiCommand::ConfirmDiscard { name, reply: tx }).is_err() {
        return DiscardChoice::Cancel;
    }
    rx.recv().unwrap_or(DiscardChoice::Cancel)
}

fn ask_overwrite(proxy: &Option<EventLoopProxy<UiCommand>>) -> bool {
    let Some(p) = proxy else {
        return false;
    };
    let (tx, rx) = mpsc::channel();
    if p.send_event(UiCommand::ConfirmOverwrite { reply: tx }).is_err() {
        return false;
    }
    rx.recv().unwrap_or(false)
}

fn ask_open_dialog(proxy: &Option<EventLoopProxy<UiCommand>>, dir: PathBuf) -> Option<PathBuf> {
    let p = proxy.as_ref()?;
    let (tx, rx) = mpsc::channel();
    if p.send_event(UiCommand::OpenFileDialog { dir, reply: tx }).is_err() {
        return None;
    }
    rx.recv().ok().flatten()
}

fn ask_save_dialog(
    proxy: &Option<EventLoopProxy<UiCommand>>,
    dir: PathBuf,
    default_name: String,
    is_html: bool,
) -> Option<PathBuf> {
    let p = proxy.as_ref()?;
    let (tx, rx) = mpsc::channel();
    if p.send_event(UiCommand::SaveFileDialog {
        dir,
        default_name,
        is_html,
        reply: tx,
    })
    .is_err()
    {
        return None;
    }
    rx.recv().ok().flatten()
}

fn do_save(
    state: &Arc<Mutex<AppState>>,
    proxy: &Option<EventLoopProxy<UiCommand>>,
    save_as: bool,
    content_override: Option<String>,
) -> Result<bool, String> {
    let (current_path, dialog_dir, is_html) = {
        let mut st = state.lock().unwrap();
        if let Some(c) = content_override {
            if c != st.content {
                st.update_content(c);
            }
        }
        (st.path.clone(), st.dialog_dir(), st.is_html_document())
    };

    let target = if current_path.is_none() || save_as {
        let default_name = current_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
            .map(String::from)
            .unwrap_or_else(|| if is_html { "Untitled.html".into() } else { "Untitled.md".into() });
        match ask_save_dialog(proxy, dialog_dir, default_name, is_html) {
            Some(p) => p,
            None => return Ok(false),
        }
    } else {
        current_path.unwrap()
    };

    let ext_changed = {
        let st = state.lock().unwrap();
        st.has_external_change(&target)?
    };
    if ext_changed && !ask_overwrite(proxy) {
        return Ok(false);
    }

    let title = {
        let mut st = state.lock().unwrap();
        st.save_to_path(&target)?;
        st.window_title()
    };
    send_ui(proxy, UiCommand::SetTitle(title));
    Ok(true)
}

fn ensure_can_leave(
    state: &Arc<Mutex<AppState>>,
    proxy: &Option<EventLoopProxy<UiCommand>>,
    content_override: Option<String>,
) -> Result<bool, String> {
    let (modified, history, name) = {
        let mut st = state.lock().unwrap();
        if let Some(c) = content_override { st.update_content(c); }
        let history = st.back.iter().position(|e| e.modified).map(|i| (false, i))
            .or_else(|| st.forward.iter().position(|e| e.modified).map(|i| (true, i)));
        let name = if let Some((forward, index)) = history {
            let entries = if forward { &st.forward } else { &st.back };
            entries[index].path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_else(|| "Untitled.md".into())
        } else { st.display_name() };
        (st.modified, history, name)
    };
    if !modified && history.is_none() { return Ok(true); }
    match ask_discard(proxy, name) {
        DiscardChoice::Discard => Ok(true),
        DiscardChoice::Cancel => Ok(false),
        DiscardChoice::Save => {
            if modified && !do_save(state, proxy, false, None)? { return Ok(false); }
            if let Some((forward, index)) = history {
                // Save the editable origin without replacing the linked document on screen.
                let (entry, support, enhanced, prefs) = {
                    let st = state.lock().unwrap();
                    let entries = if forward { &st.forward } else { &st.back };
                    (entries[index].clone(), st.support_dir.clone(), st.enhanced, st.prefs.clone())
                };
                let mut original = AppState::new(support, enhanced, String::new());
                original.prefs = prefs;
                original.restore_entry(entry);
                let original = Arc::new(Mutex::new(original));
                let result = do_save(&original, proxy, false, None);
                let mut st = state.lock().unwrap();
                send_ui(proxy, UiCommand::SetTitle(st.window_title()));
                if !result? { return Ok(false); }
                let entries = if forward { &mut st.forward } else { &mut st.back };
                entries[index] = original.lock().unwrap().history_entry();
            }
            Ok(true)
        }
    }
}

pub fn start_server(
    state: Arc<Mutex<AppState>>,
    proxy: Option<EventLoopProxy<UiCommand>>,
    start_preview: bool,
) -> Result<u16, String> {
    let editor = Server::http("127.0.0.1:0").map_err(|e| format!("Failed to bind editor server: {e}"))?;
    let preview = Server::http("127.0.0.1:0").map_err(|e| format!("Failed to bind preview server: {e}"))?;
    let port = editor.server_addr().to_ip().unwrap().port();
    let preview_port = preview.server_addr().to_ip().unwrap().port();
    state.lock().unwrap().preview_port = preview_port;
    for (server, is_preview) in [(editor, false), (preview, true)] {
        let (tx, rx) = mpsc::sync_channel::<Request>(32);
        let rx = Arc::new(Mutex::new(rx));
        for _ in 0..4 {
            let rx = Arc::clone(&rx);
            let st = Arc::clone(&state);
            let pr = proxy.clone();
            thread::spawn(move || loop {
                let request = rx.lock().unwrap().recv();
                let Ok(request) = request else { break };
                handle_request(request, port, Arc::clone(&st), pr.clone(), start_preview, is_preview);
            });
        }
        thread::spawn(move || {
            for req in server.incoming_requests() {
                match tx.try_send(req) {
                    Ok(()) => {},
                    Err(mpsc::TrySendError::Full(req)) => {
                        let _ = req.respond(text_response("Busy; retry shortly".into(), "text/plain", 503));
                    }
                    Err(mpsc::TrySendError::Disconnected(_)) => break,
                }
            }
        });
    }
    Ok(port)
}

#[derive(Deserialize)]
struct PreviewPayload {
    #[serde(default)]
    interactive: bool,
    content: String,
    #[serde(default)]
    scroll_y: i64,
}

#[derive(Deserialize)]
struct CompletePayload {
    content: String,
    cursor: usize,
    #[serde(default)]
    explicit: bool,
}

#[derive(Deserialize)]
struct CursorPayload {
    content: String,
    cursor: usize,
}

#[derive(Deserialize)]
struct AutocorrectPayload {
    content: String,
    cursor: usize,
    boundary: String,
}

#[derive(Deserialize)]
struct SpellActionPayload {
    action: String,
    #[serde(default)]
    word: String,
    #[serde(default)]
    enabled: bool,
    #[serde(default)]
    content: String,
}

#[derive(Deserialize)]
struct OpenPayload {
    #[serde(default)]
    path: Option<String>,
    #[serde(default)]
    rel: Option<String>,
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct SavePayload {
    #[serde(default)]
    save_as: bool,
    #[serde(default)]
    content: Option<String>,
}

#[derive(Deserialize)]
struct ExternalPayload {
    url: String,
}

#[derive(Deserialize)]
struct NewPayload {
    #[serde(default)]
    content: Option<String>,
}

fn handle_request(
    mut req: Request,
    port: u16,
    state: Arc<Mutex<AppState>>,
    proxy: Option<EventLoopProxy<UiCommand>>,
    start_preview: bool,
    is_preview: bool,
) {
    let raw_url = req.url().to_string();
    let (path_only, query) = match raw_url.split_once('?') {
        Some((p, q)) => (p, q),
        None => (raw_url.as_str(), ""),
    };
    let expected_port = if is_preview { state.lock().unwrap().preview_port } else { port };
    let expected_host = format!("127.0.0.1:{expected_port}");
    if !req.headers().iter().any(|h| h.field.equiv("Host") && h.value.as_str() == expected_host) {
        let _ = req.respond(text_response("Forbidden host".into(), "text/plain", 403));
        return;
    }
    let token = {
        let st = state.lock().unwrap();
        if is_preview { st.grant.clone() } else { st.token.clone() }
    };
    if token.is_empty() {
        let _ = req.respond(text_response("Expired preview".into(), "text/plain", 403));
        return;
    }

    let app_prefix = format!("/app/{token}/");
    let preview_prefix = format!("/preview/{token}/");
    let doc_prefix = format!("/doc/{token}/");
    let asset_prefix = format!("/asset/{token}/");
    let api_prefix = format!("/api/{token}/");

    // 1. App shell
    if !is_preview && req.method() == &Method::Get && (path_only == app_prefix || path_only == format!("/app/{token}")) {
        let html = UI_HTML
            .replace("__MARKVIEW_FOLDING__", include_str!("fold_view.js"))
            .replace("__MARKVIEW_TOKEN__", &token)
            .replace("__MARKVIEW_START_PREVIEW__", if start_preview { "true" } else { "false" });
        let response = text_response(html, "text/html; charset=utf-8", 200)
            .with_header(Header::from_bytes("X-Frame-Options", "DENY").unwrap())
            .with_header(Header::from_bytes("Content-Security-Policy", "frame-ancestors 'none'").unwrap());
        let _ = req.respond(response);
        return;
    }

    // 2. Preview document
    if is_preview && req.method() == &Method::Get && path_only.starts_with(&preview_prefix) {
        let st = state.lock().unwrap();
        let expected = format!("{preview_prefix}{}/index.html", st.preview_gen.load(std::sync::atomic::Ordering::Relaxed));
        if path_only != expected || token != st.grant {
            let _ = req.respond(text_response("Expired preview".into(), "text/plain", 410));
            return;
        }
        let html = st.preview_html.clone();
        let policy = st.preview_policy.clone();
        drop(st);
        let response = text_response(html, "text/html; charset=utf-8", 200)
            .with_header(Header::from_bytes("Content-Security-Policy", policy).unwrap())
            .with_header(Header::from_bytes("Referrer-Policy", "no-referrer").unwrap())
            .with_header(Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap());
        let _ = req.respond(response);
        return;
    }

    // Only the active preview can load resources. A link is never a read grant.
    if is_preview && req.method() == &Method::Get {
        let resource = {
            let st = state.lock().unwrap();
            let root = st.doc_dir();
            let vendor = st.support_dir.join("vendor/crossnote/assets");
            let tailwind = st.interactive && path_only == format!("/vendor/{token}/tailwind.js");
            let path = if tailwind {
                Some(st.support_dir.join("vendor/tailwind/play-3.4.17.js"))
            } else if let Some(rel) = path_only.strip_prefix(&doc_prefix) {
                Some(root.join(percent_decode(rel)))
            } else {
                path_only.strip_prefix(&asset_prefix).and_then(asset_path)
            };
            path.filter(|p| local_path(p)).and_then(|path| path.canonicalize().ok()).filter(|path| {
                if token != st.grant || !path.is_file() { return false; }
                let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
                let media = AppState::is_image_path(path) || matches!(ext.as_str(),
                    "css"|"woff"|"woff2"|"ttf"|"otf"|"mp3"|"mp4"|"webm"|"wav"|"ogg");
                let script = matches!(ext.as_str(), "js"|"mjs"|"json"|"wasm");
                tailwind ||
                (within_root(path, &vendor) && (media || script)) ||
                (within_root(path, &root) && (media || (st.interactive && script)))
            })
        };
        if let Some(path) = resource {
            if let Ok(bytes) = read_bounded(&path, 32 * 1024 * 1024) {
                let response = Response::from_data(bytes)
                    .with_header(Header::from_bytes("Content-Type", mime_for_path(&path)).unwrap())
                    .with_header(Header::from_bytes("Content-Security-Policy", "default-src 'none'; sandbox").unwrap())
                    .with_header(Header::from_bytes("X-Content-Type-Options", "nosniff").unwrap())
                    .with_header(Header::from_bytes("Cache-Control", "no-store").unwrap());
                let _ = req.respond(response);
                return;
            }
        }
        let _ = req.respond(text_response("Resource unavailable".into(), "text/plain", 403));
        return;
    }

    // 5. JSON API
    if !is_preview && req.method() == &Method::Post && path_only.starts_with(&api_prefix) {
        let expected_origin = format!("http://127.0.0.1:{port}");
        let origin_ok = req.headers().iter().any(|h| h.field.equiv("Origin") && h.value.as_str() == expected_origin);
        let editor_header = req.headers().iter().any(|h| h.field.equiv("X-Markview-Editor") && h.value.as_str() == "1");
        if !origin_ok || !editor_header {
            let _ = req.respond(text_response("Editor requests only".into(), "text/plain", 403));
            return;
        }
        let _ = query;
        let action = &path_only[api_prefix.len()..];
        let body = read_body(&mut req);
        if body.len() > 32 * 1024 * 1024 {
            let _ = req.respond(text_response("Document request exceeds 32 MiB".into(), "text/plain", 413));
            return;
        }
        let response = handle_api(action, &body, port, &state, &proxy);
        let _ = req.respond(response);
        return;
    }

    let _ = req.respond(text_response("Forbidden".into(), "text/plain", 403));
}

fn render_highlight_for_state(st: &mut AppState, text: &str) -> String {
    let is_html = st.is_html_document();
    let spell = if !is_html && st.spell.enabled {
        Some(&st.spell)
    } else {
        None
    };
    st.highlights.update(text, is_html, spell);
    st.highlights.full_html()
}

fn stale_response() -> Response<std::io::Cursor<Vec<u8>>> {
    json_response(&serde_json::json!({ "stale": true, "cancelled": true }), 409)
}

fn sync_request(st: &mut AppState, value: &serde_json::Value) -> bool {
    if let Some(id) = value.get("document_id").and_then(|v| v.as_u64()) {
        let revision = value.get("revision").and_then(|v| v.as_u64()).unwrap_or(0);
        if id != st.document_id || revision < st.revision { return false; }
        st.revision = revision;
    }
    if let Some(content) = value.get("content").and_then(|v| v.as_str()) {
        if st.read_only && content != st.content { return false; }
        st.update_content(content.to_string());
    }
    true
}

// Preview asset URLs omit the leading slash. Windows drive letters are
// percent-encoded in the URL and must not acquire a leading slash.
fn asset_path(encoded: &str) -> Option<PathBuf> {
    let decoded = percent_decode(encoded);
    #[cfg(windows)]
    {
        let path = PathBuf::from(decoded);
        if !path.is_absolute() || !local_path(&path) { return None; }
        Some(path)
    }
    #[cfg(unix)]
    Some(PathBuf::from("/").join(decoded))
}

fn local_path(path: &Path) -> bool {
    #[cfg(windows)]
    {
        use std::path::{Component, Prefix};
        // Never follow a document-provided UNC, device or alternate stream path.
        match path.components().next() {
            Some(Component::Prefix(prefix)) if !matches!(prefix.kind(), Prefix::Disk(_)) => return false,
            _ => {}
        }
        return path.components().all(|component| {
            !matches!(component, Component::Normal(name) if name.to_string_lossy().contains(':'))
        });
    }
    #[cfg(unix)]
    { let _ = path; true }
}

fn resolve_local_link(st: &AppState, href: &str) -> Result<PathBuf, String> {
    static LINKS: std::sync::OnceLock<regex::Regex> = std::sync::OnceLock::new();
    let links = LINKS.get_or_init(|| regex::Regex::new(
        r#"(?is)<a\b[^>]*?\shref\s*=\s*(?:"([^"]*)"|'([^']*)')"#).unwrap());
    let declared = links.captures_iter(&st.preview_html).any(|caps| {
        let value = caps.get(1).or_else(|| caps.get(2)).unwrap().as_str();
        let value = decode_html_attribute(value);
        value == href
    });
    if !declared { return Err("This link is not in the current preview.".into()); }
    let target = href.split(['?', '#']).next().unwrap_or("");
    let origin = format!("http://127.0.0.1:{}", st.preview_port);
    let asset = format!("/asset/{}/", st.grant);
    let doc = format!("/doc/{}/", st.grant);
    let path = if target.starts_with("file:") {
        url::Url::parse(target).ok()
            .filter(|url| url.host_str().is_none())
            .and_then(|url| url.to_file_path().ok())
            .ok_or("Only local file links are supported.")?
    } else {
        let local = target.strip_prefix(&origin).unwrap_or(target);
        if let Some(path) = local.strip_prefix(&asset) {
            asset_path(path).ok_or("Invalid asset path.")?
        } else if let Some(path) = local.strip_prefix(&doc) {
            st.doc_dir().join(percent_decode(path))
        } else if cfg!(windows) && Path::new(target).is_absolute() && !target.starts_with("//") {
            PathBuf::from(percent_decode(target))
        } else if target.contains(":") || target.starts_with("//") {
            return Err("Unsupported local link.".into());
        } else {
            let path = percent_decode(target);
            if let Some(rest) = path.strip_prefix("~/") {
                std::env::home_dir().unwrap_or_default().join(rest)
            } else { st.doc_dir().join(path) }
        }
    };
    canonical_local_file(path)
}

// Shell opening a script, shortcut or executable would run it. Only pass
// known document and media types to Windows file associations.
#[cfg(windows)]
fn windows_document(path: &Path) -> bool {
    let ext = path.extension().and_then(|e| e.to_str()).unwrap_or("").to_ascii_lowercase();
    AppState::is_image_path(path) || matches!(ext.as_str(),
        "doc" | "docx" | "ppt" | "pptx" | "xls" | "xlsx" | "pdf" | "txt" | "csv" |
        "rtf" | "odt" | "ods" | "odp" | "epub" | "mp3" | "wav" | "mp4" | "webm" | "ogg")
}

fn canonical_local_file(path: PathBuf) -> Result<PathBuf, String> {
    if !local_path(&path) { return Err("Only local files are supported.".into()); }
    let path = crate::state::canonicalize(path).map_err(|e| format!("Cannot open linked file: {e}"))?;
    if !path.is_file() { return Err("The link does not point to a file.".into()); }
    Ok(path)
}

// Serialize directly into the HTTP body, avoiding a second tree of line
// strings and fold objects on each background editor update.
#[derive(Serialize)]
struct HighlightResponse {
    structure: crate::structure::Structure,
    html: Option<String>,
    patch: crate::syntax::HighlightPatch,
    highlight_base: u64,
    modified: bool,
    is_html: bool,
    name: String,
}

fn handle_api(
    action: &str,
    body: &[u8],
    _port: u16,
    state: &Arc<Mutex<AppState>>,
    proxy: &Option<EventLoopProxy<UiCommand>>,
) -> Response<std::io::Cursor<Vec<u8>>> {
    let Ok(value) = serde_json::from_slice::<serde_json::Value>(body) else {
        return json_response(&serde_json::json!({"error":"Invalid request."}), 400);
    };
    if value.get("content").and_then(|v| v.as_str()).is_some_and(|s| s.len() > MAX_DOCUMENT) {
        return json_response(&serde_json::json!({"error":"Document exceeds 5 MiB."}), 413);
    }
    // Window actions don't read or change the document revision.
    let window_action = match action {
        "drag_window" => Some(UiCommand::DragWindow),
        #[cfg(target_os = "linux")]
        "minimize_window" => Some(UiCommand::Minimize),
        #[cfg(target_os = "linux")]
        "toggle_maximize" => Some(UiCommand::ToggleMaximize),
        _ => None,
    };
    if let Some(command) = window_action {
        send_ui(proxy, command);
        return json_response(&serde_json::json!({ "ok": true }), 200);
    }
    let gate = state.lock().unwrap().api_gate.clone();
    let _transaction = if action != "preview" { Some(gate.lock().unwrap()) } else { None };
    if action != "preview" && action != "init" {
        let mut st = state.lock().unwrap();
        if !sync_request(&mut st, &value) { return stale_response(); }
    }
    match action {
        "init" => {
            #[cfg(target_os = "linux")]
            send_ui(proxy, UiCommand::SyncWindowControls);
            let mut st = state.lock().unwrap();
            let snapshot = st.snapshot();
            let text = st.content.clone();
            let html = render_highlight_for_state(&mut st, &text);
            let title = st.window_title();
            drop(st);
            send_ui(proxy, UiCommand::SetTitle(title));
            let fonts = list_fonts();
            json_response(
                &serde_json::json!({
                    "snapshot": snapshot,
                    "html": html,
                    "fonts": fonts,
                }),
                200,
            )
        }
        "highlight" => {
            let Some(text) = value.get("content").and_then(|v| v.as_str()) else {
                return json_response(&serde_json::json!({ "error": "bad payload" }), 400);
            };
            // sync_request already applied this revision to the document.
            let mut st = state.lock().unwrap();
            let base = value.get("highlight_base").and_then(|v| v.as_u64());
            let compatible = base == Some(st.highlights.generation);
            let is_html = st.is_html_document();
            let spell_enabled = !is_html && st.spell.enabled;
            let st_ref: &mut AppState = &mut st;
            let patch = st_ref.highlights.update(text, is_html, if spell_enabled { Some(&st_ref.spell) } else { None });
            let html = if compatible { None } else { Some(st.highlights.full_html()) };
            send_ui(proxy, UiCommand::SetTitle(st.window_title()));
            let name = st.display_name();
            let modified = st.modified;
            let generation = st.highlights.generation;
            drop(st);
            json_response(&HighlightResponse {
                structure: crate::structure::analyze(text, is_html),
                html, patch, highlight_base: generation, modified, is_html, name,
            }, 200)
        }

        "preview" => {
            let Ok(payload) = serde_json::from_slice::<PreviewPayload>(body) else {
                return json_response(&serde_json::json!({ "error": "bad payload" }), 400);
            };
            let (support_dir, enhanced, is_html, filename, theme, font_family, font_size, cache_hit, document_id, revision, gen) = {
                let mut st = state.lock().unwrap();
                if !sync_request(&mut st, &value) { return stale_response(); }
                if payload.content != st.content {
                    st.update_content(payload.content.clone());
                }
                let default_file = st.doc_dir().join(if st.is_html_document() {
                    "Untitled.html"
                } else {
                    "Untitled.md"
                });
                let filename = st.path.clone().unwrap_or(default_file);
                let mut hasher = DefaultHasher::new();
                payload.content.hash(&mut hasher);
                filename.hash(&mut hasher);
                st.prefs.theme.hash(&mut hasher);
                st.prefs.preview_font_family.hash(&mut hasher);
                st.prefs.preview_font_size.hash(&mut hasher);
                st.enhanced.hash(&mut hasher);
                st.is_html_document().hash(&mut hasher);
                let key = hasher.finish();

                // Reuse cached preview HTML instantaneously if nothing changed (skip for HTML so fresh JS state can run)
                let hit = if !st.is_html_document() && !payload.content.contains("@import") && st.preview_cache_key == Some(key) && !st.preview_last_url.is_empty() {
                    Some((
                        st.preview_last_url.clone(),
                        st.preview_last_status.clone(),
                        st.preview_last_styled,
                    ))
                } else {
                    None
                };
                (
                    st.support_dir.clone(),
                    st.enhanced,
                    st.is_html_document(),
                    filename,
                    st.prefs.theme.clone(),
                    st.prefs.preview_font_family.clone(),
                    st.prefs.preview_font_size,
                    (key, hit.clone()),
                    st.document_id,
                    st.revision,
                    if hit.is_none() { st.next_preview_gen() } else { st.preview_gen.load(std::sync::atomic::Ordering::Relaxed) },
                )
            };

            let (cache_key, hit) = cache_hit;
            if let Some((url, status_text, has_author_styles)) = hit {
                return json_response(
                    &serde_json::json!({
                        "ok": true,
                        "url": url,
                        "status": status_text,
                        "has_author_styles": has_author_styles,
                    }),
                    200,
                );
            }

            let Ok(grant) = generate_token() else { return stale_response() };
            let Ok(nonce) = generate_token() else { return stale_response() };
            let interactive = is_html && payload.interactive;
            let preview_port = state.lock().unwrap().preview_port;
            let origin = format!("http://127.0.0.1:{preview_port}");
            let doc_prefix = format!("/doc/{grant}/");
            let doc_base_href = format!("{origin}{doc_prefix}");
            let asset_prefix = format!("{origin}/asset/{grant}");

            let (rendered_html, status_text, has_author_styles, ok) = if is_html {
                let source = if interactive {
                    tailwind_script().replace_all(&payload.content,
                        format!(r#"<script src="{origin}/vendor/{grant}/tailwind.js"></script>"#))
                } else {
                    std::borrow::Cow::Borrowed(payload.content.as_str())
                };
                let (prepared, has_styles) = prepare_html_document(
                    &source,
                    &doc_base_href,
                    &doc_prefix,
                    &theme,
                    &font_family,
                    font_size,
                    &nonce,
                    payload.scroll_y,
                );
                (
                    prepared,
                    if interactive { "HTML preview · Scripts enabled" }
                    else if tailwind_script().is_match(&source) {
                        "Scripts blocked · Enable scripts for Tailwind styling and controls"
                    } else { "HTML preview · Scripts blocked" }.to_string(),
                    has_styles,
                    true,
                )
            } else if enhanced {
                match render_crossnote(
                    &support_dir,
                    &payload.content,
                    &filename,
                    &theme,
                    &font_family,
                    font_size,
                    &asset_prefix,
                    &doc_base_href,
                    &doc_prefix,
                    payload.scroll_y,
                    &nonce,
                ) {
                    Ok(h) => (
                        h,
                        "Markdown · Crossnote".to_string(),
                        false,
                        true,
                    ),
                    Err(err) => {
                        let (bg, fg) = if theme == "light" {
                            ("#ffffff", "#333333")
                        } else {
                            ("#24292e", "#cccccc")
                        };
                        let err_page = format!(
                            "<!DOCTYPE html><html><body style=\"background:{bg};color:{fg};font:16px sans-serif;padding:32px\">\
                             <h2>Preview could not be rendered</h2><p>{}</p></body></html>",
                            escape_html(&err)
                        );
                        (err_page, "Preview could not be rendered".to_string(), false, false)
                    }
                }
            } else {
                let h = render_basic_markdown(
                    &payload.content,
                    &theme,
                    &font_family,
                    font_size,
                    &doc_base_href,
                    &doc_prefix,
                    &nonce,
                    payload.scroll_y,
                );
                (
                    h,
                    "Markdown · Basic".to_string(),
                    false,
                    true,
                )
            };

            let url = format!("{origin}/preview/{grant}/{gen}/index.html");
            {
                let mut st = state.lock().unwrap();
                if st.document_id != document_id || st.revision != revision
                    || st.preview_gen.load(std::sync::atomic::Ordering::Relaxed) != gen
                    || st.prefs.theme != theme || st.prefs.preview_font_family != font_family
                    || st.prefs.preview_font_size != font_size {
                    return stale_response();
                }
                if rendered_html.len() > 32 * 1024 * 1024 {
                    return json_response(&serde_json::json!({"error":"Preview exceeds 32 MiB."}), 413);
                }
                let scripts = if interactive {
                    "'self' 'unsafe-inline'".to_string()
                } else { format!("'nonce-{nonce}'") };
                let connect = if interactive { "'self'" } else { "'none'" };
                st.preview_policy = format!("default-src 'none'; base-uri 'self'; form-action 'none'; object-src 'none'; frame-src 'none'; worker-src 'none'; script-src {scripts}; connect-src {connect}; style-src 'self' 'unsafe-inline'; img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' data: blob:");
                st.interactive = interactive;
                st.grant = grant;
                st.preview_html = rendered_html;
                st.preview_is_html = is_html;
                st.preview_last_url = url.clone();
                if ok && !is_html {
                    st.preview_cache_key = Some(cache_key);
                    st.preview_last_status = status_text.clone();
                    st.preview_last_styled = has_author_styles;
                } else {
                    st.preview_cache_key = None;
                }
            }

            json_response(
                &serde_json::json!({
                    "ok": ok,
                    "url": url,
                    "status": status_text,
                    "has_author_styles": has_author_styles,
                }),
                200,
            )
        }
        "complete" => {
            let Ok(payload) = serde_json::from_slice::<CompletePayload>(body) else {
                return json_response(&serde_json::json!({ "start": 0, "end": 0, "items": [] }), 400);
            };
            let st = state.lock().unwrap();
            let base = st.doc_dir();
            let resp = suggest_indexed(
                &payload.content,
                payload.cursor,
                Some(&base),
                payload.explicit,
                st.is_html_document(),
                &st.prefs,
                &st.spell,
                &st.words,
            );
            json_response(&resp, 200)
        }
        "quick_fix" => {
            let Ok(payload) = serde_json::from_slice::<CursorPayload>(body) else {
                return json_response(&serde_json::json!({ "start": 0, "end": 0, "items": [] }), 400);
            };
            let st = state.lock().unwrap();
            let resp = quick_fix(&payload.content, payload.cursor, st.is_html_document(), &st.prefs, &st.spell);
            json_response(&resp, 200)
        }
        "autocorrect" => {
            let Ok(payload) = serde_json::from_slice::<AutocorrectPayload>(body) else {
                return json_response(&serde_json::json!({ "changed": false }), 400);
            };
            let st = state.lock().unwrap();
            if st.is_html_document() || !st.spell.enabled || !st.spell.auto_correct_enabled {
                return json_response(&serde_json::json!({ "changed": false }), 200);
            }
            let cursor_byte = utf16_to_byte(&payload.content, payload.cursor);
            let check_pos = cursor_byte.saturating_sub(payload.boundary.len());
            if check_pos == 0 || is_cursor_in_non_prose(&payload.content, check_pos.saturating_sub(1)) {
                return json_response(&serde_json::json!({ "changed": false }), 200);
            }
            let line_start = payload.content[..check_pos].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let line = &payload.content[line_start..check_pos];
            let trimmed = line.trim_start();
            if trimmed.starts_with("``")
                || trimmed.starts_with("~~~")
                || trimmed.starts_with("$$")
                || trimmed.starts_with("---")
            {
                return json_response(&serde_json::json!({ "changed": false }), 200);
            }
            let col = check_pos - line_start;
            let Some((ws, wl, word)) = st.spell.word_at_position(line, col) else {
                return json_response(&serde_json::json!({ "changed": false }), 200);
            };
            if ws + wl != col {
                return json_response(&serde_json::json!({ "changed": false }), 200);
            }
            let Some(replacement) = st.spell.auto_correct(&word) else {
                return json_response(&serde_json::json!({ "changed": false }), 200);
            };
            if replacement == word {
                return json_response(&serde_json::json!({ "changed": false }), 200);
            }
            json_response(
                &serde_json::json!({
                    "changed": true,
                    "start": byte_to_utf16(&payload.content, line_start + ws),
                    "end": byte_to_utf16(&payload.content, line_start + ws + wl),
                    "original": word,
                    "replacement": replacement,
                }),
                200,
            )
        }
        "spell_context" => {
            let Ok(payload) = serde_json::from_slice::<CursorPayload>(body) else {
                return json_response(&serde_json::json!({ "found": false }), 400);
            };
            let st = state.lock().unwrap();
            if st.is_html_document() || !st.spell.enabled {
                return json_response(
                    &serde_json::json!({ "found": false, "auto_correct": st.spell.auto_correct_enabled }),
                    200,
                );
            }
            let cursor_byte = utf16_to_byte(&payload.content, payload.cursor);
            if is_cursor_in_non_prose(&payload.content, cursor_byte) {
                return json_response(
                    &serde_json::json!({ "found": false, "auto_correct": st.spell.auto_correct_enabled }),
                    200,
                );
            }
            let line_start = payload.content[..cursor_byte].rfind('\n').map(|i| i + 1).unwrap_or(0);
            let line_end = payload.content[cursor_byte..]
                .find('\n')
                .map(|i| cursor_byte + i)
                .unwrap_or(payload.content.len());
            let line = &payload.content[line_start..line_end];
            if let Some((ws, wl, word)) = st.spell.word_at_position(line, cursor_byte - line_start) {
                if !st.spell.is_correct(&word) {
                    let sugs = st.spell.suggestions(&word, 5);
                    return json_response(
                        &serde_json::json!({
                            "found": true,
                            "word": word,
                            "start": byte_to_utf16(&payload.content, line_start + ws),
                            "end": byte_to_utf16(&payload.content, line_start + ws + wl),
                            "suggestions": sugs,
                            "auto_correct": st.spell.auto_correct_enabled,
                        }),
                        200,
                    );
                }
            }
            json_response(
                &serde_json::json!({ "found": false, "auto_correct": st.spell.auto_correct_enabled }),
                200,
            )
        }
        "spell_action" => {
            let Ok(payload) = serde_json::from_slice::<SpellActionPayload>(body) else {
                return json_response(&serde_json::json!({ "ok": false }), 400);
            };
            let mut st = state.lock().unwrap();
            st.highlights.clear();
            match payload.action.as_str() {
                "add_dict" => st.add_dictionary_word(&payload.word),
                "ignore_word" => st.spell.ignore_word(&payload.word),
                "toggle_autocorrect" => {
                    st.prefs.auto_correct = payload.enabled;
                    st.spell.auto_correct_enabled = payload.enabled && st.spell.enabled;
                    crate::settings::save_preferences(&st.prefs);
                }
                _ => {}
            }
            let text = if payload.content.is_empty() {
                st.content.clone()
            } else {
                payload.content
            };
            let html = render_highlight_for_state(&mut st, &text);
            json_response(
                &serde_json::json!({
                    "ok": true,
                    "html": html,
                    "auto_correct": st.spell.auto_correct_enabled,
                }),
                200,
            )
        }
        "new" => {
            let payload = serde_json::from_slice::<NewPayload>(body).ok();
            match ensure_can_leave(state, proxy, payload.and_then(|p| p.content)) {
                Ok(false) => return json_response(&serde_json::json!({ "cancelled": true }), 200),
                Err(e) => {
                    send_ui(proxy, UiCommand::ShowError { title: "Cannot save file".into(), message: e.clone() });
                    return json_response(&serde_json::json!({ "cancelled": true, "error": e }), 200);
                }
                Ok(true) => {}
            }
            let (snapshot, html, title) = {
                let mut st = state.lock().unwrap();
                st.new_document();
                let html = render_highlight_for_state(&mut st, "");
                (st.snapshot(), html, st.window_title())
            };
            send_ui(proxy, UiCommand::SetTitle(title));
            json_response(&serde_json::json!({ "cancelled": false, "snapshot": snapshot, "html": html }), 200)
        }
        "open" => {
            let payload = serde_json::from_slice::<OpenPayload>(body).unwrap_or(OpenPayload {
                path: None,
                rel: None,
                content: None,
            });
            let target_path = if let Some(p) = payload.path {
                PathBuf::from(p)
            } else if let Some(rel) = payload.rel {
                let candidate = state.lock().unwrap().doc_dir().join(rel);
                if !AppState::is_linkable_path(&candidate) || !within_root(&candidate, &state.lock().unwrap().doc_dir()) {
                    return json_response(&serde_json::json!({ "cancelled": true }), 200);
                }
                candidate
            } else {
                let dir = state.lock().unwrap().dialog_dir();
                match ask_open_dialog(proxy, dir) {
                    Some(p) => p,
                    None => return json_response(&serde_json::json!({ "cancelled": true }), 200),
                }
            };

            // Validate readability before prompting to discard unsaved work
            if let Err(err) = read_bounded(&target_path, MAX_DOCUMENT)
                .map_err(|e| format!("Could not read file: {e}"))
                .and_then(|b| {
                    let slice = if b.starts_with(&[0xEF, 0xBB, 0xBF]) { &b[3..] } else { &b[..] };
                    std::str::from_utf8(slice).map(|_| ()).map_err(|e| format!("Invalid UTF-8: {e}"))
                })
            {
                send_ui(proxy, UiCommand::ShowError { title: "Cannot open file".into(), message: err.clone() });
                return json_response(&serde_json::json!({ "cancelled": true, "error": err }), 200);
            }

            match ensure_can_leave(state, proxy, payload.content) {
                Ok(false) => return json_response(&serde_json::json!({ "cancelled": true }), 200),
                Err(e) => {
                    send_ui(proxy, UiCommand::ShowError { title: "Cannot save file".into(), message: e.clone() });
                    return json_response(&serde_json::json!({ "cancelled": true, "error": e }), 200);
                }
                Ok(true) => {}
            }

            let mut st = state.lock().unwrap();
            if let Err(err) = st.load_file(&target_path) {
                drop(st);
                send_ui(proxy, UiCommand::ShowError { title: "Cannot open file".into(), message: err.clone() });
                return json_response(&serde_json::json!({ "cancelled": true, "error": err }), 200);
            }
            let snapshot = st.snapshot();
            let text = st.content.clone();
            let html = render_highlight_for_state(&mut st, &text);
            let title = st.window_title();
            drop(st);
            send_ui(proxy, UiCommand::SetTitle(title));
            json_response(&serde_json::json!({ "cancelled": false, "snapshot": snapshot, "html": html }), 200)
        }
        "follow_link" | "navigate_history" => {
            let mut st = state.lock().unwrap();
            st.scroll_y = value.get("scroll_y").and_then(|v| v.as_i64()).unwrap_or(0).max(0);
            if action == "follow_link" {
                if st.interactive {
                    return json_response(&serde_json::json!({"error":"Disable scripts before following links."}), 403);
                }
                let href = value.get("href").and_then(|v| v.as_str()).unwrap_or("");
                let path = match resolve_local_link(&st, href) {
                    Ok(path) => path,
                    Err(error) => return json_response(&serde_json::json!({"error":error}), 400),
                };
                if !AppState::is_linkable_path(&path) {
                    #[cfg(windows)]
                    if !windows_document(&path) {
                        return json_response(&serde_json::json!({"error":"This file type cannot be launched from a document."}), 403);
                    }
                    send_ui(proxy, UiCommand::OpenLocalFile(path));
                    return json_response(&serde_json::json!({"external":true}), 200);
                }
                if let Err(error) = st.follow_link(&path) {
                    return json_response(&serde_json::json!({"error":error}), 400);
                }
            } else {
                let forward = value.get("forward").and_then(|v| v.as_bool()).unwrap_or(false);
                if !st.navigate_history(forward) {
                    return json_response(&serde_json::json!({"cancelled":true}), 200);
                }
            }
            let snapshot = st.snapshot();
            let text = st.content.clone();
            let html = render_highlight_for_state(&mut st, &text);
            send_ui(proxy, UiCommand::SetTitle(st.window_title()));
            json_response(&serde_json::json!({"snapshot":snapshot,"html":html}), 200)
        }
        "save" => {
            if state.lock().unwrap().read_only {
                return json_response(&serde_json::json!({"saved":false,"error":"Linked documents are read-only. Use Open to edit this file."}), 403);
            }
            let payload = serde_json::from_slice::<SavePayload>(body).unwrap_or(SavePayload {
                save_as: false,
                content: None,
            });
            match do_save(state, proxy, payload.save_as, payload.content) {
                Ok(saved) => {
                    let mut st = state.lock().unwrap();
                    let snapshot = st.snapshot();
                    let text = st.content.clone();
                    let html = render_highlight_for_state(&mut st, &text);
                    json_response(&serde_json::json!({ "saved": saved, "snapshot": snapshot, "html": html }), 200)
                }
                Err(err) => {
                    send_ui(proxy, UiCommand::ShowError { title: "Cannot save file".into(), message: err.clone() });
                    json_response(&serde_json::json!({ "saved": false, "error": err }), 200)
                }
            }
        }
        "toggle_theme" => {
            let mut st = state.lock().unwrap();
            st.prefs.theme = if st.prefs.theme == "dark" {
                "light".to_string()
            } else {
                "dark".to_string()
            };
            crate::settings::save_preferences(&st.prefs);
            let theme = st.prefs.theme.clone();
            json_response(&serde_json::json!({ "theme": theme }), 200)
        }
        "save_settings" => {
            let Ok(prefs) = serde_json::from_slice::<AppPreferences>(body) else {
                return json_response(&serde_json::json!({ "ok": false }), 400);
            };
            let mut st = state.lock().unwrap();
            st.apply_preferences(prefs);
            let text = st.content.clone();
            let html = render_highlight_for_state(&mut st, &text);
            let updated = st.prefs.clone();
            json_response(&serde_json::json!({ "ok": true, "prefs": updated, "html": html }), 200)
        }
        "revoke_preview" => {
            let mut st = state.lock().unwrap();
            if value.get("url").and_then(|v| v.as_str()) == Some(st.preview_last_url.as_str()) {
                st.invalidate_preview_cache();
                st.next_preview_gen();
            }
            json_response(&serde_json::json!({"ok":true}), 200)
        }
        "open_external" => {
            if state.lock().unwrap().interactive {
                return json_response(&serde_json::json!({"error":"Disable scripts before following links."}), 403);
            }
            if let Ok(payload) = serde_json::from_slice::<ExternalPayload>(body) {
                if payload.url.starts_with("https://") || payload.url.starts_with("http://") || payload.url.starts_with("mailto:") {
                    send_ui(proxy, UiCommand::OpenExternal(payload.url));
                }
            }
            json_response(&serde_json::json!({ "ok": true }), 200)
        }
        "quit" => {
            let payload = serde_json::from_slice::<NewPayload>(body).ok();
            match ensure_can_leave(state, proxy, payload.and_then(|p| p.content)) {
                Ok(true) => {
                    send_ui(proxy, UiCommand::RequestQuit);
                    json_response(&serde_json::json!({ "quit": true }), 200)
                }
                _ => json_response(&serde_json::json!({ "quit": false }), 200),
            }
        }
        _ => json_response(&serde_json::json!({ "error": "unknown endpoint" }), 404),
    }
}

#[cfg(test)]
mod regression_tests {
    use super::*;
    #[cfg(windows)]
    #[test]
    fn windows_drive_assets_and_document_types() {
        let doc = Path::new(r"C:\Study notes\report.docx");
        assert_eq!(asset_path("C%3A/Study%20notes/report.docx").as_deref(), Some(doc));
        assert!(windows_document(doc));
        assert!(!windows_document(Path::new("report.docx.exe")));
        assert!(!windows_document(Path::new("shortcut.lnk")));
        assert!(asset_path("%5C%5Cserver%5Cshare%5Cfile.pdf").is_none());
        assert!(asset_path("C%3A/note.md%3Astream").is_none());
    }

    #[test]
    fn local_links_route_documents_and_preserve_unsaved_navigation() {
        let dir = crate::tests::temp_dir("links");
        fs::create_dir_all(dir.join("sub")).unwrap();
        let origin = dir.join("origin.md");
        let child = dir.join("sub/child.md");
        let html = dir.join("page.html");
        let docx = dir.join("report & notes.docx");
        fs::write(&origin, "# Original").unwrap();
        fs::write(&child, "# Child").unwrap();
        fs::write(&html, "<h1>HTML</h1>").unwrap();
        fs::write(&docx, [0, 255, 1]).unwrap();
        let mut st = AppState::new(dir.to_path_buf(), false, "links".into());
        st.load_file(&origin).unwrap();
        st.update_content("# Original unsaved".into());
        st.preview_port = 12345;
        st.grant = "links".into();
        let absolute = url::Url::from_file_path(&docx).unwrap().to_string();
        let asset = format!("http://127.0.0.1:12345/asset/links/{}", crate::html_preview::percent_encode(docx.to_str().unwrap().replace('\\', "/").trim_start_matches('/')));
        st.preview_html = format!(r#"<a href="sub/child.md">child</a><a href="report%20%26%20notes.docx">report</a><a href="{absolute}">absolute</a><a href="{asset}">asset</a><a href="missing.docx">missing</a>"#);
        for link in ["report%20%26%20notes.docx", &absolute, &asset] {
            assert_eq!(resolve_local_link(&st, link).unwrap(), docx);
        }
        assert!(resolve_local_link(&st, "/etc/passwd").is_err());
        assert!(resolve_local_link(&st, "missing.docx").is_err());
        let state = Arc::new(Mutex::new(st));
        let external = serde_json::json!({"href":asset}).to_string();
        let response = handle_api("follow_link", external.as_bytes(), 0, &state, &None);
        let mut body = String::new();
        response.into_reader().read_to_string(&mut body).unwrap();
        assert!(body.contains("\"external\":true"));
        assert_eq!(state.lock().unwrap().path.as_ref(), Some(&origin));
        assert!(state.lock().unwrap().back.is_empty());
        let link = serde_json::json!({"href":"sub/child.md","scroll_y":123}).to_string();
        assert_eq!(handle_api("follow_link", link.as_bytes(), 0, &state, &None).status_code().0, 200);
        {
            let mut st = state.lock().unwrap();
            assert!(st.read_only);
            assert_eq!(st.path.as_ref(), Some(&child));
            st.update_content("should not be written".into());
            assert_eq!(st.content, "# Child");
            assert!(st.save_to_path(&child).is_err());
            st.preview_html = r#"<a href="../page.html">HTML</a>"#.into();
            assert_eq!(resolve_local_link(&st, "../page.html").unwrap(), html);
        }
        assert_eq!(handle_api("save", b"{}", 0, &state, &None).status_code().0, 403);
        assert!(!ensure_can_leave(&state, &None, None).unwrap(), "unsaved origin still requires confirmation on close");
        {
            let mut st = state.lock().unwrap();
            assert!(st.navigate_history(false));
            assert!(!st.read_only);
            assert_eq!(st.content, "# Original unsaved");
            assert!(st.modified);
            assert_eq!(st.scroll_y, 123);
            assert!(st.navigate_history(true));
            assert!(st.read_only);
            assert_eq!(st.content, "# Child");
            assert!(st.navigate_history(false));
            st.follow_link(&html).unwrap();
            assert!(st.forward.is_empty(), "a new link discards the old forward branch");
            let before = st.history_entry();
            assert!(st.follow_link(&dir.join("missing.md")).is_err());
            assert_eq!(st.path, before.path);
            assert_eq!(st.back.len(), 1);
            st.new_document();
            assert!(!st.read_only && st.back.is_empty() && st.forward.is_empty());
        }
        assert_eq!(fs::read_to_string(&origin).unwrap(), "# Original");
        assert_eq!(fs::read_to_string(&child).unwrap(), "# Child");
    }

    #[test]
    fn external_change_cannot_be_overwritten_without_confirmation() {
        let dir = crate::tests::temp_dir("save-conflict");
        let file = dir.join("note.md");
        fs::write(&file, "original").unwrap();
        let mut app = AppState::new(PathBuf::from("/tmp"), false, "test".into());
        app.load_file(&file).unwrap();
        fs::write(&file, "external change").unwrap();
        let state = Arc::new(Mutex::new(app));
        assert!(!do_save(&state, &None, false, Some("latest unsaved text".into())).unwrap());
        assert_eq!(fs::read_to_string(&file).unwrap(), "external change");
        assert_eq!(state.lock().unwrap().content, "latest unsaved text");
    }
    #[test]
    fn stale_edits_cannot_replace_newer_text_or_another_document() {
        let mut st = AppState::new(PathBuf::from("/tmp"), false, "test".into());
        let id = st.document_id;
        assert!(sync_request(&mut st, &serde_json::json!({"document_id":id,"revision":2,"content":"latest"})));
        assert!(!sync_request(&mut st, &serde_json::json!({"document_id":id,"revision":1,"content":"old"})));
        assert_eq!(st.content, "latest");
        st.new_document();
        assert!(!sync_request(&mut st, &serde_json::json!({"document_id":id,"revision":99,"content":"old file"})));
        assert!(st.content.is_empty());
    }
}
