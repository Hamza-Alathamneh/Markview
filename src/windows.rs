//! Native Windows window integration. All dialogs run on Tao's UI thread.
use super::DiscardChoice;
use std::ffi::OsString;
use std::os::windows::ffi::{OsStrExt, OsStringExt};
use std::path::{Path, PathBuf};
use tao::{platform::windows::WindowExtWindows, window::Window};
use windows_sys::Win32::UI::{Controls::Dialogs::*, WindowsAndMessaging::*};
use wry::{WebView, WebViewBuilder, WebViewBuilderExtWindows};

pub fn build_view<'a>(builder: WebViewBuilder<'a>, window: &'a Window) -> wry::Result<WebView> {
    builder.with_browser_accelerator_keys(false).build(window)
}

fn wide(value: &str) -> Vec<u16> {
    value.encode_utf16().chain([0]).collect()
}

fn message(window: &Window, title: &str, text: &str, flags: MESSAGEBOX_STYLE) -> i32 {
    // MessageBoxW borrows both terminated strings only until it returns.
    unsafe { MessageBoxW(window.hwnd() as _, wide(text).as_ptr(), wide(title).as_ptr(), flags) }
}

pub fn show_discard_dialog(window: &Window, name: &str) -> DiscardChoice {
    let text = format!("Save your changes to {name} before continuing?");
    match message(window, "Save changes?", &text, MB_YESNOCANCEL | MB_ICONWARNING) {
        IDYES => DiscardChoice::Save,
        IDNO => DiscardChoice::Discard,
        _ => DiscardChoice::Cancel,
    }
}

pub fn show_overwrite_dialog(window: &Window) -> bool {
    message(window, "File changed on disk",
        "This file was changed or removed outside Markview. Overwrite it with your version?",
        MB_YESNO | MB_DEFBUTTON2 | MB_ICONWARNING) == IDYES
}

pub fn show_error_dialog(window: &Window, title: &str, text: &str) {
    message(window, title, text, MB_OK | MB_ICONERROR);
}

pub fn open_file_dialog(window: &Window, dir: &Path) -> Option<PathBuf> {
    choose_file(window, dir, None, false)
}

pub fn save_file_dialog(window: &Window, dir: &Path, name: &str, html: bool) -> Option<PathBuf> {
    choose_file(window, dir, Some(name), html)
}

fn choose_file(window: &Window, dir: &Path, name: Option<&str>, html: bool) -> Option<PathBuf> {
    let save = name.is_some();
    let mut buffer = wide(name.unwrap_or_default());
    buffer.resize(32768, 0);
    let directory: Vec<u16> = dir.as_os_str().encode_wide().chain([0]).collect();
    let filter = wide(concat!(
        "Markdown and HTML\0*.md;*.markdown;*.mdown;*.mkd;*.html;*.htm\0",
        "Markdown\0*.md;*.markdown;*.mdown;*.mkd\0HTML\0*.html;*.htm\0",
        "Text files\0*.txt\0All files\0*.*\0"
    ));
    let extension = wide(if html { "html" } else { "md" });
    let mut options = OPENFILENAMEW {
        lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
        hwndOwner: window.hwnd() as _,
        lpstrInitialDir: directory.as_ptr(),
        lpstrFilter: filter.as_ptr(),
        nFilterIndex: if !save { 1 } else if html { 3 } else { 2 },
        lpstrDefExt: if save { extension.as_ptr() } else { std::ptr::null() },
        lpstrFile: buffer.as_mut_ptr(),
        nMaxFile: buffer.len() as u32,
        Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_PATHMUSTEXIST | OFN_HIDEREADONLY |
            if save { OFN_OVERWRITEPROMPT } else { OFN_FILEMUSTEXIST },
        ..Default::default()
    };
    // The dialog is synchronous. Its output buffer and strings outlive the call.
    let accepted = unsafe {
        if save { GetSaveFileNameW(&mut options) } else { GetOpenFileNameW(&mut options) }
    };
    if accepted == 0 {
        let code = unsafe { CommDlgExtendedError() };
        if code != 0 { show_error_dialog(window, "File dialog", &format!("Windows error {code:#x}")); }
        return None;
    }
    let len = buffer.iter().position(|&c| c == 0)?;
    Some(PathBuf::from(OsString::from_wide(&buffer[..len])))
}
