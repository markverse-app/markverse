//! Syntax highlighting for fenced code. Highlighting runs on the UI thread
//! but is cached per block by content hash, so a keystroke re-highlights only
//! the block being edited; oversized blocks stay plain.
use std::{cell::RefCell, collections::HashMap, ops::Range, sync::OnceLock};
use syntect::{
    easy::HighlightLines,
    highlighting::{FontStyle, ThemeSet},
    parsing::SyntaxSet,
    util::LinesWithEndings,
};

/// Blocks larger than this stay plain: highlighting them on every edit would
/// cost more than the coloring is worth.
const MAX_BODY: usize = 200_000;

#[derive(Clone, Debug)]
pub struct Token {
    pub range: Range<usize>,
    pub rgb: u32,
    pub bold: bool,
    pub italic: bool,
}

fn syntaxes() -> &'static SyntaxSet {
    static SET: OnceLock<SyntaxSet> = OnceLock::new();
    SET.get_or_init(SyntaxSet::load_defaults_newlines)
}

fn themes() -> &'static ThemeSet {
    static SET: OnceLock<ThemeSet> = OnceLock::new();
    SET.get_or_init(ThemeSet::load_defaults)
}

fn highlight(language: &str, code: &str, dark: bool) -> Vec<Token> {
    if code.len() > MAX_BODY {
        return vec![];
    }
    let set = syntaxes();
    let Some(syntax) = set.find_syntax_by_token(language) else {
        return vec![];
    };
    let theme = &themes().themes[if dark {
        "base16-ocean.dark"
    } else {
        "InspiredGitHub"
    }];
    let mut tokens = Vec::new();
    let mut lines = HighlightLines::new(syntax, theme);
    let mut offset = 0;
    for line in LinesWithEndings::from(code) {
        let Ok(spans) = lines.highlight_line(line, set) else {
            return vec![];
        };
        for (style, text) in spans {
            let fg = style.foreground;
            tokens.push(Token {
                range: offset..offset + text.len(),
                rgb: (fg.r as u32) << 16 | (fg.g as u32) << 8 | fg.b as u32,
                bold: style.font_style.contains(FontStyle::BOLD),
                italic: style.font_style.contains(FontStyle::ITALIC),
            });
            offset += text.len();
        }
    }
    tokens
}

pub(super) fn highlight_tokens(language: &str, code: &str, dark: bool) -> Vec<Token> {
    highlight(language, code, dark)
}

/// Render a fenced code block into static HTML `<span style="...">` markup for HTML/PDF export.
pub fn highlight_html(language: &str, code: &str, dark: bool) -> Option<String> {
    if language.trim().is_empty() || code.len() > MAX_BODY {
        return None;
    }
    let tokens = highlight(language, code, dark);
    if tokens.is_empty() {
        return None;
    }
    let mut out = String::with_capacity(code.len() * 2);
    let mut cursor = 0usize;
    let push_escaped = |buf: &mut String, s: &str| {
        for ch in s.chars() {
            match ch {
                '&' => buf.push_str("&amp;"),
                '<' => buf.push_str("&lt;"),
                '>' => buf.push_str("&gt;"),
                '"' => buf.push_str("&quot;"),
                '\'' => buf.push_str("&#39;"),
                _ => buf.push(ch),
            }
        }
    };
    for tok in tokens {
        if tok.range.start > cursor && tok.range.start <= code.len() {
            push_escaped(&mut out, &code[cursor..tok.range.start]);
        }
        if tok.range.start <= tok.range.end && tok.range.end <= code.len() {
            let slice = &code[tok.range.clone()];
            if !slice.is_empty() {
                use std::fmt::Write as _;
                let _ = write!(out, "<span style=\"color:#{:06x}", tok.rgb & 0xffffff);
                if tok.bold {
                    out.push_str(";font-weight:600");
                }
                if tok.italic {
                    out.push_str(";font-style:italic");
                }
                out.push_str("\">");
                push_escaped(&mut out, slice);
                out.push_str("</span>");
            }
            cursor = tok.range.end;
        }
    }
    if cursor < code.len() {
        push_escaped(&mut out, &code[cursor..]);
    }
    Some(out)
}

fn hash(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
    }
    hash
}

const MAX_HIGHLIGHT_ENTRIES: usize = 256;

struct Entry {
    lang: u64,
    content: u64,
    dark: bool,
    tokens: std::sync::Arc<[Token]>,
}

/// Per-block token cache keyed by language, content hash and appearance.
#[derive(Default)]
pub struct Highlights {
    entries: RefCell<HashMap<usize, Entry>>,
}

impl Highlights {
    /// Tokens for a code block, in offsets relative to the body start.
    /// Returns `None` for unknown languages and oversized blocks.
    pub fn tokens(
        &self,
        index: usize,
        language: &str,
        body: &str,
        dark: bool,
    ) -> Option<std::sync::Arc<[Token]>> {
        let lang = hash(language);
        let content = hash(body);
        if let Some(tokens) = self
            .entries
            .borrow()
            .get(&index)
            .filter(|e| e.lang == lang && e.content == content && e.dark == dark)
            .map(|e| std::sync::Arc::clone(&e.tokens))
        {
            return Some(tokens);
        }
        let tokens: std::sync::Arc<[Token]> = highlight(language, body, dark).into();
        let mut map = self.entries.borrow_mut();
        if !map.contains_key(&index) && map.len() >= MAX_HIGHLIGHT_ENTRIES {
            map.clear();
        }
        map.insert(
            index,
            Entry {
                lang,
                content,
                dark,
                tokens: std::sync::Arc::clone(&tokens),
            },
        );
        Some(tokens)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cache_invalidates_when_language_changes() {
        let cache = Highlights::default();
        let body = "fn main() { let x = 1; }";
        let plain = cache.tokens(0, "txt", body, false).unwrap();
        let rust = cache.tokens(0, "rust", body, false).unwrap();
        assert_ne!(
            plain.len(),
            rust.len(),
            "changing language with identical body must re-highlight instead of returning stale tokens"
        );
    }
}
