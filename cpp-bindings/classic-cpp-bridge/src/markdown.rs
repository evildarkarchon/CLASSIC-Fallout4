//! Markdown-to-HTML bridge for CXX FFI.
//!
//! Converts CLASSIC crash report markdown into a complete HTML document
//! with inline dark-theme CSS, suitable for rendering in QTextBrowser.
//!
//! Delegates pure CommonMark normalization to
//! [`classic_scan_presentation::normalize_report_content`].

use classic_scan_presentation::normalize_report_content;
use pulldown_cmark::{Options, Parser, html::push_html};

// ── Dark-theme CSS (PRD §2.8) ─────────────────────────────────────

/// Inline CSS for QTextBrowser dark-theme rendering.
///
/// Design constraints from PRD §2.8:
/// - Body: 13px, color #e0e0e0, background transparent
/// - H1: 22px bold, H2: 18px bold, H3: 15px bold (default text color, NO colored headers)
/// - pre/code: 12px Consolas, background #2a2a2e, border-radius 4px, padding 8px
/// - code (inline): same font, background #2a2a2e, border-radius 3px, padding 2px 4px
/// - hr: 1px solid #555555
/// - blockquote: border-left 3px solid #555555, italic, padding-left 8px
/// - ul/ol list items: standard bullets
/// - a (links): color #4da6ff (readable blue on dark)
/// - NO teal headers, NO colored boxes, NO orange inline code
const DARK_THEME_CSS: &str = r#"
body {
    font-family: "Segoe UI", sans-serif;
    font-size: 13px;
    color: #e0e0e0;
    background: transparent;
    margin: 4px;
    line-height: 1.5;
}
h1 {
    font-size: 22px;
    font-weight: bold;
    margin: 12px 0 8px 0;
}
h2 {
    font-size: 18px;
    font-weight: bold;
    margin: 10px 0 6px 0;
}
h3 {
    font-size: 15px;
    font-weight: bold;
    margin: 8px 0 4px 0;
}
h4, h5, h6 {
    font-size: 13px;
    font-weight: bold;
    margin: 6px 0 4px 0;
}
p {
    margin: 4px 0;
}
pre {
    font-family: Consolas, monospace;
    font-size: 12px;
    background-color: #2a2a2e;
    border-radius: 4px;
    padding: 8px;
    margin: 4px 0;
    white-space: pre-wrap;
    word-wrap: break-word;
}
code {
    font-family: Consolas, monospace;
    font-size: 12px;
    background-color: #2a2a2e;
    border-radius: 3px;
    padding: 2px 4px;
}
pre code {
    padding: 0;
    background: none;
    border-radius: 0;
}
hr {
    border: none;
    border-top: 1px solid #555555;
    margin: 8px 0;
}
blockquote {
    border-left: 3px solid #555555;
    padding-left: 8px;
    margin: 4px 0;
    font-style: italic;
}
ul, ol {
    margin: 4px 0;
    padding-left: 20px;
}
li {
    margin: 2px 0;
}
a {
    color: #4da6ff;
    text-decoration: none;
}
a:hover {
    text-decoration: underline;
}
"#;

// ── Public bridge functions ────────────────────────────────────────

/// Convert markdown to a complete HTML document with inline dark-theme CSS.
///
/// The output is a self-contained HTML document suitable for
/// `QTextBrowser::setHtml()`. Includes:
/// - CLASSIC report normalization (star framing, indented breaks, etc.)
/// - CommonMark parsing via pulldown-cmark
/// - Complete `<html>` wrapper with inline `<style>` block
fn markdown_to_html(markdown: &str) -> String {
    let normalized = normalize_report_content(markdown);
    let parser = Parser::new_ext(&normalized, Options::empty());

    let mut html_body = String::new();
    push_html(&mut html_body, parser);

    let mut document = String::with_capacity(DARK_THEME_CSS.len() + html_body.len() + 128);
    document.push_str("<html><head><style>");
    document.push_str(DARK_THEME_CSS);
    document.push_str("</style></head><body>");
    document.push_str(&html_body);
    document.push_str("</body></html>");
    document
}

#[cxx::bridge(namespace = "classic::markdown")]
mod ffi {
    extern "Rust" {
        fn markdown_to_html(markdown: &str) -> String;
    }
}

#[cfg(test)]
#[path = "markdown_tests.rs"]
mod tests;
