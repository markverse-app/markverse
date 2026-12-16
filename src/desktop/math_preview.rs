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
use gpui_kit::{
    IntoElement,
    component::{ActiveTheme, Sizable, scroll::ScrollableElement},
    prelude::*,
    *,
};

/// Horizontally scrollable container that renders a native draggable horizontal
/// scrollbar whenever its content overflows, without hijacking vertical page scroll.
#[derive(IntoElement)]
struct MathHorizontalScroll {
    id: ElementId,
    content: Div,
    parent_scroll: ScrollHandle,
}

impl RenderOnce for MathHorizontalScroll {
    fn render(self, window: &mut Window, cx: &mut App) -> impl IntoElement {
        let handle = window
            .use_keyed_state(self.id.clone(), cx, |_, _| ScrollHandle::new())
            .read(cx)
            .clone();
        let parent_scroll = self.parent_scroll;
        div()
            .relative()
            .w_full()
            .child(
                self.content
                    .id(self.id)
                    .w_full()
                    .overflow_x_scroll()
                    .track_scroll(&handle)
                    .on_scroll(move |ev: &ScrollEvent, _w, cx| {
                        let delta = ev.delta.pixel_delta(px(24.));
                        if !ev.modifiers.shift && delta.y.abs() > delta.x.abs() {
                            let mut off = parent_scroll.offset();
                            let min_y = -parent_scroll.max_offset().y;
                            off.y = (off.y + delta.y).clamp(min_y, px(0.));
                            parent_scroll.set_offset(off);
                            cx.stop_propagation();
                        }
                    }),
            )
            .horizontal_scrollbar(&handle)
    }
}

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
    Tag {
        label: Box<MathNode>,
        starred: bool,
    },
    UnknownCmd(String),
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
            // Equation tags & metadata
            "tag" => {
                let starred = self.peek() == Some('*');
                if starred {
                    self.pos += 1;
                }
                let label = self.parse_brace_group();
                MathNode::Tag {
                    label: Box::new(label),
                    starred,
                }
            }
            "label" => {
                let _ = self.read_raw_brace_text();
                MathNode::Row(Vec::new())
            }
            "nonumber" | "notag" => MathNode::Row(Vec::new()),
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
                    MathNode::UnknownCmd(format!("\\{cmd}"))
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
        "prec" => "≺",
        "succ" => "≻",
        "preceq" => "⪯",
        "succeq" => "⪰",
        "models" => "⊨",
        "vdash" => "⊢",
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
        "lvert" | "rvert" | "vert" => "|",
        "lVert" | "rVert" | "Vert" => "‖",
        "langle" => "⟨",
        "rangle" => "⟩",
        "lfloor" => "⌊",
        "rfloor" => "⌋",
        "lceil" => "⌈",
        "rceil" => "⌉",
        "top" => "⊤",
        "bot" => "⊥",
        "hbar" => "ℏ",
        "ell" => "ℓ",
        "Re" => "ℜ",
        "Im" => "ℑ",
        "dagger" => "†",
        "ddagger" => "‡",
        "star" => "⋆",
        "diamond" => "⋄",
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

fn math_italic_char(c: char) -> char {
    match c {
        'A'..='Z' => char::from_u32(0x1D434 + (c as u32 - 'A' as u32)).unwrap_or(c),
        'h' => 'ℎ',
        'a'..='z' => char::from_u32(0x1D44E + (c as u32 - 'a' as u32)).unwrap_or(c),
        'α'..='ω' => char::from_u32(0x1D6FC + (c as u32 - 'α' as u32)).unwrap_or(c),
        'ϵ' => '𝜖',
        'ϑ' => '𝜗',
        'ϰ' => '𝜘',
        'ϕ' => '𝜙',
        'ϱ' => '𝜚',
        'ϖ' => '𝜛',
        _ => c,
    }
}

fn math_bold_char(c: char) -> char {
    match c {
        'A'..='Z' => char::from_u32(0x1D400 + (c as u32 - 'A' as u32)).unwrap_or(c),
        'a'..='z' => char::from_u32(0x1D41A + (c as u32 - 'a' as u32)).unwrap_or(c),
        '0'..='9' => char::from_u32(0x1D7CE + (c as u32 - '0' as u32)).unwrap_or(c),
        _ => c,
    }
}

fn math_calligraphic_char(c: char) -> char {
    match c {
        'B' => 'ℬ',
        'E' => 'ℰ',
        'F' => 'ℱ',
        'H' => 'ℋ',
        'I' => 'ℐ',
        'L' => 'ℒ',
        'M' => 'ℳ',
        'R' => 'ℛ',
        'A'..='Z' => char::from_u32(0x1D49C + (c as u32 - 'A' as u32)).unwrap_or(c),
        _ => c,
    }
}

fn map_math_chars(s: &str, f: fn(char) -> char) -> String {
    s.chars().map(f).collect()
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
            let display_text = match ctx.force_style {
                Some(MathFontStyle::Roman | MathFontStyle::Blackboard) => s.clone(),
                Some(MathFontStyle::Bold) => map_math_chars(s, math_bold_char),
                Some(MathFontStyle::Mono) => {
                    el = el.font_family(ctx.mono.clone());
                    s.clone()
                }
                Some(MathFontStyle::Calligraphic) => map_math_chars(s, math_calligraphic_char),
                Some(MathFontStyle::Italic) | None => map_math_chars(s, math_italic_char),
            };
            el.child(display_text).into_any_element()
        }
        MathNode::Number(s) => {
            let display_text = if ctx.force_style == Some(MathFontStyle::Bold) {
                map_math_chars(s, math_bold_char)
            } else {
                s.clone()
            };
            div()
                .flex_shrink_0()
                .font_family(ctx.font.clone())
                .text_size(px(ctx.size))
                .line_height(px(ctx.size * 1.18))
                .text_color(ctx.ink)
                .child(display_text)
                .into_any_element()
        }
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
            let display_text = if use_italic {
                map_math_chars(sym, math_italic_char)
            } else {
                (*sym).to_owned()
            };
            div()
                .flex_shrink_0()
                .font_family(ctx.font.clone())
                .text_size(px(ctx.size))
                .line_height(px(ctx.size * 1.18))
                .text_color(ctx.ink)
                .when(ctx.force_style == Some(MathFontStyle::Bold), |d| {
                    d.font_weight(FontWeight::BOLD)
                })
                .child(display_text)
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
            let ink = ctx.ink;
            let stroke_w = (ctx.size * 0.065).clamp(1.1, 1.8);
            let rad_w = (ctx.size * 0.62).max(9.0);
            wrap.child(
                div().flex_shrink_0().w(px(rad_w)).child(
                    canvas(
                        |_, _, _| (),
                        move |bounds, (), window, _| {
                            let w = f32::from(bounds.size.width);
                            let h = f32::from(bounds.size.height);
                            if w < 2.0 || h < 4.0 {
                                return;
                            }
                            let x0 = f32::from(bounds.origin.x);
                            let y0 = f32::from(bounds.origin.y);
                            let mut pb = PathBuilder::stroke(px(stroke_w));
                            pb.move_to(point(px(x0 + w * 0.06), px(y0 + h * 0.58)));
                            pb.line_to(point(px(x0 + w * 0.26), px(y0 + h * 0.52)));
                            pb.line_to(point(px(x0 + w * 0.50), px(y0 + h - stroke_w)));
                            pb.line_to(point(px(x0 + w), px(y0 + stroke_w * 0.5)));
                            if let Ok(path) = pb.build() {
                                window.paint_path(path, ink);
                            }
                        },
                    )
                    .size_full(),
                ),
            )
            .child(
                div()
                    .border_t_1()
                    .border_color(ctx.ink)
                    .pt(px(2.))
                    .px(px(3.))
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
                .line_height(px(op_size * 1.05))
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
                            .mb(px(1.5))
                            .flex()
                            .justify_center()
                            .child(render_node(sup_node, &lim_ctx)),
                    );
                }
                col = col.child(op_el);
                if let Some(sub_node) = sub {
                    col = col.child(
                        div()
                            .mt(px(3.))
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
                                    .mt(px(-ctx.size * 0.16))
                                    .child(render_node(sup_n, &sc_ctx)),
                            )
                            .child(
                                div()
                                    .mb(px(-ctx.size * 0.16))
                                    .child(render_node(sub_n, &sc_ctx)),
                            ),
                    );
                }
                (Some(sup_n), None) => {
                    wrap = wrap.child(
                        div()
                            .flex_shrink_0()
                            .ml(px(0.5))
                            .relative()
                            .top(px(-ctx.size * 0.28))
                            .child(render_node(sup_n, &sc_ctx)),
                    );
                }
                (None, Some(sub_n)) => {
                    wrap = wrap.child(
                        div()
                            .flex_shrink_0()
                            .ml(px(0.5))
                            .relative()
                            .top(px(ctx.size * 0.28))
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
                let (mark, mark_scale, top_offset) = match kind {
                    AccentKind::Hat => ("ˆ", 0.68, 0.22),
                    AccentKind::Bar => ("¯", 0.68, 0.20),
                    AccentKind::Vec => ("→", 0.56, 0.26),
                    AccentKind::Tilde => ("˜", 0.68, 0.22),
                    AccentKind::Dot => ("˙", 0.68, 0.20),
                    AccentKind::Ddot => ("¨", 0.68, 0.20),
                    AccentKind::Overline | AccentKind::Underline => ("", 0.65, 0.20),
                };
                // Position the accent absolutely over the base glyph with zero vertical
                // padding so the base letter stays on the exact mathematical baseline.
                div()
                    .flex_shrink_0()
                    .relative()
                    .child(render_node(body, ctx))
                    .child(
                        div()
                            .absolute()
                            .left_0()
                            .right_0()
                            .top(px(-ctx.size * top_offset))
                            .flex()
                            .justify_center()
                            .font_family(ctx.font.clone())
                            .text_size(px((ctx.size * mark_scale).max(8.5)))
                            .line_height(px((ctx.size * 0.45).max(7.)))
                            .text_color(ctx.ink)
                            .child(mark),
                    )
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
            let rendered_rows: Vec<Vec<AnyElement>> = rows
                .iter()
                .map(|r| r.iter().map(|cell| render_node(cell, &cell_ctx)).collect())
                .collect();
            let col_gap = if *kind == MatrixKind::Aligned {
                px(4.)
            } else {
                px(14.)
            };
            let grid = MathGridElement {
                rows: rendered_rows,
                kind: *kind,
                col_gap,
                row_gap: px(6.),
            }
            .into_any_element();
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
        MathNode::Tag { label, starred } => render_tag_el(label, *starred, ctx),
        MathNode::UnknownCmd(cmd) => div()
            .flex_shrink_0()
            .font_family(ctx.mono.clone())
            .text_size(px((ctx.size * 0.85).max(10.)))
            .line_height(px(ctx.size * 1.15))
            .text_color(ctx.ink)
            .child(cmd.clone())
            .into_any_element(),
    }
}

fn render_tag_el(label: &MathNode, starred: bool, ctx: &MathRenderCtx) -> AnyElement {
    let mut tag_ctx = ctx.scaled(0.86, false);
    tag_ctx.force_style = Some(MathFontStyle::Roman);
    let mut row = div().flex_shrink_0().flex().flex_row().items_center();
    if !starred {
        row = row.child(
            div()
                .flex_shrink_0()
                .font_family(tag_ctx.font.clone())
                .text_size(px(tag_ctx.size))
                .line_height(px(tag_ctx.size * 1.15))
                .text_color(tag_ctx.ink)
                .child("("),
        );
    }
    row = row.child(render_node(label, &tag_ctx));
    if !starred {
        row = row.child(
            div()
                .flex_shrink_0()
                .font_family(tag_ctx.font.clone())
                .text_size(px(tag_ctx.size))
                .line_height(px(tag_ctx.size * 1.15))
                .text_color(tag_ctx.ink)
                .child(")"),
        );
    }
    row.into_any_element()
}

fn has_unknown_cmd(node: &MathNode) -> bool {
    match node {
        MathNode::UnknownCmd(_) => true,
        MathNode::Row(items) | MathNode::Substack(items) => items.iter().any(has_unknown_cmd),
        MathNode::Frac { num, den } => has_unknown_cmd(num) || has_unknown_cmd(den),
        MathNode::Sqrt { index, body } => {
            index.as_deref().is_some_and(has_unknown_cmd) || has_unknown_cmd(body)
        }
        MathNode::BigOp { sub, sup, .. } => {
            sub.as_deref().is_some_and(has_unknown_cmd)
                || sup.as_deref().is_some_and(has_unknown_cmd)
        }
        MathNode::Script { base, sup, sub } => {
            has_unknown_cmd(base)
                || sup.as_deref().is_some_and(has_unknown_cmd)
                || sub.as_deref().is_some_and(has_unknown_cmd)
        }
        MathNode::Delimited { body, .. }
        | MathNode::Accent { body, .. }
        | MathNode::Styled { body, .. } => has_unknown_cmd(body),
        MathNode::Tag { label, .. } => has_unknown_cmd(label),
        MathNode::Matrix { rows, .. } => rows.iter().any(|r| r.iter().any(has_unknown_cmd)),
        _ => false,
    }
}

/// True 2D math grid layout for `\begin{aligned}`, `\begin{cases}`, and matrices.
///
/// Measures each cell's intrinsic size independently so every row shares exact column
/// widths:
/// - `Aligned`: even columns right-aligned (`&` left), odd columns left-aligned (`&` right),
///   matching standard LaTeX `aligned` / `align` alignment.
/// - `Cases`: all columns left-aligned.
/// - Matrices (`pmatrix`, `bmatrix`, etc.): columns horizontally centered.
struct MathGridElement {
    rows: Vec<Vec<AnyElement>>,
    kind: MatrixKind,
    col_gap: Pixels,
    row_gap: Pixels,
}

struct MathGridLayoutState {
    cell_sizes: Vec<Vec<Size<Pixels>>>,
    col_widths: Vec<Pixels>,
    row_heights: Vec<Pixels>,
}

impl Element for MathGridElement {
    type RequestLayoutState = MathGridLayoutState;
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static std::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let max_cols = self.rows.iter().map(Vec::len).max().unwrap_or(0);
        let mut col_widths = vec![px(0.); max_cols];
        let mut row_heights = vec![px(0.); self.rows.len()];
        let mut cell_sizes = Vec::with_capacity(self.rows.len());
        let avail = size(AvailableSpace::MaxContent, AvailableSpace::MaxContent);

        for (r_idx, row) in self.rows.iter_mut().enumerate() {
            let mut r_sizes = Vec::with_capacity(row.len());
            for (c_idx, cell) in row.iter_mut().enumerate() {
                let sz = cell.layout_as_root(avail, window, cx);
                col_widths[c_idx] = col_widths[c_idx].max(sz.width);
                row_heights[r_idx] = row_heights[r_idx].max(sz.height);
                r_sizes.push(sz);
            }
            cell_sizes.push(r_sizes);
        }

        let total_w: Pixels = col_widths.iter().copied().fold(px(0.), |a, b| a + b)
            + self.col_gap * max_cols.saturating_sub(1) as f32;
        let total_h: Pixels = row_heights.iter().copied().fold(px(0.), |a, b| a + b)
            + self.row_gap * self.rows.len().saturating_sub(1) as f32;

        let style = Style {
            flex_shrink: 0.0,
            size: size(total_w.into(), total_h.into()),
            ..Default::default()
        };
        let layout_id = window.request_layout(style, [], cx);
        (
            layout_id,
            MathGridLayoutState {
                cell_sizes,
                col_widths,
                row_heights,
            },
        )
    }

    fn prepaint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        bounds: Bounds<Pixels>,
        state: &mut Self::RequestLayoutState,
        window: &mut Window,
        cx: &mut App,
    ) {
        let mut y = bounds.origin.y;
        for (r_idx, row) in self.rows.iter_mut().enumerate() {
            let rh = state.row_heights[r_idx];
            let mut x = bounds.origin.x;
            for (c_idx, cell) in row.iter_mut().enumerate() {
                let cw = state.col_widths[c_idx];
                let sz = state.cell_sizes[r_idx][c_idx];
                let x_off = match self.kind {
                    MatrixKind::Aligned => {
                        if c_idx % 2 == 0 {
                            (cw - sz.width).max(px(0.))
                        } else {
                            px(0.)
                        }
                    }
                    MatrixKind::Cases => px(0.),
                    _ => ((cw - sz.width) / 2.).max(px(0.)),
                };
                let y_off = ((rh - sz.height) / 2.).max(px(0.));
                cell.prepaint_at(point(x + x_off, y + y_off), window, cx);
                x += cw + self.col_gap;
            }
            y += rh + self.row_gap;
        }
    }

    fn paint(
        &mut self,
        _: Option<&GlobalElementId>,
        _: Option<&InspectorElementId>,
        _: Bounds<Pixels>,
        _: &mut Self::RequestLayoutState,
        _: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        for row in &mut self.rows {
            for cell in row {
                cell.paint(window, cx);
            }
        }
    }
}

/// Extract a trailing/top-level `\tag{...}` or `\tag*{...}` from a display line
/// so it can be right-aligned on the equation row without shifting the centered body.
fn extract_line_tag(line: &MathNode) -> (MathNode, Option<(MathNode, bool)>) {
    match line {
        MathNode::Tag { label, starred } => {
            (MathNode::Row(Vec::new()), Some((*label.clone(), *starred)))
        }
        MathNode::Row(items) => {
            let mut tag = None;
            let mut kept = Vec::with_capacity(items.len());
            for item in items {
                if let MathNode::Tag { label, starred } = item {
                    tag = Some((*label.clone(), *starred));
                } else {
                    kept.push(item.clone());
                }
            }
            (MathNode::Row(kept), tag)
        }
        other => (other.clone(), None),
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

fn cached_latex_lines(raw: &str) -> std::sync::Arc<Vec<MathNode>> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    use std::sync::Arc;
    const MAX_ENTRIES: usize = 128;

    type CacheEntry = (String, Arc<Vec<MathNode>>);

    thread_local! {
        static CACHE: RefCell<HashMap<u64, CacheEntry>> = RefCell::new(HashMap::new());
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    raw.hash(&mut hasher);
    let key = hasher.finish();

    CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some((src, lines)) = map.get(&key)
            && src == raw
        {
            return Arc::clone(lines);
        }
        let parsed = Arc::new(parse_latex_lines(raw));
        if map.len() >= MAX_ENTRIES {
            map.clear();
        }
        map.insert(key, (raw.to_owned(), Arc::clone(&parsed)));
        parsed
    })
}

fn cached_latex_inline(raw: &str) -> std::sync::Arc<MathNode> {
    use std::cell::RefCell;
    use std::collections::HashMap;
    use std::hash::{Hash, Hasher};
    use std::sync::Arc;
    const MAX_ENTRIES: usize = 256;

    thread_local! {
        static CACHE: RefCell<HashMap<u64, (String, Arc<MathNode>)>> =
            RefCell::new(HashMap::new());
    }

    let mut hasher = std::collections::hash_map::DefaultHasher::new();
    raw.hash(&mut hasher);
    let key = hasher.finish();

    CACHE.with(|cell| {
        let mut map = cell.borrow_mut();
        if let Some((src, node)) = map.get(&key)
            && src == raw
        {
            return Arc::clone(node);
        }
        let parsed = Arc::new(parse_latex_inline(raw));
        if map.len() >= MAX_ENTRIES {
            map.clear();
        }
        map.insert(key, (raw.to_owned(), Arc::clone(&parsed)));
        parsed
    })
}

/// Render a display-math (`$$ ... $$` or standalone `$ ... $`) block as a 2D
/// typeset mathematical formula with horizontal scrolling for wide equations.
pub(super) fn render_math_block_preview(
    writer: &Writer,
    raw: &str,
    node_pos: usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let lines = cached_latex_lines(raw);
    let math_size = (writer.prose_size.clamp(14., 24.) * 1.15).min(28.);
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
        .pt(px(6.))
        .pb(px(14.))
        .flex()
        .flex_col()
        .items_start()
        .gap(px(10.));

    let is_card_selected = writer.selected_image == Some(node_pos);
    let is_card_select_all = is_card_selected && writer.block_select_all_armed;
    let selected = writer.prose.is_block_selected(node_pos) || is_card_select_all;
    let has_unknown = lines.iter().any(has_unknown_cmd);
    if lines.is_empty() {
        body = body.child(
            div()
                .w_full()
                .flex()
                .justify_center()
                .text_size(px(12.5))
                .text_color(rgb(p.muted))
                .child(crate::i18n::current().math_empty_placeholder),
        );
    } else if has_unknown {
        body = body.child(
            div()
                .min_w_full()
                .px(px(12.))
                .py(px(8.))
                .rounded(px(6.))
                .bg(Hsla {
                    a: if p.dark { 0.16 } else { 0.08 },
                    ..rgb(p.danger()).into()
                })
                .border_1()
                .border_color(Hsla {
                    a: 0.35,
                    ..rgb(p.danger()).into()
                })
                .font_family(ctx.mono.clone())
                .text_size(px((writer.prose_size * 0.88).clamp(12., 18.)))
                .line_height(px((writer.prose_size * 1.45).clamp(18., 28.)))
                .text_color(rgb(p.prose_ink()))
                .child(strip_math_fences(raw).to_owned()),
        );
    } else {
        for line in lines.iter() {
            let (expr, tag) = extract_line_tag(line);
            let mut row = div()
                .min_w_full()
                .px(px(6.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_shrink_0()
                        .mx_auto()
                        .when(selected, |d| {
                            d.px(px(4.)).py(px(1.)).rounded(px(3.)).bg(p.selection_bg())
                        })
                        .child(render_node(&expr, &ctx)),
                );
            if let Some((tag_label, starred)) = tag {
                let tag_ctx = MathRenderCtx {
                    ink: rgb(p.muted).into(),
                    ..ctx.clone()
                };
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .pr(px(4.))
                        .child(render_tag_el(&tag_label, starred, &tag_ctx)),
                );
            }
            body = body.child(row);
        }
    }

    let is_empty_math = lines.is_empty();
    let lb_source_card = raw.to_owned();
    let lb_source_btn = raw.to_owned();
    let read_only = writer.read_only;

    div()
        .id(("math-preview", node_pos))
        .group(group_id.clone())
        .relative()
        .w_full()
        .my(px(8.))
        .cursor_pointer()
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(move |s, ev: &MouseDownEvent, w, c| {
                c.stop_propagation();
                s.slash = None;
                if s.read_only {
                    if !is_empty_math {
                        c.emit(super::writer::Changed::Lightbox(
                            super::writer::LightboxContent::Math {
                                source: lb_source_card.clone(),
                                node_pos,
                            },
                        ));
                    }
                } else if (is_empty_math || ev.click_count >= 2) && s.prose.focus_block(node_pos) {
                    s.selected_image = None;
                    s.block_select_all_armed = false;
                    s.caret_placed = true;
                    s.changed(w, c);
                    s.focus(w, c);
                } else {
                    s.selected_image = Some(node_pos);
                    s.block_select_all_armed = false;
                    s.prose_overlay_dirty = true;
                    s.focus(w, c);
                    c.notify();
                }
            }),
        )
        .child(
            div()
                .w_full()
                .px(px(14.))
                .py(px(10.))
                .rounded(px(8.))
                .bg(Hsla {
                    a: 0.28,
                    ..rgb(p.rail).into()
                })
                .border_1()
                .border_color(if is_card_selected {
                    Hsla {
                        a: 0.85,
                        ..rgb(p.accent).into()
                    }
                } else {
                    Hsla {
                        a: 0.28,
                        ..rgb(p.edge).into()
                    }
                })
                .group_hover(group_id.clone(), move |s| {
                    s.border_color(Hsla {
                        a: 0.65,
                        ..rgb(p.accent).into()
                    })
                })
                .child(MathHorizontalScroll {
                    id: ElementId::from(("math-scroll", node_pos)),
                    content: body,
                    parent_scroll: writer.scroll.clone(),
                }),
        )
        .when(!is_empty_math || !read_only, |d| {
            let fp = p.floating();
            d.child(
                div()
                    .absolute()
                    .top(px(8.))
                    .right(px(8.))
                    .h(px(28.))
                    .px(px(3.))
                    .rounded(px(7.))
                    .bg(rgb(fp.paper))
                    .border_1()
                    .border_color(rgb(fp.edge))
                    .shadow_sm()
                    .flex()
                    .items_center()
                    .gap(px(2.))
                    .opacity(if is_card_selected { 1. } else { 0. })
                    .group_hover(group_id, |s| s.opacity(1.))
                    .when(!is_empty_math, |bar| {
                        bar.child(
                            div()
                                .id(("math-view-btn", node_pos))
                                .size(px(22.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(fp.muted))
                                .hover(move |s| s.bg(rgb(fp.hover)).text_color(rgb(fp.ink)))
                                .tooltip(|w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        crate::i18n::current().img_zoom_tip,
                                    )
                                    .build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(move |_, _, _, c| {
                                    c.emit(super::writer::Changed::Lightbox(
                                        super::writer::LightboxContent::Math {
                                            source: lb_source_btn.clone(),
                                            node_pos,
                                        },
                                    ));
                                }))
                                .child(super::assets::icon("eye").with_size(px(13.5))),
                        )
                    })
                    .when(!read_only, |bar| {
                        bar.when(!is_empty_math, |b| {
                            b.child(div().w(px(1.)).h(px(12.)).bg(rgb(p.edge)))
                        })
                        .child(
                            div()
                                .id(("math-edit-btn", node_pos))
                                .size(px(24.))
                                .rounded(px(5.))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(rgb(p.muted))
                                .hover(move |s| s.bg(rgb(p.hover)).text_color(rgb(p.accent)))
                                .tooltip(|w, c| {
                                    gpui_kit::component::tooltip::Tooltip::new(
                                        crate::i18n::current().edit_source,
                                    )
                                    .build(w, c)
                                })
                                .on_mouse_down(MouseButton::Left, |_, _, c| c.stop_propagation())
                                .on_click(cx.listener(move |s, _, w, c| {
                                    if !s.read_only && s.prose.focus_block(node_pos) {
                                        s.caret_placed = true;
                                        s.changed(w, c);
                                        s.focus(w, c);
                                    }
                                }))
                                .child(super::assets::icon("edit").with_size(px(13.))),
                        )
                    }),
            )
        })
        .into_any_element()
}

/// Render display-mode 2D LaTeX lines at an arbitrary zoom font size inside the Unified Lightbox.
pub(super) fn render_math_lightbox_body(
    raw: &str,
    p: Palette,
    font_size: f32,
    cx: &App,
) -> AnyElement {
    let lines = cached_latex_lines(raw);
    let ctx = MathRenderCtx {
        font: super::theme::default_math_font(cx),
        mono: cx.theme().mono_font_family.clone(),
        ink: rgb(p.prose_ink()).into(),
        size: font_size.clamp(14., 64.),
        display: true,
        force_style: None,
    };
    let mut col = div()
        .flex()
        .flex_col()
        .items_center()
        .gap(px((font_size * 0.55).max(10.)));
    for line in lines.iter() {
        col = col.child(div().flex_shrink_0().child(render_node(line, &ctx)));
    }
    col.into_any_element()
}

/// Render a compact live 2D math preview strip inside an active LaTeX editor card.
pub(super) fn render_math_live_preview(
    writer: &Writer,
    raw: &str,
    node_pos: usize,
    p: Palette,
    cx: &App,
) -> AnyElement {
    let lines = cached_latex_lines(raw);
    let math_size = (writer.prose_size.clamp(14., 24.) * 1.08).min(26.);
    let ctx = MathRenderCtx {
        font: super::theme::default_math_font(cx),
        mono: cx.theme().mono_font_family.clone(),
        ink: rgb(p.prose_ink()).into(),
        size: math_size,
        display: true,
        force_style: None,
    };

    let mut body = div()
        .px(px(14.))
        .pt(px(10.))
        .pb(px(14.))
        .bg(rgb(p.paper))
        .border_t_1()
        .border_color(Hsla {
            a: 0.45,
            ..rgb(p.edge).into()
        })
        .flex()
        .flex_col()
        .items_start()
        .gap(px(8.));

    if lines.is_empty() {
        body = body.child(
            div()
                .w_full()
                .flex()
                .justify_center()
                .text_size(px(12.))
                .text_color(rgb(p.muted))
                .child(crate::i18n::current().math_empty_placeholder),
        );
    } else if lines.iter().any(has_unknown_cmd) {
        body = body.child(
            div()
                .min_w_full()
                .px(px(10.))
                .py(px(6.))
                .rounded(px(5.))
                .bg(Hsla {
                    a: if p.dark { 0.16 } else { 0.08 },
                    ..rgb(p.danger()).into()
                })
                .font_family(ctx.mono.clone())
                .text_size(px(12.5))
                .text_color(rgb(p.prose_ink()))
                .child(strip_math_fences(raw).to_owned()),
        );
    } else {
        for line in lines.iter() {
            let (expr, tag) = extract_line_tag(line);
            let mut row = div()
                .min_w_full()
                .px(px(6.))
                .flex()
                .flex_row()
                .items_center()
                .gap(px(12.))
                .child(
                    div()
                        .flex_shrink_0()
                        .mx_auto()
                        .child(render_node(&expr, &ctx)),
                );
            if let Some((tag_label, starred)) = tag {
                let tag_ctx = MathRenderCtx {
                    ink: rgb(p.muted).into(),
                    ..ctx.clone()
                };
                row = row.child(
                    div()
                        .flex_shrink_0()
                        .pr(px(4.))
                        .child(render_tag_el(&tag_label, starred, &tag_ctx)),
                );
            }
            body = body.child(row);
        }
    }

    MathHorizontalScroll {
        id: ElementId::from(("math-live-scroll", node_pos)),
        content: body,
        parent_scroll: writer.scroll.clone(),
    }
    .into_any_element()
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
    let ast = cached_latex_inline(raw);
    let mono = cx.theme().mono_font_family.clone();
    if has_unknown_cmd(&ast) {
        return div()
            .id(("inline-math-scroll", id))
            .max_w_full()
            .mx(px(3.))
            .px(px(4.))
            .rounded(px(4.))
            .bg(Hsla { a: 0.10, ..ink })
            .font_family(mono)
            .text_size(px(font_size * 0.88))
            .text_color(ink)
            .child(raw.to_owned())
            .into_any_element();
    }
    let ctx = MathRenderCtx {
        font: super::theme::default_math_font(cx),
        mono,
        ink,
        size: font_size * 0.98,
        display: false,
        force_style: None,
    };
    div()
        .id(("inline-math-scroll", id))
        .max_w_full()
        .overflow_x_scroll()
        .mx(px(3.))
        .flex()
        .flex_row()
        .items_center()
        .child(render_node(&ast, &ctx))
        .into_any_element()
}

/// Pure-Rust 2D SVG layout box for rasterizing display LaTeX formulas into crisp HiDPI PNGs.
struct MathSvgBox {
    w: f32,
    h: f32,
    /// Vertical offset of the mathematical axis from the top of the box.
    axis: f32,
    svg: String,
}

fn svg_escape_text(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

fn math_svg_font_family() -> &'static str {
    #[cfg(target_os = "windows")]
    {
        "Cambria Math, Georgia, Times New Roman, Microsoft YaHei, serif"
    }
    #[cfg(target_os = "macos")]
    {
        "STIX Two Math, Georgia, Times New Roman, PingFang SC, serif"
    }
    #[cfg(not(any(target_os = "windows", target_os = "macos")))]
    {
        "STIX Two Math, DejaVu Serif, Noto Serif, serif"
    }
}

fn estimate_math_text_w(text: &str, size: f32) -> f32 {
    let units: f32 = text
        .chars()
        .map(|c| match c {
            ' ' => 0.30,
            'i' | 'l' | 'j' | '!' | '|' | '.' | ',' | ':' | ';' | '\'' => 0.34,
            '(' | ')' | '[' | ']' | '{' | '}' | '/' => 0.40,
            'm' | 'w' | 'M' | 'W' => 0.84,
            '∑' | '∏' | '∫' | '∮' | '∬' | '∭' | '⋃' | '⋂' => 0.92,
            c if c.is_ascii_uppercase() => 0.70,
            c if c.is_ascii() => 0.56,
            _ => 0.92,
        })
        .sum();
    (units * size).max(size * 0.32)
}

fn layout_math_svg_text(
    text: &str,
    size: f32,
    italic: bool,
    bold: bool,
    ink_hex: &str,
) -> MathSvgBox {
    let w = estimate_math_text_w(text, size);
    let h = size * 1.25;
    let axis = h * 0.54;
    let baseline = h * 0.78;
    let style = if italic { " font-style=\"italic\"" } else { "" };
    let weight = if bold { " font-weight=\"700\"" } else { "" };
    let svg = format!(
        "<text x=\"{:.2}\" y=\"{:.2}\" font-family=\"{}\" font-size=\"{:.2}\"{}{} fill=\"{}\">{}</text>",
        0.0,
        baseline,
        math_svg_font_family(),
        size,
        style,
        weight,
        ink_hex,
        svg_escape_text(text),
    );
    MathSvgBox { w, h, axis, svg }
}

fn layout_math_svg_node(node: &MathNode, size: f32, ink_hex: &str) -> MathSvgBox {
    match node {
        MathNode::Row(items) => {
            if items.is_empty() {
                return MathSvgBox {
                    w: 0.0,
                    h: size,
                    axis: size * 0.5,
                    svg: String::new(),
                };
            }
            let boxes: Vec<MathSvgBox> = items
                .iter()
                .map(|n| layout_math_svg_node(n, size, ink_hex))
                .collect();
            let max_above = boxes.iter().map(|b| b.axis).fold(0.0_f32, f32::max);
            let max_below = boxes
                .iter()
                .map(|b| (b.h - b.axis).max(0.0))
                .fold(0.0_f32, f32::max);
            let h = (max_above + max_below).max(size);
            let mut x = 0.0_f32;
            let mut svg = String::new();
            for b in boxes {
                let dy = max_above - b.axis;
                svg.push_str(&format!(
                    "<g transform=\"translate({x:.2},{dy:.2})\">{}</g>",
                    b.svg
                ));
                x += b.w;
            }
            MathSvgBox {
                w: x,
                h,
                axis: max_above,
                svg,
            }
        }
        MathNode::Ident(s) => layout_math_svg_text(s, size, true, false, ink_hex),
        MathNode::Number(s) | MathNode::Punct(s) => {
            layout_math_svg_text(s, size, false, false, ink_hex)
        }
        MathNode::Func(s) => {
            let mut b = layout_math_svg_text(s, size, false, false, ink_hex);
            b.w += size * 0.16;
            b
        }
        MathNode::Op { sym, unary } => {
            let pad = if *unary { size * 0.06 } else { size * 0.22 };
            let inner = layout_math_svg_text(sym, size, false, false, ink_hex);
            let w = inner.w + pad * 2.0;
            let svg = format!("<g transform=\"translate({pad:.2},0)\">{}</g>", inner.svg);
            MathSvgBox {
                w,
                h: inner.h,
                axis: inner.axis,
                svg,
            }
        }
        MathNode::Greek { sym, italic } => layout_math_svg_text(sym, size, *italic, false, ink_hex),
        MathNode::Space(em) => MathSvgBox {
            w: (*em * size).max(0.0),
            h: size,
            axis: size * 0.5,
            svg: String::new(),
        },
        MathNode::Frac { num, den } => {
            let child_size = (size * 0.82).max(11.0);
            let n = layout_math_svg_node(num, child_size, ink_hex);
            let d = layout_math_svg_node(den, child_size, ink_hex);
            let pad_x = size * 0.16;
            let gap = size * 0.14;
            let rule_h = (size * 0.055).clamp(1.1, 2.2);
            let w = n.w.max(d.w) + pad_x * 2.0;
            let nx = (w - n.w) * 0.5;
            let dx = (w - d.w) * 0.5;
            let rule_y = n.h + gap;
            let dy = rule_y + rule_h + gap;
            let h = dy + d.h;
            let svg = format!(
                "<g transform=\"translate({nx:.2},0)\">{}</g>\
                 <line x1=\"0\" y1=\"{:.2}\" x2=\"{w:.2}\" y2=\"{:.2}\" stroke=\"{ink_hex}\" stroke-width=\"{rule_h:.2}\"/>\
                 <g transform=\"translate({dx:.2},{dy:.2})\">{}</g>",
                n.svg,
                rule_y + rule_h * 0.5,
                rule_y + rule_h * 0.5,
                d.svg,
            );
            MathSvgBox {
                w,
                h,
                axis: rule_y + rule_h * 0.5,
                svg,
            }
        }
        MathNode::Sqrt { index, body } => {
            let b = layout_math_svg_node(body, size, ink_hex);
            let pad_top = size * 0.18;
            let stroke = (size * 0.055).clamp(1.1, 2.0);
            let rad_w = size * 0.52;
            let idx_box = index
                .as_ref()
                .map(|i| layout_math_svg_node(i, (size * 0.58).max(9.0), ink_hex));
            let left_pad = idx_box
                .as_ref()
                .map_or(0.0, |ib| (ib.w - rad_w * 0.45).max(0.0));
            let bx = left_pad + rad_w;
            let w = bx + b.w + size * 0.12;
            let h = b.h + pad_top;
            let top_y = stroke;
            let bot_y = h - stroke;
            let mid_y = h * 0.58;
            let path = format!(
                "M {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2} L {:.2} {:.2}",
                left_pad,
                mid_y,
                left_pad + rad_w * 0.22,
                mid_y - size * 0.06,
                left_pad + rad_w * 0.52,
                bot_y,
                bx,
                top_y,
                w,
                top_y,
            );
            let mut svg = format!(
                "<path d=\"{path}\" fill=\"none\" stroke=\"{ink_hex}\" stroke-width=\"{stroke:.2}\" stroke-linejoin=\"round\" stroke-linecap=\"round\"/>\
                 <g transform=\"translate({bx:.2},{pad_top:.2})\">{}</g>",
                b.svg
            );
            if let Some(ib) = idx_box {
                let iy = (mid_y - ib.h - size * 0.05).max(0.0);
                svg.push_str(&format!(
                    "<g transform=\"translate(0,{iy:.2})\">{}</g>",
                    ib.svg
                ));
            }
            MathSvgBox {
                w,
                h,
                axis: pad_top + b.axis,
                svg,
            }
        }
        MathNode::BigOp {
            sym,
            is_word,
            limits_in_display,
            sub,
            sup,
        } => {
            let op_size = if *is_word { size } else { size * 1.55 };
            let op_box = layout_math_svg_text(sym, op_size, false, false, ink_hex);
            let script_size = (size * 0.64).max(10.0);
            let sup_box = sup
                .as_ref()
                .map(|s| layout_math_svg_node(s, script_size, ink_hex));
            let sub_box = sub
                .as_ref()
                .map(|s| layout_math_svg_node(s, script_size, ink_hex));

            if *limits_in_display {
                let w = op_box
                    .w
                    .max(sup_box.as_ref().map_or(0.0, |b| b.w))
                    .max(sub_box.as_ref().map_or(0.0, |b| b.w))
                    + size * 0.16;
                let mut y = 0.0_f32;
                let mut svg = String::new();
                if let Some(sb) = &sup_box {
                    let sx = (w - sb.w) * 0.5;
                    svg.push_str(&format!(
                        "<g transform=\"translate({sx:.2},{y:.2})\">{}</g>",
                        sb.svg
                    ));
                    y += sb.h;
                }
                let ox = (w - op_box.w) * 0.5;
                let axis = y + op_box.axis;
                svg.push_str(&format!(
                    "<g transform=\"translate({ox:.2},{y:.2})\">{}</g>",
                    op_box.svg
                ));
                y += op_box.h;
                if let Some(sb) = &sub_box {
                    let sx = (w - sb.w) * 0.5;
                    svg.push_str(&format!(
                        "<g transform=\"translate({sx:.2},{y:.2})\">{}</g>",
                        sb.svg
                    ));
                    y += sb.h;
                }
                MathSvgBox { w, h: y, axis, svg }
            } else {
                // Integral-style side limits (e.g. \int_0^\infty)
                let side_w = sup_box
                    .as_ref()
                    .map_or(0.0, |b| b.w)
                    .max(sub_box.as_ref().map_or(0.0, |b| b.w));
                let w = op_box.w + side_w + size * 0.16;
                let h = op_box.h;
                let mut svg = op_box.svg;
                let sx = op_box.w + size * 0.04;
                if let Some(sb) = sup_box {
                    svg.push_str(&format!(
                        "<g transform=\"translate({sx:.2},0)\">{}</g>",
                        sb.svg
                    ));
                }
                if let Some(sb) = sub_box {
                    let sy = (h - sb.h).max(0.0);
                    svg.push_str(&format!(
                        "<g transform=\"translate({sx:.2},{sy:.2})\">{}</g>",
                        sb.svg
                    ));
                }
                MathSvgBox {
                    w,
                    h,
                    axis: op_box.axis,
                    svg,
                }
            }
        }
        MathNode::Script { base, sup, sub } => {
            let b = layout_math_svg_node(base, size, ink_hex);
            let script_size = (size * 0.68).max(10.0);
            let sup_box = sup
                .as_ref()
                .map(|s| layout_math_svg_node(s, script_size, ink_hex));
            let sub_box = sub
                .as_ref()
                .map(|s| layout_math_svg_node(s, script_size, ink_hex));
            let script_w = sup_box
                .as_ref()
                .map_or(0.0, |x| x.w)
                .max(sub_box.as_ref().map_or(0.0, |x| x.w));
            let sup_extra = sup_box.as_ref().map_or(0.0, |x| x.h * 0.45);
            let sub_extra = sub_box.as_ref().map_or(0.0, |x| x.h * 0.40);
            let h = b.h + sup_extra + sub_extra;
            let mut svg = format!("<g transform=\"translate(0,{sup_extra:.2})\">{}</g>", b.svg);
            let sx = b.w + size * 0.03;
            if let Some(sb) = sup_box {
                svg.push_str(&format!(
                    "<g transform=\"translate({sx:.2},0)\">{}</g>",
                    sb.svg
                ));
            }
            if let Some(sb) = sub_box {
                let sy = (h - sb.h).max(0.0);
                svg.push_str(&format!(
                    "<g transform=\"translate({sx:.2},{sy:.2})\">{}</g>",
                    sb.svg
                ));
            }
            MathSvgBox {
                w: b.w + script_w + size * 0.06,
                h,
                axis: sup_extra + b.axis,
                svg,
            }
        }
        MathNode::Substack(lines) => {
            let boxes: Vec<MathSvgBox> = lines
                .iter()
                .map(|l| layout_math_svg_node(l, size, ink_hex))
                .collect();
            let w = boxes.iter().map(|b| b.w).fold(0.0_f32, f32::max);
            let mut y = 0.0_f32;
            let mut svg = String::new();
            for b in boxes {
                let x = (w - b.w) * 0.5;
                svg.push_str(&format!(
                    "<g transform=\"translate({x:.2},{y:.2})\">{}</g>",
                    b.svg
                ));
                y += b.h;
            }
            MathSvgBox {
                w,
                h: y,
                axis: y * 0.5,
                svg,
            }
        }
        MathNode::Delimited { left, right, body } => {
            let b = layout_math_svg_node(body, size, ink_hex);
            let delim_size = (b.h * 0.92).max(size);
            let l = if left.is_empty() || left == "." {
                MathSvgBox {
                    w: 0.0,
                    h: b.h,
                    axis: b.axis,
                    svg: String::new(),
                }
            } else {
                layout_math_svg_text(left, delim_size, false, false, ink_hex)
            };
            let r = if right.is_empty() || right == "." {
                MathSvgBox {
                    w: 0.0,
                    h: b.h,
                    axis: b.axis,
                    svg: String::new(),
                }
            } else {
                layout_math_svg_text(right, delim_size, false, false, ink_hex)
            };
            let max_above = l.axis.max(b.axis).max(r.axis);
            let max_below = (l.h - l.axis).max(b.h - b.axis).max(r.h - r.axis).max(0.0);
            let h = max_above + max_below;
            let svg = format!(
                "<g transform=\"translate(0,{:.2})\">{}</g>\
                 <g transform=\"translate({:.2},{:.2})\">{}</g>\
                 <g transform=\"translate({:.2},{:.2})\">{}</g>",
                max_above - l.axis,
                l.svg,
                l.w,
                max_above - b.axis,
                b.svg,
                l.w + b.w,
                max_above - r.axis,
                r.svg,
            );
            MathSvgBox {
                w: l.w + b.w + r.w,
                h,
                axis: max_above,
                svg,
            }
        }
        MathNode::Accent { kind, body } => {
            let b = layout_math_svg_node(body, size, ink_hex);
            let pad = size * 0.22;
            let stroke = (size * 0.05).clamp(1.0, 1.8);
            let mark = match kind {
                AccentKind::Bar | AccentKind::Overline => format!(
                    "<line x1=\"0\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{ink_hex}\" stroke-width=\"{stroke:.2}\"/>",
                    pad * 0.5,
                    b.w,
                    pad * 0.5
                ),
                AccentKind::Underline => format!(
                    "<line x1=\"0\" y1=\"{:.2}\" x2=\"{:.2}\" y2=\"{:.2}\" stroke=\"{ink_hex}\" stroke-width=\"{stroke:.2}\"/>",
                    b.h + pad * 0.4,
                    b.w,
                    b.h + pad * 0.4
                ),
                AccentKind::Hat => {
                    layout_math_svg_text("^", size * 0.72, false, false, ink_hex).svg
                }
                AccentKind::Tilde => {
                    layout_math_svg_text("~", size * 0.72, false, false, ink_hex).svg
                }
                AccentKind::Vec => {
                    layout_math_svg_text("→", size * 0.65, false, false, ink_hex).svg
                }
                AccentKind::Dot => {
                    layout_math_svg_text("˙", size * 0.72, false, false, ink_hex).svg
                }
                AccentKind::Ddot => {
                    layout_math_svg_text("¨", size * 0.72, false, false, ink_hex).svg
                }
            };
            let dy = if matches!(kind, AccentKind::Underline) {
                0.0
            } else {
                pad
            };
            MathSvgBox {
                w: b.w,
                h: b.h + pad,
                axis: dy + b.axis,
                svg: format!("{mark}<g transform=\"translate(0,{dy:.2})\">{}</g>", b.svg),
            }
        }
        MathNode::Matrix { kind, rows } => {
            let col_count = rows.iter().map(Vec::len).max().unwrap_or(0);
            let grid: Vec<Vec<MathSvgBox>> = rows
                .iter()
                .map(|r| {
                    r.iter()
                        .map(|c| layout_math_svg_node(c, size * 0.9, ink_hex))
                        .collect()
                })
                .collect();
            let mut col_w = vec![0.0_f32; col_count];
            for r in &grid {
                for (ci, cell) in r.iter().enumerate() {
                    col_w[ci] = col_w[ci].max(cell.w);
                }
            }
            let col_gap = size * 0.65;
            let row_gap = size * 0.35;
            let total_w: f32 =
                col_w.iter().sum::<f32>() + col_gap * col_count.saturating_sub(1) as f32;
            let mut y = 0.0_f32;
            let mut body_svg = String::new();
            for (ri, r) in grid.iter().enumerate() {
                if ri > 0 {
                    y += row_gap;
                }
                let row_h = r.iter().map(|c| c.h).fold(size, f32::max);
                let mut x = 0.0_f32;
                for (ci, cell) in r.iter().enumerate() {
                    let cx = x + (col_w[ci] - cell.w) * 0.5;
                    let cy = y + (row_h - cell.h) * 0.5;
                    body_svg.push_str(&format!(
                        "<g transform=\"translate({cx:.2},{cy:.2})\">{}</g>",
                        cell.svg
                    ));
                    x += col_w[ci] + col_gap;
                }
                y += row_h;
            }
            let (ld, rd) = match kind {
                MatrixKind::Paren => ("(", ")"),
                MatrixKind::Bracket => ("[", "]"),
                MatrixKind::Brace => ("{", "}"),
                MatrixKind::Cases => ("{", ""),
                MatrixKind::Pipe => ("|", "|"),
                MatrixKind::DoublePipe => ("‖", "‖"),
                MatrixKind::Plain | MatrixKind::Aligned => ("", ""),
            };
            let body_box = MathSvgBox {
                w: total_w,
                h: y,
                axis: y * 0.5,
                svg: body_svg,
            };
            if ld.is_empty() && rd.is_empty() {
                body_box
            } else {
                let delim_size = (body_box.h * 0.92).max(size);
                let l = if ld.is_empty() {
                    MathSvgBox {
                        w: 0.0,
                        h: body_box.h,
                        axis: body_box.axis,
                        svg: String::new(),
                    }
                } else {
                    layout_math_svg_text(ld, delim_size, false, false, ink_hex)
                };
                let r = if rd.is_empty() {
                    MathSvgBox {
                        w: 0.0,
                        h: body_box.h,
                        axis: body_box.axis,
                        svg: String::new(),
                    }
                } else {
                    layout_math_svg_text(rd, delim_size, false, false, ink_hex)
                };
                let h = body_box.h.max(l.h).max(r.h);
                let svg = format!(
                    "<g transform=\"translate(0,{:.2})\">{}</g>\
                     <g transform=\"translate({:.2},{:.2})\">{}</g>\
                     <g transform=\"translate({:.2},{:.2})\">{}</g>",
                    (h - l.h) * 0.5,
                    l.svg,
                    l.w,
                    (h - body_box.h) * 0.5,
                    body_box.svg,
                    l.w + body_box.w,
                    (h - r.h) * 0.5,
                    r.svg,
                );
                MathSvgBox {
                    w: l.w + body_box.w + r.w,
                    h,
                    axis: h * 0.5,
                    svg,
                }
            }
        }
        MathNode::Styled { style, body } => {
            let bold = matches!(style, MathFontStyle::Bold);
            let italic = matches!(style, MathFontStyle::Italic);
            if let MathNode::Ident(s) | MathNode::Number(s) | MathNode::Func(s) = body.as_ref() {
                layout_math_svg_text(s, size, italic, bold, ink_hex)
            } else {
                layout_math_svg_node(body, size, ink_hex)
            }
        }
        MathNode::Tag { label, starred } => {
            let inner = layout_math_svg_node(label, size * 0.86, ink_hex);
            let gap = size * 0.8;
            if *starred {
                MathSvgBox {
                    w: gap + inner.w,
                    h: inner.h,
                    axis: inner.axis,
                    svg: format!("<g transform=\"translate({gap:.2},0)\">{}</g>", inner.svg),
                }
            } else {
                let lp = layout_math_svg_text("(", size * 0.86, false, false, ink_hex);
                let rp = layout_math_svg_text(")", size * 0.86, false, false, ink_hex);
                MathSvgBox {
                    w: gap + lp.w + inner.w + rp.w,
                    h: inner.h.max(lp.h),
                    axis: inner.axis,
                    svg: format!(
                        "<g transform=\"translate({gap:.2},0)\">{}</g><g transform=\"translate({:.2},0)\">{}</g><g transform=\"translate({:.2},0)\">{}</g>",
                        lp.svg,
                        gap + lp.w,
                        inner.svg,
                        gap + lp.w + inner.w,
                        rp.svg,
                    ),
                }
            }
        }
        MathNode::UnknownCmd(cmd) => layout_math_svg_text(cmd, size * 0.85, false, false, ink_hex),
    }
}

/// Rasterize a display LaTeX formula into a crisp 2× HiDPI PNG on a solid themed background
/// so users can click "Copy Image" in the Math Lightbox and paste directly into chat/doc apps.
pub(super) fn rasterize_math_png(raw: &str, p: Palette) -> Option<Vec<u8>> {
    let lines = cached_latex_lines(raw);
    if lines.is_empty() {
        return None;
    }
    let font_size = 28.0_f32;
    let ink = p.prose_ink();
    let ink_hex = format!("#{:06X}", ink & 0x00FF_FFFF);
    let bg = p.paper;
    let bg_hex = format!("#{:06X}", bg & 0x00FF_FFFF);

    let boxes: Vec<MathSvgBox> = lines
        .iter()
        .map(|l| layout_math_svg_node(l, font_size, &ink_hex))
        .collect();
    let pad_x = 32.0_f32;
    let pad_y = 24.0_f32;
    let line_gap = 16.0_f32;
    let content_w = boxes.iter().map(|b| b.w).fold(0.0_f32, f32::max).max(40.0);
    let content_h: f32 =
        boxes.iter().map(|b| b.h).sum::<f32>() + line_gap * boxes.len().saturating_sub(1) as f32;
    let total_w = (content_w + pad_x * 2.0).ceil();
    let total_h = (content_h + pad_y * 2.0).ceil();

    let mut body_svg = String::new();
    let mut y = pad_y;
    for (i, b) in boxes.iter().enumerate() {
        if i > 0 {
            y += line_gap;
        }
        let x = pad_x + (content_w - b.w) * 0.5;
        body_svg.push_str(&format!(
            "<g transform=\"translate({x:.2},{y:.2})\">{}</g>",
            b.svg
        ));
        y += b.h;
    }

    let svg = format!(
        "<svg xmlns=\"http://www.w3.org/2000/svg\" width=\"{total_w}\" height=\"{total_h}\" viewBox=\"0 0 {total_w} {total_h}\">\
         <rect width=\"100%\" height=\"100%\" fill=\"{bg_hex}\"/>\
         {body_svg}\
         </svg>"
    );

    let renderer = gpui_kit::SvgRenderer::new(std::sync::Arc::new(super::assets::Assets));
    let img = renderer.render_single_frame(svg.as_bytes(), 2.0).ok()?;
    let sz = img.size(0);
    let w = i32::from(sz.width).max(1) as u32;
    let h = i32::from(sz.height).max(1) as u32;
    let bgra = img.as_bytes(0)?;

    let mut rgba = Vec::with_capacity(bgra.len());
    for &[b, g, r, a] in bgra.as_chunks::<4>().0 {
        rgba.extend_from_slice(&[r, g, b, a]);
    }
    let buf = image::RgbaImage::from_raw(w, h, rgba)?;
    let mut png = std::io::Cursor::new(Vec::new());
    image::DynamicImage::ImageRgba8(buf)
        .write_to(&mut png, image::ImageFormat::Png)
        .ok()?;
    Some(png.into_inner())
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

    #[test]
    fn rasterizes_display_math_to_png_for_copy_image() {
        let png = super::rasterize_math_png(
            r"\int_{0}^{\infty} e^{-x^2}\,dx = \frac{\sqrt{\pi}}{2}",
            crate::desktop::theme::THEME_FAMILIES[0].light,
        )
        .expect("display math should rasterize to PNG");
        assert!(png.starts_with(b"\x89PNG\r\n\x1a\n"));
        assert!(png.len() > 256);
    }

    #[test]
    fn parses_tag_starred_tag_and_detects_unknown_commands() {
        let eq = r"$$\varphi(\vec t) = \exp(i\vec t^{\,T}\vec\mu)\,\Psi(\vec t^{\,T}\Sigma\vec t) \tag{6.3}$$";
        let lines = parse_latex_lines(eq);
        assert_eq!(lines.len(), 1);
        assert!(!super::has_unknown_cmd(&lines[0]));
        let (body, tag) = super::extract_line_tag(&lines[0]);
        assert!(!super::has_unknown_cmd(&body));
        let (tag_label, starred) = tag.expect("expected \\tag{6.3}");
        assert!(!starred);
        assert!(format!("{tag_label:?}").contains("6.3"));

        let starred_lines = parse_latex_lines(r"$$E = mc^2 \tag*{A.1}$$");
        let (_, stag) = super::extract_line_tag(&starred_lines[0]);
        assert!(stag.expect("expected \\tag*{A.1}").1);

        let norm = parse_latex_inline(r"$\lambda \lVert \theta \rVert_2^2$");
        assert!(!super::has_unknown_cmd(&norm));

        let typo = parse_latex_inline(r"$\fraq{1}{2}$");
        assert!(super::has_unknown_cmd(&typo));
    }
}
