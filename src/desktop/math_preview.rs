//! Pure-Rust LaTeX display-math (`$$ ... $$`) preview renderer for GPUI.
//!
//! Translates common LaTeX symbols, Greek letters, operators, fractions,
//! roots, blackboard-bold sets, and superscripts/subscripts into crisp
//! Unicode mathematical typography while keeping the exact raw LaTeX bytes
//! untouched in the ProseMirror tree.

use super::{theme::Palette, writer::Writer};
use gpui_kit::{prelude::*, *};

/// Strip outer `$$` fences and translate LaTeX math into clean Unicode math lines.
pub(super) fn render_latex_to_unicode(raw: &str) -> Vec<String> {
    let inner = raw
        .trim()
        .strip_prefix("$$")
        .unwrap_or(raw.trim())
        .strip_suffix("$$")
        .unwrap_or_else(|| raw.trim().strip_prefix("$$").unwrap_or(raw.trim()))
        .trim();
    if inner.is_empty() {
        return Vec::new();
    }
    inner
        .split("\\\\")
        .map(|line| format_tex_expr(line.trim()))
        .filter(|l| !l.is_empty())
        .collect()
}

fn format_tex_expr(input: &str) -> String {
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0usize;
    let mut out = String::with_capacity(input.len());

    while i < chars.len() {
        let ch = chars[i];
        if ch == '\\' {
            i += 1;
            if i >= chars.len() {
                break;
            }
            if !chars[i].is_ascii_alphabetic() {
                // Escaped punctuation like `\{`, `\}`, `\,`, `\;`, `\ `
                match chars[i] {
                    ',' | ';' | ':' | ' ' => out.push(' '),
                    '!' => {}
                    other => out.push(other),
                }
                i += 1;
                continue;
            }
            let start = i;
            while i < chars.len() && chars[i].is_ascii_alphabetic() {
                i += 1;
            }
            let cmd: String = chars[start..i].iter().collect();
            match cmd.as_str() {
                "frac" | "dfrac" | "tfrac" => {
                    let num = read_group(&chars, &mut i).unwrap_or_default();
                    let den = read_group(&chars, &mut i).unwrap_or_default();
                    let nf = format_tex_expr(&num);
                    let df = format_tex_expr(&den);
                    out.push('(');
                    out.push_str(&nf);
                    out.push_str(") / (");
                    out.push_str(&df);
                    out.push(')');
                }
                "sqrt" => {
                    // Optional root index `[n]`
                    skip_ws(&chars, &mut i);
                    if i < chars.len() && chars[i] == '[' {
                        i += 1;
                        let mut idx = String::new();
                        while i < chars.len() && chars[i] != ']' {
                            idx.push(chars[i]);
                            i += 1;
                        }
                        if i < chars.len() {
                            i += 1;
                        }
                        out.push_str(&to_superscript(&idx));
                    }
                    let arg = read_group(&chars, &mut i).unwrap_or_default();
                    let af = format_tex_expr(&arg);
                    out.push('√');
                    if af.chars().count() > 1 {
                        out.push('(');
                        out.push_str(&af);
                        out.push(')');
                    } else {
                        out.push_str(&af);
                    }
                }
                "text" | "mathrm" | "mathbf" | "mathit" | "operatorname" => {
                    let arg = read_group(&chars, &mut i).unwrap_or_default();
                    out.push_str(&arg);
                }
                "mathbb" => {
                    let arg = read_group(&chars, &mut i).unwrap_or_default();
                    for c in arg.chars() {
                        out.push(blackboard_bold(c));
                    }
                }
                "left" | "right" | "big" | "Big" | "bigg" | "Bigg" | "displaystyle" => {}
                "quad" | "qquad" => out.push_str("  "),
                _ => {
                    if let Some(sym) = lookup_latex_symbol(&cmd) {
                        out.push_str(sym);
                    } else {
                        out.push('\\');
                        out.push_str(&cmd);
                    }
                }
            }
        } else if ch == '^' {
            i += 1;
            if let Some(arg) = read_script_arg(&chars, &mut i) {
                let formatted = format_tex_expr(&arg);
                out.push_str(&to_superscript(&formatted));
            }
        } else if ch == '_' {
            i += 1;
            if let Some(arg) = read_script_arg(&chars, &mut i) {
                let formatted = format_tex_expr(&arg);
                out.push_str(&to_subscript(&formatted));
            }
        } else if ch == '{' || ch == '}' {
            i += 1;
        } else if ch == '&' {
            out.push_str("  ");
            i += 1;
        } else {
            out.push(ch);
            i += 1;
        }
    }

    out.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn skip_ws(chars: &[char], i: &mut usize) {
    while *i < chars.len() && chars[*i].is_whitespace() {
        *i += 1;
    }
}

fn read_group(chars: &[char], i: &mut usize) -> Option<String> {
    skip_ws(chars, i);
    if *i >= chars.len() {
        return None;
    }
    if chars[*i] == '{' {
        *i += 1;
        let mut depth = 1usize;
        let mut out = String::new();
        while *i < chars.len() && depth > 0 {
            let c = chars[*i];
            *i += 1;
            if c == '{' {
                depth += 1;
                out.push(c);
            } else if c == '}' {
                depth -= 1;
                if depth > 0 {
                    out.push(c);
                }
            } else {
                out.push(c);
            }
        }
        Some(out)
    } else {
        let c = chars[*i];
        *i += 1;
        Some(c.to_string())
    }
}

fn read_script_arg(chars: &[char], i: &mut usize) -> Option<String> {
    skip_ws(chars, i);
    if *i >= chars.len() {
        return None;
    }
    if chars[*i] == '{' {
        read_group(chars, i)
    } else if chars[*i] == '\\' {
        let start = *i;
        *i += 1;
        while *i < chars.len() && chars[*i].is_ascii_alphabetic() {
            *i += 1;
        }
        Some(chars[start..*i].iter().collect())
    } else {
        let c = chars[*i];
        *i += 1;
        Some(c.to_string())
    }
}

fn blackboard_bold(c: char) -> char {
    match c {
        'R' => 'ℝ',
        'N' => 'ℕ',
        'Z' => 'ℤ',
        'Q' => 'ℚ',
        'C' => 'ℂ',
        'E' => '𝔼',
        'P' => 'ℙ',
        other => other,
    }
}

fn to_superscript(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let mapped = match c {
            '0' => '⁰',
            '1' => '¹',
            '2' => '²',
            '3' => '³',
            '4' => '⁴',
            '5' => '⁵',
            '6' => '⁶',
            '7' => '⁷',
            '8' => '⁸',
            '9' => '⁹',
            '+' => '⁺',
            '-' => '⁻',
            '=' => '⁼',
            '(' => '⁽',
            ')' => '⁾',
            'n' => 'ⁿ',
            'i' => 'ⁱ',
            'T' => 'ᵀ',
            'x' => 'ˣ',
            'y' => 'ʸ',
            'k' => 'ᵏ',
            _ => return format!("^({s})"),
        };
        out.push(mapped);
    }
    out
}

fn to_subscript(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for c in s.chars() {
        let mapped = match c {
            '0' => '₀',
            '1' => '₁',
            '2' => '₂',
            '3' => '₃',
            '4' => '₄',
            '5' => '₅',
            '6' => '₆',
            '7' => '₇',
            '8' => '₈',
            '9' => '₉',
            '+' => '₊',
            '-' => '₋',
            '=' => '₌',
            '(' => '₍',
            ')' => '₎',
            'a' => 'ₐ',
            'e' => 'ₑ',
            'i' => 'ᵢ',
            'j' => 'ⱼ',
            'k' => 'ₖ',
            'm' => 'ₘ',
            'n' => 'ₙ',
            'o' => 'ₒ',
            'p' => 'ₚ',
            'r' => 'ᵣ',
            's' => 'ₛ',
            't' => 'ₜ',
            'u' => 'ᵤ',
            'v' => 'ᵥ',
            'x' => 'ₓ',
            _ => return format!("_({s})"),
        };
        out.push(mapped);
    }
    out
}

fn lookup_latex_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        // Greek lowercase
        "alpha" => "α",
        "beta" => "β",
        "gamma" => "γ",
        "delta" => "δ",
        "epsilon" | "varepsilon" => "ε",
        "zeta" => "ζ",
        "eta" => "η",
        "theta" | "vartheta" => "θ",
        "iota" => "ι",
        "kappa" => "κ",
        "lambda" => "λ",
        "mu" => "μ",
        "nu" => "ν",
        "xi" => "ξ",
        "pi" | "varpi" => "π",
        "rho" | "varrho" => "ρ",
        "sigma" | "varsigma" => "σ",
        "tau" => "τ",
        "upsilon" => "υ",
        "phi" | "varphi" => "φ",
        "chi" => "χ",
        "psi" => "ψ",
        "omega" => "ω",
        // Greek uppercase
        "Gamma" => "Γ",
        "Delta" => "Δ",
        "Theta" => "Θ",
        "Lambda" => "Λ",
        "Xi" => "Ξ",
        "Pi" => "Π",
        "Sigma" => "Σ",
        "Phi" => "Φ",
        "Psi" => "Ψ",
        "Omega" => "Ω",
        // Calculus & big operators
        "sum" => "∑",
        "prod" => "∏",
        "int" => "∫",
        "iint" => "∬",
        "oint" => "∮",
        "infty" => "∞",
        "partial" => "∂",
        "nabla" => "∇",
        "lim" => "lim",
        "log" => "log",
        "ln" => "ln",
        "exp" => "exp",
        "sin" => "sin",
        "cos" => "cos",
        "tan" => "tan",
        "max" => "max",
        "min" => "min",
        "arg" => "arg",
        // Relations & binary operators
        "pm" => "±",
        "mp" => "∓",
        "times" => "×",
        "div" => "÷",
        "cdot" => "·",
        "cdots" | "ldots" | "dots" => "…",
        "leq" | "le" => "≤",
        "geq" | "ge" => "≥",
        "neq" | "ne" => "≠",
        "approx" => "≈",
        "equiv" => "≡",
        "sim" => "∼",
        "propto" => "∝",
        "in" => "∈",
        "notin" => "∉",
        "subset" => "⊂",
        "subseteq" => "⊆",
        "supset" => "⊃",
        "supseteq" => "⊇",
        "cup" => "∪",
        "cap" => "∩",
        "emptyset" | "varnothing" => "∅",
        "forall" => "∀",
        "exists" => "∃",
        "neg" | "lnot" => "¬",
        "land" | "wedge" => "∧",
        "lor" | "vee" => "∨",
        "to" | "rightarrow" => "→",
        "leftarrow" => "←",
        "leftrightarrow" => "↔",
        "Rightarrow" | "implies" => "⇒",
        "Leftarrow" => "⇐",
        "Leftrightarrow" | "iff" => "⇔",
        "mapsto" => "↦",
        "circ" => "∘",
        "otimes" => "⊗",
        "oplus" => "⊕",
        "langle" => "⟨",
        "rangle" => "⟩",
        _ => return None,
    })
}

/// Render a `raw = "math"` (`$$ ... $$`) block as a centered typographic math card.
pub(super) fn render_math_block_preview(
    writer: &Writer,
    raw: &str,
    node_pos: usize,
    p: Palette,
    cx: &mut Context<Writer>,
) -> AnyElement {
    let lines = render_latex_to_unicode(raw);
    let math_size = (writer.prose_size.clamp(14., 24.) * 1.12).min(24.);
    let group_id = SharedString::from(format!("raw-math-{node_pos}"));

    let mut body = div().w_full().flex().flex_col().items_center().gap(px(4.));
    if lines.is_empty() {
        body = body.child(
            div()
                .text_size(px(12.5))
                .text_color(rgb(p.muted))
                .child("空公式块（点击编辑 LaTeX）"),
        );
    } else {
        for line in lines {
            body = body.child(
                div()
                    .max_w_full()
                    .text_size(px(math_size))
                    .line_height(px(math_size * 1.55))
                    .text_color(rgb(p.prose_ink()))
                    .text_center()
                    .child(line),
            );
        }
    }

    div()
        .id(("math-preview", node_pos))
        .group(group_id.clone())
        .relative()
        .w_full()
        .my(px(10.))
        .px(px(18.))
        .py(px(14.))
        .rounded(px(9.))
        .bg(Hsla {
            a: 0.55,
            ..rgb(p.rail).into()
        })
        .border_1()
        .border_color(Hsla {
            a: 0.48,
            ..rgb(p.edge).into()
        })
        .when(!writer.read_only, |d| {
            d.cursor_pointer()
                .hover(move |s| {
                    s.border_color(Hsla {
                        a: 0.72,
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

#[cfg(test)]
mod tests {
    use super::render_latex_to_unicode;

    #[test]
    fn converts_common_latex_formulas_to_clean_unicode() {
        let lines =
            render_latex_to_unicode("$$\nE = mc^2 \\\\\n\\sum_{i=1}^{n} x_i \\leq \\infty\n$$");
        assert_eq!(lines.len(), 2);
        assert_eq!(lines[0], "E = mc²");
        assert!(lines[1].contains('∑') && lines[1].contains('≤') && lines[1].contains('∞'));

        let frac = render_latex_to_unicode("$$\\frac{\\alpha + \\beta}{2} \\in \\mathbb{R}$$");
        assert_eq!(frac[0], "(α + β) / (2) ∈ ℝ");
    }
}
