//! Interactive HTML preview preparation and Crossnote HTML rewriting for Markview's WebView.
use crate::syntax::escape_html;
use regex::{Captures, Regex};
use std::sync::OnceLock;

fn base_tag_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<base(?:\s[^>]*)?>").unwrap())
}

fn doc_shell_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<!doctype\b|<html(?:\s[^>]*)?>|<head(?:\s[^>]*)?>|<body(?:\s[^>]*)?>").unwrap())
}

fn head_open_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<head(?:\s[^>]*)?>").unwrap())
}

fn html_open_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<html(?:\s[^>]*)?>").unwrap())
}

fn doctype_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r"(?i)<!doctype[^>]*>").unwrap())
}

fn author_style_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)<style(?:\s[^>]*)?>|rel\s*=\s*["']?[^"'>]*\bstylesheet\b|\bstyle\s*=|\bbgcolor\s*="#).unwrap())
}

fn color_scheme_re() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(r#"(?i)<meta\b[^>]*name\s*=\s*["']?color-scheme\b"#).unwrap())
}

/// Decode one HTML attribute layer before interpreting a URL or filesystem path.
pub fn decode_html_attribute(value: &str) -> String {
    static ENTITY: OnceLock<Regex> = OnceLock::new();
    let re = ENTITY.get_or_init(|| Regex::new(r"&(#(?:[xX][0-9a-fA-F]+|[0-9]+)|amp|quot|apos|lt|gt);").unwrap());
    re.replace_all(value, |caps: &Captures| {
        let entity = &caps[1];
        let decoded = match entity {
            "amp" => Some('&'), "quot" => Some('"'), "apos" => Some('\''),
            "lt" => Some('<'), "gt" => Some('>'),
            _ => {
                let number = &entity[1..];
                let parsed = if number.starts_with(['x', 'X']) {
                    u32::from_str_radix(&number[1..], 16)
                } else { number.parse::<u32>() };
                parsed.ok().and_then(char::from_u32)
            }
        };
        decoded.map(|ch| ch.to_string()).unwrap_or_else(|| caps[0].to_string())
    }).into_owned()
}

pub fn percent_encode(input: &str) -> String {
    let mut out = String::with_capacity(input.len() + 16);
    for &b in input.as_bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~' | b'/') {
            out.push(b as char);
        } else {
            out.push_str(&format!("%{:02X}", b));
        }
    }
    out
}

pub fn percent_decode(input: &str) -> String {
    let bytes = input.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%' && i + 2 < bytes.len() {
            if let Some(val) = input.get(i+1..i+3).and_then(|hex| u8::from_str_radix(hex, 16).ok()) {
                out.push(val);
                i += 3;
                continue;
            }
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&out).into_owned()
}

/// Bridge script injected into preview documents so:
/// 1. Clicking external links opens in the system browser via parent window.
/// 2. Clicking local .md/.html links loads that file inside Markview.
/// 3. Markview global shortcuts (Ctrl+E, Ctrl+S, Ctrl+F, Ctrl+Shift+L, Ctrl+, etc.)
///    still work when the preview iframe has keyboard focus.
pub fn preview_bridge_script(nonce: Option<&str>, doc_prefix: &str, scroll_y: i64) -> String {
    let nonce_attr = nonce
        .map(|n| format!(r#" nonce="{}""#, escape_html(n)))
        .unwrap_or_default();
    let doc_prefix_json = serde_json::to_string(doc_prefix).unwrap_or_else(|_| "\"\"".to_string());
    format!(
        r#"<script{nonce_attr}>
(() => {{
  const DOC_PREFIX = {doc_prefix_json};
  const INITIAL_SCROLL = {scroll_y};
  if (INITIAL_SCROLL > 0) {{
    window.addEventListener('load', () => window.scrollTo(0, INITIAL_SCROLL), {{ once: true }});
  }}
  window.addEventListener('message', (ev) => {{
    if (ev.source !== window.parent) return;
    const msg = ev.data;
    if (!msg || typeof msg !== 'object') return;
    if (msg.type === 'markview-outline' || msg.type === 'markview-section') {{
      const nodes = document.querySelectorAll('h1,h2,h3,h4,h5,h6');
      if (msg.type === 'markview-section') {{
        if (Number.isInteger(msg.index)) nodes[msg.index]?.scrollIntoView();
      }} else {{
        const items = [];
        for (const node of nodes) {{
          items.push({{label:node.textContent.trim().slice(0,250), level:Number(node.tagName[1])}});
          if (items.length === 500) break;
        }}
        window.parent.postMessage({{page:location.href, type:'markview-headings', items}}, '*');
      }}
    }} else if (msg.type === 'markview-find') {{
      window.find(msg.text || '', false, Boolean(msg.backwards), true, false, false, false);
    }} else if (msg.type === 'markview-get-scroll') {{
      window.parent.postMessage({{ page: location.href, type: 'markview-scroll', y: window.scrollY || 0 }}, '*');
    }} else if (msg.type === 'markview-zoom') {{
      const z = Math.max(0.5, Math.min(3.0, Number(msg.zoom) || 1));
      document.documentElement.style.zoom = String(z);
      requestAnimationFrame(reportProgress);
    }}
  }});
  window.parent.postMessage({{ page: location.href, type: 'markview-preview-ready' }}, '*');
  function reportProgress() {{
    const range = document.documentElement.scrollHeight - innerHeight;
    window.parent.postMessage({{page:location.href, type:'markview-scroll', y:scrollY,
      progress:range > 0 ? scrollY / range : 0}}, '*');
  }}
  let scrollTimer;
  window.addEventListener('scroll', () => {{
    if (!scrollTimer) scrollTimer = setTimeout(() => {{
      scrollTimer = null;
      reportProgress();
    }}, 50);
  }}, {{ passive: true }});
  window.addEventListener('wheel', (ev) => {{
    if (ev.ctrlKey || ev.metaKey) {{
      ev.preventDefault();
      window.parent.postMessage({{ page: location.href, type: 'markview-wheel-zoom', deltaY: ev.deltaY }}, '*');
    }}
  }}, {{ passive: false }});
  document.addEventListener('click', (ev) => {{
    if (!ev.isTrusted) return;
    const a = ev.target && ev.target.closest ? ev.target.closest('a[href]') : null;
    if (!a) return;
    const raw = a.getAttribute('href') || '';
    if (!raw) return;
    if (/^[a-z]:[\\/]/i.test(raw)) {{
      ev.preventDefault();
      window.parent.postMessage({{ page: location.href, type: 'markview-open-local', href: raw }}, '*');
      return;
    }}
    if (!/^(https?:|mailto:|file:)/i.test(a.protocol)) {{ ev.preventDefault(); return; }}
    if (raw.startsWith('#')) {{
      ev.preventDefault();
      const id = raw.slice(1);
      if (!id) {{ window.scrollTo(0, 0); return; }}
      const el = document.getElementById(id) || document.getElementsByName(id)[0];
      if (el) el.scrollIntoView();
      return;
    }}
    try {{
      const resolved = new URL(a.href, document.baseURI);
      const local = resolved.protocol === 'file:' ||
        (resolved.origin === window.location.origin && (
          resolved.pathname.startsWith(DOC_PREFIX) ||
          resolved.pathname.startsWith(DOC_PREFIX.replace('/doc/', '/asset/')) ||
          !/^[a-z][a-z0-9+.-]*:/i.test(raw)
        ));
      if (local) {{
        ev.preventDefault();
        window.parent.postMessage({{ page: location.href, type: 'markview-open-local', href: raw }}, '*');
        return;
      }}
      if (resolved.protocol === 'http:' || resolved.protocol === 'https:' || resolved.protocol === 'mailto:') {{
        if (resolved.origin !== window.location.origin) {{
          ev.preventDefault();
          window.parent.postMessage({{ page: location.href, type: 'markview-open-external', url: resolved.href }}, '*');
        }}
      }}
    }} catch {{}}
  }}, true);
  document.addEventListener('keydown', (ev) => {{
    if (!ev.isTrusted) return;
    const mod = ev.ctrlKey || ev.metaKey;
    const key = (ev.key || '').toLowerCase();
    const code = ev.code || '';
    const isZoom = mod && !ev.altKey && (
      ['+', '=', '-', '_', '0'].includes(key) ||
      ['Equal', 'NumpadAdd', 'Minus', 'NumpadSubtract', 'Digit0', 'Numpad0'].includes(code)
    );
    const forward =
      isZoom || (ev.altKey && ['ArrowLeft', 'ArrowRight'].includes(ev.key)) ||
      (mod && ['e', 's', 'o', 'n', 'f', 'q', ',', 'k'].includes(key)) ||
      (mod && ev.shiftKey && ['l', 's', 'b'].includes(key)) ||
      ev.key === 'F3' ||
      ev.key === 'Escape';
    if (forward) {{
      ev.preventDefault();
      window.parent.postMessage({{ page: location.href,
        type: 'markview-shortcut',
        key: ev.key,
        code: ev.code,
        ctrlKey: ev.ctrlKey || ev.metaKey,
        shiftKey: ev.shiftKey,
        altKey: ev.altKey,
      }}, '*');
    }}
  }}, true);
}})();
</script>"#
    )
}

/// Prepare raw HTML for live interactive WebView preview without mutating the source file.
/// Returns `(prepared_html, has_author_styles)`.
pub fn prepare_html_document(
    source: &str,
    base_href: &str,
    doc_prefix: &str,
    theme: &str,
    font_family: &str,
    font_size: u32,
    nonce: &str,
    scroll_y: i64,
) -> (String, bool) {
    let escaped_base = escape_html(base_href);
    let has_base = base_tag_re().is_match(source);
    let has_shell = doc_shell_re().is_match(source);
    let has_author_styles = author_style_re().is_match(source);
    let has_color_scheme = color_scheme_re().is_match(source);
    let theme_key = if theme == "light" { "light" } else { "dark" };
    let (web_base, web_text, accent) = if theme_key == "light" {
        ("#ffffff", "#333333", "#176c60")
    } else {
        ("#24292e", "#cccccc", "#8edbcc")
    };
    let bridge = preview_bridge_script(Some(nonce), doc_prefix, scroll_y);

    if !has_shell {
        let safe_family: String = font_family
            .chars()
            .filter(|c| !matches!(c, '"' | '\'' | '\\' | '<' | '>' | '{' | '}' | ';'))
            .collect();
        let font_stack = if safe_family.trim().is_empty() {
            "system-ui, -apple-system, sans-serif".to_string()
        } else {
            format!("\"{}\", sans-serif", safe_family.trim())
        };
        let size_pt = font_size.clamp(9, 28);
        let base_tag = if has_base {
            String::new()
        } else {
            format!(r#"<base href="{escaped_base}">"#)
        };
        let wrapped = format!(
            "<!DOCTYPE html>\n<html>\n<head>\n<meta charset=\"utf-8\">\n\
             <meta name=\"color-scheme\" content=\"{theme_key}\">\n\
             {base_tag}\n\
             <style>\n\
             :where(html, body) {{ background: {web_base}; color: {web_text}; font-family: {font_stack}; font-size: {size_pt}pt; line-height: 1.6; margin: 0; }}\n\
             :where(body) {{ padding: 24px 32px; }}\n\
             :where(a) {{ color: {accent}; }}\n\
             </style>\n\
             </head>\n<body>\n{source}\n{bridge}\n</body>\n</html>\n"
        );
        return (wrapped, has_author_styles);
    }

    let mut inject = String::new();
    if !has_base {
        inject.push_str(&format!(r#"<base href="{escaped_base}">"#));
    }
    if !has_author_styles && !has_color_scheme {
        inject.push_str(&format!(r#"<meta name="color-scheme" content="{theme_key}">"#));
    }

    let mut out = if inject.is_empty() {
        source.to_string()
    } else if let Some(m) = head_open_re().find(source) {
        format!("{}{}{}", &source[..m.end()], inject, &source[m.end()..])
    } else if let Some(m) = html_open_re().find(source) {
        format!("{}<head>{}</head>{}", &source[..m.end()], inject, &source[m.end()..])
    } else if let Some(m) = doctype_re().find(source) {
        format!("{}{}{}", &source[..m.end()], inject, &source[m.end()..])
    } else {
        format!("{inject}{source}")
    };

    if let Some(body_end) = out.to_ascii_lowercase().rfind("</body>") {
        out.insert_str(body_end, &bridge);
    } else {
        out.push_str(&bridge);
    }
    (out, has_author_styles)
}

/// Apply Markview's preview policy to the sanitized Crossnote export.
pub fn rewrite_crossnote_html(
    crossnote_html: &str,
    asset_prefix: &str,
    doc_base_href: &str,
    doc_prefix: &str,
    scroll_y: i64,
    nonce: &str,
    theme: &str,
    style: &str,
) -> String {
    static FILE_URL_RE: OnceLock<Regex> = OnceLock::new();
    static SCRIPT_RE: OnceLock<Regex> = OnceLock::new();
    static MERMAID: OnceLock<Regex> = OnceLock::new();
    let file_url_re = FILE_URL_RE.get_or_init(|| Regex::new(r#"(?i)(src|href)="file://([^"]+)""#).unwrap());
    let script_re = SCRIPT_RE.get_or_init(|| Regex::new(r"<script\b").unwrap());
    let mermaid = MERMAID.get_or_init(|| Regex::new(r#"MERMAID_CONFIG\.theme = "[^"]*""#).unwrap());
    let light = theme == "light";
    let diagram_theme = if light { "default" } else { "dark" };
    let scheme = if light { "light" } else { "dark" };
    let themed = mermaid.replace_all(crossnote_html, format!(r#"MERMAID_CONFIG.theme = "{diagram_theme}""#));
    let step1 = script_re.replace_all(&themed, format!(r#"<script nonce="{nonce}""#));

    // Rewrite file:// asset references to path-based /asset/<token>/<path>
    // so relative CSS url(...) links (e.g. KaTeX fonts) resolve cleanly.
    let step2 = file_url_re.replace_all(&step1, |caps: &Captures| {
        let attr = caps.get(1).unwrap().as_str();
        let raw_path = decode_html_attribute(caps.get(2).unwrap().as_str());
        let (path_only, suffix) = match raw_path.find(['?', '#']) {
            Some(idx) => (&raw_path[..idx], &raw_path[idx..]),
            None => (raw_path.as_str(), ""),
        };
        let decoded = percent_decode(path_only);
        let encoded = percent_encode(decoded.trim_start_matches('/'));
        format!(r#"{attr}="{asset_prefix}/{encoded}{}""#, escape_html(suffix))
    });

    let mut final_html = step2.into_owned();
    let policy = format!("default-src 'none'; script-src 'nonce-{nonce}'; style-src 'unsafe-inline' 'self'; img-src 'self' data: blob:; font-src 'self' data:; media-src 'self' data: blob:; connect-src 'none'; object-src 'none'; base-uri 'self'; form-action 'none'");
    let head = format!(r#"<meta http-equiv="Content-Security-Policy" content="{policy}"><base href="{}"><meta name="color-scheme" content="{scheme}">"#, escape_html(doc_base_href));
    if let Some(pos) = head_open_re().find(&final_html) {
        final_html.insert_str(pos.end(), &head);
    }
    if let Some(pos) = final_html.find("</head>") {
        final_html.insert_str(pos, style);
    }
    let bridge = preview_bridge_script(Some(nonce), doc_prefix, scroll_y);
    if let Some(body_end) = final_html.to_ascii_lowercase().rfind("</body>") {
        final_html.insert_str(body_end, &bridge);
    } else {
        final_html.push_str(&bridge);
    }
    final_html
}

/// Only substitute the supported Play CDN script tag in the preview copy.
pub fn tailwind_script() -> &'static Regex {
    static RE: OnceLock<Regex> = OnceLock::new();
    RE.get_or_init(|| Regex::new(
        r#"(?i)<script\s+src\s*=\s*["']https://cdn\.tailwindcss\.com(?:/3\.4\.17|/)?["']\s*>\s*</script\s*>"#
    ).unwrap())
}
