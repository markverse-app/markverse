//! Pure-Rust Mermaid source preprocessing, theme init injection, and SVG helpers.
//! Shared between the GPUI desktop client and the macOS Quick Look extension so
//! both render identical Merman + ELK Mermaid diagrams without depending on GPUI.

/// Preprocess Mermaid source before parsing:
/// 1. Strip outer double quotes on pipe edge labels (`|"是"|` -> `|是|`) so
///    quoted CJK edge labels never render literal quote characters.
/// 2. Auto-wrap long single-line diamond labels (`F{"内网能查到本人在有效期内的记录"}`)
///    with `<br/>` so decision diamonds stay compact and well-proportioned.
pub fn preprocess_mermaid_source(source: &str) -> String {
    fn visual_units(s: &str) -> f32 {
        s.chars()
            .map(|c| if c.is_ascii() { 0.55 } else { 1.0 })
            .sum()
    }

    fn wrap_diamond_label(inner: &str) -> String {
        if inner.contains("<br") || inner.contains('\n') || visual_units(inner) <= 9.5 {
            return inner.to_owned();
        }
        let chars: Vec<char> = inner.chars().collect();
        let total = visual_units(inner);
        let lines_needed = (total / 8.5).ceil().clamp(2.0, 3.0) as usize;
        let target_per_line = total / lines_needed as f32;
        let mut out = String::with_capacity(inner.len() + 16);
        let mut cur_units = 0.0_f32;
        let mut breaks = 0usize;
        for (i, &ch) in chars.iter().enumerate() {
            out.push(ch);
            cur_units += if ch.is_ascii() { 0.55 } else { 1.0 };
            let remaining = chars.len().saturating_sub(i + 1);
            if breaks + 1 < lines_needed && cur_units >= target_per_line && remaining >= 2 {
                out.push_str("<br/>");
                cur_units = 0.0;
                breaks += 1;
            }
        }
        out
    }

    let mut out_lines = Vec::new();
    for line in source.lines() {
        let mut s = line.to_owned();

        // 1. Strip outer quotes on `|"..."|` pipe edge labels.
        let mut rebuilt = String::with_capacity(s.len());
        let mut rest = s.as_str();
        while let Some(open) = rest.find("|\"") {
            rebuilt.push_str(&rest[..open]);
            let after_open = &rest[open + 2..];
            if let Some(close) = after_open.find("\"|") {
                let inner = &after_open[..close];
                if !inner.contains('"') && !inner.contains('|') {
                    rebuilt.push('|');
                    rebuilt.push_str(inner);
                    rebuilt.push('|');
                    rest = &after_open[close + 2..];
                    continue;
                }
            }
            rebuilt.push_str("|\"");
            rest = after_open;
        }
        rebuilt.push_str(rest);
        s = rebuilt;

        // 2. Wrap long single-line diamond labels `{"..."}` (excluding `{{...}}` hexagons).
        let mut wrapped = String::with_capacity(s.len());
        let bytes = s.as_bytes();
        let mut i = 0usize;
        while i < bytes.len() {
            if bytes[i] == b'{'
                && bytes.get(i + 1) == Some(&b'"')
                && (i == 0 || bytes[i - 1] != b'{')
            {
                let after = &s[i + 2..];
                if let Some(close) = after.find("\"}") {
                    let inner = &after[..close];
                    if !inner.contains('"') {
                        wrapped.push_str("{\"");
                        wrapped.push_str(&wrap_diamond_label(inner));
                        wrapped.push_str("\"}");
                        i += 2 + close + 2;
                        continue;
                    }
                }
            }
            let ch = s[i..].chars().next().unwrap();
            wrapped.push(ch);
            i += ch.len_utf8();
        }
        out_lines.push(wrapped);
    }
    out_lines.join("\n")
}

/// Prepend a Mermaid `%%{init: ...}%%` theme directive unless the author
/// already supplied an explicit `%%{init:` directive or YAML frontmatter.
pub fn prepend_theme_init(source: &str, init_json: &str) -> String {
    let trimmed = source.trim_start();
    if trimmed.starts_with("%%{init:") || trimmed.starts_with("---") {
        return source.to_owned();
    }
    format!("%%{{init: {init_json}}}%%\n{source}")
}

/// Extract `(width, height)` in user units from the root `<svg ...>` tag's
/// `viewBox` (preferred) or explicit numeric `width`/`height` attributes.
pub fn extract_svg_dimensions(svg: &str) -> Option<(f32, f32)> {
    let start = svg.find("<svg")?;
    let end = svg[start..].find('>')? + start;
    let tag = &svg[start..end];

    if let Some(vb_pos) = tag.find("viewBox=\"") {
        let rest = &tag[vb_pos + 9..];
        if let Some(close) = rest.find('"') {
            let nums: Vec<f32> = rest[..close]
                .split(|c: char| c.is_ascii_whitespace() || c == ',')
                .filter(|s| !s.is_empty())
                .filter_map(|s| s.parse::<f32>().ok())
                .collect();
            if nums.len() == 4
                && nums[2].is_finite()
                && nums[3].is_finite()
                && nums[2] > 1.0
                && nums[3] > 1.0
            {
                return Some((nums[2], nums[3]));
            }
        }
    }

    let parse_attr = |name: &str| -> Option<f32> {
        let pat = format!("{name}=\"");
        let pos = tag.find(&pat)?;
        let rest = &tag[pos + pat.len()..];
        let close = rest.find('"')?;
        let val = rest[..close].trim().trim_end_matches("px");
        val.parse::<f32>()
            .ok()
            .filter(|v| v.is_finite() && *v > 1.0)
    };
    Some((parse_attr("width")?, parse_attr("height")?))
}

/// Light editorial SVG refinement for exported inline SVGs.
pub fn refine_mermaid_svg(svg: String) -> String {
    svg
}

/// Merman's `sankey-beta` CSV parser restricts field text to RFC-4180 ASCII
/// (`0x20..=0x7E`), rejecting CJK/Unicode node names. When a `sankey-beta`
/// diagram contains non-ASCII node labels, replace each distinct non-ASCII
/// label with a deterministic ASCII placeholder (`MVSNK0X`, `MVSNK1X`, ...)
/// before handing the source to Merman, returning `(masked_source, replacements)`
/// so [`restore_sankey_labels`] can restore the exact original Unicode text in
/// the rendered SVG.
pub fn mask_non_ascii_sankey_labels(source: &str) -> Option<(String, Vec<(String, String)>)> {
    if source.is_ascii() {
        return None;
    }

    let first_code_line = source
        .lines()
        .map(str::trim)
        .find(|line| !line.is_empty() && !line.starts_with("%%"))?;
    let header_lower = first_code_line.to_ascii_lowercase();
    if header_lower != "sankey-beta" && header_lower != "sankey" {
        return None;
    }

    fn parse_csv_row(line: &str) -> Option<[String; 3]> {
        let mut fields = Vec::with_capacity(3);
        let mut chars = line.chars().peekable();
        while chars.peek().is_some() {
            while matches!(chars.peek(), Some(' ' | '\t')) {
                chars.next();
            }
            if chars.peek() == Some(&'"') {
                chars.next();
                let mut val = String::new();
                let mut closed = false;
                while let Some(ch) = chars.next() {
                    if ch == '"' {
                        if chars.peek() == Some(&'"') {
                            chars.next();
                            val.push('"');
                        } else {
                            closed = true;
                            break;
                        }
                    } else {
                        val.push(ch);
                    }
                }
                if !closed {
                    return None;
                }
                while matches!(chars.peek(), Some(' ' | '\t')) {
                    chars.next();
                }
                if chars.peek() == Some(&',') {
                    chars.next();
                }
                fields.push(val);
            } else {
                let mut val = String::new();
                while let Some(&ch) = chars.peek() {
                    chars.next();
                    if ch == ',' {
                        break;
                    }
                    val.push(ch);
                }
                fields.push(val.trim().to_owned());
            }
        }
        if fields.len() == 3 {
            let mut it = fields.into_iter();
            Some([it.next()?, it.next()?, it.next()?])
        } else {
            None
        }
    }

    let mut replacements: Vec<(String, String)> = Vec::new();
    let mut intern = |label: &str| -> String {
        if label.is_ascii() {
            return label.to_owned();
        }
        if let Some((token, _)) = replacements.iter().find(|(_, orig)| orig == label) {
            return token.clone();
        }
        let token = format!("MVSNK{}X", replacements.len());
        replacements.push((token.clone(), label.to_owned()));
        token
    };

    let mut out_lines = Vec::new();
    let mut past_header = false;
    for line in source.lines() {
        let trimmed = line.trim();
        if !past_header {
            out_lines.push(line.to_owned());
            if !trimmed.is_empty() && !trimmed.starts_with("%%") {
                past_header = true;
            }
            continue;
        }
        if trimmed.is_empty() || trimmed.starts_with("%%") {
            out_lines.push(line.to_owned());
            continue;
        }
        if let Some([src, dst, val]) = parse_csv_row(trimmed) {
            let src_masked = intern(&src);
            let dst_masked = intern(&dst);
            let fmt_field = |f: &str| {
                if f.contains(',') || f.contains('"') {
                    format!("\"{}\"", f.replace('"', "\"\""))
                } else {
                    f.to_owned()
                }
            };
            out_lines.push(format!(
                "{},{},{}",
                fmt_field(&src_masked),
                fmt_field(&dst_masked),
                val.trim()
            ));
        } else {
            out_lines.push(line.to_owned());
        }
    }

    if replacements.is_empty() {
        None
    } else {
        Some((out_lines.join("\n"), replacements))
    }
}

/// Restore Unicode Sankey node labels previously masked by
/// [`mask_non_ascii_sankey_labels`], escaping XML entities cleanly.
pub fn restore_sankey_labels(mut svg: String, replacements: &[(String, String)]) -> String {
    fn escape_xml(text: &str) -> String {
        let mut out = String::with_capacity(text.len());
        for ch in text.chars() {
            match ch {
                '&' => out.push_str("&amp;"),
                '<' => out.push_str("&lt;"),
                '>' => out.push_str("&gt;"),
                '"' => out.push_str("&quot;"),
                '\'' => out.push_str("&#39;"),
                _ => out.push(ch),
            }
        }
        out
    }

    for (token, original) in replacements {
        svg = svg.replace(token, &escape_xml(original));
    }
    svg
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn preprocess_strips_pipe_edge_quotes_and_wraps_long_diamonds() {
        let src = "flowchart TD\n  A --> B{\"内网能查到本人在有效期内的记录\"}\n  B -->|\"是\"| C[通过]\n";
        let out = preprocess_mermaid_source(src);
        assert!(out.contains("|是|"), "expected unquoted edge label: {out}");
        assert!(
            out.contains("<br/>"),
            "expected wrapped diamond label: {out}"
        );
    }

    #[test]
    fn extract_svg_dimensions_reads_viewbox_and_fallback_attrs() {
        assert_eq!(
            extract_svg_dimensions(
                r#"<svg xmlns="http://www.w3.org/2000/svg" viewBox="0 0 325 536">"#
            ),
            Some((325.0, 536.0))
        );
        assert_eq!(
            extract_svg_dimensions(r#"<svg width="420px" height="240px">"#),
            Some((420.0, 240.0))
        );
    }

    #[test]
    fn masks_and_restores_non_ascii_sankey_labels() {
        let src =
            "sankey-beta\n\n\"GitHub访问\",\"下载安装包\",65\n\"下载安装包\",\"日常写作留存\",48\n";
        let (masked, map) = mask_non_ascii_sankey_labels(src).expect("should mask chinese sankey");
        assert!(masked.is_ascii());
        assert_eq!(map.len(), 3);
        assert!(masked.contains("MVSNK0X,MVSNK1X,65"));
        assert!(masked.contains("MVSNK1X,MVSNK2X,48"));
        let restored =
            restore_sankey_labels("<text>MVSNK0X</text><text>MVSNK2X</text>".into(), &map);
        assert_eq!(restored, "<text>GitHub访问</text><text>日常写作留存</text>");
    }
}
