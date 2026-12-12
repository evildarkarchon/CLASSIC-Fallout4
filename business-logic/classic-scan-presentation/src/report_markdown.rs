//! Pure-`std` CommonMark normalization for generated CLASSIC Autoscan Reports.
//!
//! Preserves ADR-0005's boundary around private Autoscan Report Assembly: this module
//! normalizes existing report Markdown text for CommonMark parsers (such as `pulldown-cmark`
//! or Iced's Markdown widget) without generating or assembling report sections.

/// Normalize CLASSIC report content for CommonMark-compliant parsing.
///
/// CLASSIC reports use patterns that break standard Markdown parsers:
/// - `* text *` patterns where the leading `*` is parsed as a list bullet instead of
///   decorative framing text (while preserving real list items and `* - ...` sub-items)
/// - Indented `-----` (4+ spaces) that becomes an indented code block instead of a
///   thematic break separator
/// - `-----` or `---` thematic breaks immediately before `#` / `##` / `###` headings with
///   no blank line, which can prevent heading recognition
#[must_use]
pub fn normalize_report_content(source: &str) -> String {
    let mut lines: Vec<String> = Vec::new();

    for line in source.lines() {
        let trimmed = line.trim();

        // Convert indented ----- to regular thematic break.
        // In CommonMark, 4+ space indent makes it an indented code block.
        if trimmed == "-----" && line.starts_with(' ') {
            lines.push("-----".to_string());
            continue;
        }

        // Also handle indented ----- with trailing whitespace (e.g. "    -----  ")
        if trimmed.chars().all(|c| c == '-') && trimmed.len() >= 3 && line.starts_with(' ') {
            lines.push(trimmed.to_string());
            continue;
        }

        // Remove standalone * text * framing patterns that aren't real list items.
        // In CLASSIC reports, lines like:
        //   * **SUSPECTS DETECTED!** *
        //   * COULDN'T FIND ANY PLUGIN SUSPECTS *
        // use outer asterisks as decorative framing. CommonMark parses the leading
        // `*` as a list bullet marker, which is wrong. We strip the framing
        // asterisks and keep only the inner content.
        // In "* *" the framing delimiters overlap, so there is no valid inner slice.
        if trimmed.len() >= 4
            && trimmed.starts_with("* ")
            && trimmed.ends_with(" *")
            && !trimmed.starts_with("* -")
        {
            let inner = &trimmed[2..trimmed.len() - 2];
            if !inner.is_empty() {
                lines.push(inner.to_string());
                continue;
            }
        }

        lines.push(line.to_string());
    }

    // Ensure blank lines before headings that follow thematic breaks.
    // Pattern: "-----\n### Heading" -> "-----\n\n### Heading"
    // Without the blank line, some content combinations can prevent
    // the heading from being recognized.
    let mut result = Vec::new();
    for (i, line) in lines.iter().enumerate() {
        result.push(line.clone());

        let trimmed = line.trim();
        let is_thematic_break = trimmed == "---"
            || trimmed == "-----"
            || (trimmed.chars().all(|c| c == '-') && trimmed.len() >= 3);
        if is_thematic_break && i + 1 < lines.len() {
            let next_trimmed = lines[i + 1].trim();
            if next_trimmed.starts_with("### ")
                || next_trimmed.starts_with("## ")
                || next_trimmed.starts_with("# ")
            {
                result.push(String::new());
            }
        }
    }

    result.join("\n")
}

#[cfg(test)]
#[path = "report_markdown_tests.rs"]
mod tests;
