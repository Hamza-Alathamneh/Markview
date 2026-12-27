use super::DiscardChoice;
use gtk::prelude::*;
use std::path::{Path, PathBuf};
use tao::{platform::unix::WindowExtUnix, window::Window};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtUnix};

pub fn build_view(builder: WebViewBuilder, window: &Window) -> wry::Result<WebView> {
    builder.build_gtk(window.default_vbox().expect("GTK default vbox unavailable"))
}

pub fn open_file_dialog(window: &Window, dir: &Path) -> Option<PathBuf> {
    let dialog = gtk::FileChooserNative::new(
        Some("Open Document"),
        Some(window.gtk_window()),
        gtk::FileChooserAction::Open,
        Some("Open"),
        Some("Cancel"),
    );
    if dir.is_dir() {
        let _ = dialog.set_current_folder(dir);
    }
    let filters: &[(&str, &[&str])] = &[
        (
            "Markdown & HTML (*.md, *.html)",
            &["*.md", "*.markdown", "*.mdown", "*.mkd", "*.html", "*.htm"],
        ),
        ("Markdown (*.md)", &["*.md", "*.markdown", "*.mdown", "*.mkd"]),
        ("HTML (*.html, *.htm)", &["*.html", "*.htm"]),
        ("Text files (*.txt)", &["*.txt"]),
        ("All files (*)", &["*"]),
    ];
    for (name, patterns) in filters {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(name));
        for pat in *patterns {
            filter.add_pattern(pat);
        }
        dialog.add_filter(filter);
    }
    let chosen = if dialog.run() == gtk::ResponseType::Accept {
        dialog.filename()
    } else {
        None
    };
    dialog.destroy();
    chosen
}

pub fn save_file_dialog(
    window: &Window,
    dir: &Path,
    default_name: &str,
    is_html: bool,
) -> Option<PathBuf> {
    let dialog = gtk::FileChooserNative::new(
        Some("Save Document"),
        Some(window.gtk_window()),
        gtk::FileChooserAction::Save,
        Some("Save"),
        Some("Cancel"),
    );
    dialog.set_do_overwrite_confirmation(true);
    if dir.is_dir() {
        let _ = dialog.set_current_folder(dir);
    }
    dialog.set_current_name(default_name);
    let filters: &[(&str, &[&str])] = if is_html {
        &[
            ("HTML (*.html, *.htm)", &["*.html", "*.htm"]),
            ("Markdown (*.md)", &["*.md"]),
            ("All files (*)", &["*"]),
        ]
    } else {
        &[
            ("Markdown (*.md)", &["*.md"]),
            ("HTML (*.html, *.htm)", &["*.html", "*.htm"]),
            ("All files (*)", &["*"]),
        ]
    };
    for (name, patterns) in filters {
        let filter = gtk::FileFilter::new();
        filter.set_name(Some(name));
        for pat in *patterns {
            filter.add_pattern(pat);
        }
        dialog.add_filter(filter);
    }
    let chosen = if dialog.run() == gtk::ResponseType::Accept {
        dialog.filename()
    } else {
        None
    };
    dialog.destroy();
    chosen
}

pub fn show_discard_dialog(window: &Window, name: &str) -> DiscardChoice {
    let dialog = gtk::MessageDialog::new(
        Some(window.gtk_window()),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Warning,
        gtk::ButtonsType::None,
        &format!("Save your changes to {name} before continuing?"),
    );
    dialog.set_title("Save changes?");
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Discard", gtk::ResponseType::Reject);
    dialog.add_button("Save", gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Accept);
    let resp = dialog.run();
    dialog.hide();
    unsafe { dialog.destroy(); }
    match resp {
        gtk::ResponseType::Accept => DiscardChoice::Save,
        gtk::ResponseType::Reject => DiscardChoice::Discard,
        _ => DiscardChoice::Cancel,
    }
}

pub fn show_overwrite_dialog(window: &Window) -> bool {
    let dialog = gtk::MessageDialog::new(
        Some(window.gtk_window()),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Warning,
        gtk::ButtonsType::None,
        "This file was changed or removed outside Markview. Overwrite it with your version?",
    );
    dialog.set_title("File changed on disk");
    dialog.add_button("Cancel", gtk::ResponseType::Cancel);
    dialog.add_button("Save", gtk::ResponseType::Accept);
    dialog.set_default_response(gtk::ResponseType::Cancel);
    let resp = dialog.run();
    dialog.hide();
    unsafe { dialog.destroy(); }
    resp == gtk::ResponseType::Accept
}

pub fn show_error_dialog(window: &Window, title: &str, message: &str) {
    let dialog = gtk::MessageDialog::new(
        Some(window.gtk_window()),
        gtk::DialogFlags::MODAL | gtk::DialogFlags::DESTROY_WITH_PARENT,
        gtk::MessageType::Error,
        gtk::ButtonsType::Ok,
        message,
    );
    dialog.set_title(title);
    dialog.run();
    dialog.hide();
    unsafe { dialog.destroy(); }
}
