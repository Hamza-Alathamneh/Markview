//! Desktop checks run in their own GTK process with isolated preferences.
//! The scripts exercise real textarea, selection, clipboard and iframe events.
use super::{support_dir, temp_dir};
use crate::{start_server, AppState};
use gtk::{gdk, glib, prelude::*};
use glib::translate::ToGlibPtr;
use std::{fs, path::Path, sync::{Arc, Mutex}, time::Duration};
use webkit2gtk::{UserContentInjectedFrames, UserContentManagerExt, UserScript,
                 UserScriptInjectionTime, WebView, WebViewExt};

#[test]
#[ignore = "requires a graphical session and loopback"]
fn desktop() {
    if std::env::var_os("MARKVIEW_UI_TEST_CHILD").is_none() {
        let root = temp_dir("webkit");
        let status = std::process::Command::new(std::env::current_exe().unwrap())
            .args(["--ignored", "--exact", "tests::browser::desktop", "--nocapture"])
            .env("MARKVIEW_UI_TEST_CHILD", "1")
            .env("XDG_CONFIG_HOME", root.join("config"))
            .status().unwrap();
        assert!(status.success());
        return;
    };
    let folder = temp_dir("windows");
    gtk::init().expect("GTK display required");
    let context = glib::MainContext::default();
    context.block_on(async {
        for enhanced in [false, true] {
            let dir = folder.join(if enhanced { "links" } else { "editor" });
            fs::create_dir(&dir).unwrap();
            glib::future_with_timeout(Duration::from_secs(45), run(&dir, enhanced))
                .await.expect("WebKit suite timed out");
        }
    });
    crate::renderer::shutdown_crossnote_worker();
}

fn click(view: &WebView, x: f64, y: f64) {
    let device = view.display().default_seat().unwrap().pointer().unwrap();
    view.grab_focus();
    for kind in [gdk::EventType::ButtonPress, gdk::EventType::ButtonRelease] {
        let mut event = gdk::Event::new(kind);
        let button = event.downcast_mut::<gdk::EventButton>().unwrap().as_mut();
        // GDK owns and releases this reference with the event.
        button.window = view.window().unwrap().to_glib_full();
        button.send_event = 1;
        button.button = 1;
        button.x = x;
        button.y = y;
        event.set_device(Some(&device));
        view.event(&event);
    }
}

async fn run(root: &Path, enhanced: bool) {
    let notes = root.join("notes.md");
    fs::write(&notes, "# Browser test\n").unwrap();
    let view = WebView::new();
    let test = if enhanced {
        fs::create_dir(root.join("sub")).unwrap();
        fs::write(root.join("sub/child.md"), "# Child body\n[Next](../second.md)").unwrap();
        fs::write(root.join("second.md"), "# Second linked document").unwrap();
        let docx = root.join("report & notes.docx");
        fs::write(&docx, "test external document").unwrap();
        view.user_content_manager().unwrap().add_script(&UserScript::new(
            include_str!("../../tests/link_probe.js"), UserContentInjectedFrames::AllFrames,
            UserScriptInjectionTime::Start, &[], &[]));
        include_str!("../../tests/link_navigation_smoke.js")
            .replace("__DOCX_URI__", url::Url::from_file_path(docx).unwrap().as_str())
    } else {
        let html = root.join("interactive.html");
        fs::write(root.join("data.json"), r#"{"local":true}"#).unwrap();
        fs::write(&html, include_str!("../../tests/interactive.html")).unwrap();
        include_str!("../../tests/webkit_smoke.js")
            .replace("__HTML_FILE__", &serde_json::to_string(&html).unwrap())
    };
    let mut app = AppState::new(support_dir(), enhanced, "browser-test".into());
    app.load_file(&notes).unwrap();
    let port = start_server(Arc::new(Mutex::new(app)), None, false).unwrap();
    let window = gtk::Window::new(gtk::WindowType::Toplevel);
    window.set_default_size(1000, 760);
    window.add(&view);
    window.show_all();
    view.load_uri(&format!("http://127.0.0.1:{port}/app/browser-test/"));
    while view.is_loading() { glib::timeout_future(Duration::from_millis(25)).await; }
    let script = format!("window.testPassed=[];{test}\nvoid 0;");
    view.evaluate_javascript_future(&script, None, None).await.unwrap();
    let poll = "(() => { const click=window.testClickRequest; window.testClickRequest=null;
                return JSON.stringify({result:window.testResult,click}); })()";
    loop {
        glib::timeout_future(Duration::from_millis(150)).await;
        let value = view.evaluate_javascript_future(poll, None, None).await.unwrap();
        let status: serde_json::Value = serde_json::from_str(&value.to_string()).unwrap();
        if let Some(point) = status["click"].as_object() {
            click(&view, point["x"].as_f64().unwrap(), point["y"].as_f64().unwrap());
        }
        if let Some(result) = status.get("result") {
            assert_eq!(result["ok"], true, "{result}");
            eprintln!("{} WebKit checks passed", result["passed"].as_array().unwrap().len());
            break;
        }
    }
    window.close();
}
