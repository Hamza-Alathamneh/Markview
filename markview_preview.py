"""Asynchronous Crossnote Markdown and interactive HTML rendering in Qt WebEngine."""
import hashlib
import html
import json
from pathlib import Path
import re
import tempfile

from PySide6.QtCore import QEvent, QTimer, Qt, QUrl, Signal
from PySide6.QtGui import QColor
from PySide6.QtWebEngineCore import (
    QWebEnginePage, QWebEngineProfile, QWebEngineSettings,
    QWebEngineUrlRequestInfo, QWebEngineUrlRequestInterceptor,
)
from PySide6.QtWebEngineWidgets import QWebEngineView

from markview_renderer import Renderer
from markview_theme import THEMES

BASE_TAG_RE = re.compile(r'<base(?:\s[^>]*)?>', re.IGNORECASE)
DOC_SHELL_RE = re.compile(r'<!doctype\b|<html(?:\s[^>]*)?>|<head(?:\s[^>]*)?>|<body(?:\s[^>]*)?>', re.IGNORECASE)
HEAD_OPEN_RE = re.compile(r'<head(?:\s[^>]*)?>', re.IGNORECASE)
HTML_OPEN_RE = re.compile(r'<html(?:\s[^>]*)?>', re.IGNORECASE)
DOCTYPE_RE = re.compile(r'<!doctype[^>]*>', re.IGNORECASE)
AUTHOR_STYLE_RE = re.compile(
    r'<style(?:\s[^>]*)?>|rel\s*=\s*["\']?[^"\'>]*\bstylesheet\b|\bstyle\s*=|\bbgcolor\s*=',
    re.IGNORECASE,
)
COLOR_SCHEME_RE = re.compile(r'<meta\b[^>]*name\s*=\s*["\']?color-scheme\b', re.IGNORECASE)


def prepare_html_document(source, filename, theme='dark', font_family='', font_size=12):
    """Prepare raw HTML for local WebEngine preview without mutating the source file.

    Returns (html_markup, has_author_styles).
    """
    doc_dir = Path(filename).expanduser().resolve().parent
    base_href = QUrl.fromLocalFile(doc_dir.as_posix().rstrip('/') + '/').toString()
    escaped_base = html.escape(base_href, quote=True)
    has_base = bool(BASE_TAG_RE.search(source))
    has_shell = bool(DOC_SHELL_RE.search(source))
    has_author_styles = bool(AUTHOR_STYLE_RE.search(source))
    has_color_scheme = bool(COLOR_SCHEME_RE.search(source))
    theme_key = theme if theme in THEMES else 'dark'
    c = THEMES[theme_key]

    if not has_shell:
        safe_family = re.sub(r'["\'\\<>{};]', '', font_family or '').strip()
        font_stack = f'"{safe_family}", sans-serif' if safe_family else 'system-ui, -apple-system, sans-serif'
        size_pt = max(9, min(28, int(font_size) if font_size else 12))
        base_tag = '' if has_base else f'<base href="{escaped_base}">\n'
        wrapped = (
            '<!DOCTYPE html>\n'
            '<html>\n'
            '<head>\n'
            '<meta charset="utf-8">\n'
            f'<meta name="color-scheme" content="{theme_key}">\n'
            f'{base_tag}'
            '<style>\n'
            f':where(html, body) {{ background: {c["web_base"]}; color: {c["web_text"]}; '
            f'font-family: {font_stack}; font-size: {size_pt}pt; line-height: 1.6; margin: 0; }}\n'
            ':where(body) { padding: 24px 32px; }\n'
            f':where(a) {{ color: {c["accent"]}; }}\n'
            '</style>\n'
            '</head>\n'
            '<body>\n'
            f'{source}\n'
            '</body>\n'
            '</html>\n'
        )
        return wrapped, has_author_styles

    inject_parts = []
    if not has_base:
        inject_parts.append(f'<base href="{escaped_base}">')
    if not has_author_styles and not has_color_scheme:
        inject_parts.append(f'<meta name="color-scheme" content="{theme_key}">')
    if not inject_parts:
        return source, has_author_styles

    injected = ''.join(inject_parts)
    head_match = HEAD_OPEN_RE.search(source)
    if head_match:
        pos = head_match.end()
        return source[:pos] + injected + source[pos:], has_author_styles
    html_match = HTML_OPEN_RE.search(source)
    if html_match:
        pos = html_match.end()
        return source[:pos] + f'<head>{injected}</head>' + source[pos:], has_author_styles
    doctype_match = DOCTYPE_RE.search(source)
    if doctype_match:
        pos = doctype_match.end()
        return source[:pos] + injected + source[pos:], has_author_styles
    return injected + source, has_author_styles


class LocalResources(QWebEngineUrlRequestInterceptor):
    HTML_WEB_RESOURCE_TYPES = {
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeImage,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeMedia,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeStylesheet,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeScript,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeFontResource,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeSubResource,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeSubFrame,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeXhr,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeJson,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeFavicon,
        QWebEngineUrlRequestInfo.ResourceType.ResourceTypeWorker,
    }

    def __init__(self, parent=None):
        super().__init__(parent)
        self.allow_web_resources = False

    def interceptRequest(self, info):
        scheme = info.requestUrl().scheme()
        if scheme in {'file', 'data', 'about', 'blob', 'qrc'}:
            return
        if scheme in {'http', 'https'}:
            if self.allow_web_resources and info.resourceType() in self.HTML_WEB_RESOURCE_TYPES:
                return
            if info.resourceType() in {
                QWebEngineUrlRequestInfo.ResourceType.ResourceTypeImage,
                QWebEngineUrlRequestInfo.ResourceType.ResourceTypeMedia,
            }:
                return
        info.block(True)


class _PopupRedirectPage(QWebEnginePage):
    def __init__(self, profile, link_signal, parent=None):
        super().__init__(profile, parent)
        self._link_signal = link_signal

    def acceptNavigationRequest(self, url, kind, is_main_frame):
        if is_main_frame and url.isValid() and url.scheme() not in {'', 'about'}:
            self._link_signal.emit(url)
        self.deleteLater()
        return False


class PreviewPage(QWebEnginePage):
    linkClicked = Signal(QUrl)

    def acceptNavigationRequest(self, url, kind, is_main_frame):
        if kind == QWebEnginePage.NavigationType.NavigationTypeLinkClicked:
            if url.scheme() == 'javascript':
                return True
            if url.toString().split('#')[0] == self.url().toString().split('#')[0]:
                return True
            self.linkClicked.emit(url)
            return False
        if is_main_frame and url.scheme() in {'http', 'https', 'mailto'}:
            self.linkClicked.emit(url)
            return False
        return True

    def createWindow(self, window_type):
        return _PopupRedirectPage(self.profile(), self.linkClicked, self)


class EnhancedPreview(QWebEngineView):
    anchorClicked = Signal(QUrl)
    renderStatus = Signal(str)
    zoomRequested = Signal(int)

    def __init__(self, parent=None):
        super().__init__(parent)
        self.setAccessibleName('Markdown Preview Enhanced')
        self.theme = 'dark'
        self.mode = 'markdown'
        self.font_family = ''
        self.font_size = 12
        self.zoom_factor = 1.0
        self.profile = QWebEngineProfile(self)
        self.interceptor = LocalResources(self.profile)
        self.profile.setUrlRequestInterceptor(self.interceptor)
        page = PreviewPage(self.profile, self)
        self.setPage(page)
        page.linkClicked.connect(self.anchorClicked)
        page.setBackgroundColor(QColor('#0d1117'))
        settings = page.settings()
        settings.setAttribute(QWebEngineSettings.WebAttribute.AutoLoadImages, True)
        settings.setAttribute(QWebEngineSettings.WebAttribute.LocalContentCanAccessFileUrls, True)
        settings.setAttribute(QWebEngineSettings.WebAttribute.LocalContentCanAccessRemoteUrls, True)
        settings.setAttribute(QWebEngineSettings.WebAttribute.JavascriptEnabled, True)
        settings.setAttribute(QWebEngineSettings.WebAttribute.LocalStorageEnabled, True)
        settings.setAttribute(QWebEngineSettings.WebAttribute.JavascriptCanOpenWindows, False)
        settings.setAttribute(QWebEngineSettings.WebAttribute.JavascriptCanAccessClipboard, False)
        self.renderer = Renderer(self)
        self.renderer.rendered.connect(self._rendered)
        self.renderer.failed.connect(self.show_error)
        self.temporary = tempfile.TemporaryDirectory(prefix='markview-preview-', ignore_cleanup_errors=True)
        self.generation = 0
        self.scroll_y = 0
        self.base = QUrl()
        self.output_html = ''
        self._cache_key = None
        self._pending_cache_key = None
        self._cached_target: Path | None = None
        self._loading_timer = QTimer(self)
        self._loading_timer.setSingleShot(True)
        self._loading_timer.timeout.connect(self._show_loading_placeholder)
        self.loadFinished.connect(self._loaded)

    def _compute_cache_key(self, source, resolved_path):
        h = hashlib.sha256()
        h.update(source.encode('utf-8'))
        h.update(b'\0')
        h.update(str(resolved_path).encode('utf-8'))
        h.update(b'\0')
        h.update(f'{self.theme}\0{self.font_family}\0{self.font_size}'.encode('utf-8'))
        return h.hexdigest()

    def invalidate_cache(self):
        self._cache_key = None
        self._pending_cache_key = None
        self._cached_target = None

    def prewarm(self, doc_dir, theme=None):
        self.renderer.prewarm(doc_dir, theme or self.theme)

    def _show_loading_placeholder(self):
        if self.renderer.active:
            self.setHtml(self.message_page('Rendering preview…'))

    def show_markdown(self, source, filename, scroll=0):
        self.cancel()
        resolved = Path(filename).expanduser().resolve()
        self.mode = 'markdown'
        self.interceptor.allow_web_resources = False
        self.page().setBackgroundColor(QColor(THEMES[self.theme]['web_base']))
        self.scroll_y = scroll
        self.base = QUrl.fromLocalFile(resolved.parent.as_posix().rstrip('/') + '/')

        cache_key = self._compute_cache_key(source, resolved)
        if self._cache_key == cache_key and self._cached_target and self._cached_target.is_file():
            self.setZoomFactor(self.zoom_factor)
            current_local = Path(self.url().toLocalFile()) if self.url().isLocalFile() else None
            if current_local == self._cached_target:
                self.renderStatus.emit('Enhanced preview · Crossnote · Ctrl+E: edit Markdown')
                return
            self.load(QUrl.fromLocalFile(str(self._cached_target)))
            return

        self.generation += 1
        self._pending_cache_key = cache_key
        self.renderStatus.emit('Rendering enhanced preview…')
        # Delay placeholder briefly so ~10ms warm renders swap with zero flicker
        if not self.output_html:
            self.setHtml(self.message_page('Rendering preview…'))
        else:
            self._loading_timer.start(220)
        self.renderer.render(source, filename, self.theme, self.font_family, self.font_size)

    def show_html(self, source, filename, scroll=0):
        self.cancel()
        self.invalidate_cache()
        self.mode = 'html'
        self.interceptor.allow_web_resources = True
        self.generation += 1
        self.scroll_y = scroll
        self.base = QUrl.fromLocalFile(Path(filename).expanduser().resolve().parent.as_posix().rstrip('/') + '/')
        self.renderStatus.emit('Rendering HTML preview…')
        prepared, has_author_styles = prepare_html_document(
            source, filename, self.theme, self.font_family, self.font_size,
        )
        bg = '#ffffff' if has_author_styles else THEMES[self.theme]['web_base']
        self.page().setBackgroundColor(QColor(bg))
        self._load_preview_html(prepared)

    def set_theme(self, theme):
        if self.theme != theme:
            self.invalidate_cache()
        self.theme = theme
        if self.mode == 'markdown':
            self.page().setBackgroundColor(QColor(THEMES[theme]['web_base']))

    def set_font(self, family, size):
        fam = family or ''
        sz = int(size) if size else 12
        if self.font_family != fam or self.font_size != sz:
            self.invalidate_cache()
        self.font_family = fam
        self.font_size = sz

    def set_zoom(self, factor):
        self.zoom_factor = max(0.5, min(3.0, float(factor)))
        self.setZoomFactor(self.zoom_factor)

    def wheelEvent(self, event):
        if event.modifiers() & Qt.KeyboardModifier.ControlModifier:
            delta = event.angleDelta().y()
            if delta:
                self.zoomRequested.emit(1 if delta > 0 else -1)
            event.accept()
            return
        super().wheelEvent(event)

    def event(self, event):
        if event.type() == QEvent.Type.ChildPolished:
            child = event.child()
            if child is not None:
                child.installEventFilter(self)
        return super().event(event)

    def eventFilter(self, obj, event):
        if event.type() == QEvent.Type.Wheel and (event.modifiers() & Qt.KeyboardModifier.ControlModifier):
            delta = event.angleDelta().y()
            if delta:
                self.zoomRequested.emit(1 if delta > 0 else -1)
            event.accept()
            return True
        return super().eventFilter(obj, event)

    def message_page(self, content):
        c = THEMES[self.theme]
        return (f'<body style="background:{c["web_base"]};color:{c["web_text"]};'
                f'font:16px sans-serif;padding:32px">{content}</body>')

    def _load_preview_html(self, markup):
        try:
            self.output_html = markup
            target = Path(self.temporary.name) / f'preview-{self.generation}.html'
            target.write_text(self.output_html, encoding='utf-8')
            if self.mode == 'markdown':
                self._cached_target = target
            self.load(QUrl.fromLocalFile(str(target)))
            for older in Path(self.temporary.name).glob('preview-*.html'):
                if int(older.stem.split('-')[-1]) < self.generation - 1:
                    older.unlink(missing_ok=True)
        except (ValueError, OSError) as error:
            self.show_error(str(error))

    def _rendered(self, markup):
        self._loading_timer.stop()
        if self.mode != 'markdown':
            return
        self._cache_key = self._pending_cache_key
        self._load_preview_html(markup)

    def _loaded(self, ok):
        if ok and self.url().isLocalFile():
            self.setZoomFactor(self.zoom_factor)
            if self.scroll_y:
                self.page().runJavaScript(f'window.scrollTo(0, {int(self.scroll_y)})')
            if self.mode == 'html':
                self.renderStatus.emit('HTML preview · Interactive (HTML/CSS/JS) · Ctrl+E: edit HTML')
            else:
                self.renderStatus.emit('Enhanced preview · Crossnote · Ctrl+E: edit Markdown')

    def show_error(self, message):
        self._loading_timer.stop()
        self.invalidate_cache()
        self.renderStatus.emit('Preview could not be rendered')
        self.setHtml(self.message_page('<h2>Preview could not be rendered</h2><p>' + html.escape(message) + '</p>'))

    def capture_scroll(self):
        self.scroll_y = self.page().scrollPosition().y()
        return self.scroll_y

    def find_text(self, text, backwards=False):
        flags = QWebEnginePage.FindFlag.FindBackward if backwards else QWebEnginePage.FindFlag(0)
        self.findText(text, flags)

    def scroll_to_anchor(self, anchor):
        if not anchor:
            self.page().runJavaScript('window.scrollTo(0, 0)')
            return
        key = json.dumps(anchor)
        self.page().runJavaScript(
            f'(() => {{ const id = {key}; '
            'const el = document.getElementById(id) || document.getElementsByName(id)[0]; '
            'if (el) el.scrollIntoView(); })()'
        )

    def cancel(self):
        self._loading_timer.stop()
        self.renderer.cancel()

    def shutdown(self):
        self._loading_timer.stop()
        self.renderer.shutdown()
        self.stop()
        self.temporary.cleanup()
