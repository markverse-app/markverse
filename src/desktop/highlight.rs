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

fn hash(text: &str) -> u64 {
    let mut hash = 0xcbf29ce484222325u64;
    for byte in text.as_bytes() {
        hash = (hash ^ u64::from(*byte)).wrapping_mul(0x100000001b3);
    }
    hash
}

struct Entry {
    lang: u64,
    content: u64,
    dark: bool,
    tokens: Vec<Token>,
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
    ) -> Option<Vec<Token>> {
        let lang = hash(language);
        let content = hash(body);
        if let Some(tokens) = self
            .entries
            .borrow()
            .get(&index)
            .filter(|e| e.lang == lang && e.content == content && e.dark == dark)
            .map(|e| e.tokens.clone())
        {
            return Some(tokens);
        }
        let tokens = highlight(language, body, dark);
        self.entries.borrow_mut().insert(
            index,
            Entry {
                lang,
                content,
                dark,
                tokens: tokens.clone(),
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
