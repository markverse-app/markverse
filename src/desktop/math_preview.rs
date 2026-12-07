//! Pure-Rust 2D LaTeX math parser and native GPUI typesetter.
//!
//! Renders both display math (`$$ ... $$` / standalone `$ ... $` paragraphs)
//! and inline math (`$ ... $`) using GPUI flexbox primitives:
//! - True 2D stacked fractions (`\frac`, `\dfrac`, `\tfrac`) with a horizontal vinculum bar
//! - Enlarged big operators (`\sum`, `\prod`, `\int`, `\bigcup`, `\lim`, …) with
//!   stacked above/below limits in display style (including `\substack{a \\ b}`)
//! - True 2D superscripts & subscripts for arbitrary sub-expressions (`f^{(n+1)}`, `x_j`, `\xi_k`)
//! - Radicals with overbar (`\sqrt[n]{...}`), accents (`\hat`, `\bar`, `\vec`, `\tilde`, `\overline`),
//!   matrices / cases / aligned environments, and math serif italic/upright typography
//! - Horizontal scrolling for wide display equations while keeping the exact raw LaTeX
//!   untouched in the ProseMirror document.

use super::{theme::Palette, writer::Writer};
use gpui_kit::{component::ActiveTheme, prelude::*, *};

// ─────────────────────────────────────────────────────────────────────────────
// AST
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub(super) enum MathNode {
    Row(Vec<MathNode>),
    Ident(String),
    Number(String),
    Op {
        sym: String,
        unary: bool,
    },
    Punct(String),
    Func(String),
    Greek {
        sym: &'static str,
        italic: bool,
    },
    Frac {
        num: Box<MathNode>,
        den: Box<MathNode>,
    },
    Sqrt {
        index: Option<Box<MathNode>>,
        body: Box<MathNode>,
    },
    BigOp {
        sym: &'static str,
        is_word: bool,
        limits_in_display: bool,
        sub: Option<Box<MathNode>>,
        sup: Option<Box<MathNode>>,
    },
    Script {
        base: Box<MathNode>,
        sup: Option<Box<MathNode>>,
        sub: Option<Box<MathNode>>,
    },
    Substack(Vec<MathNode>),
    Delimited {
        left: String,
        right: String,
        body: Box<MathNode>,
    },
    Accent {
        kind: AccentKind,
        body: Box<MathNode>,
    },
    Matrix {
        kind: MatrixKind,
        rows: Vec<Vec<MathNode>>,
    },
    Styled {
        style: MathFontStyle,
        body: Box<MathNode>,
    },
    Space(f32),
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum AccentKind {
    Hat,
    Bar,
    Overline,
    Underline,
    Vec,
    Tilde,
    Dot,
    Ddot,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MatrixKind {
    Plain,
    Paren,
    Bracket,
    Brace,
    Pipe,
    DoublePipe,
    Cases,
    Aligned,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum MathFontStyle {
    Roman,
    Bold,
    Italic,
    Blackboard,
    Calligraphic,
    Mono,
}

// ─────────────────────────────────────────────────────────────────────────────
// Parser
// ─────────────────────────────────────────────────────────────────────────────

/// Strip outer `$$` or `$` math fences from raw LaTeX text.
pub(super) fn strip_math_fences(raw: &str) -> &str {
    let trimmed = raw.trim();
    if let Some(rest) = trimmed.strip_prefix("$$") {
        rest.strip_suffix("$$").unwrap_or(rest).trim()
    } else if let Some(rest) = trimmed.strip_prefix('$') {
        rest.strip_suffix('$').unwrap_or(rest).trim()
    } else {
        trimmed
    }
}

/// Parse a LaTeX math block into one or more display lines (splitting top-level `\\`).
pub(super) fn parse_latex_lines(raw: &str) -> Vec<MathNode> {
    let inner = strip_math_fences(raw);
    if inner.is_empty() {
        return Vec::new();
    }
    let chars: Vec<char> = inner.chars().collect();
    let mut p = Parser {
        chars: &chars,
        pos: 0,
    };
    let mut lines = Vec::new();
    loop {
        let row = p.parse_until_line_break();
        if !is_empty_node(&row) {
            lines.push(row);
        }
        if p.pos >= p.chars.len() {
            break;
        }
        // Consume `\\` and optional `[spacing]`
        if p.peek() == Some('\\') && p.peek_at(1) == Some('\\') {
            p.pos += 2;
            p.skip_ws();
            if p.peek() == Some('[') {
                let _ = p.read_bracket_group();
            }
        } else {
            break;
        }
    }
    lines
}

/// Parse a single inline LaTeX expression (strips `$...$` if present).
pub(super) fn parse_latex_inline(raw: &str) -> MathNode {
    let inner = strip_math_fences(raw);
    let chars: Vec<char> = inner.chars().collect();
    let mut p = Parser {
        chars: &chars,
        pos: 0,
    };
    p.parse_sequence(StopAt::End)
}

fn is_empty_node(node: &MathNode) -> bool {
    match node {
        MathNode::Row(items) => items.is_empty(),
        _ => false,
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum StopAt {
    End,
    CloseBrace,
    RightDelim,
    LineBreak,
    CellOrLine,
}

struct Parser<'a> {
    chars: &'a [char],
    pos: usize,
}

impl<'a> Parser<'a> {
    fn peek(&self) -> Option<char> {
        self.chars.get(self.pos).copied()
    }

    fn peek_at(&self, offset: usize) -> Option<char> {
        self.chars.get(self.pos + offset).copied()
    }

    fn skip_ws(&mut self) {
        while let Some(c) = self.peek() {
            if c.is_whitespace() {
                self.pos += 1;
            } else {
                break;
            }
        }
    }

    fn starts_with_cmd(&self, cmd: &str) -> bool {
        if self.peek() != Some('\\') {
            return false;
        }
        let mut idx = self.pos + 1;
        for expected in cmd.chars() {
            if self.chars.get(idx).copied() != Some(expected) {
                return false;
            }
            idx += 1;
        }
        !self.chars.get(idx).is_some_and(|c| c.is_ascii_alphabetic())
    }

    fn parse_until_line_break(&mut self) -> MathNode {
        self.parse_sequence(StopAt::LineBreak)
    }

    fn parse_sequence(&mut self, stop: StopAt) -> MathNode {
        let mut items: Vec<MathNode> = Vec::new();
        while self.pos < self.chars.len() {
            self.skip_ws();
            let Some(ch) = self.peek() else {
                break;
            };
            match stop {
                StopAt::CloseBrace if ch == '}' => break,
                StopAt::LineBreak if ch == '\\' && self.peek_at(1) == Some('\\') => break,
                StopAt::RightDelim if self.starts_with_cmd("right") => break,
                StopAt::CellOrLine
                    if ch == '&'
                        || (ch == '\\' && self.peek_at(1) == Some('\\'))
                        || self.starts_with_cmd("end") =>
                {
                    break;
                }
                _ => {}
            }
            if ch == '}' {
                // Stray closing brace outside group; skip to avoid infinite loop.
                self.pos += 1;
                continue;
            }

            let prev_is_prefix = items.last().is_none_or(|prev| {
                matches!(
                    prev,
                    MathNode::Op { .. } | MathNode::Space(_) | MathNode::BigOp { .. }
                ) || matches!(
                    prev,
                    MathNode::Punct(s)
                        if matches!(s.as_str(), "(" | "[" | "{" | "," | ";" | ":" | "|")
                )
            });

            let atom = self.parse_atom(prev_is_prefix);
            let atom = self.attach_scripts(atom);
            items.push(atom);
        }
        if items.len() == 1 {
            items.pop().unwrap()
        } else {
            MathNode::Row(items)
        }
    }

    fn attach_scripts(&mut self, mut base: MathNode) -> MathNode {
        let mut sup: Option<MathNode> = None;
        let mut sub: Option<MathNode> = None;
        let mut prime_count = 0usize;

        loop {
            self.skip_ws();
            match self.peek() {
                Some('\'') => {
                    self.pos += 1;
                    prime_count += 1;
                }
                Some('^') => {
                    self.pos += 1;
                    let arg = self.parse_script_arg();
                    sup = Some(match sup {
                        Some(existing) => MathNode::Row(vec![existing, arg]),
                        None => arg,
                    });
                }
                Some('_') => {
                    self.pos += 1;
                    let arg = self.parse_script_arg();
                    sub = Some(match sub {
                        Some(existing) => MathNode::Row(vec![existing, arg]),
                        None => arg,
                    });
                }
                _ => break,
            }
        }

        if prime_count > 0 {
            let primes = match prime_count {
                1 => "′".to_owned(),
                2 => "″".to_owned(),
                3 => "‴".to_owned(),
                n => "′".repeat(n),
            };
            let p_node = MathNode::Punct(primes);
            sup = Some(match sup {
                Some(existing) => MathNode::Row(vec![p_node, existing]),
                None => p_node,
            });
        }

        if sup.is_none() && sub.is_none() {
            return base;
        }

        if let MathNode::BigOp {
            sub: ref mut b_sub,
            sup: ref mut b_sup,
            ..
        } = base
        {
            if let Some(s) = sub {
                *b_sub = Some(Box::new(s));
            }
            if let Some(s) = sup {
                *b_sup = Some(Box::new(s));
            }
            return base;
        }

        MathNode::Script {
            base: Box::new(base),
            sup: sup.map(Box::new),
            sub: sub.map(Box::new),
        }
    }

    fn parse_script_arg(&mut self) -> MathNode {
        self.skip_ws();
        match self.peek() {
            Some('{') => self.parse_brace_group(),
            Some('\\') => self.parse_command(false),
            Some(c) => {
                self.pos += 1;
                classify_single_char(c, false)
            }
            None => MathNode::Row(Vec::new()),
        }
    }

    fn parse_brace_group(&mut self) -> MathNode {
        self.skip_ws();
        if self.peek() == Some('{') {
            self.pos += 1;
            let inner = self.parse_sequence(StopAt::CloseBrace);
            if self.peek() == Some('}') {
                self.pos += 1;
            }
            inner
        } else {
            self.parse_script_arg()
        }
    }

    fn read_raw_brace_text(&mut self) -> String {
        self.skip_ws();
        if self.peek() != Some('{') {
            return self
                .peek()
                .map(|c| {
                    self.pos += 1;
                    c.to_string()
                })
                .unwrap_or_default();
        }
        self.pos += 1;
        let mut depth = 1usize;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == '{' {
                depth += 1;
                out.push(c);
            } else if c == '}' {
                depth -= 1;
                if depth == 0 {
                    break;
                }
                out.push(c);
            } else {
                out.push(c);
            }
        }
        out
    }

    fn read_bracket_group(&mut self) -> Option<String> {
        self.skip_ws();
        if self.peek() != Some('[') {
            return None;
        }
        self.pos += 1;
        let mut out = String::new();
        while let Some(c) = self.peek() {
            self.pos += 1;
            if c == ']' {
                break;
            }
            out.push(c);
        }
        Some(out)
    }

    fn parse_atom(&mut self, prev_is_prefix: bool) -> MathNode {
        let ch = self.peek().unwrap();
        match ch {
            '\\' => self.parse_command(prev_is_prefix),
            '{' => self.parse_brace_group(),
            '0'..='9' => {
                let start = self.pos;
                while self.peek().is_some_and(|c| c.is_ascii_digit() || c == '.') {
                    self.pos += 1;
                }
                MathNode::Number(self.chars[start..self.pos].iter().collect())
            }
            '+' => {
                self.pos += 1;
                MathNode::Op {
                    sym: "+".into(),
                    unary: prev_is_prefix,
                }
            }
            '-' => {
                self.pos += 1;
                MathNode::Op {
                    sym: "−".into(),
                    unary: prev_is_prefix,
                }
            }
            '=' | '<' | '>' => {
                self.pos += 1;
                MathNode::Op {
                    sym: ch.to_string(),
                    unary: false,
                }
            }
            '*' => {
                self.pos += 1;
                MathNode::Op {
                    sym: "∗".into(),
                    unary: false,
                }
            }
            '(' | ')' | '[' | ']' | ',' | ';' | '!' | '|' | ':' | '/' => {
                self.pos += 1;
                MathNode::Punct(ch.to_string())
            }
            _ => {
                self.pos += 1;
                classify_single_char(ch, prev_is_prefix)
            }
        }
    }

    fn parse_command(&mut self, prev_is_prefix: bool) -> MathNode {
        self.pos += 1; // skip `\`
        let Some(next) = self.peek() else {
            return MathNode::Row(Vec::new());
        };
        if !next.is_ascii_alphabetic() {
            self.pos += 1;
            return match next {
                ',' => MathNode::Space(0.16),
                ':' => MathNode::Space(0.22),
                ';' => MathNode::Space(0.28),
                ' ' => MathNode::Space(0.26),
                '!' => MathNode::Space(0.0),
                '{' | '}' => MathNode::Punct(next.to_string()),
                '|' => MathNode::Punct("‖".into()),
                _ => MathNode::Punct(next.to_string()),
            };
        }

        let start = self.pos;
        while self.peek().is_some_and(|c| c.is_ascii_alphabetic()) {
            self.pos += 1;
        }
        let cmd: String = self.chars[start..self.pos].iter().collect();

        match cmd.as_str() {
            // Fractions
            "frac" | "dfrac" | "tfrac" | "cfrac" => {
                let num = self.parse_brace_group();
                let den = self.parse_brace_group();
                MathNode::Frac {
                    num: Box::new(num),
                    den: Box::new(den),
                }
            }
            "binom" | "dbinom" | "tbinom" => {
                let top = self.parse_brace_group();
                let bot = self.parse_brace_group();
                MathNode::Delimited {
                    left: "(".into(),
                    right: ")".into(),
                    body: Box::new(MathNode::Substack(vec![top, bot])),
                }
            }
            // Radicals
            "sqrt" => {
                let index = self.read_bracket_group().map(|s| {
                    let cs: Vec<char> = s.chars().collect();
                    let mut sub_p = Parser { chars: &cs, pos: 0 };
                    Box::new(sub_p.parse_sequence(StopAt::End))
                });
                let body = self.parse_brace_group();
                MathNode::Sqrt {
                    index,
                    body: Box::new(body),
                }
            }
            // Substack (handles both `\\` and single `\ ` separator typos)
            "substack" => {
                let raw = self.read_raw_brace_text();
                let lines = split_substack_lines(&raw)
                    .into_iter()
                    .map(|line| {
                        let cs: Vec<char> = line.chars().collect();
                        let mut sub_p = Parser { chars: &cs, pos: 0 };
                        sub_p.parse_sequence(StopAt::End)
                    })
                    .filter(|n| !is_empty_node(n))
                    .collect();
                MathNode::Substack(lines)
            }
            // Delimiters
            "left" => {
                let left = self.read_delimiter();
                let body = self.parse_sequence(StopAt::RightDelim);
                let right = if self.starts_with_cmd("right") {
                    self.pos += 6; // `\right`
                    self.read_delimiter()
                } else {
                    String::new()
                };
                MathNode::Delimited {
                    left,
                    right,
                    body: Box::new(body),
                }
            }
            "right" => {
                let d = self.read_delimiter();
                MathNode::Punct(d)
            }
            "big" | "Big" | "bigg" | "Bigg" | "bigl" | "bigr" | "Bigl" | "Bigr" | "biggl"
            | "biggr" | "Biggl" | "Biggr" => {
                let d = self.read_delimiter();
                MathNode::Punct(d)
            }
            // Environments
            "begin" => self.parse_environment(),
            // Accents
            "hat" | "widehat" => MathNode::Accent {
                kind: AccentKind::Hat,
                body: Box::new(self.parse_brace_group()),
            },
            "bar" => MathNode::Accent {
                kind: AccentKind::Bar,
                body: Box::new(self.parse_brace_group()),
            },
            "overline" => MathNode::Accent {
                kind: AccentKind::Overline,
                body: Box::new(self.parse_brace_group()),
            },
            "underline" => MathNode::Accent {
                kind: AccentKind::Underline,
                body: Box::new(self.parse_brace_group()),
            },
            "vec" | "overrightarrow" => MathNode::Accent {
                kind: AccentKind::Vec,
                body: Box::new(self.parse_brace_group()),
            },
            "tilde" | "widetilde" => MathNode::Accent {
                kind: AccentKind::Tilde,
                body: Box::new(self.parse_brace_group()),
            },
            "dot" => MathNode::Accent {
                kind: AccentKind::Dot,
                body: Box::new(self.parse_brace_group()),
            },
            "ddot" => MathNode::Accent {
                kind: AccentKind::Ddot,
                body: Box::new(self.parse_brace_group()),
            },
            // Font styles / text
            "text" | "textrm" | "mbox" => {
                let raw = self.read_raw_brace_text();
                MathNode::Func(raw)
            }
            "mathrm" | "operatorname" => MathNode::Styled {
                style: MathFontStyle::Roman,
                body: Box::new(self.parse_brace_group()),
            },
            "mathbf" | "textbf" | "boldsymbol" | "bm" => MathNode::Styled {
                style: MathFontStyle::Bold,
                body: Box::new(self.parse_brace_group()),
            },
            "mathit" | "textit" => MathNode::Styled {
                style: MathFontStyle::Italic,
                body: Box::new(self.parse_brace_group()),
            },
            "mathbb" => {
                let raw = self.read_raw_brace_text();
                let mapped: String = raw.chars().map(blackboard_bold).collect();
                MathNode::Styled {
                    style: MathFontStyle::Blackboard,
                    body: Box::new(MathNode::Func(mapped)),
                }
            }
            "mathcal" | "mathscr" => MathNode::Styled {
                style: MathFontStyle::Calligraphic,
                body: Box::new(self.parse_brace_group()),
            },
            "texttt" | "mathtt" => {
                let raw = self.read_raw_brace_text();
                MathNode::Styled {
                    style: MathFontStyle::Mono,
                    body: Box::new(MathNode::Func(raw)),
                }
            }
            // Spacing
            "quad" => MathNode::Space(1.0),
            "qquad" => MathNode::Space(1.8),
            "enspace" => MathNode::Space(0.5),
            "thinspace" => MathNode::Space(0.16),
            "medspace" => MathNode::Space(0.22),
            "thickspace" => MathNode::Space(0.28),
            // No-op layout directives
            "displaystyle" | "textstyle" | "scriptstyle" | "limits" | "nolimits" => {
                MathNode::Row(Vec::new())
            }
            // Big operators
            "sum" => MathNode::BigOp {
                sym: "∑",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "prod" => MathNode::BigOp {
                sym: "∏",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "coprod" => MathNode::BigOp {
                sym: "∐",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "bigcup" => MathNode::BigOp {
                sym: "⋃",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "bigcap" => MathNode::BigOp {
                sym: "⋂",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "bigoplus" => MathNode::BigOp {
                sym: "⨁",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "bigotimes" => MathNode::BigOp {
                sym: "⨂",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "bigvee" => MathNode::BigOp {
                sym: "⋁",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "bigwedge" => MathNode::BigOp {
                sym: "⋀",
                is_word: false,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "int" => MathNode::BigOp {
                sym: "∫",
                is_word: false,
                limits_in_display: false,
                sub: None,
                sup: None,
            },
            "iint" => MathNode::BigOp {
                sym: "∬",
                is_word: false,
                limits_in_display: false,
                sub: None,
                sup: None,
            },
            "iiint" => MathNode::BigOp {
                sym: "∭",
                is_word: false,
                limits_in_display: false,
                sub: None,
                sup: None,
            },
            "oint" => MathNode::BigOp {
                sym: "∮",
                is_word: false,
                limits_in_display: false,
                sub: None,
                sup: None,
            },
            "lim" => MathNode::BigOp {
                sym: "lim",
                is_word: true,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "limsup" => MathNode::BigOp {
                sym: "lim sup",
                is_word: true,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "liminf" => MathNode::BigOp {
                sym: "lim inf",
                is_word: true,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "sup" => MathNode::BigOp {
                sym: "sup",
                is_word: true,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "inf" => MathNode::BigOp {
                sym: "inf",
                is_word: true,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "argmax" => MathNode::BigOp {
                sym: "arg max",
                is_word: true,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            "argmin" => MathNode::BigOp {
                sym: "arg min",
                is_word: true,
                limits_in_display: true,
                sub: None,
                sup: None,
            },
            // Standard upright function names
            "min" | "max" | "sin" | "cos" | "tan" | "cot" | "sec" | "csc" | "arcsin" | "arccos"
            | "arctan" | "sinh" | "cosh" | "tanh" | "coth" | "log" | "ln" | "lg" | "exp"
            | "det" | "dim" | "ker" | "gcd" | "arg" | "deg" | "Pr" | "hom" | "mod" | "bmod"
            | "pmod" => MathNode::Func(cmd),
            // Special math identifiers
            "ell" => MathNode::Ident("ℓ".into()),
            "imath" => MathNode::Ident("ı".into()),
            "jmath" => MathNode::Ident("ȷ".into()),
            "hbar" => MathNode::Ident("ℏ".into()),
            "Re" => MathNode::Func("Re".into()),
            "Im" => MathNode::Func("Im".into()),
            // Ellipses
            "dots" | "ldots" => MathNode::Punct("…".into()),
            "cdots" => MathNode::Punct("⋯".into()),
            "vdots" => MathNode::Punct("⋮".into()),
            "ddots" => MathNode::Punct("⋱".into()),
            // Angles / delimiters
            "langle" => MathNode::Punct("⟨".into()),
            "rangle" => MathNode::Punct("⟩".into()),
            "lfloor" => MathNode::Punct("⌊".into()),
            "rfloor" => MathNode::Punct("⌋".into()),
            "lceil" => MathNode::Punct("⌈".into()),
            "rceil" => MathNode::Punct("⌉".into()),
            "vert" => MathNode::Punct("|".into()),
            "Vert" => MathNode::Punct("‖".into()),
            _ => {
                if let Some((sym, italic)) = lookup_greek(&cmd) {
                    MathNode::Greek { sym, italic }
                } else if let Some(sym) = lookup_operator(&cmd) {
                    MathNode::Op {
                        sym: sym.into(),
                        unary: prev_is_prefix
                            && matches!(cmd.as_str(), "pm" | "mp" | "neg" | "lnot"),
                    }
                } else if let Some(sym) = lookup_symbol(&cmd) {
                    MathNode::Ident(sym.into())
                } else {
                    MathNode::Func(format!("\\{cmd}"))
                }
            }
        }
    }

    fn read_delimiter(&mut self) -> String {
        self.skip_ws();
        match self.peek() {
            Some('.') => {
                self.pos += 1;
                String::new()
            }
            Some('\\') => {
                self.pos += 1;
                if let Some(c) = self.peek() {
                    if !c.is_ascii_alphabetic() {
                        self.pos += 1;
                        return match c {
                            '|' => "‖".into(),
                            other => other.to_string(),
                        };
                    }
                    let start = self.pos;
                    while self.peek().is_some_and(|ch| ch.is_ascii_alphabetic()) {
                        self.pos += 1;
                    }
                    let cmd: String = self.chars[start..self.pos].iter().collect();
                    match cmd.as_str() {
                        "langle" => "⟨".into(),
                        "rangle" => "⟩".into(),
                        "lfloor" => "⌊".into(),
                        "rfloor" => "⌋".into(),
                        "lceil" => "⌈".into(),
                        "rceil" => "⌉".into(),
                        "vert" => "|".into(),
                        "Vert" => "‖".into(),
                        "lbrace" => "{".into(),
                        "rbrace" => "}".into(),
                        _ => cmd,
                    }
                } else {
                    String::new()
                }
            }
            Some(c) => {
                self.pos += 1;
                c.to_string()
            }
            None => String::new(),
        }
    }

    fn parse_environment(&mut self) -> MathNode {
        let env = self.read_raw_brace_text();
        // Skip optional `{ccc}` column spec for `array`
        if env == "array" {
            let _ = self.read_raw_brace_text();
        }
        let kind = match env.as_str() {
            "pmatrix" => MatrixKind::Paren,
            "bmatrix" => MatrixKind::Bracket,
            "Bmatrix" => MatrixKind::Brace,
            "vmatrix" => MatrixKind::Pipe,
            "Vmatrix" => MatrixKind::DoublePipe,
            "cases" | "dcases" => MatrixKind::Cases,
            "aligned" | "align" | "align*" | "gather" | "gather*" | "split" => MatrixKind::Aligned,
            _ => MatrixKind::Plain,
        };
        let mut rows: Vec<Vec<MathNode>> = Vec::new();
        let mut current_row: Vec<MathNode> = Vec::new();
        while self.pos < self.chars.len() {
            self.skip_ws();
            if self.starts_with_cmd("end") {
                self.pos += 4; // `\end`
                let _ = self.read_raw_brace_text();
                break;
            }
            let cell = self.parse_sequence(StopAt::CellOrLine);
            current_row.push(cell);
            self.skip_ws();
            if self.peek() == Some('&') {
                self.pos += 1;
            } else if self.peek() == Some('\\') && self.peek_at(1) == Some('\\') {
                self.pos += 2;
                self.skip_ws();
                if self.peek() == Some('[') {
                    let _ = self.read_bracket_group();
                }
                rows.push(std::mem::take(&mut current_row));
            } else if self.starts_with_cmd("end") {
                self.pos += 4;
                let _ = self.read_raw_brace_text();
                break;
            } else {
                break;
            }
        }
        if !current_row.is_empty() && !(current_row.len() == 1 && is_empty_node(&current_row[0])) {
            rows.push(current_row);
        }
        MathNode::Matrix { kind, rows }
    }
}

fn split_substack_lines(raw: &str) -> Vec<String> {
    // Standard LaTeX uses `\\`, but AI-generated equations sometimes emit `\ ` inside `\substack`.
    if raw.contains("\\\\") {
        raw.split("\\\\").map(|s| s.trim().to_owned()).collect()
    } else if raw.contains("\\ ") {
        raw.split("\\ ").map(|s| s.trim().to_owned()).collect()
    } else {
        vec![raw.trim().to_owned()]
    }
}

fn classify_single_char(ch: char, prev_is_prefix: bool) -> MathNode {
    if ch.is_ascii_alphabetic() {
        MathNode::Ident(ch.to_string())
    } else if ch.is_ascii_digit() {
        MathNode::Number(ch.to_string())
    } else if matches!(ch, '+' | '-' | '=' | '<' | '>') {
        MathNode::Op {
            sym: if ch == '-' {
                "−".into()
            } else {
                ch.to_string()
            },
            unary: prev_is_prefix && matches!(ch, '+' | '-'),
        }
    } else {
        MathNode::Punct(ch.to_string())
    }
}

fn lookup_greek(cmd: &str) -> Option<(&'static str, bool)> {
    Some(match cmd {
        "alpha" => ("α", true),
        "beta" => ("β", true),
        "gamma" => ("γ", true),
        "delta" => ("δ", true),
        "epsilon" => ("ϵ", true),
        "varepsilon" => ("ε", true),
        "zeta" => ("ζ", true),
        "eta" => ("η", true),
        "theta" => ("θ", true),
        "vartheta" => ("ϑ", true),
        "iota" => ("ι", true),
        "kappa" => ("κ", true),
        "lambda" => ("λ", true),
        "mu" => ("μ", true),
        "nu" => ("ν", true),
        "xi" => ("ξ", true),
        "pi" => ("π", true),
        "varpi" => ("ϖ", true),
        "rho" => ("ρ", true),
        "varrho" => ("ϱ", true),
        "sigma" => ("σ", true),
        "varsigma" => ("ς", true),
        "tau" => ("τ", true),
        "upsilon" => ("υ", true),
        "phi" => ("ϕ", true),
        "varphi" => ("φ", true),
        "chi" => ("χ", true),
        "psi" => ("ψ", true),
        "omega" => ("ω", true),
        "Gamma" => ("Γ", false),
        "Delta" => ("Δ", false),
        "Theta" => ("Θ", false),
        "Lambda" => ("Λ", false),
        "Xi" => ("Ξ", false),
        "Pi" => ("Π", false),
        "Sigma" => ("Σ", false),
        "Upsilon" => ("Υ", false),
        "Phi" => ("Φ", false),
        "Psi" => ("Ψ", false),
        "Omega" => ("Ω", false),
        _ => return None,
    })
}

fn lookup_operator(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "pm" => "±",
        "mp" => "∓",
        "times" => "×",
        "div" => "÷",
        "cdot" => "·",
        "ast" => "∗",
        "star" => "⋆",
        "circ" => "∘",
        "bullet" => "•",
        "oplus" => "⊕",
        "otimes" => "⊗",
        "odot" => "⊙",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "simeq" => "≃",
        "cong" => "≅",
        "propto" => "∝",
        "ll" => "≪",
        "gg" => "≫",
        "in" => "∈",
        "notin" => "∉",
        "ni" => "∋",
        "subset" => "⊂",
        "supset" => "⊃",
        "subseteq" => "⊆",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "setminus" => "∖",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "neg" | "lnot" => "¬",
        "to" | "rightarrow" => "→",
        "leftarrow" | "gets" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "longrightarrow" => "⟶",
        "Longrightarrow" => "⟹",
        "perp" => "⊥",
        "parallel" => "∥",
        "mid" => "∣",
        _ => return None,
    })
}

fn lookup_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "emptyset" | "varnothing" => "∅",
        "forall" => "∀",
        "exists" => "∃",
        "nexists" => "∄",
        "aleph" => "ℵ",
        "wp" => "℘",
        "angle" => "∠",
        "triangle" => "△",
        "degree" => "°",
        "prime" => "′",
        "therefore" => "∴",
        "because" => "∵",
        _ => return None,
    })
}

fn blackboard_bold(c: char) -> char {
    match c {
        'C' => 'ℂ',
        'H' => 'ℍ',
        'N' => 'ℕ',
        'P' => 'ℙ',
        'Q' => 'ℚ',
        'R' => 'ℝ',
        'Z' => 'ℤ',
        'E' => '𝔼',
        'F' => '𝔽',
        'K' => '𝕂',
        _ => c,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// GPUI 2D Renderer
// ─────────────────────────────────────────────────────────────────────────────

#[derive(Clone)]
struct MathRenderCtx {
    font: SharedString,
    mono: SharedString,
    ink: Hsla,
    size: f32,
    display: bool,
    force_style: Option<MathFontStyle>,
}

impl MathRenderCtx {
    fn scaled(&self, factor: f32, display: bool) -> Self {
        Self {
            font: self.font.clone(),
            mono: self.mono.clone(),
            ink: self.ink,
            size: (self.size * factor).max(9.5),
            display,
            force_style: self.force_style,
        }
    }

    fn with_style(&self, style: MathFontStyle) -> Self {
        Self {
            font: self.font.clone(),
            mono: self.mono.clone(),
            ink: self.ink,
            size: self.size,
            display: self.display,
            force_style: Some(style),
        }
    }
}

fn render_node(node: &MathNode, ctx: &MathRenderCtx) -> AnyElement {
    match node {
        MathNode::Row(items) => {
            let mut row = div().flex().flex_row().items_center().flex_shrink_0();
            for item in items {
                row = row.child(render_node(item, ctx));
            }
            row.into_any_element()
        }
        MathNode::Ident(s) => {
            let mut el = div()
                .flex_shrink_0()
                .font_family(ctx.font.clone())
                .text_size(px(ctx.size))
                .line_height(px(ctx.size * 1.18))
                .text_color(ctx.ink);
            match ctx.force_style {
                Some(MathFontStyle::Roman | MathFontStyle::Blackboard) => {}
                Some(MathFontStyle::Bold) => el = el.font_weight(FontWeight::BOLD),
                Some(MathFontStyle::Mono) => el = el.font_family(ctx.mono.clone()),
                Some(MathFontStyle::Calligraphic) => {
                    el = el.italic().font_weight(FontWeight::MEDIUM);
                }
                Some(MathFontStyle::Italic) | None => el = el.italic(),
            }
            el.child(s.clone()).into_any_element()
        }
        MathNode::Number(s) => div()
            .flex_shrink_0()
            .font_family(ctx.font.clone())
            .text_size(px(ctx.size))
            .line_height(px(ctx.size * 1.18))
            .text_color(ctx.ink)
            .when(ctx.force_style == Some(MathFontStyle::Bold), |d| {
                d.font_weight(FontWeight::BOLD)
            })
            .child(s.clone())
            .into_any_element(),
        MathNode::Func(s) => {
            let mut el = div()
                .flex_shrink_0()
                .font_family(if ctx.force_style == Some(MathFontStyle::Mono) {
                    ctx.mono.clone()
                } else {
                    ctx.font.clone()
                })
                .text_size(px(ctx.size))
                .line_height(px(ctx.size * 1.18))
                .text_color(ctx.ink)
                .mx(px(if s.len() > 1 { ctx.size * 0.06 } else { 0. }));
            if ctx.force_style == Some(MathFontStyle::Bold) {
                el = el.font_weight(FontWeight::BOLD);
            }
            el.child(s.clone()).into_any_element()
        }
        MathNode::Greek { sym, italic } => {
            let use_italic = match ctx.force_style {
                Some(MathFontStyle::Roman | MathFontStyle::Bold) => false,
                Some(MathFontStyle::Italic) => true,
                _ => *italic,
            };
            div()
                .flex_shrink_0()
                .font_family(ctx.font.clone())
                .text_size(px(ctx.size))
                .line_height(px(ctx.size * 1.18))
                .text_color(ctx.ink)
                .when(use_italic, |d| d.italic())
                .when(ctx.force_style == Some(MathFontStyle::Bold), |d| {
                    d.font_weight(FontWeight::BOLD)
                })
                .child(*sym)
                .into_any_element()
        }
        MathNode::Op { sym, unary } => {
            let pad = if *unary { 0.04 } else { 0.20 };
            div()
                .flex_shrink_0()
                .font_family(ctx.font.clone())
                .text_size(px(ctx.size))
                .line_height(px(ctx.size * 1.18))
                .text_color(ctx.ink)
                .mx(px(ctx.size * pad))
                .child(sym.clone())
                .into_any_element()
        }
        MathNode::Punct(s) => {
            let mr = if matches!(s.as_str(), "," | ";" | ":") {
                ctx.size * 0.16
            } else {
                0.
            };
            div()
                .flex_shrink_0()
                .font_family(ctx.font.clone())
                .text_size(px(ctx.size))
                .line_height(px(ctx.size * 1.18))
                .text_color(ctx.ink)
                .mr(px(mr))
                .child(s.clone())
                .into_any_element()
        }
        MathNode::Space(em) => div()
            .flex_shrink_0()
            .w(px((ctx.size * *em).max(0.)))
            .into_any_element(),
        MathNode::Styled { style, body } => render_node(body, &ctx.with_style(*style)),
        MathNode::Frac { num, den } => {
            let child_scale = if ctx.display { 0.86 } else { 0.74 };
            let child_ctx = ctx.scaled(child_scale, false);
            div()
                .flex_shrink_0()
                .mx(px(ctx.size * 0.14))
                .flex()
                .flex_col()
                .items_center()
                .justify_center()
                .child(
                    div()
                        .px(px(ctx.size * 0.14))
                        .pb(px(1.5))
                        .flex()
                        .justify_center()
                        .child(render_node(num, &child_ctx)),
                )
                .child(div().w_full().h(px(1.05)).bg(ctx.ink))
                .child(
                    div()
                        .px(px(ctx.size * 0.14))
                        .pt(px(1.5))
                        .flex()
                        .justify_center()
                        .child(render_node(den, &child_ctx)),
                )
                .into_any_element()
        }
        MathNode::Sqrt { index, body } => {
            let body_el = render_node(body, ctx);
            let mut wrap = div()
                .flex_shrink_0()
                .mx(px(ctx.size * 0.08))
                .flex()
                .flex_row()
                .items_stretch();
            if let Some(idx) = index {
                let idx_ctx = ctx.scaled(0.58, false);
                wrap = wrap.child(
                    div()
                        .flex()
                        .items_start()
                        .mr(px(-ctx.size * 0.12))
                        .mt(px(-ctx.size * 0.10))
                        .child(render_node(idx, &idx_ctx)),
                );
            }
            wrap.child(
                div()
                    .flex_shrink_0()
                    .flex()
                    .items_center()
                    .font_family(ctx.font.clone())
                    .text_size(px(ctx.size * 1.15))
                    .line_height(px(ctx.size * 1.1))
                    .text_color(ctx.ink)
                    .child("√"),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(ctx.ink)
                    .pt(px(1.))
                    .px(px(2.5))
                    .flex()
                    .items_center()
                    .child(body_el),
            )
            .into_any_element()
        }
        MathNode::BigOp {
            sym,
            is_word,
            limits_in_display,
            sub,
            sup,
        } => {
            let op_size = if *is_word {
                ctx.size
            } else if ctx.display {
                ctx.size * 1.62
            } else {
                ctx.size * 1.18
            };
            let op_el = div()
                .flex_shrink_0()
                .font_family(ctx.font.clone())
                .text_size(px(op_size))
                .line_height(px(op_size * 0.98))
                .text_color(ctx.ink)
                .child(*sym);

            if ctx.display && *limits_in_display && (sub.is_some() || sup.is_some()) {
                let lim_ctx = ctx.scaled(0.64, false);
                let mut col = div()
                    .flex_shrink_0()
                    .mx(px(ctx.size * 0.16))
                    .flex()
                    .flex_col()
                    .items_center()
                    .justify_center();
                if let Some(sup_node) = sup {
                    col = col.child(
                        div()
                            .mb(px(1.))
                            .flex()
                            .justify_center()
                            .child(render_node(sup_node, &lim_ctx)),
                    );
                }
                col = col.child(op_el);
                if let Some(sub_node) = sub {
                    col = col.child(
                        div()
                            .mt(px(1.))
                            .flex()
                            .justify_center()
                            .child(render_node(sub_node, &lim_ctx)),
                    );
                }
                col.into_any_element()
            } else if sub.is_some() || sup.is_some() {
                let lim_ctx = ctx.scaled(0.64, false);
                let mut scripts = div()
                    .flex_shrink_0()
                    .ml(px(1.5))
                    .flex()
                    .flex_col()
                    .justify_between();
                if let Some(sup_node) = sup {
                    scripts =
                        scripts.child(div().mb(px(1.)).child(render_node(sup_node, &lim_ctx)));
                }
                if let Some(sub_node) = sub {
                    scripts =
                        scripts.child(div().mt(px(1.)).child(render_node(sub_node, &lim_ctx)));
                }
                div()
                    .flex_shrink_0()
                    .mx(px(ctx.size * 0.12))
                    .flex()
                    .flex_row()
                    .items_center()
                    .child(op_el)
                    .child(scripts)
                    .into_any_element()
            } else {
                div()
                    .flex_shrink_0()
                    .mx(px(ctx.size * 0.12))
                    .child(op_el)
                    .into_any_element()
            }
        }
        MathNode::Script { base, sup, sub } => {
            let sc_ctx = ctx.scaled(0.68, false);
            let mut wrap = div()
                .flex_shrink_0()
                .flex()
                .flex_row()
                .items_center()
                .child(render_node(base, ctx));

            match (sup, sub) {
                (Some(sup_n), Some(sub_n)) => {
                    wrap = wrap.child(
                        div()
                            .flex_shrink_0()
                            .ml(px(0.5))
                            .flex()
                            .flex_col()
                            .items_start()
                            .justify_between()
                            .child(
                                div()
                                    .mt(px(-ctx.size * 0.22))
                                    .child(render_node(sup_n, &sc_ctx)),
                            )
                            .child(
                                div()
                                    .mb(px(-ctx.size * 0.22))
                                    .child(render_node(sub_n, &sc_ctx)),
                            ),
                    );
                }
                (Some(sup_n), None) => {
                    wrap = wrap.child(
                        div()
                            .flex_shrink_0()
                            .ml(px(0.5))
                            .mt(px(-ctx.size * 0.42))
                            .child(render_node(sup_n, &sc_ctx)),
                    );
                }
                (None, Some(sub_n)) => {
                    wrap = wrap.child(
                        div()
                            .flex_shrink_0()
                            .ml(px(0.5))
                            .mt(px(ctx.size * 0.34))
                            .child(render_node(sub_n, &sc_ctx)),
                    );
                }
                (None, None) => {}
            }
            wrap.into_any_element()
        }
        MathNode::Substack(lines) => {
            let mut col = div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_center()
                .gap(px(0.5));
            for line in lines {
                col = col.child(render_node(line, ctx));
            }
            col.into_any_element()
        }
        MathNode::Delimited { left, right, body } => {
            let delim_size = if ctx.display && contains_tall_node(body) {
                ctx.size * 1.45
            } else {
                ctx.size
            };
            let mut row = div().flex_shrink_0().flex().flex_row().items_center();
            if !left.is_empty() {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .font_family(ctx.font.clone())
                        .text_size(px(delim_size))
                        .line_height(px(delim_size * 1.05))
                        .text_color(ctx.ink)
                        .mr(px(1.))
                        .child(left.clone()),
                );
            }
            row = row.child(render_node(body, ctx));
            if !right.is_empty() {
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .font_family(ctx.font.clone())
                        .text_size(px(delim_size))
                        .line_height(px(delim_size * 1.05))
                        .text_color(ctx.ink)
                        .ml(px(1.))
                        .child(right.clone()),
                );
            }
            row.into_any_element()
        }
        MathNode::Accent { kind, body } => match kind {
            AccentKind::Overline => div()
                .flex_shrink_0()
                .border_t_1()
                .border_color(ctx.ink)
                .pt(px(1.))
                .child(render_node(body, ctx))
                .into_any_element(),
            AccentKind::Underline => div()
                .flex_shrink_0()
                .border_b_1()
                .border_color(ctx.ink)
                .pb(px(1.))
                .child(render_node(body, ctx))
                .into_any_element(),
            _ => {
                let mark = match kind {
                    AccentKind::Hat => "ˆ",
                    AccentKind::Bar => "¯",
                    AccentKind::Vec => "→",
                    AccentKind::Tilde => "˜",
                    AccentKind::Dot => "˙",
                    AccentKind::Ddot => "¨",
                    AccentKind::Overline | AccentKind::Underline => "",
                };
                div()
                    .flex_shrink_0()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(
                        div()
                            .font_family(ctx.font.clone())
                            .text_size(px((ctx.size * 0.65).max(9.)))
                            .line_height(px((ctx.size * 0.45).max(7.)))
                            .text_color(ctx.ink)
                            .child(mark),
                    )
                    .child(render_node(body, ctx))
                    .into_any_element()
            }
        },
        MathNode::Matrix { kind, rows } => {
            let cell_ctx = ctx.scaled(if ctx.display { 0.92 } else { 0.80 }, false);
            let (left_d, right_d) = match kind {
                MatrixKind::Paren => ("(", ")"),
                MatrixKind::Bracket => ("[", "]"),
                MatrixKind::Brace => ("{", "}"),
                MatrixKind::Pipe => ("|", "|"),
                MatrixKind::DoublePipe => ("‖", "‖"),
                MatrixKind::Cases => ("{", ""),
                MatrixKind::Plain | MatrixKind::Aligned => ("", ""),
            };
            let mut grid = div()
                .flex_shrink_0()
                .flex()
                .flex_col()
                .items_start()
                .gap(px(4.));
            for r in rows {
                let mut row_el = div().flex().flex_row().items_center().gap(px(
                    if *kind == MatrixKind::Aligned {
                        6.
                    } else {
                        14.
                    },
                ));
                for cell in r {
                    row_el = row_el.child(render_node(cell, &cell_ctx));
                }
                grid = grid.child(row_el);
            }
            let delim_size =
                ctx.size * (1.2 + (rows.len().saturating_sub(1) as f32) * 0.55).min(3.2);
            let mut wrap = div()
                .flex_shrink_0()
                .mx(px(ctx.size * 0.10))
                .flex()
                .flex_row()
                .items_center();
            if !left_d.is_empty() {
                wrap = wrap.child(
                    div()
                        .flex_shrink_0()
                        .font_family(ctx.font.clone())
                        .text_size(px(delim_size))
                        .line_height(px(delim_size * 0.95))
                        .text_color(ctx.ink)
                        .mr(px(3.))
                        .child(left_d),
                );
            }
            wrap = wrap.child(grid);
            if !right_d.is_empty() {
                wrap = wrap.child(
                    div()
                        .flex_shrink_0()
                        .font_family(ctx.font.clone())
                        .text_size(px(delim_size))
                        .line_height(px(delim_size * 0.95))
                        .text_color(ctx.ink)
                        .ml(px(3.))
                        .child(right_d),
                );
            }
            wrap.into_any_element()
        }
    }
}

fn contains_tall_node(node: &MathNode) -> bool {
    match node {
        MathNode::Frac { .. } | MathNode::BigOp { .. } | MathNode::Matrix { .. } => true,
        MathNode::Row(items) | MathNode::Substack(items) => items.iter().any(contains_tall_node),
        MathNode::Script { base, .. }
        | MathNode::Sqrt { body: base, .. }
        | MathNode::Delimited { body: base, .. }
        | MathNode::Accent { body: base, .. }
        | MathNode::Styled { body: base, .. } => contains_tall_node(base),
        _ => false,
    }
}

// ─────────────────────────────────────────────────────────────────────────────
// Public Entry Points
// ─────────────────────────────────────────────────────────────────────────────

/// Render a display-math (`$$ ... $$` or standalone `$ ... $`) block as a 2D
/// typeset mathematical formula with horizontal scrolling for wide equations.
pub(super) fn render_math_block_preview(
    writer: &Writer,
    raw: &str,
    node_pos: usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let lines = parse_latex_lines(raw);
    let math_size = (writer.prose_size.clamp(14., 24.) * 1.15).min(24.);
    let group_id = SharedString::from(format!("raw-math-{node_pos}"));
    let ctx = MathRenderCtx {
        font: super::theme::default_math_font(cx),
        mono: cx.theme().mono_font_family.clone(),
        ink: rgb(p.prose_ink()).into(),
        size: math_size,
        display: true,
        force_style: None,
    };

    let mut body = div()
        .id(("math-scroll", node_pos))
        .w_full()
        .overflow_x_scroll()
        .py(px(6.))
        .flex()
        .flex_col()
        .items_center()
        .gap(px(10.));

    let selected = writer.prose.is_block_selected(node_pos);
    if lines.is_empty() {
        body = body.child(
            div()
                .text_size(px(12.5))
                .text_color(rgb(p.muted))
                .child(crate::i18n::current().math_empty_placeholder),
        );
    } else {
        for line in &lines {
            body = body.child(
                div()
                    .min_w_full()
                    .px(px(6.))
                    .flex()
                    .flex_row()
                    .justify_center()
                    .items_center()
                    .child(
                        div()
                            .flex_shrink_0()
                            .when(selected, |d| {
                                d.px(px(4.)).py(px(1.)).rounded(px(3.)).bg(p.selection_bg())
                            })
                            .child(render_node(line, &ctx)),
                    ),
            );
        }
    }

    div()
        .id(("math-preview", node_pos))
        .group(group_id.clone())
        .relative()
        .w_full()
        .my(px(8.))
        .px(px(14.))
        .py(px(10.))
        .rounded(px(8.))
        .bg(Hsla {
            a: 0.28,
            ..rgb(p.rail).into()
        })
        .border_1()
        .border_color(Hsla {
            a: 0.28,
            ..rgb(p.edge).into()
        })
        .when(!writer.read_only, |d| {
            d.cursor_pointer()
                .hover(move |s| {
                    s.border_color(Hsla {
                        a: 0.65,
                        ..rgb(p.accent).into()
                    })
                })
                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                .on_click(cx.listener(move |s, _, w, c| {
                    if !s.read_only && s.prose.focus_block(node_pos) {
                        s.caret_placed = true;
                        s.changed(w, c);
                        s.focus(w, c);
                    }
                }))
        })
        .child(body)
        .when(!writer.read_only, |d| {
            d.child(
                div()
                    .absolute()
                    .top(px(-9.))
                    .right(px(10.))
                    .px(px(7.))
                    .py(px(1.5))
                    .rounded(px(5.))
                    .bg(rgb(p.paper))
                    .border_1()
                    .border_color(Hsla {
                        a: 0.72,
                        ..rgb(p.edge).into()
                    })
                    .shadow_xs()
                    .text_size(px(10.5))
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(rgb(p.muted))
                    .opacity(0.)
                    .group_hover(group_id, |s| s.opacity(1.))
                    .child("LaTeX"),
            )
        })
        .into_any_element()
}

/// Render a compact live 2D math preview strip inside an active LaTeX editor card.
pub(super) fn render_math_live_preview(
    writer: &Writer,
    raw: &str,
    node_pos: usize,
    p: Palette,
    cx: &App,
) -> AnyElement {
    let lines = parse_latex_lines(raw);
    let math_size = (writer.prose_size.clamp(14., 22.) * 1.08).min(22.);
    let ctx = MathRenderCtx {
        font: super::theme::default_math_font(cx),
        mono: cx.theme().mono_font_family.clone(),
        ink: rgb(p.prose_ink()).into(),
        size: math_size,
        display: true,
        force_style: None,
    };

    let mut body = div()
        .id(("math-live-scroll", node_pos))
        .w_full()
        .overflow_x_scroll()
        .px(px(14.))
        .py(px(10.))
        .bg(rgb(p.paper))
        .border_t_1()
        .border_color(Hsla {
            a: 0.45,
            ..rgb(p.edge).into()
        })
        .flex()
        .flex_col()
        .items_center()
        .gap(px(8.));

    if lines.is_empty() {
        body = body.child(
            div()
                .text_size(px(12.))
                .text_color(rgb(p.muted))
                .child(crate::i18n::current().math_empty_placeholder),
        );
    } else {
        for line in &lines {
            body = body.child(
                div()
                    .min_w_full()
                    .px(px(6.))
                    .flex()
                    .flex_row()
                    .justify_center()
                    .items_center()
                    .child(render_node(line, &ctx)),
            );
        }
    }

    body.into_any_element()
}

/// Render an inline math expression (`$ ... $`) as a compact 2D math box suitable
/// for embedding inside a prose paragraph flow. Clamps to `max_w_full()` with
/// horizontal scrolling if an individual inline formula is wider than the line.
pub(super) fn render_inline_math(
    id: usize,
    raw: &str,
    font_size: f32,
    ink: Hsla,
    cx: &App,
) -> AnyElement {
    let ast = parse_latex_inline(raw);
    let ctx = MathRenderCtx {
        font: super::theme::default_math_font(cx),
        mono: cx.theme().mono_font_family.clone(),
        ink,
        size: font_size * 1.04,
        display: false,
        force_style: None,
    };
    div()
        .id(("inline-math-scroll", id))
        .max_w_full()
        .overflow_x_scroll()
        .mx(px(2.))
        .flex()
        .flex_row()
        .items_center()
        .child(render_node(&ast, &ctx))
        .into_any_element()
}

// ─────────────────────────────────────────────────────────────────────────────
// Tests
// ─────────────────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::{parse_latex_inline, parse_latex_lines};

    #[test]
    fn parses_lagrange_interpolation_and_remainder() {
        let eq1 = "$L(x)=\\sum_{i=0}^{n} y_i \\ell_i(x),\\qquad\n\\ell_i(x)=\\prod_{\\substack{j=0 \\ j\\neq i}}^{n} \\frac{x-x_j}{x_i-x_j}$";
        let lines = parse_latex_lines(eq1);
        assert_eq!(lines.len(), 1);
        let debug = format!("{:?}", lines[0]);
        assert!(debug.contains("BigOp { sym: \"∑\""), "{debug}");
        assert!(debug.contains("BigOp { sym: \"∏\""), "{debug}");
        assert!(debug.contains("Substack("), "{debug}");
        assert!(debug.contains("Frac {"), "{debug}");
        assert!(debug.contains("Ident(\"ℓ\")"), "{debug}");

        let eq2 = "$$\nR_n(x)=f(x)-L(x)=\\frac{f^{(n+1)}(\\xi)}{(n+1)!}\\prod_{i=0}^{n}(x-x_i),\\qquad \\xi\\in(\\min(x,x_0,\\dots,x_n),\\ \\max(x,x_0,\\dots,x_n))\n$$";
        let lines2 = parse_latex_lines(eq2);
        assert_eq!(lines2.len(), 1);
        let debug2 = format!("{:?}", lines2[0]);
        assert!(debug2.contains("Frac {"), "{debug2}");
        assert!(debug2.contains("sym: \"ξ\""), "{debug2}");
        assert!(debug2.contains("Func(\"min\")"), "{debug2}");
        assert!(debug2.contains("Func(\"max\")"), "{debug2}");
        assert!(debug2.contains("BigOp { sym: \"∏\""), "{debug2}");
    }

    #[test]
    fn parses_multiline_and_environments() {
        let multi = "$$\nE = mc^2 \\\\\n\\sum_{i=1}^{n} x_i \\leq \\infty\n$$";
        let lines = parse_latex_lines(multi);
        assert_eq!(lines.len(), 2);

        let cases = "$$f(x) = \\begin{cases} x^2 & x \\ge 0 \\\\ -x & x < 0 \\end{cases}$$";
        let lines_c = parse_latex_lines(cases);
        assert_eq!(lines_c.len(), 1);
        let debug_c = format!("{:?}", lines_c[0]);
        assert!(debug_c.contains("Matrix { kind: Cases"), "{debug_c}");
    }

    #[test]
    fn parses_inline_math_strips_delimiters() {
        let ast = parse_latex_inline("$y_1, \\dots, y_n$");
        let debug = format!("{ast:?}");
        assert!(debug.contains("Script { base: Ident(\"y\")"), "{debug}");
        assert!(debug.contains("Punct(\"…\")"), "{debug}");
    }
}
