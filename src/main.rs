//! Markview — Native Rust Markdown & Interactive HTML Editor + WebView Preview.
#![cfg_attr(all(windows, not(debug_assertions)), windows_subsystem = "windows")]

#[cfg(target_os = "linux")]
#[path = "linux.rs"]
mod desktop;
#[cfg(windows)]
#[path = "windows.rs"]
mod desktop;

mod complete;
mod html_preview;
mod langs;
mod markdown;
mod renderer;
mod server;
mod settings;
mod spell;
mod state;
mod structure;
mod syntax;

use desktop::*;
use server::{start_server, DiscardChoice, UiCommand};
use settings::resolve_support_dir;
use state::{generate_token, AppState};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};
use tao::dpi::LogicalSize;
use tao::event::{Event, WindowEvent};
use tao::event_loop::{ControlFlow, EventLoopBuilder};
use tao::window::{Icon, WindowBuilder};
use wry::{DragDropEvent, WebViewBuilder};

struct CliArgs {
    file: Option<PathBuf>,
    preview: bool,
    basic: bool,
}

fn parse_args() -> Result<CliArgs, i32> {
    let mut args = std::env::args().skip(1);
    let mut file = None;
    let mut preview = false;
    let mut basic = false;

    while let Some(arg) = args.next() {
        match arg.as_str() {
            "-h" | "--help" => {
                println!(
                    "usage: markview [-h] [--preview] [--basic] [file]\n\n\
                     Markview — native Rust Markdown and HTML editor and preview\n\n\
                     positional arguments:\n  \
                     file        Markdown or HTML file to open\n\n\
                     options:\n  \
                     -h, --help  show this help message and exit\n  \
                     --preview   Start in rendered preview mode\n  \
                     --basic     Use the lightweight native Rust Markdown preview without Node.js"
                );
                return Err(0);
            }
            "--preview" => preview = true,
            "--basic" => basic = true,
            other if other.starts_with('-') => {
                eprintln!("markview: unrecognized option '{other}'\nRun 'markview --help' for usage.");
                return Err(2);
            }
            other => {
                if file.is_none() {
                    file = Some(PathBuf::from(other));
                }
            }
        }
    }
    Ok(CliArgs { file, preview, basic })
}

fn load_window_icon(support_dir: &Path) -> Option<Icon> {
    let icon_path = support_dir.join("icon.png");
    let file = std::fs::File::open(icon_path).ok()?;
    let mut decoder = png::Decoder::new(file);
    decoder.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
    let mut reader = decoder.read_info().ok()?;
    let mut buf = vec![0u8; reader.output_buffer_size()];
    let info = reader.next_frame(&mut buf).ok()?;
    let raw = &buf[..info.buffer_size()];
    let rgba = match info.color_type {
        png::ColorType::Rgba => raw.to_vec(),
        png::ColorType::Rgb => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in raw.chunks_exact(3) {
                out.extend_from_slice(&[chunk[0], chunk[1], chunk[2], 255]);
            }
            out
        }
        png::ColorType::GrayscaleAlpha => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for chunk in raw.chunks_exact(2) {
                out.extend_from_slice(&[chunk[0], chunk[0], chunk[0], chunk[1]]);
            }
            out
        }
        png::ColorType::Grayscale => {
            let mut out = Vec::with_capacity((info.width * info.height * 4) as usize);
            for &g in raw {
                out.extend_from_slice(&[g, g, g, 255]);
            }
            out
        }
        _ => return None,
    };
    Icon::from_rgba(rgba, info.width, info.height).ok()
}

fn main() {
    let cli = match parse_args() {
        Ok(c) => c,
        Err(code) => std::process::exit(code),
    };

    let support_dir = resolve_support_dir();
    let token = generate_token().expect("Cannot start Markview without OS randomness");
    let app_state = Arc::new(Mutex::new(AppState::new(
        support_dir.clone(),
        !cli.basic,
        token.clone(),
    )));

    if let Some(ref file) = cli.file {
        let mut st = app_state.lock().unwrap();
        if let Err(err) = st.load_file(file) {
            eprintln!("markview: cannot open {}: {err}", file.display());
        }
    }

    if !cli.basic && !cli.preview {
        let (doc_dir, theme) = {
            let st = app_state.lock().unwrap();
            (st.doc_dir(), st.prefs.theme.clone())
        };
        renderer::prewarm_crossnote_worker(support_dir.clone(), doc_dir, theme);
    }

    let event_loop = EventLoopBuilder::<UiCommand>::with_user_event().build();
    let proxy = event_loop.create_proxy();

    let port = match start_server(Arc::clone(&app_state), Some(proxy.clone()), cli.preview) {
        Ok(p) => p,
        Err(e) => {
            eprintln!("markview: {e}");
            std::process::exit(1);
        }
    };

    let initial_title = app_state.lock().unwrap().window_title();
    let mut wb = WindowBuilder::new()
        .with_title(&initial_title)
        .with_decorations(cfg!(windows))
        .with_inner_size(LogicalSize::new(1000.0, 760.0))
        .with_min_inner_size(LogicalSize::new(600.0, 420.0));
    if let Some(icon) = load_window_icon(&support_dir) {
        wb = wb.with_window_icon(Some(icon));
    }
    let window = wb.build(&event_loop).expect("Failed to create Markview window");
    #[cfg(target_os = "linux")]
    connect_window_controls(&window, proxy.clone());

    let app_url = format!("http://127.0.0.1:{port}/app/{token}/");
    let local_origin = format!("http://127.0.0.1:{port}/");
    let preview_origin = format!("http://127.0.0.1:{}/", app_state.lock().unwrap().preview_port);

    let drop_state = Arc::clone(&app_state);
    let drop_proxy = proxy.clone();

    #[cfg(windows)]
    let mut context = wry::WebContext::new(Some(settings::windows_data_dir().join("WebView2")));
    #[cfg(windows)]
    let builder = WebViewBuilder::with_web_context(&mut context);
    #[cfg(not(windows))]
    let builder = WebViewBuilder::new();
    let builder = builder
        .with_new_window_req_handler(|_| false)
        .with_url(&app_url)
        .with_navigation_handler(move |url| {
            if url.starts_with(&local_origin) || url.starts_with(&preview_origin) || url == "about:blank" {
                return true;
            }
            false
        })
        .with_drag_drop_handler(move |event| {
            if let DragDropEvent::Drop { paths, .. } = event {
                if let Some(first) = paths.first() {
                    let st = drop_state.lock().unwrap();
                    let payload = if AppState::is_image_path(first) {
                        serde_json::json!({
                            "kind": "image",
                            "snippet": st.format_image_insertion(first),
                        })
                    } else {
                        serde_json::json!({
                            "kind": "file",
                            "path": first.display().to_string(),
                        })
                    };
                    drop(st);
                    let _ = drop_proxy.send_event(UiCommand::OpenExternal(format!(
                        "__MARKVIEW_DROP__{}",
                        payload
                    )));
                }
            }
            true
        });
    let webview = build_view(builder, &window).unwrap_or_else(|e| {
        show_error_dialog(&window, "Markview", &format!("Could not initialize the web view. {e}"));
        std::process::exit(1);
    });

    event_loop.run(move |event, _, control_flow| {
        *control_flow = ControlFlow::Wait;
        match event {
            Event::WindowEvent {
                event: WindowEvent::CloseRequested,
                ..
            } => {
                // The frontend owns the latest edits, including any pending debounced work.
                // Route window-manager close through the same save/conflict flow as Ctrl+Q.
                let _ = webview.evaluate_script("window.__markviewRequestClose?.()");
            }
            Event::UserEvent(cmd) => {
                match cmd {
                    UiCommand::SetTitle(t) => window.set_title(&t),
                    UiCommand::OpenFileDialog { dir, reply } => {
                        let _ = reply.send(open_file_dialog(&window, &dir));
                    }
                    UiCommand::SaveFileDialog {
                        dir,
                        default_name,
                        is_html,
                        reply,
                    } => {
                        let _ = reply.send(save_file_dialog(&window, &dir, &default_name, is_html));
                    }
                    UiCommand::ConfirmDiscard { name, reply } => {
                        let _ = reply.send(show_discard_dialog(&window, &name));
                    }
                    UiCommand::ConfirmOverwrite { reply } => {
                        let _ = reply.send(show_overwrite_dialog(&window));
                    }
                    UiCommand::ShowError { title, message } => {
                        show_error_dialog(&window, &title, &message);
                    }
                    UiCommand::OpenExternal(url) => {
                        if let Some(json_str) = url.strip_prefix("__MARKVIEW_DROP__") {
                            let script = format!("window.__markviewDrop && window.__markviewDrop({json_str});");
                            let _ = webview.evaluate_script(&script);
                        } else if url.starts_with("https://") || url.starts_with("http://") || url.starts_with("mailto:") {
                            let _ = open::that(&url);
                        }
                    }
                    UiCommand::OpenLocalFile(path) => {
                        let error_proxy = proxy.clone();
                        std::thread::spawn(move || {
                            if let Err(error) = open::that_detached(&path) {
                                let _ = error_proxy.send_event(UiCommand::ShowError {
                                    title: "Cannot open linked file".into(), message: error.to_string(),
                                });
                            }
                        });
                    }
                    UiCommand::DragWindow => {
                        let _ = window.drag_window();
                    }
                    #[cfg(target_os = "linux")]
                    UiCommand::Minimize => window.set_minimized(true),
                    #[cfg(target_os = "linux")]
                    UiCommand::ToggleMaximize => toggle_maximize(&window),
                    #[cfg(target_os = "linux")]
                    UiCommand::SyncWindowControls => sync_window_controls(&window, &webview),
                    UiCommand::RequestQuit => {
                        renderer::shutdown_crossnote_worker();
                        *control_flow = ControlFlow::Exit;
                    }
                }
            }
            Event::LoopDestroyed => {
                renderer::shutdown_crossnote_worker();
            }
            _ => {}
        }
    });
}

#[cfg(test)]
mod tests;
