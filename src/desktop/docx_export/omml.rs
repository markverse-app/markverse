//! Pure-Rust LaTeX → Word native OMML (`<m:oMath>` / `<m:oMathPara>`) converter.
//!
//! Produces natively editable Microsoft Word / WPS Office mathematical equations
//! covering fractions, roots, sub/superscripts, n-ary operators (`\sum`, `\int`,
//! `\prod`), scaled delimiters (`\left...\right`), matrices/cases, accents, text
//! runs, Greek letters, and common math operators.

use super::xml_escape;

/// Convert LaTeX math into an inline `<m:oMath>...</m:oMath>` XML fragment.
pub(super) fn latex_to_omml_inline(latex: &str) -> String {
    let inner = parse_omml_seq(latex.trim());
    format!("<m:oMath>{inner}</m:oMath>")
}

/// Convert LaTeX display math into a centered `<m:oMathPara><m:oMath>...</m:oMath></m:oMathPara>`
/// wrapped inside a Word paragraph.
pub(super) fn latex_to_omml_display_paragraph(latex: &str) -> String {
    let inner = parse_omml_seq(latex.trim());
    format!(
        "<w:p><w:pPr><w:spacing w:before=\"120\" w:after=\"120\"/><w:jc w:val=\"center\"/></w:pPr>\
         <m:oMathPara><m:oMath>{inner}</m:oMath></m:oMathPara></w:p>"
    )
}

#[derive(Debug, Clone)]
enum Tok {
    Cmd(String),
    LBrace,
    RBrace,
    LBracket,
    RBracket,
    Caret,
    Underscore,
    Amp,
    BackslashBackslash,
    Space,
    Char(char),
}

fn tokenize(input: &str) -> Vec<Tok> {
    let mut toks = Vec::new();
    let chars: Vec<char> = input.chars().collect();
    let mut i = 0;
    while i < chars.len() {
        let ch = chars[i];
        if ch.is_whitespace() {
            if !matches!(toks.last(), Some(Tok::Space)) {
                toks.push(Tok::Space);
            }
            i += 1;
            continue;
        }
        match ch {
            '{' => {
                toks.push(Tok::LBrace);
                i += 1;
            }
            '}' => {
                toks.push(Tok::RBrace);
                i += 1;
            }
            '[' => {
                toks.push(Tok::LBracket);
                i += 1;
            }
            ']' => {
                toks.push(Tok::RBracket);
                i += 1;
            }
            '^' => {
                toks.push(Tok::Caret);
                i += 1;
            }
            '_' => {
                toks.push(Tok::Underscore);
                i += 1;
            }
            '&' => {
                toks.push(Tok::Amp);
                i += 1;
            }
            '\\' => {
                if i + 1 < chars.len() {
                    let next = chars[i + 1];
                    if next == '\\' {
                        toks.push(Tok::BackslashBackslash);
                        i += 2;
                    } else if next.is_ascii_alphabetic() {
                        let start = i + 1;
                        let mut end = start;
                        while end < chars.len() && chars[end].is_ascii_alphabetic() {
                            end += 1;
                        }
                        let name: String = chars[start..end].iter().collect();
                        toks.push(Tok::Cmd(name));
                        i = end;
                    } else {
                        toks.push(Tok::Cmd(next.to_string()));
                        i += 2;
                    }
                } else {
                    i += 1;
                }
            }
            other => {
                toks.push(Tok::Char(other));
                i += 1;
            }
        }
    }
    toks
}

struct Parser {
    toks: Vec<Tok>,
    pos: usize,
}

impl Parser {
    fn new(toks: Vec<Tok>) -> Self {
        Self { toks, pos: 0 }
    }

    fn skip_spaces(&mut self) {
        while matches!(self.toks.get(self.pos), Some(Tok::Space)) {
            self.pos += 1;
        }
    }

    fn peek(&self) -> Option<&Tok> {
        let mut idx = self.pos;
        while matches!(self.toks.get(idx), Some(Tok::Space)) {
            idx += 1;
        }
        self.toks.get(idx)
    }

    fn next(&mut self) -> Option<Tok> {
        self.skip_spaces();
        let t = self.toks.get(self.pos).cloned()?;
        self.pos += 1;
        Some(t)
    }

    fn next_raw(&mut self) -> Option<Tok> {
        let t = self.toks.get(self.pos).cloned()?;
        self.pos += 1;
        Some(t)
    }

    fn parse_until_rbrace(&mut self) -> String {
        let mut out = String::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, Tok::RBrace) {
                self.skip_spaces();
                self.pos += 1;
                break;
            }
            out.push_str(&self.parse_atom_with_scripts());
        }
        out
    }

    fn parse_all(&mut self) -> String {
        let mut out = String::new();
        while self.peek().is_some() {
            out.push_str(&self.parse_atom_with_scripts());
        }
        out
    }

    fn parse_group(&mut self) -> String {
        match self.peek() {
            Some(Tok::LBrace) => {
                self.skip_spaces();
                self.pos += 1;
                self.parse_until_rbrace()
            }
            Some(_) => self.parse_primary(),
            None => String::new(),
        }
    }

    fn parse_raw_group_text(&mut self) -> String {
        self.skip_spaces();
        if !matches!(self.toks.get(self.pos), Some(Tok::LBrace)) {
            return match self.next() {
                Some(Tok::Char(c)) => c.to_string(),
                Some(Tok::Cmd(s)) => s,
                _ => String::new(),
            };
        }
        self.pos += 1;
        let mut depth = 1usize;
        let mut out = String::new();
        while let Some(tok) = self.next_raw() {
            match tok {
                Tok::LBrace => {
                    depth += 1;
                    out.push('{');
                }
                Tok::RBrace => {
                    depth -= 1;
                    if depth == 0 {
                        break;
                    }
                    out.push('}');
                }
                Tok::Space => out.push(' '),
                Tok::Char(c) => out.push(c),
                Tok::LBracket => out.push('['),
                Tok::RBracket => out.push(']'),
                Tok::Caret => out.push('^'),
                Tok::Underscore => out.push('_'),
                Tok::Amp => out.push('&'),
                Tok::BackslashBackslash => out.push_str("\\\\"),
                Tok::Cmd(s) => {
                    if let Some(sym) = latex_symbol(&s) {
                        out.push_str(sym);
                    } else {
                        out.push_str(&s);
                    }
                }
            }
        }
        out
    }

    fn parse_optional_bracket(&mut self) -> Option<String> {
        if !matches!(self.peek(), Some(Tok::LBracket)) {
            return None;
        }
        self.skip_spaces();
        self.pos += 1;
        let mut out = String::new();
        while let Some(tok) = self.peek() {
            if matches!(tok, Tok::RBracket) {
                self.skip_spaces();
                self.pos += 1;
                break;
            }
            out.push_str(&self.parse_atom_with_scripts());
        }
        Some(out)
    }

    fn parse_atom_with_scripts(&mut self) -> String {
        // Handle n-ary operators (\sum, \int, \prod, etc.) with optional _ and ^ limits
        if let Some(Tok::Cmd(cmd)) = self.peek()
            && let Some(nary_ch) = nary_symbol(cmd)
        {
            self.skip_spaces();
            self.pos += 1;
            let (sub, sup) = self.parse_sub_sup();
            let body = if matches!(
                self.peek(),
                None | Some(Tok::RBrace | Tok::Amp | Tok::BackslashBackslash)
            ) {
                String::new()
            } else {
                self.parse_atom_with_scripts()
            };
            let mut pr = format!("<m:chr m:val=\"{}\"/>", xml_escape(nary_ch));
            if sub.is_none() {
                pr.push_str("<m:subHide m:val=\"1\"/>");
            }
            if sup.is_none() {
                pr.push_str("<m:supHide m:val=\"1\"/>");
            }
            return format!(
                "<m:nary><m:naryPr>{pr}</m:naryPr><m:sub>{}</m:sub><m:sup>{}</m:sup><m:e>{body}</m:e></m:nary>",
                sub.unwrap_or_default(),
                sup.unwrap_or_default()
            );
        }

        let base = self.parse_primary();
        let (sub, sup) = self.parse_sub_sup();
        match (sub, sup) {
            (Some(s), Some(p)) => {
                format!(
                    "<m:sSubSup><m:e>{base}</m:e><m:sub>{s}</m:sub><m:sup>{p}</m:sup></m:sSubSup>"
                )
            }
            (Some(s), None) => format!("<m:sSub><m:e>{base}</m:e><m:sub>{s}</m:sub></m:sSub>"),
            (None, Some(p)) => format!("<m:sSup><m:e>{base}</m:e><m:sup>{p}</m:sup></m:sSup>"),
            (None, None) => base,
        }
    }

    fn parse_sub_sup(&mut self) -> (Option<String>, Option<String>) {
        let mut sub = None;
        let mut sup = None;
        for _ in 0..2 {
            match self.peek() {
                Some(Tok::Underscore) if sub.is_none() => {
                    self.skip_spaces();
                    self.pos += 1;
                    sub = Some(self.parse_group());
                }
                Some(Tok::Caret) if sup.is_none() => {
                    self.skip_spaces();
                    self.pos += 1;
                    sup = Some(self.parse_group());
                }
                _ => break,
            }
        }
        (sub, sup)
    }

    fn parse_primary(&mut self) -> String {
        let Some(tok) = self.next() else {
            return String::new();
        };
        match tok {
            Tok::LBrace => self.parse_until_rbrace(),
            Tok::RBrace | Tok::Space => String::new(),
            Tok::LBracket => omml_run("[", false),
            Tok::RBracket => omml_run("]", false),
            Tok::Char(c) => omml_run(&c.to_string(), false),
            Tok::Amp => omml_run(" ", true),
            Tok::BackslashBackslash => omml_run(" ", true),
            Tok::Caret | Tok::Underscore => String::new(),
            Tok::Cmd(cmd) => self.parse_command(&cmd),
        }
    }

    fn parse_command(&mut self, cmd: &str) -> String {
        match cmd {
            "frac" | "dfrac" | "tfrac" => {
                let num = self.parse_group();
                let den = self.parse_group();
                format!("<m:f><m:num>{num}</m:num><m:den>{den}</m:den></m:f>")
            }
            "sqrt" => {
                let deg = self.parse_optional_bracket();
                let rad = self.parse_group();
                if let Some(d) = deg {
                    format!("<m:rad><m:deg>{d}</m:deg><m:e>{rad}</m:e></m:rad>")
                } else {
                    format!(
                        "<m:rad><m:radPr><m:degHide m:val=\"1\"/></m:radPr><m:deg/><m:e>{rad}</m:e></m:rad>"
                    )
                }
            }
            "left" => {
                let open = self.consume_delim();
                let mut inner = String::new();
                let mut close = String::new();
                while let Some(tok) = self.peek() {
                    if let Tok::Cmd(c) = tok
                        && c == "right"
                    {
                        self.skip_spaces();
                        self.pos += 1;
                        close = self.consume_delim();
                        break;
                    }
                    inner.push_str(&self.parse_atom_with_scripts());
                }
                wrap_delim(&open, &close, &inner)
            }
            "right" => {
                let _ = self.consume_delim();
                String::new()
            }
            "begin" => {
                let env = self.parse_raw_group_text();
                self.parse_environment(&env)
            }
            "end" => {
                let _ = self.parse_raw_group_text();
                String::new()
            }
            "text" | "textrm" | "mathrm" | "operatorname" => {
                let txt = self.parse_raw_group_text();
                omml_run(&txt, true)
            }
            "mathbf" | "boldsymbol" | "bm" => {
                let txt = self.parse_raw_group_text();
                omml_styled_run(&txt, "b", false)
            }
            "mathbb" => {
                let txt = self.parse_raw_group_text();
                omml_run(&to_double_struck(&txt), true)
            }
            "hat" => self.wrap_accent("\u{0302}"),
            "bar" => self.wrap_accent("\u{0304}"),
            "vec" => self.wrap_accent("\u{20D7}"),
            "tilde" => self.wrap_accent("\u{0303}"),
            "dot" => self.wrap_accent("\u{0307}"),
            "ddot" => self.wrap_accent("\u{0308}"),
            "overline" => {
                let inner = self.parse_group();
                format!(
                    "<m:bar><m:barPr><m:pos m:val=\"top\"/></m:barPr><m:e>{inner}</m:e></m:bar>"
                )
            }
            "underline" => {
                let inner = self.parse_group();
                format!(
                    "<m:bar><m:barPr><m:pos m:val=\"bot\"/></m:barPr><m:e>{inner}</m:e></m:bar>"
                )
            }
            "quad" => omml_run("\u{2003}", true),
            "qquad" => omml_run("\u{2003}\u{2003}", true),
            "," | ";" | ":" | " " => omml_run("\u{2009}", true),
            "!" | "limits" | "nolimits" | "displaystyle" | "textstyle" => String::new(),
            "{" => omml_run("{", false),
            "}" => omml_run("}", false),
            "%" => omml_run("%", false),
            "$" => omml_run("$", false),
            "_" => omml_run("_", false),
            "&" => omml_run("&", false),
            "#" => omml_run("#", false),
            "|" => omml_run("\u{2016}", false),
            _ => {
                if let Some(sym) = latex_symbol(cmd) {
                    omml_run(sym, false)
                } else {
                    omml_run(cmd, true)
                }
            }
        }
    }

    fn wrap_accent(&mut self, chr: &str) -> String {
        let inner = self.parse_group();
        format!(
            "<m:acc><m:accPr><m:chr m:val=\"{}\"/></m:accPr><m:e>{inner}</m:e></m:acc>",
            xml_escape(chr)
        )
    }

    fn consume_delim(&mut self) -> String {
        match self.next() {
            Some(Tok::Char('.')) => String::new(),
            Some(Tok::Char(c)) => c.to_string(),
            Some(Tok::LBracket) => "[".to_owned(),
            Some(Tok::RBracket) => "]".to_owned(),
            Some(Tok::Cmd(c)) => match c.as_str() {
                "{" | "lbrace" => "{".to_owned(),
                "}" | "rbrace" => "}".to_owned(),
                "|" | "Vert" => "\u{2016}".to_owned(),
                "langle" => "\u{27E8}".to_owned(),
                "rangle" => "\u{27E9}".to_owned(),
                "lfloor" => "\u{230A}".to_owned(),
                "rfloor" => "\u{230B}".to_owned(),
                "lceil" => "\u{2308}".to_owned(),
                "rceil" => "\u{2309}".to_owned(),
                _ => c,
            },
            _ => String::new(),
        }
    }

    fn parse_environment(&mut self, env: &str) -> String {
        let mut rows: Vec<Vec<String>> = vec![vec![String::new()]];
        while let Some(tok) = self.peek() {
            match tok {
                Tok::Cmd(c) if c == "end" => {
                    self.skip_spaces();
                    self.pos += 1;
                    let _ = self.parse_raw_group_text();
                    break;
                }
                Tok::Amp => {
                    self.skip_spaces();
                    self.pos += 1;
                    if let Some(row) = rows.last_mut() {
                        row.push(String::new());
                    }
                }
                Tok::BackslashBackslash => {
                    self.skip_spaces();
                    self.pos += 1;
                    rows.push(vec![String::new()]);
                }
                _ => {
                    let atom = self.parse_atom_with_scripts();
                    if let Some(row) = rows.last_mut()
                        && let Some(cell) = row.last_mut()
                    {
                        cell.push_str(&atom);
                    }
                }
            }
        }
        // Drop trailing completely empty row after final `\\`
        if rows.len() > 1 && rows.last().is_some_and(|r| r.iter().all(|c| c.is_empty())) {
            rows.pop();
        }
        let mut m_xml = String::from("<m:m>");
        for row in rows {
            m_xml.push_str("<m:mr>");
            for cell in row {
                m_xml.push_str("<m:e>");
                m_xml.push_str(&cell);
                m_xml.push_str("</m:e>");
            }
            m_xml.push_str("</m:mr>");
        }
        m_xml.push_str("</m:m>");

        match env {
            "pmatrix" => wrap_delim("(", ")", &m_xml),
            "bmatrix" => wrap_delim("[", "]", &m_xml),
            "Bmatrix" => wrap_delim("{", "}", &m_xml),
            "vmatrix" => wrap_delim("|", "|", &m_xml),
            "Vmatrix" => wrap_delim("\u{2016}", "\u{2016}", &m_xml),
            "cases" => wrap_delim("{", "", &m_xml),
            _ => m_xml,
        }
    }
}

fn parse_omml_seq(latex: &str) -> String {
    let toks = tokenize(latex);
    let mut parser = Parser::new(toks);
    parser.parse_all()
}

fn wrap_delim(open: &str, close: &str, inner: &str) -> String {
    format!(
        "<m:d><m:dPr><m:begChr m:val=\"{}\"/><m:endChr m:val=\"{}\"/></m:dPr><m:e>{inner}</m:e></m:d>",
        xml_escape(open),
        xml_escape(close)
    )
}

fn omml_run(text: &str, normal: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    let rpr = if normal {
        "<m:rPr><m:nor/></m:rPr>"
    } else {
        ""
    };
    format!(
        "<m:r>{rpr}<m:t xml:space=\"preserve\">{}</m:t></m:r>",
        xml_escape(text)
    )
}

fn omml_styled_run(text: &str, sty: &str, normal: bool) -> String {
    if text.is_empty() {
        return String::new();
    }
    let nor = if normal { "<m:nor/>" } else { "" };
    format!(
        "<m:r><m:rPr>{nor}<m:sty m:val=\"{sty}\"/></m:rPr><m:t xml:space=\"preserve\">{}</m:t></m:r>",
        xml_escape(text)
    )
}

fn to_double_struck(s: &str) -> String {
    s.chars()
        .map(|c| match c {
            'C' => '\u{2102}',
            'H' => '\u{210D}',
            'N' => '\u{2115}',
            'P' => '\u{2119}',
            'Q' => '\u{211A}',
            'R' => '\u{211D}',
            'Z' => '\u{2124}',
            other => other,
        })
        .collect()
}

fn nary_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        "sum" => "\u{2211}",
        "prod" => "\u{220F}",
        "coprod" => "\u{2210}",
        "int" => "\u{222B}",
        "iint" => "\u{222C}",
        "iiint" => "\u{222D}",
        "oint" => "\u{222E}",
        "bigcup" => "\u{22C3}",
        "bigcap" => "\u{22C2}",
        "bigoplus" => "\u{2A01}",
        "bigotimes" => "\u{2A02}",
        _ => return None,
    })
}

fn latex_symbol(cmd: &str) -> Option<&'static str> {
    Some(match cmd {
        // Lowercase Greek
        "alpha" => "\u{03B1}",
        "beta" => "\u{03B2}",
        "gamma" => "\u{03B3}",
        "delta" => "\u{03B4}",
        "epsilon" | "varepsilon" => "\u{03B5}",
        "zeta" => "\u{03B6}",
        "eta" => "\u{03B7}",
        "theta" | "vartheta" => "\u{03B8}",
        "iota" => "\u{03B9}",
        "kappa" => "\u{03BA}",
        "lambda" => "\u{03BB}",
        "mu" => "\u{03BC}",
        "nu" => "\u{03BD}",
        "xi" => "\u{03BE}",
        "pi" | "varpi" => "\u{03C0}",
        "rho" | "varrho" => "\u{03C1}",
        "sigma" | "varsigma" => "\u{03C3}",
        "tau" => "\u{03C4}",
        "upsilon" => "\u{03C5}",
        "phi" | "varphi" => "\u{03C6}",
        "chi" => "\u{03C7}",
        "psi" => "\u{03C8}",
        "omega" => "\u{03C9}",
        // Uppercase Greek
        "Gamma" => "\u{0393}",
        "Delta" => "\u{0394}",
        "Theta" => "\u{0398}",
        "Lambda" => "\u{039B}",
        "Xi" => "\u{039E}",
        "Pi" => "\u{03A0}",
        "Sigma" => "\u{03A3}",
        "Upsilon" => "\u{03A5}",
        "Phi" => "\u{03A6}",
        "Psi" => "\u{03A8}",
        "Omega" => "\u{03A9}",
        // Operators & relations
        "pm" => "\u{00B1}",
        "mp" => "\u{2213}",
        "times" => "\u{00D7}",
        "div" => "\u{00F7}",
        "cdot" => "\u{22C5}",
        "ast" => "\u{2217}",
        "star" => "\u{22C6}",
        "circ" => "\u{2218}",
        "bullet" => "\u{2022}",
        "oplus" => "\u{2295}",
        "otimes" => "\u{2297}",
        "le" | "leq" => "\u{2264}",
        "ge" | "geq" => "\u{2265}",
        "ne" | "neq" => "\u{2260}",
        "approx" => "\u{2248}",
        "equiv" => "\u{2261}",
        "sim" => "\u{223C}",
        "simeq" => "\u{2243}",
        "cong" => "\u{2245}",
        "propto" => "\u{221D}",
        "ll" => "\u{226A}",
        "gg" => "\u{226B}",
        "in" => "\u{2208}",
        "notin" => "\u{2209}",
        "ni" => "\u{220B}",
        "subset" => "\u{2282}",
        "supset" => "\u{2283}",
        "subseteq" => "\u{2286}",
        "supseteq" => "\u{2287}",
        "cup" => "\u{222A}",
        "cap" => "\u{2229}",
        "emptyset" | "varnothing" => "\u{2205}",
        "infty" => "\u{221E}",
        "partial" => "\u{2202}",
        "nabla" => "\u{2207}",
        "forall" => "\u{2200}",
        "exists" => "\u{2203}",
        "neg" | "lnot" => "\u{00AC}",
        "land" | "wedge" => "\u{2227}",
        "lor" | "vee" => "\u{2228}",
        "implies" | "Rightarrow" => "\u{21D2}",
        "Leftarrow" => "\u{21D0}",
        "iff" | "Leftrightarrow" => "\u{21D4}",
        "to" | "rightarrow" => "\u{2192}",
        "leftarrow" => "\u{2190}",
        "leftrightarrow" => "\u{2194}",
        "mapsto" => "\u{21A6}",
        "uparrow" => "\u{2191}",
        "downarrow" => "\u{2193}",
        "ldots" | "dots" => "\u{2026}",
        "cdots" => "\u{22EF}",
        "vdots" => "\u{22EE}",
        "ddots" => "\u{22F1}",
        "perp" => "\u{22A5}",
        "parallel" => "\u{2225}",
        "angle" => "\u{2220}",
        "triangle" => "\u{25B3}",
        "therefore" => "\u{2234}",
        "because" => "\u{2235}",
        "prime" => "\u{2032}",
        "degree" => "\u{00B0}",
        "hbar" => "\u{210F}",
        "ell" => "\u{2113}",
        "Re" => "\u{211C}",
        "Im" => "\u{2111}",
        _ => return None,
    })
}
