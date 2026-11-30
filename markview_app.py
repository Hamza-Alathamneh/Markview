"""A native Markdown and HTML editor with embedded Qt WebEngine preview for Qt 6 / Wayland."""
import argparse
import codecs
import html
from pathlib import Path
import re
import sys

from PySide6.QtCore import QIODevice, QSaveFile, QTimer, Qt, QUrl
from PySide6.QtGui import (
    QAction, QColor, QDesktopServices, QFont, QFontDatabase, QIcon, QKeySequence,
    QSyntaxHighlighter, QTextCharFormat, QTextDocument,
)
from markview_complete import HTML_EXTENSIONS, IMAGE_EXTENSIONS, MarkdownEditor
from markview_settings import (
    SettingsDialog, load_preferences, resolve_editor_font, resolve_preview_font,
    save_preferences,
)
from markview_spell import SpellChecker
from markview_syntax import (
    CODE_TOKEN_COLORS, decode_fence_state, encode_fence_state, is_fence_close,
    normalize_double_backtick_fences, parse_fence_open, resolve_lang_id,
    tokenize_code_line,
)
from markview_theme import THEMES, appearance_settings, apply_theme, saved_theme
from PySide6.QtWidgets import (
    QApplication, QFileDialog, QHBoxLayout, QLabel, QLineEdit, QMainWindow,
    QMessageBox, QPushButton, QStackedWidget, QTextBrowser,
    QVBoxLayout, QWidget,
)

MARKDOWN_EXTENSIONS = {".md", ".markdown", ".mdown", ".mkd"}
LINKABLE_EXTENSIONS = MARKDOWN_EXTENSIONS | HTML_EXTENSIONS


class MarkdownHighlighter(QSyntaxHighlighter):
    theme = 'dark'
    mode = 'markdown'

    _JS_KEYWORDS_RE = re.compile(
        r'\b(?:const|let|var|function|return|if|else|for|while|do|switch|case|break|continue|'
        r'class|extends|new|this|super|import|export|default|from|async|await|try|catch|finally|'
        r'throw|typeof|instanceof|in|of|true|false|null|undefined|void)\b'
    )

    def __init__(self, document, spell=None):
        super().__init__(document)
        self.spell = spell
        self._token_formats = {}
        self._build_token_formats()

    def _build_token_formats(self):
        self._token_formats = {}
        for theme_key, palette in CODE_TOKEN_COLORS.items():
            theme_map = {}
            for kind, (color, bold, italic) in palette.items():
                fmt = QTextCharFormat()
                fmt.setForeground(QColor(color))
                if bold:
                    fmt.setFontWeight(QFont.Weight.Bold)
                if italic:
                    fmt.setFontItalic(True)
                theme_map[kind] = fmt
            self._token_formats[theme_key] = theme_map

    def highlightBlock(self, text):
        if self.mode == 'html':
            self._highlight_html_block(text)
            return

        stripped = text.strip()
        prev = self.previousBlockState()
        if self.currentBlock().blockNumber() == 0 and stripped == "---":
            self.setCurrentBlockState(3)
            self.paint(0, len(text), "#b2a1df")
            return
        if prev == 3:
            self.setCurrentBlockState(0 if stripped in ("---", "...") else 3)
            self.paint(0, len(text), "#b2a1df")
            return
        fence_state = decode_fence_state(prev)
        if fence_state is not None:
            fence_char, fence_len, lang_id, substate = fence_state
            if is_fence_close(text, fence_char, fence_len):
                self.setCurrentBlockState(0)
                self.paint_token(0, len(text), 'fence')
                return
            tokens, next_substate = tokenize_code_line(text, lang_id, substate)
            self.setCurrentBlockState(encode_fence_state(fence_char, fence_len, lang_id, next_substate))
            for start, length, kind in tokens:
                self.paint_token(start, length, kind)
            return
        if prev == 2:
            self.setCurrentBlockState(0 if stripped == "$$" else 2)
            self.paint(0, len(text), "#b2a1df")
            return
        opened = parse_fence_open(text)
        if opened is not None:
            fence_char, fence_len, raw_lang, marker_span, lang_span = opened
            lang_id = resolve_lang_id(raw_lang)
            self.setCurrentBlockState(encode_fence_state(fence_char, fence_len, lang_id, 0))
            self.paint_token(marker_span[0], marker_span[1] - marker_span[0], 'fence')
            if lang_span is not None:
                self.paint_token(lang_span[0], lang_span[1] - lang_span[0], 'fence_lang')
                if lang_span[1] < len(text):
                    self.paint_token(lang_span[1], len(text) - lang_span[1], 'fence')
            return
        if stripped == "$$":
            self.setCurrentBlockState(2)
            self.paint(0, len(text), "#b2a1df")
            return

        self.setCurrentBlockState(0)
        for pattern, color, bold in [
            (r"^#{1,6}\s+.*", "#8edbcc", True),
            (r"^\s*(?:[-*+] |\d+\. |>).*", "#acbfe6", False),
            (r"\*\*.+?\*\*|__.+?__", "#f1d3a1", True),
            (r"``.+?``|`[^`]+`", "#e6be7a", False),
            (r"!?\[[^\]]*\]\([^)]*\)", "#9fc4fa", False),
            (r"</?[^>]+>", "#b2a1df", False),
        ]:
            for match in re.finditer(pattern, text):
                self.paint(match.start(), len(match.group()), color, bold)

        if self.spell is not None:
            for start, length, _ in self.spell.find_misspelled(text):
                self.paint_spelling_error(start, length)

    def _highlight_html_block(self, text):
        prev = self.previousBlockState()
        state = prev if prev in (10, 11, 12) else 0

        if state == 10:
            end_idx = text.find("-->")
            if end_idx == -1:
                self.setCurrentBlockState(10)
                self.paint(0, len(text), "#acbfe6")
                return
            self.paint(0, end_idx + 3, "#acbfe6")
            state = 0
            pos = end_idx + 3
        else:
            pos = 0

        if state == 11:
            close_match = re.search(r"</style\s*>", text, re.IGNORECASE)
            css_end = close_match.start() if close_match else len(text)
            self._highlight_css_span(text, 0, css_end)
            if not close_match:
                self.setCurrentBlockState(11)
                return
            self.paint(close_match.start(), close_match.end() - close_match.start(), "#8edbcc", True)
            state = 0
            pos = close_match.end()
        elif state == 12:
            close_match = re.search(r"</script\s*>", text, re.IGNORECASE)
            js_end = close_match.start() if close_match else len(text)
            self._highlight_js_span(text, 0, js_end)
            if not close_match:
                self.setCurrentBlockState(12)
                return
            self.paint(close_match.start(), close_match.end() - close_match.start(), "#8edbcc", True)
            state = 0
            pos = close_match.end()

        self.setCurrentBlockState(0)
        rest = text[pos:]
        for match in re.finditer(r"<!DOCTYPE[^>]*>|<!--[\s\S]*?(?:-->|$)|</?[A-Za-z][^>]*>", rest, re.IGNORECASE):
            token = match.group(0)
            m_start = pos + match.start()
            m_end = pos + match.end()
            if token.startswith("<!--"):
                self.paint(m_start, m_end - m_start, "#acbfe6")
                if not token.endswith("-->"):
                    self.setCurrentBlockState(10)
                    return
            elif token.lower().startswith("<!doctype"):
                self.paint(m_start, m_end - m_start, "#b2a1df", True)
            else:
                self.paint(m_start, m_end - m_start, "#8edbcc")
                tag_name = re.match(r"</?([A-Za-z0-9:-]+)", token)
                if tag_name:
                    self.paint(m_start, tag_name.end(), "#8edbcc", True)
                for attr in re.finditer(r'([A-Za-z_:][\w:.-]*)\s*=\s*("[^"]*"|\'[^\']*\'|[^\s>]+)', token):
                    self.paint(m_start + attr.start(1), len(attr.group(1)), "#9fc4fa")
                    self.paint(m_start + attr.start(2), len(attr.group(2)), "#e6be7a")
                low_tag = tag_name.group(1).lower() if tag_name else ""
                if low_tag == "style" and not token.startswith("</") and not token.endswith("/>"):
                    close_inline = re.search(r"</style\s*>", text[m_end:], re.IGNORECASE)
                    if close_inline:
                        self._highlight_css_span(text, m_end, m_end + close_inline.start())
                    else:
                        self._highlight_css_span(text, m_end, len(text))
                        self.setCurrentBlockState(11)
                        return
                elif low_tag == "script" and not token.startswith("</") and not token.endswith("/>"):
                    if not re.search(r'\bsrc\s*=', token, re.IGNORECASE):
                        close_inline = re.search(r"</script\s*>", text[m_end:], re.IGNORECASE)
                        if close_inline:
                            self._highlight_js_span(text, m_end, m_end + close_inline.start())
                        else:
                            self._highlight_js_span(text, m_end, len(text))
                            self.setCurrentBlockState(12)
                            return

    def _highlight_css_span(self, text, start, end):
        span = text[start:end]
        for match in re.finditer(r"([A-Za-z-]+)\s*:", span):
            self.paint(start + match.start(1), len(match.group(1)), "#9fc4fa")
        for match in re.finditer(r"#[0-9A-Fa-f]{3,8}\b|\b\d+(?:\.\d+)?(?:px|em|rem|%|vh|vw|s|ms|deg)?\b", span):
            self.paint(start + match.start(), len(match.group()), "#f1d3a1")
        for match in re.finditer(r'"[^"]*"|\'[^\']*\'', span):
            self.paint(start + match.start(), len(match.group()), "#e6be7a")
        for match in re.finditer(r"/\*.*?\*/", span):
            self.paint(start + match.start(), len(match.group()), "#acbfe6")

    def _highlight_js_span(self, text, start, end):
        span = text[start:end]
        for match in self._JS_KEYWORDS_RE.finditer(span):
            self.paint(start + match.start(), len(match.group()), "#b2a1df", True)
        for match in re.finditer(r"\b\d+(?:\.\d+)?\b", span):
            self.paint(start + match.start(), len(match.group()), "#f1d3a1")
        for match in re.finditer(r'"(?:\\.|[^"\\])*"|\'(?:\\.|[^\'\\])*\'|`(?:\\.|[^`\\])*`', span):
            self.paint(start + match.start(), len(match.group()), "#e6be7a")
        for match in re.finditer(r"//.*", span):
            self.paint(start + match.start(), len(match.group()), "#acbfe6")

    def paint(self, start, length, color, bold=False):
        if self.theme == 'light':
            color = {'#e6be7a': '#875206', '#8edbcc': '#176c60', '#acbfe6': '#435c8c',
                     '#f1d3a1': '#82500c', '#9fc4fa': '#145ab6', '#b2a1df': '#7952a3'}.get(color, color)
        style = QTextCharFormat()
        style.setForeground(QColor(color))
        if bold:
            style.setFontWeight(QFont.Weight.Bold)
        self.setFormat(start, length, style)

    def paint_token(self, start, length, kind):
        if length <= 0:
            return
        theme_map = self._token_formats['light' if self.theme == 'light' else 'dark']
        self.setFormat(start, length, theme_map.get(kind, theme_map['plain']))

    def paint_spelling_error(self, start, length):
        fmt = QTextCharFormat(self.format(start))
        fmt.setUnderlineStyle(QTextCharFormat.UnderlineStyle.SpellCheckUnderline)
        fmt.setUnderlineColor(QColor("#ff5f6d" if self.theme == "dark" else "#d93025"))
        fmt.setBackground(QColor(255, 95, 109, 44) if self.theme == "dark" else QColor(217, 48, 37, 32))
        self.setFormat(start, length, fmt)


class MarkdownWindow(QMainWindow):
    ZOOM_MIN = 0.5
    ZOOM_MAX = 3.0
    ZOOM_STEP = 0.1

    def __init__(self, enhanced=True, settings=None):
        super().__init__()
        self.enhanced = enhanced
        self.settings = settings if settings is not None else appearance_settings()
        self.theme = saved_theme(self.settings)
        self.prefs = load_preferences(self.settings)
        saved_dir = str(self.settings.value("files/last_dir", "") or "")
        self.last_dir = Path(saved_dir) if saved_dir else None
        self.path = None
        self.original_bytes = b""
        self.newline = "\n"
        self.bom = False
        self.preview_scroll = 0
        self.zoom_factor = 1.0
        self._preview_status = ""
        self._show_reset_zoom = False
        self._zoom_notice_timer = QTimer(self)
        self._zoom_notice_timer.setSingleShot(True)
        self._zoom_notice_timer.timeout.connect(self._clear_reset_zoom_notice)
        self.resize(1000, 760)
        self.setMinimumSize(600, 420)
        self.setAcceptDrops(True)

        root = QWidget()
        layout = QVBoxLayout(root)
        layout.setContentsMargins(20, 16, 20, 12)
        layout.setSpacing(14)
        toolbar = QHBoxLayout()
        brand = QLabel("Markview")
        brand.setObjectName("brand")
        toolbar.addWidget(brand)
        toolbar.addSpacing(18)
        self.add_button(toolbar, "New", "Ctrl+N", self.new_file)
        self.add_button(toolbar, "Open…", "Ctrl+O", self.open_dialog)
        self.add_button(toolbar, "Save", "Ctrl+S", self.save_file)
        self.add_button(toolbar, "Save as…", "Ctrl+Shift+S", lambda: self.save_file(True))
        self.add_button(toolbar, "Settings", "Ctrl+,", self.open_settings)
        toolbar.addStretch()
        self.toggle = QPushButton("Preview")
        self.toggle.setObjectName("toggle")
        self.toggle.setCheckable(True)
        self.toggle.setToolTip("Switch between source and preview (Ctrl+E)")
        self.toggle.toggled.connect(self.set_preview)
        toolbar.addWidget(self.toggle)
        self.shortcut("Ctrl+E", self.toggle.click)
        self.shortcut("Ctrl+Q", self.close)
        layout.addLayout(toolbar)

        self.filename = QLabel()
        self.filename.setObjectName("filename")
        self.filename.setTextFormat(Qt.TextFormat.PlainText)
        details = QHBoxLayout()
        details.addWidget(self.filename, 1)
        self.theme_button = QPushButton()
        self.theme_button.setObjectName('themeSwitch')
        self.theme_button.setToolTip('Switch light / dark appearance (Ctrl+Shift+L)')
        self.theme_button.clicked.connect(self.toggle_theme)
        self.shortcut('Ctrl+Shift+L', self.toggle_theme)
        details.addWidget(self.theme_button)
        layout.addLayout(details)

        self.search_row = QWidget()
        search_layout = QHBoxLayout(self.search_row)
        search_layout.setContentsMargins(0, 0, 0, 0)
        self.search = QLineEdit()
        self.search.setPlaceholderText("Find in this document…")
        self.search.returnPressed.connect(self.find_next)
        search_layout.addWidget(self.search)
        self.add_button(search_layout, "Previous", "Shift+F3", lambda: self.find_next(True))
        self.add_button(search_layout, "Next", "F3", self.find_next)
        close_search = QPushButton("×")
        close_search.setAccessibleName("Close search")
        close_search.clicked.connect(self.search_row.hide)
        search_layout.addWidget(close_search)
        self.search_row.hide()
        layout.addWidget(self.search_row)
        self.shortcut("Ctrl+F", self.show_search)
        self.shortcut("Escape", self.handle_escape)
        self._add_shortcuts(
            [QKeySequence.StandardKey.ZoomIn, QKeySequence("Ctrl+="), QKeySequence("Ctrl++"), QKeySequence("Ctrl+Shift+=")],
            self.zoom_in,
        )
        self._add_shortcuts(
            [QKeySequence.StandardKey.ZoomOut, QKeySequence("Ctrl+-"), QKeySequence("Ctrl+_")],
            self.zoom_out,
        )
        self._add_shortcuts([QKeySequence("Ctrl+0")], self.reset_zoom)

        self.editor = MarkdownEditor()
        self.editor.zoomRequested.connect(self._on_wheel_zoom)
        self.editor.base_dir_provider = lambda: self.path.parent if self.path else Path.cwd()
        self.editor.setAcceptDrops(False)
        self.editor.setAccessibleName("Markdown source")
        self.editor.setPlaceholderText("# Your next idea\n\nWrite Markdown here, then click Preview.")
        mono = QFontDatabase.systemFont(QFontDatabase.SystemFont.FixedFont)
        mono.setPointSize(12)
        self.editor.setFont(mono)
        self.editor.setTabStopDistance(self.editor.fontMetrics().horizontalAdvance(" ") * 4)
        self.editor.document().setDocumentMargin(24)
        self.spell = SpellChecker(settings=self.settings)
        self.highlighter = MarkdownHighlighter(self.editor.document(), spell=self.spell)
        self.editor.set_spell_checker(self.spell, self.rehighlight_document)
        if enhanced:
            from markview_preview import EnhancedPreview
            self.preview = EnhancedPreview()
            self.preview.zoomRequested.connect(self._on_wheel_zoom)
        else:
            self.preview = QTextBrowser()
            self.preview.setOpenLinks(False)
            self.preview.setAccessibleName("Rendered Markdown preview")
            self.preview.setFont(QFont("sans-serif", 12))
            self.preview.document().setDocumentMargin(32)
        self.preview.setAcceptDrops(False)
        self.preview.anchorClicked.connect(self.open_link)
        self.pages = QStackedWidget()
        self.pages.addWidget(self.editor)
        self.pages.addWidget(self.preview)
        layout.addWidget(self.pages, 1)
        self.status = QLabel()
        self.status.setObjectName("status")
        if enhanced:
            self.preview.renderStatus.connect(self._on_render_status)
        layout.addWidget(self.status)
        self.setCentralWidget(root)
        self.editor.textChanged.connect(self.update_info)
        self.editor.cursorPositionChanged.connect(self.update_info)
        self.editor.document().modificationChanged.connect(self.update_info)
        self.editor.document().setModified(False)
        self.refresh_theme()
        self.apply_preferences(refresh_preview=False)
        self.update_info()

    def open_settings(self):
        self.editor.hide_completions()
        # Keep auto_correct synced in case user toggled it from the right-click menu
        self.prefs.auto_correct = self.spell.auto_correct_enabled
        dialog = SettingsDialog(self.prefs, theme=self.theme, parent=self)
        if dialog.exec():
            self.prefs = dialog.preferences()
            save_preferences(self.settings, self.prefs)
            self.apply_preferences(refresh_preview=True)

    def _apply_fonts(self):
        editor_font = resolve_editor_font(self.prefs)
        editor_font.setPointSizeF(max(6.0, round(self.prefs.editor_font_size * self.zoom_factor, 2)))
        self.editor.setFont(editor_font)
        self.editor.document().setDefaultFont(editor_font)
        self.editor.setTabStopDistance(self.editor.fontMetrics().horizontalAdvance(" ") * 4)
        if self.enhanced:
            self.preview.set_font(self.prefs.preview_font_family, self.prefs.preview_font_size)
            self.preview.set_zoom(self.zoom_factor)
        else:
            preview_font = resolve_preview_font(self.prefs)
            preview_font.setPointSizeF(max(6.0, round(self.prefs.preview_font_size * self.zoom_factor, 2)))
            self.preview.setFont(preview_font)
            self.preview.document().setDefaultFont(preview_font)

    def _zoom_tag(self) -> str:
        pct = round(self.zoom_factor * 100)
        if pct != 100 or self._show_reset_zoom:
            return f"   ·   Zoom {pct}%"
        return ""

    def _clear_reset_zoom_notice(self):
        self._show_reset_zoom = False
        self._refresh_status_text()

    def _on_render_status(self, text: str):
        self._preview_status = text
        if self.toggle.isChecked():
            self.status.setText(f"{text}{self._zoom_tag()}")

    def _refresh_status_text(self):
        if self.toggle.isChecked() and self.enhanced and self._preview_status:
            self.status.setText(f"{self._preview_status}{self._zoom_tag()}")
        else:
            self.update_info()

    def set_zoom(self, factor: float, flash_reset: bool = False):
        clamped = max(self.ZOOM_MIN, min(self.ZOOM_MAX, round(float(factor), 1)))
        self.zoom_factor = clamped
        self._zoom_notice_timer.stop()
        self._show_reset_zoom = flash_reset and clamped == 1.0
        if self._show_reset_zoom:
            self._zoom_notice_timer.start(1400)
        self._apply_fonts()
        self._refresh_status_text()

    def zoom_in(self):
        self.set_zoom(self.zoom_factor + self.ZOOM_STEP, False)

    def zoom_out(self):
        self.set_zoom(self.zoom_factor - self.ZOOM_STEP, False)

    def reset_zoom(self):
        self.set_zoom(1.0, True)

    def _on_wheel_zoom(self, step: int):
        if step > 0:
            self.zoom_in()
        elif step < 0:
            self.zoom_out()

    def apply_preferences(self, refresh_preview=True):
        self._apply_fonts()

        self.spell.enabled = (self.prefs.spelling_mode != 'off')
        self.spell.auto_correct_enabled = self.prefs.auto_correct and self.spell.enabled
        self.editor.apply_preferences(self.prefs)

        self.rehighlight_document()
        if refresh_preview and self.toggle.isChecked():
            self.preview_scroll = (self.preview.capture_scroll() if self.enhanced
                                   else self.preview.verticalScrollBar().value())
            self.set_preview(True)

    def toggle_theme(self):
        self.theme = 'light' if self.theme == 'dark' else 'dark'
        self.settings.setValue('appearance/theme', self.theme)
        self.settings.sync()
        self.refresh_theme()

    def handle_escape(self):
        if self.editor.completions_visible():
            self.editor.hide_completions()
        else:
            self.search_row.hide()

    def rehighlight_document(self):
        modified = self.editor.document().isModified()
        self.highlighter.rehighlight()
        self.editor.document().setModified(modified)

    def refresh_theme(self):
        apply_theme(QApplication.instance(), self.theme)
        self.theme_button.setText('Light mode' if self.theme == 'dark' else 'Dark mode')
        self._apply_fonts()
        self.editor.apply_theme(self.theme)
        self.highlighter.theme = self.theme
        self.rehighlight_document()
        if self.enhanced:
            self.preview.set_theme(self.theme)
        else:
            c = THEMES[self.theme]
            self.preview.document().setDefaultStyleSheet(
                f"a {{ color: {c['accent']}; }} pre {{ background-color: {c['button']}; }} "
                f"code {{ color: {c['code']}; }} blockquote {{ color: {c['quote']}; }} "
                f"th {{ background-color: {c['button']}; }} td, th {{ padding: 8px; }}"
            )
        if self.toggle.isChecked():
            self.preview_scroll = (self.preview.capture_scroll() if self.enhanced
                                   else self.preview.verticalScrollBar().value())
            self.set_preview(True)

    def shortcut(self, sequence, callback):
        action = QAction(self)
        action.setShortcut(QKeySequence(sequence))
        action.triggered.connect(lambda checked=False: callback())
        self.addAction(action)

    def _add_shortcuts(self, sequences, callback):
        action = QAction(self)
        action.setShortcuts(sequences)
        action.setShortcutContext(Qt.ShortcutContext.WindowShortcut)
        action.triggered.connect(lambda checked=False: callback())
        self.addAction(action)

    def add_button(self, layout, label, shortcut, callback):
        button = QPushButton(label)
        button.setToolTip(f"{label} ({shortcut})")
        button.clicked.connect(lambda checked=False: callback())
        layout.addWidget(button)
        self.shortcut(shortcut, callback)

    def is_html_document(self) -> bool:
        return bool(self.path and self.path.suffix.lower() in HTML_EXTENSIONS)

    def _sync_document_mode(self):
        mode = 'html' if self.is_html_document() else 'markdown'
        changed = (self.highlighter.mode != mode)
        self.highlighter.mode = mode
        self.editor.set_document_mode(mode)
        self.editor.setAccessibleName("HTML source" if mode == 'html' else "Markdown source")
        return changed

    def update_info(self, *_):
        modified = self.editor.document().isModified()
        is_html = self.is_html_document()
        name = self.path.name if self.path else "Untitled.md"
        doc_type = "HTML" if is_html else "Markdown"
        self.setWindowTitle(f"{'● ' if modified else ''}{name} — Markview")
        self.filename.setText(f"{name}   /   {'Unsaved changes' if modified else doc_type}")
        self.filename.setToolTip(str(self.path) if self.path else "New document")
        cursor = self.editor.textCursor()
        if self.toggle.isChecked():
            mode = "HTML PREVIEW" if is_html else ("ENHANCED PREVIEW" if self.enhanced else "PREVIEW")
        else:
            mode = "WRITE"
        self.status.setText(
            f"{mode}   ·   {len(self.editor.toPlainText().split()):,} words"
            f"   ·   Ln {cursor.blockNumber() + 1}, Col {cursor.positionInBlock() + 1}"
            f"   ·   UTF-8{self._zoom_tag()}   ·   Ctrl+E: switch view   ·   Ctrl+Space: complete"
        )

    def set_preview(self, enabled):
        is_html = self.is_html_document()
        if enabled:
            self.editor.hide_completions()
            base = self.path.parent if self.path else Path.cwd()
            if self.enhanced:
                if is_html:
                    self.preview.show_html(self.editor.toPlainText(),
                                           self.path or base / 'Untitled.html', self.preview_scroll)
                else:
                    self.preview.show_markdown(self.editor.toPlainText(),
                                               self.path or base / 'Untitled.md', self.preview_scroll)
            else:
                self.preview.document().setBaseUrl(QUrl.fromLocalFile(base.as_posix().rstrip('/') + '/'))
                if is_html:
                    self.preview.setHtml(self.editor.toPlainText())
                else:
                    self.preview.setMarkdown(normalize_double_backtick_fences(self.editor.toPlainText()))
            self.pages.setCurrentWidget(self.preview)
            if not self.enhanced:
                self.preview.verticalScrollBar().setValue(self.preview_scroll)
            self.preview.setFocus()
        else:
            self._preview_status = ""
            if self.enhanced:
                self.preview_scroll = self.preview.capture_scroll()
                self.preview.cancel()
            else:
                self.preview_scroll = self.preview.verticalScrollBar().value()
            self.pages.setCurrentWidget(self.editor)
            self.editor.setFocus()
        self.toggle.setText(("Edit HTML" if is_html else "Edit Markdown") if enabled else "Preview")
        if not (enabled and self.enhanced and self._preview_status):
            self.update_info()

    def confirm_discard(self):
        if not self.editor.document().isModified():
            return True
        result = QMessageBox.warning(
            self, "Save changes?", "Save your changes before leaving this document?",
            QMessageBox.StandardButton.Save | QMessageBox.StandardButton.Discard
            | QMessageBox.StandardButton.Cancel, QMessageBox.StandardButton.Save,
        )
        if result == QMessageBox.StandardButton.Save:
            return self.save_file()
        return result == QMessageBox.StandardButton.Discard

    def new_file(self):
        if not self.confirm_discard():
            return
        self.editor.hide_completions()
        self.path, self.original_bytes, self.newline, self.bom = None, b"", "\n", False
        if self.enhanced:
            self.preview.invalidate_cache()
        self._sync_document_mode()
        self.editor.setPlainText("")
        self.editor.document().setModified(False)
        self.preview_scroll = 0
        self.toggle.setChecked(False)
        self.preview_scroll = 0
        self.update_info()

    def _remember_dir(self, directory: Path):
        if directory and directory.is_dir():
            self.last_dir = directory
            self.settings.setValue("files/last_dir", str(directory))
            self.settings.sync()

    def _dialog_dir(self) -> Path:
        if self.path and self.path.parent.is_dir():
            return self.path.parent
        if self.last_dir and self.last_dir.is_dir():
            return self.last_dir
        return Path.home()

    def open_dialog(self):
        filename, _ = QFileDialog.getOpenFileName(
            self, "Open Document", str(self._dialog_dir()),
            "Markdown & HTML (*.md *.markdown *.mdown *.mkd *.html *.htm);;"
            "Markdown (*.md *.markdown *.mdown *.mkd);;HTML (*.html *.htm);;"
            "Text files (*.txt);;All files (*)",
        )
        if filename:
            self.load_file(filename)

    def load_file(self, filename):
        try:
            path = Path(filename).expanduser().resolve()
            data = path.read_bytes()
            content = data.decode("utf-8-sig")
        except (OSError, UnicodeError) as error:
            QMessageBox.critical(self, "Cannot open file", f"Could not read this UTF-8 file:\n{error}")
            return False
        if not self.confirm_discard():
            return False
        self.editor.hide_completions()
        self.path, self.original_bytes = path, data
        if self.enhanced:
            self.preview.invalidate_cache()
        self._sync_document_mode()
        self._remember_dir(path.parent)
        self.bom = data.startswith(codecs.BOM_UTF8)
        self.newline = "\r\n" if b"\r\n" in data else ("\r" if b"\r" in data else "\n")
        self.editor.setPlainText(content.replace("\r\n", "\n").replace("\r", "\n"))
        self.editor.document().setModified(False)
        self.preview_scroll = 0
        self.set_preview(self.toggle.isChecked())
        return True

    def save_file(self, save_as=False):
        target = self.path
        if target is None or save_as:
            is_html = self.is_html_document()
            default_name = "Untitled.html" if is_html else "Untitled.md"
            filters = (
                "HTML (*.html *.htm);;Markdown (*.md);;All files (*)"
                if is_html else
                "Markdown (*.md);;HTML (*.html *.htm);;All files (*)"
            )
            filename, _ = QFileDialog.getSaveFileName(
                self, "Save Document", str(target or (self._dialog_dir() / default_name)),
                filters,
            )
            if not filename:
                return False
            target = Path(filename).expanduser().resolve()
        if target == self.path:
            try:
                changed = target.read_bytes() != self.original_bytes
            except FileNotFoundError:
                changed = True
            except OSError as error:
                QMessageBox.critical(self, "Cannot check file", str(error))
                return False
            if changed:
                answer = QMessageBox.warning(
                    self, "File changed on disk",
                    "This file was changed or removed outside Markview. Overwrite it with your version?",
                    QMessageBox.StandardButton.Save | QMessageBox.StandardButton.Cancel,
                    QMessageBox.StandardButton.Cancel,
                )
                if answer != QMessageBox.StandardButton.Save:
                    return False

        data = self.original_bytes
        if self.editor.document().isModified():
            data = self.editor.toPlainText().replace("\n", self.newline).encode("utf-8")
            if self.bom:
                data = codecs.BOM_UTF8 + data
        output = QSaveFile(str(target))
        if not output.open(QIODevice.OpenModeFlag.WriteOnly):
            QMessageBox.critical(self, "Cannot save file", output.errorString())
            return False
        if output.write(data) != len(data):
            output.cancelWriting()
            QMessageBox.critical(self, "Cannot save file", output.errorString())
            return False
        if not output.commit():
            QMessageBox.critical(self, "Cannot save file", output.errorString())
            return False
        self.path, self.original_bytes = target, data
        mode_changed = self._sync_document_mode()
        self._remember_dir(target.parent)
        self.editor.document().setModified(False)
        if mode_changed:
            self.rehighlight_document()
        if self.toggle.isChecked():
            self.set_preview(True)
        self.update_info()
        return True

    def show_search(self):
        self.search_row.show()
        self.search.setFocus()
        self.search.selectAll()

    def find_next(self, backwards=False):
        text = self.search.text()
        if not text:
            self.show_search()
            return
        widget = self.pages.currentWidget()
        if self.enhanced and widget is self.preview:
            self.preview.find_text(text, backwards)
            return
        flags = QTextDocument.FindFlag.FindBackward if backwards else QTextDocument.FindFlag(0)
        original = widget.textCursor()
        if not widget.find(text, flags):
            cursor = widget.textCursor()
            cursor.movePosition(cursor.MoveOperation.End if backwards else cursor.MoveOperation.Start)
            widget.setTextCursor(cursor)
            if not widget.find(text, flags):
                widget.setTextCursor(original)
                self.status.setText(f'No match for “{text}”')

    def open_link(self, url):
        if self.enhanced and url.hasFragment():
            without_fragment = QUrl(url)
            without_fragment.setFragment("")
            if not url.path() or without_fragment == self.preview.base or (
                self.path and without_fragment == QUrl.fromLocalFile(str(self.path))
            ):
                self.preview.scroll_to_anchor(url.fragment())
                return
        if url.isRelative() and not url.path() and url.hasFragment():
            self.preview.scrollToAnchor(url.fragment())
            return
        base = self.preview.base if self.enhanced else self.preview.document().baseUrl()
        resolved = base.resolved(url)
        if resolved.isLocalFile() and Path(resolved.toLocalFile()).suffix.lower() in LINKABLE_EXTENSIONS:
            self.load_file(resolved.toLocalFile())
        elif resolved.scheme() in {"https", "http", "mailto"}:
            QDesktopServices.openUrl(resolved)

    def dragEnterEvent(self, event):
        if event.mimeData().hasUrls() and len(event.mimeData().urls()) == 1 and event.mimeData().urls()[0].isLocalFile():
            event.acceptProposedAction()

    def dropEvent(self, event):
        urls = event.mimeData().urls()
        if len(urls) == 1 and urls[0].isLocalFile():
            dropped = Path(urls[0].toLocalFile())
            if dropped.suffix.lower() in IMAGE_EXTENSIONS:
                self.insert_image_path(dropped)
                event.acceptProposedAction()
            elif self.load_file(dropped):
                event.acceptProposedAction()

    def insert_image_path(self, image_path: Path):
        target = image_path.resolve()
        base = self.path.parent if self.path else Path.cwd()
        try:
            rel = target.relative_to(base.resolve()).as_posix()
        except ValueError:
            rel = target.as_posix()
        if self.is_html_document():
            self.editor.insertPlainText(
                f'<img src="{html.escape(rel, quote=True)}" alt="{html.escape(target.stem, quote=True)}">'
            )
        else:
            dest = f"<{rel}>" if " " in rel else rel
            self.editor.insertPlainText(f"![{target.stem}]({dest})")
        if self.toggle.isChecked():
            self.set_preview(True)

    def closeEvent(self, event):
        if self.confirm_discard():
            if self.enhanced:
                self.preview.shutdown()
            event.accept()
        else:
            event.ignore()


def configure_app(app):
    if sys.platform == "win32":
        try:
            import ctypes
            ctypes.windll.shell32.SetCurrentProcessExplicitAppUserModelID("Markview.Markview")
        except (AttributeError, OSError):
            pass
    app.setApplicationName("Markview")
    app.setDesktopFileName("markview")
    icon_path = Path(__file__).resolve().parent / "markview-files" / "icon.png"
    if icon_path.is_file():
        app.setWindowIcon(QIcon(str(icon_path)))
    app.setStyle("Fusion")
    app.setFont(QFont("sans-serif", 11))
    apply_theme(app, saved_theme())


def main():
    parser = argparse.ArgumentParser(description="Markview — native Markdown and HTML editor and preview")
    parser.add_argument("file", nargs="?", help="Markdown or HTML file to open")
    parser.add_argument("--preview", action="store_true", help="Start in rendered preview mode")
    parser.add_argument("--basic", action="store_true", help="Use the lightweight Qt preview without enhanced syntax")
    args = parser.parse_args()
    if not args.basic:
        try:
            import markview_preview
        except ImportError as error:
            hint = "pip install PySide6" if sys.platform == "win32" else "sudo dnf install python3-pyside6 qt6-qtwebengine"
            parser.exit(1, f"Enhanced preview needs Qt WebEngine: {error}\nInstall: {hint}\nOr launch with --basic.\n")
    app = QApplication([sys.argv[0]])
    configure_app(app)
    window = MarkdownWindow(enhanced=not args.basic)
    if args.file:
        window.load_file(args.file)
    if not args.basic and not args.preview:
        doc_dir = window.path.parent if window.path else Path.cwd()
        window.preview.prewarm(doc_dir, window.theme)
    window.toggle.setChecked(args.preview)
    window.show()
    return app.exec()


if __name__ == "__main__":
    raise SystemExit(main())
