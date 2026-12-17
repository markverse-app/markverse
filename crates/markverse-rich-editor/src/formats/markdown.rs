//! Markdown (CommonMark with GFM's strikethrough, tables and task lists), read with
//! the `markdown` crate's syntax tree and written as prosemirror-markdown
//! writes: escaped text, marks opened and closed around runs, whitespace
//! moved outside delimiters, fences longer than the code's backtick runs.
//!
//! Tables (the schema's types with table roles, `tables::table_role`)
//! read from GFM pipe tables, the first row as header cells, and from
//! HTML `<table>` blocks. A table GFM can express (a header row of header
//! cells, no merged cells, each cell one paragraph without line breaks)
//! is written as a pipe table; any other is written as its HTML, which
//! reads back as it was.

use std::{cell::Cell, collections::BTreeSet};

use markdown::mdast;
use serde_json::Value;

use super::{DocFormat, DomParser, DomSerializer, FormatError, ParseOptions};
use crate::{
    mdast_tree::{Mdast, plain_text},
    model::{Attrs, Fragment, Mark, Node, Schema},
    tables::{TableRole, colspan, rowspan, table_node_types, table_role},
};

/// The schema's names for what Markdown expresses. The defaults are the
/// starter schema's (`extensions::starter`); an app with other names maps
/// them here. A construct whose type the schema lacks reads as its text.
#[derive(Debug, Clone)]
#[non_exhaustive]
pub struct MarkdownNames {
    /// Paragraphs (`paragraph`).
    pub paragraph: String,
    /// Headings (`heading`), their level in [`Self::heading_level`].
    pub heading: String,
    /// The heading level attribute (`level`).
    pub heading_level: String,
    /// Block quotes (`blockquote`).
    pub blockquote: String,
    /// Fenced and indented code (`codeBlock`).
    pub code_block: String,
    /// The code block's language attribute (`language`).
    pub code_language: String,
    /// Thematic breaks (`horizontalRule`).
    pub horizontal_rule: String,
    /// Hard line breaks (`hardBreak`).
    pub hard_break: String,
    /// Images (`image`, attributes `src`, `alt`, `title`).
    pub image: String,
    /// Bullet lists (`bulletList`).
    pub bullet_list: String,
    /// Ordered lists (`orderedList`).
    pub ordered_list: String,
    /// The ordered list's first number attribute (`start`).
    pub list_start: String,
    /// List items (`listItem`).
    pub list_item: String,
    /// Strong emphasis (`bold`).
    pub strong: String,
    /// Emphasis (`italic`).
    pub emphasis: String,
    /// Code spans (`code`).
    pub code: String,
    /// Links (`link`, attributes `href`, `title`).
    pub link: String,
    /// Strikethrough (`strike`).
    pub strike: String,
    /// GFM task lists (`taskList`).
    pub task_list: String,
    /// Their items (`taskItem`).
    pub task_item: String,
    /// A task item's checked attribute (`checked`).
    pub task_checked: String,
    /// Highlights (`highlight`), written `==text==`.
    pub highlight: String,
    /// Underlines (`underline`), written `<u>text</u>`.
    pub underline: String,
    /// Inline text / background color (`textStyle`), written `<span style="...">text</span>`.
    pub text_style: String,
    /// Markdown kept as source (`raw`), written verbatim.
    pub raw: String,
}

impl Default for MarkdownNames {
    fn default() -> Self {
        Self {
            paragraph: "paragraph".into(),
            heading: "heading".into(),
            heading_level: "level".into(),
            blockquote: "blockquote".into(),
            code_block: "codeBlock".into(),
            code_language: "language".into(),
            horizontal_rule: "horizontalRule".into(),
            hard_break: "hardBreak".into(),
            image: "image".into(),
            bullet_list: "bulletList".into(),
            ordered_list: "orderedList".into(),
            list_start: "start".into(),
            list_item: "listItem".into(),
            strong: "bold".into(),
            emphasis: "italic".into(),
            code: "code".into(),
            link: "link".into(),
            strike: "strike".into(),
            task_list: "taskList".into(),
            task_item: "taskItem".into(),
            task_checked: "checked".into(),
            highlight: "highlight".into(),
            underline: "underline".into(),
            text_style: "textStyle".into(),
            raw: "raw".into(),
        }
    }
}

impl MarkdownNames {
    fn node_names(&self) -> [&str; 12] {
        [
            &self.paragraph,
            &self.heading,
            &self.blockquote,
            &self.code_block,
            &self.horizontal_rule,
            &self.hard_break,
            &self.image,
            &self.bullet_list,
            &self.ordered_list,
            &self.list_item,
            &self.task_list,
            &self.task_item,
        ]
    }

    fn mark_names(&self) -> [&str; 8] {
        [
            &self.strong,
            &self.emphasis,
            &self.code,
            &self.link,
            &self.highlight,
            &self.underline,
            &self.text_style,
            &self.raw,
        ]
    }
}

/// Documents as Markdown, mapped to the schema by [`MarkdownNames`].
#[derive(Debug, Clone, Default)]
#[non_exhaustive]
pub struct MarkdownFormat {
    /// The schema's names for Markdown's constructs.
    pub names: MarkdownNames,
}

impl MarkdownFormat {
    /// A format with the schema's own names.
    pub fn new(names: MarkdownNames) -> Self {
        Self { names }
    }

    /// The node and mark types in `doc` that Markdown cannot express, by
    /// name, sorted: what writing `doc` loses besides attributes Markdown
    /// has no syntax for and whitespace it collapses.
    pub fn losses(&self, doc: &Node) -> Vec<String> {
        let mut lost = BTreeSet::new();
        self.collect_losses(doc, &mut lost);
        lost.into_iter().collect()
    }

    fn collect_losses(&self, node: &Node, lost: &mut BTreeSet<String>) {
        for i in 0..node.child_count() {
            let child = node.child(i);
            let name = child.ty().name();
            // Tables are written as GFM tables or as HTML.
            let in_table = table_role(child.ty()).is_some();
            if !child.is_text() && !in_table && !self.names.node_names().contains(&name) {
                lost.insert(name.to_string());
            }
            for mark in child.marks() {
                let m = mark.ty.name();
                if !self.names.mark_names().contains(&m) && m != self.names.strike {
                    lost.insert(m.to_string());
                }
            }
            self.collect_losses(child, lost);
        }
    }
}

impl MarkdownFormat {
    /// Writes blocks (or inline content, as one paragraph) as Markdown,
    /// without a trailing newline: what a copied slice puts on the
    /// clipboard.
    pub fn serialize_fragment(&self, fragment: &Fragment) -> String {
        self.writer(false).fragment(fragment)
    }

    /// Writes one block as Markdown, without a trailing newline. `minimal`
    /// escapes only what would otherwise read as syntax where it stands;
    /// the result must be checked by reading it back (see
    /// [`Self::parse_blocks`]), while the default escaping always reads
    /// back as the same text.
    pub fn serialize_block(&self, node: &Node, minimal: bool) -> String {
        self.writer(minimal).block(node)
    }

    fn writer(&self, minimal: bool) -> Writer<'_> {
        Writer {
            names: &self.names,
            minimal,
        }
    }

    /// Reads Markdown as [`DocFormat::parse`] does, with the source range
    /// of each top-level construct and how many of the document's blocks it
    /// became (none for an empty document's placeholder paragraph).
    pub fn parse_blocks(
        &self,
        schema: &Schema,
        input: &str,
    ) -> Result<(Node, Vec<BlockSpan>), FormatError> {
        let root = markdown::to_mdast(input, &parse_options())
            .map(Mdast)
            .map_err(|e| FormatError::Markdown(e.to_string()))?;
        let children = root.children().map(Vec::as_slice).unwrap_or(&[]);
        let reader = Reader {
            schema,
            names: &self.names,
            depth: Cell::new(1),
            source: input,
            definitions: collect_definitions(children),
        };
        let mut blocks = Vec::new();
        let mut spans = Vec::new();
        for node in children {
            let before = blocks.len();
            reader.block(node, &mut blocks)?;
            if let Some(position) = node.position() {
                spans.push(BlockSpan {
                    nodes: blocks.len() - before,
                    range: position.start.offset..position.end.offset,
                });
            }
        }
        if blocks.is_empty() {
            blocks.push(reader.node(&self.names.paragraph, Attrs::new(), Vec::new())?);
        }
        let top = schema.top_node_type();
        let doc = reader.node(top.name(), Attrs::new(), blocks)?;
        doc.check()
            .map_err(|e| FormatError::Schema(e.to_string()))?;
        Ok((doc, spans))
    }

    /// Reads Markdown into the blocks of a document of `schema`.
    pub fn parse_fragment(&self, schema: &Schema, input: &str) -> Result<Fragment, FormatError> {
        Ok(self.parse(schema, input)?.content().clone())
    }
}

impl DocFormat for MarkdownFormat {
    type Error = FormatError;

    fn parse(&self, schema: &Schema, input: &str) -> Result<Node, FormatError> {
        self.parse_blocks(schema, input).map(|(doc, _)| doc)
    }

    fn serialize(&self, doc: &Node) -> Result<String, FormatError> {
        let writer = self.writer(false);
        let mut out = writer.blocks(doc);
        if !out.is_empty() {
            out.push('\n');
        }
        Ok(out)
    }

    fn is_lossless_for(&self, schema: &Schema) -> bool {
        // Underlines, custom nodes and attributes beyond those mapped have
        // no Markdown syntax; a schema without any of them still loses
        // empty paragraphs and leading whitespace, which Markdown
        // collapses, so no schema is lossless.
        let _ = schema;
        false
    }
}

/// One top-level construct of a Markdown source: its byte range and how
/// many blocks of the document it was read as.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct BlockSpan {
    /// The document blocks it became, in order after the previous span's.
    pub nodes: usize,
    /// Its bytes in the source read.
    pub range: std::ops::Range<usize>,
}

/// CommonMark with GFM, front matter and math: what the source view also
/// recognizes, so neither view reads the other's syntax as text.
fn parse_options() -> markdown::ParseOptions {
    markdown::ParseOptions {
        constructs: markdown::Constructs {
            frontmatter: true,
            math_flow: true,
            math_text: true,
            ..markdown::Constructs::gfm()
        },
        ..markdown::ParseOptions::gfm()
    }
}

/// Link definitions by identifier: their URL and title. Walked without
/// recursion, as deeply nested input must not run the stack out.
fn collect_definitions(
    nodes: &[mdast::Node],
) -> std::collections::HashMap<String, (String, Option<String>)> {
    let mut found = std::collections::HashMap::new();
    let mut stack: Vec<&mdast::Node> = nodes.iter().rev().collect();
    while let Some(node) = stack.pop() {
        if let mdast::Node::Definition(d) = node {
            found
                .entry(d.identifier.clone())
                .or_insert_with(|| (d.url.clone(), d.title.clone()));
        } else if let Some(children) = node.children() {
            stack.extend(children.iter().rev());
        }
    }
    found
}

/// Reads mdast into the schema's nodes.
struct Reader<'a> {
    schema: &'a Schema,
    names: &'a MarkdownNames,
    /// How many `blocks` / `inlines` are being read around the current
    /// node ([`MAX_DEPTH`]).
    depth: Cell<usize>,
    /// The source read, for constructs kept as their text.
    source: &'a str,
    /// Link definitions, for reference links' URLs.
    definitions: std::collections::HashMap<String, (String, Option<String>)>,
}

/// How deep blocks and inline content are read: deeper content is its text.
/// The tree is read recursively, so without a bound a paste of thousands of
/// nested quotes or lists ran the stack out (`TextView` bounds it the same
/// way).
const MAX_DEPTH: usize = 64;

impl<'a> Reader<'a> {
    fn has_node(&self, name: &str) -> bool {
        self.schema.node_type(name).is_some()
    }

    fn node(&self, name: &str, attrs: Attrs, content: Vec<Node>) -> Result<Node, FormatError> {
        self.schema
            .node(name, Some(attrs), Fragment::from(content), Vec::new())
            .map_err(|e| FormatError::Schema(e.to_string()))
    }

    fn mark(&self, name: &str, attrs: Attrs) -> Option<Mark> {
        self.schema.mark_type(name)?;
        self.schema.mark(name, Some(attrs)).ok()
    }

    // Whether the schema's paragraphs have `textAlign`.
    fn aligns_paragraphs(&self) -> bool {
        self.schema
            .node_type(&self.names.paragraph)
            .is_some_and(|t| t.spec().attrs.iter().any(|(name, _)| name == TEXT_ALIGN))
    }

    fn paragraph(&self, inline: Vec<Node>) -> Result<Node, FormatError> {
        self.node(&self.names.paragraph, Attrs::new(), inline)
    }

    /// The source a node was read from.
    fn slice(&self, node: &mdast::Node) -> Option<&'a str> {
        let position = node.position()?;
        self.source.get(position.start.offset..position.end.offset)
    }

    /// A block kept as its source: a code block marked `raw` with `kind`,
    /// or a paragraph of the text where the schema has no code blocks.
    fn raw_block(&self, kind: &str, language: &str, text: &str) -> Result<Node, FormatError> {
        let n = self.names;
        let content = self.text(text, Vec::new());
        if self.has_node(&n.code_block) {
            let mut attrs = Attrs::new();
            attrs.insert(n.code_language.clone(), Value::from(language));
            attrs.insert(RAW.into(), Value::from(kind));
            self.node(&n.code_block, attrs, content)
        } else {
            self.paragraph(content)
        }
    }

    /// Inline source kept verbatim under the `raw` mark.
    fn raw_inline(&self, kind: &str, text: &str, marks: &[Mark], out: &mut Vec<Node>) {
        let mut attrs = Attrs::new();
        attrs.insert("kind".into(), Value::from(kind));
        let marks = self.with_mark(marks, &self.names.raw, attrs);
        out.extend(self.text(text, marks));
    }

    /// Text, with `==highlights==` (not written with escapes) marked.
    fn text_with_highlights(
        &self,
        node: &mdast::Node,
        value: &str,
        marks: &[Mark],
        out: &mut Vec<Node>,
    ) {
        let n = self.names;
        if !value.contains("==")
            || self.schema.mark_type(&n.highlight).is_none()
            || self.slice(node) != Some(value)
        {
            out.extend(self.text(value, marks.to_vec()));
            return;
        }
        let highlighted = self.with_mark(marks, &n.highlight, Attrs::new());
        let mut rest = value;
        while let Some((before, inner, after)) = split_highlight(rest) {
            out.extend(self.text(before, marks.to_vec()));
            out.extend(self.text(inner, highlighted.clone()));
            rest = after;
        }
        out.extend(self.text(rest, marks.to_vec()));
    }

    fn blocks(&self, nodes: &[mdast::Node]) -> Result<Vec<Node>, FormatError> {
        if self.depth.get() >= MAX_DEPTH {
            let text = plain_text(nodes);
            let inline = self.text(text.trim(), Vec::new());
            return Ok(vec![self.paragraph(inline)?]);
        }
        self.depth.set(self.depth.get() + 1);
        let mut out = Vec::new();
        let read = nodes.iter().try_for_each(|node| self.block(node, &mut out));
        self.depth.set(self.depth.get() - 1);
        read.map(|()| out)
    }

    fn block(&self, node: &mdast::Node, out: &mut Vec<Node>) -> Result<(), FormatError> {
        let n = self.names;
        match node {
            mdast::Node::Paragraph(p) => {
                let inline = self.inlines(&p.children, &[]);
                out.push(self.paragraph(inline)?);
            }
            mdast::Node::Heading(h) => {
                let inline = self.inlines(&h.children, &[]);
                if self.has_node(&n.heading) {
                    let mut attrs = Attrs::new();
                    attrs.insert(n.heading_level.clone(), Value::from(h.depth));
                    out.push(self.node(&n.heading, attrs, inline)?);
                } else {
                    out.push(self.paragraph(inline)?);
                }
            }
            mdast::Node::Blockquote(q) => {
                let inner = self.blocks(&q.children)?;
                if self.has_node(&n.blockquote) {
                    out.push(self.node(&n.blockquote, Attrs::new(), inner)?);
                } else {
                    out.extend(inner);
                }
            }
            mdast::Node::Code(c) => {
                let text = self.text(&c.value, Vec::new());
                if self.has_node(&n.code_block) {
                    let mut attrs = Attrs::new();
                    if let Some(lang) = &c.lang {
                        attrs.insert(n.code_language.clone(), Value::from(lang.as_str()));
                    }
                    if let Some(meta) = &c.meta
                        && !meta.is_empty()
                    {
                        attrs.insert("meta".into(), Value::from(meta.as_str()));
                    }
                    if let Some(pos) = &c.position
                        && let Some(slice) = self.source.get(pos.start.offset..pos.end.offset)
                        && slice.trim_start().starts_with('~')
                    {
                        attrs.insert("fence".into(), Value::from("~"));
                    }
                    out.push(self.node(&n.code_block, attrs, text)?);
                } else {
                    out.push(self.paragraph(text)?);
                }
            }
            mdast::Node::ThematicBreak(_) => {
                if self.has_node(&n.horizontal_rule) {
                    out.push(self.node(&n.horizontal_rule, Attrs::new(), Vec::new())?);
                }
            }
            mdast::Node::List(l) => {
                let (name, attrs) = if l.ordered {
                    let mut attrs = Attrs::new();
                    attrs.insert(n.list_start.clone(), Value::from(l.start.unwrap_or(1)));
                    if let Some(pos) = &l.position
                        && let Some(slice) = self.source.get(pos.start.offset..pos.end.offset)
                    {
                        let after_digits = slice
                            .trim_start()
                            .trim_start_matches(|ch: char| ch.is_ascii_digit());
                        if after_digits.starts_with(')') {
                            attrs.insert("delimiter".into(), Value::from(")"));
                        }
                    }
                    (&n.ordered_list, attrs)
                } else {
                    let mut attrs = Attrs::new();
                    if let Some(pos) = &l.position
                        && let Some(slice) = self.source.get(pos.start.offset..pos.end.offset)
                    {
                        match slice.trim_start().chars().next() {
                            Some('*') => {
                                attrs.insert("marker".into(), Value::from("*"));
                            }
                            Some('+') => {
                                attrs.insert("marker".into(), Value::from("+"));
                            }
                            _ => {}
                        }
                    }
                    (&n.bullet_list, attrs)
                };
                let tasks =
                    !l.ordered && self.has_node(&n.task_list) && self.has_node(&n.task_item);
                if self.has_node(name) && self.has_node(&n.list_item) {
                    // GFM task items (`- [x]`) make a task list; a run of
                    // them inside a bullet list splits it there.
                    let mut run: Option<bool> = None;
                    let mut items = Vec::new();
                    for item in &l.children {
                        let checked = match item {
                            mdast::Node::ListItem(i) if tasks => i.checked,
                            _ => None,
                        };
                        if run.is_some_and(|task| task != checked.is_some()) {
                            let list = if run == Some(true) {
                                &n.task_list
                            } else {
                                name
                            };
                            out.push(self.node(list, attrs.clone(), std::mem::take(&mut items))?);
                        }
                        run = Some(checked.is_some());
                        let children = item.children().map(Vec::as_slice).unwrap_or(&[]);
                        let mut inner = self.blocks(children)?;
                        if inner.is_empty() {
                            inner.push(self.paragraph(Vec::new())?);
                        }
                        items.push(match checked {
                            Some(done) => {
                                let mut a = Attrs::new();
                                a.insert(n.task_checked.clone(), Value::Bool(done));
                                self.node(&n.task_item, a, inner)?
                            }
                            None => self.node(&n.list_item, Attrs::new(), inner)?,
                        });
                    }
                    let list = if run == Some(true) {
                        &n.task_list
                    } else {
                        name
                    };
                    out.push(self.node(list, attrs, items)?);
                } else {
                    for item in &l.children {
                        out.extend(self.blocks(item.children().map(Vec::as_slice).unwrap_or(&[]))?);
                    }
                }
            }
            mdast::Node::Table(t) if table_node_types(self.schema).is_some() => {
                out.push(self.table(t)?);
            }
            mdast::Node::Html(h)
                if !h.value.contains('\n')
                    && is_html_table(&h.value)
                    && table_node_types(self.schema).is_some() =>
            {
                // A table written as HTML: read with the schema's rules.
                let parsed =
                    DomParser::from_schema(self.schema).parse(&h.value, &ParseOptions::default());
                for i in 0..parsed.child_count() {
                    out.push(parsed.child(i).clone());
                }
            }
            mdast::Node::Html(h)
                if self.has_node(&n.image)
                    && let Some(attrs) = parse_html_image(&h.value)
                    && let Ok(img) =
                        self.schema
                            .node(&n.image, Some(attrs), Fragment::empty(), Vec::new()) =>
            {
                out.push(self.paragraph(vec![img])?);
            }
            mdast::Node::Html(h) => {
                out.push(self.raw_block("html", "html", &h.value)?);
            }
            mdast::Node::Yaml(y) => {
                out.push(self.raw_block("frontmatter", "yaml", &y.value)?);
            }
            mdast::Node::Math(m) => {
                out.push(self.raw_block("math", "latex", &m.value)?);
            }
            mdast::Node::Definition(d) => {
                // Top-level definitions keep their source; nested ones
                // (whose source has container markers) are rewritten.
                let text = match self.slice(node) {
                    Some(source) if self.depth.get() == 1 => source.to_owned(),
                    _ => {
                        let label = d.label.as_deref().unwrap_or(&d.identifier);
                        format!(
                            "[{label}]: {}",
                            destination(&d.url, d.title.as_deref().unwrap_or(""))
                        )
                    }
                };
                out.push(self.raw_block("definition", "markdown", &text)?);
            }
            mdast::Node::FootnoteDefinition(_)
                if self.depth.get() == 1
                    && let Some(source) = self.slice(node) =>
            {
                out.push(self.raw_block("footnote", "markdown", source)?);
            }
            other => match other.children() {
                // Containers the schema does not know (tables, footnotes)
                // keep their blocks; what has no children keeps its text.
                Some(children) if children.iter().any(is_block) => {
                    out.extend(self.blocks(children)?);
                }
                _ => {
                    let inline = self.inlines(std::slice::from_ref(other), &[]);
                    if !inline.is_empty() {
                        out.push(self.paragraph(inline)?);
                    }
                }
            },
        }
        Ok(())
    }

    // A GFM table: its first row of header cells, each cell a paragraph,
    // rows short of the header's cells filled with empty ones.
    fn table(&self, table: &mdast::Table) -> Result<Node, FormatError> {
        let Some(types) = table_node_types(self.schema) else {
            return Err(FormatError::Schema("the schema has no tables".into()));
        };
        let width = table.align.len().max(1);
        let make = |e: crate::model::SchemaError| FormatError::Schema(e.to_string());
        let mut rows = Vec::new();
        for (i, row) in table.children.iter().enumerate() {
            let ty = if i == 0 {
                &types.header_cell
            } else {
                &types.cell
            };
            let cells_in = row.children().map(Vec::as_slice).unwrap_or(&[]);
            let mut cells = Vec::new();
            for j in 0..width {
                let inline = match cells_in.get(j) {
                    Some(cell) => {
                        self.inlines(cell.children().map(Vec::as_slice).unwrap_or(&[]), &[])
                    }
                    None => Vec::new(),
                };
                // A column's alignment (`:---:`) is its paragraphs'
                // `textAlign`, where the schema has it.
                let mut attrs = Attrs::new();
                if let Some(align) = table.align.get(j).and_then(|a| match a {
                    mdast::AlignKind::Left => Some("left"),
                    mdast::AlignKind::Center => Some("center"),
                    mdast::AlignKind::Right => Some("right"),
                    mdast::AlignKind::None => None,
                }) && self.aligns_paragraphs()
                {
                    attrs.insert(TEXT_ALIGN.into(), Value::from(align));
                }
                let paragraph = self.node(&self.names.paragraph, attrs, inline)?;
                cells.push(
                    ty.create(None, Fragment::from(vec![paragraph]), Vec::new())
                        .map_err(make)?,
                );
            }
            rows.push(
                types
                    .row
                    .create(None, Fragment::from(cells), Vec::new())
                    .map_err(make)?,
            );
        }
        types
            .table
            .create(None, Fragment::from(rows), Vec::new())
            .map_err(make)
    }

    fn text(&self, text: &str, marks: Vec<Mark>) -> Vec<Node> {
        if text.is_empty() {
            Vec::new()
        } else {
            vec![self.schema.text(text, marks)]
        }
    }

    fn inlines(&self, nodes: &[mdast::Node], marks: &[Mark]) -> Vec<Node> {
        if self.depth.get() >= MAX_DEPTH {
            return self.text(&plain_text(nodes), marks.to_vec());
        }
        self.depth.set(self.depth.get() + 1);
        let mut out = Vec::new();
        let n = self.names;
        let mut stack: Vec<(InlineHtmlMark, Vec<Mark>)> = Vec::new();
        let mut current = marks.to_vec();
        for (idx, node) in nodes.iter().enumerate() {
            if let mdast::Node::Html(h) = node {
                let trimmed = h.value.trim();
                if is_open_u_tag(trimmed)
                    && self.schema.mark_type(&n.underline).is_some()
                    && has_matching_close_tag(&nodes[idx + 1..], InlineHtmlMark::Underline)
                {
                    stack.push((InlineHtmlMark::Underline, current.clone()));
                    current = self.with_mark(&current, &n.underline, Attrs::new());
                    continue;
                }
                if is_close_u_tag(trimmed)
                    && stack
                        .last()
                        .is_some_and(|(k, _)| *k == InlineHtmlMark::Underline)
                {
                    if let Some((_, prev)) = stack.pop() {
                        current = prev;
                    }
                    continue;
                }
                if let Some(attrs) = parse_open_span_style(trimmed)
                    && self.schema.mark_type(&n.text_style).is_some()
                    && has_matching_close_tag(&nodes[idx + 1..], InlineHtmlMark::SpanStyle)
                {
                    stack.push((InlineHtmlMark::SpanStyle, current.clone()));
                    current = self.with_mark(&current, &n.text_style, attrs);
                    continue;
                }
                if is_close_span_tag(trimmed)
                    && stack
                        .last()
                        .is_some_and(|(k, _)| *k == InlineHtmlMark::SpanStyle)
                {
                    if let Some((_, prev)) = stack.pop() {
                        current = prev;
                    }
                    continue;
                }
            }
            self.inline(node, &current, &mut out);
        }
        self.depth.set(self.depth.get() - 1);
        out
    }

    fn with_mark(&self, marks: &[Mark], name: &str, attrs: Attrs) -> Vec<Mark> {
        match self.mark(name, attrs) {
            Some(mark) => mark.add_to_set(marks),
            None => marks.to_vec(),
        }
    }

    fn inline(&self, node: &mdast::Node, marks: &[Mark], out: &mut Vec<Node>) {
        let n = self.names;
        match node {
            mdast::Node::Text(t) => self.text_with_highlights(node, &t.value, marks, out),
            mdast::Node::Html(h) => {
                if self.has_node(&n.image)
                    && let Some(attrs) = parse_html_image(&h.value)
                    && let Ok(img) =
                        self.schema
                            .node(&n.image, Some(attrs), Fragment::empty(), marks.to_vec())
                {
                    out.push(img);
                } else {
                    self.raw_inline("html", &h.value, marks, out);
                }
            }
            mdast::Node::InlineMath(m) => {
                let source = self
                    .slice(node)
                    .map_or_else(|| format!("${}$", m.value), str::to_owned);
                // Accept `$$ ... $$` unconditionally (spaces inside display fences are valid LaTeX).
                // For single `$ ... $`, reject prices like `$5 and $10` while allowing
                // `$ \frac{a}{b} $` when unmistakable LaTeX syntax (`\`, `^`, `_`) is present.
                let next = node
                    .position()
                    .and_then(|p| self.source.get(p.end.offset..))
                    .and_then(|rest| rest.chars().next());
                let is_double =
                    source.starts_with("$$") && source.ends_with("$$") && source.len() >= 5;
                let has_tex_signal =
                    m.value.contains('\\') || m.value.contains('^') || m.value.contains('_');
                let math = !m.value.trim().is_empty()
                    && (is_double
                        || (!next.is_some_and(|c| c.is_ascii_digit())
                            && ((!m.value.starts_with(char::is_whitespace)
                                && !m.value.ends_with(char::is_whitespace))
                                || has_tex_signal)));
                if math {
                    self.raw_inline("math", &source, marks, out);
                } else {
                    out.extend(self.text(&source, marks.to_vec()));
                }
            }
            mdast::Node::FootnoteReference(f) => {
                let source = self
                    .slice(node)
                    .map_or_else(|| format!("[^{}]", f.identifier), str::to_owned);
                self.raw_inline("footnote", &source, marks, out);
            }
            mdast::Node::ImageReference(i) => {
                let source = self
                    .slice(node)
                    .map_or_else(|| format!("![{}]", i.alt), str::to_owned);
                self.raw_inline("image", &source, marks, out);
            }
            mdast::Node::LinkReference(l) => {
                let (url, title) = self
                    .definitions
                    .get(&l.identifier)
                    .cloned()
                    .unwrap_or_default();
                let kind = match l.reference_kind {
                    mdast::ReferenceKind::Full => "full",
                    mdast::ReferenceKind::Collapsed => "collapsed",
                    mdast::ReferenceKind::Shortcut => "shortcut",
                };
                let mut attrs = Attrs::new();
                attrs.insert("href".into(), Value::from(url.as_str()));
                attrs.insert("title".into(), title.map_or(Value::Null, Value::from));
                attrs.insert(
                    "reference".into(),
                    Value::from(l.label.as_deref().unwrap_or(&l.identifier)),
                );
                attrs.insert("referenceKind".into(), Value::from(kind));
                attrs.insert("referenceHref".into(), Value::from(url.as_str()));
                let marks = self.with_mark(marks, &n.link, attrs);
                out.extend(self.inlines(&l.children, &marks));
            }
            mdast::Node::InlineCode(c) => {
                let marks = self.with_mark(marks, &n.code, Attrs::new());
                out.extend(self.text(&c.value, marks));
            }
            mdast::Node::Strong(s) => {
                let marks = self.with_mark(marks, &n.strong, Attrs::new());
                out.extend(self.inlines(&s.children, &marks));
            }
            mdast::Node::Emphasis(e) => {
                let marks = self.with_mark(marks, &n.emphasis, Attrs::new());
                out.extend(self.inlines(&e.children, &marks));
            }
            mdast::Node::Delete(d) => {
                let marks = self.with_mark(marks, &n.strike, Attrs::new());
                out.extend(self.inlines(&d.children, &marks));
            }
            mdast::Node::Link(l) => {
                let mut attrs = Attrs::new();
                attrs.insert("href".into(), Value::from(l.url.as_str()));
                attrs.insert(
                    "title".into(),
                    l.title.as_deref().map_or(Value::Null, Value::from),
                );
                let marks = self.with_mark(marks, &n.link, attrs);
                out.extend(self.inlines(&l.children, &marks));
            }
            mdast::Node::Break(_) => {
                match self
                    .schema
                    .node(&n.hard_break, None, Fragment::empty(), marks.to_vec())
                {
                    Ok(node) if self.has_node(&n.hard_break) => out.push(node),
                    _ => out.extend(self.text("\n", marks.to_vec())),
                }
            }
            mdast::Node::Image(i) => {
                let mut attrs = Attrs::new();
                attrs.insert("src".into(), Value::from(i.url.as_str()));
                attrs.insert("alt".into(), Value::from(i.alt.as_str()));
                attrs.insert(
                    "title".into(),
                    i.title.as_deref().map_or(Value::Null, Value::from),
                );
                match self
                    .schema
                    .node(&n.image, Some(attrs), Fragment::empty(), marks.to_vec())
                {
                    Ok(node) if self.has_node(&n.image) => out.push(node),
                    _ => out.extend(self.text(&i.alt, marks.to_vec())),
                }
            }
            other => match other.children() {
                Some(children) => out.extend(self.inlines(children, marks)),
                None => out.extend(self.text(&other.to_string(), marks.to_vec())),
            },
        }
    }
}

// The paragraph attribute a table column's alignment reads and writes.
const TEXT_ALIGN: &str = "textAlign";

// The code block attribute naming Markdown kept as its source.
const RAW: &str = "raw";

/// The first `==highlight==` in `text`: what precedes it, its text and what
/// follows. Its text has no `=` and neither starts nor ends with white
/// space, as the `==text==` input rule makes it.
fn split_highlight(text: &str) -> Option<(&str, &str, &str)> {
    let mut from = 0;
    while let Some(open) = text[from..].find("==").map(|i| from + i) {
        let inner_start = open + 2;
        let rest = &text[inner_start..];
        if let Some(close) = rest.find('=') {
            let inner = &rest[..close];
            if rest[close..].starts_with("==")
                && !inner.is_empty()
                && !inner.starts_with(char::is_whitespace)
                && !inner.ends_with(char::is_whitespace)
            {
                let end = inner_start + close + 2;
                return Some((&text[..open], inner, &text[end..]));
            }
        }
        from = open + 1;
    }
    None
}

// An HTML block holding a table.
fn is_html_table(html: &str) -> bool {
    html.trim_start()
        .get(..6)
        .is_some_and(|start| start.eq_ignore_ascii_case("<table"))
}

fn extract_html_attr(tag: &str, name: &str) -> Option<String> {
    let lower = tag.to_ascii_lowercase();
    let bytes = lower.as_bytes();
    let needle = format!("{name}=");
    let mut pos = 0;
    while let Some(idx) = lower[pos..].find(&needle) {
        let abs = pos + idx;
        let boundary_ok =
            abs == 0 || bytes[abs - 1].is_ascii_whitespace() || bytes[abs - 1] == b'<';
        pos = abs + needle.len();
        if !boundary_ok {
            continue;
        }
        let rest = tag.get(pos..)?.trim_start();
        let (val, _) = if let Some(after_q) = rest.strip_prefix('"') {
            after_q.split_once('"')?
        } else if let Some(after_q) = rest.strip_prefix('\'') {
            after_q.split_once('\'')?
        } else {
            let end = rest
                .find(|c: char| c.is_ascii_whitespace() || c == '>' || c == '/')
                .unwrap_or(rest.len());
            (&rest[..end], "")
        };
        return Some(
            val.replace("&quot;", "\"")
                .replace("&amp;", "&")
                .replace("&lt;", "<")
                .replace("&gt;", ">"),
        );
    }
    None
}

/// Parse standard GitHub / MarkText / Typora HTML image blocks such as
/// `<p align="center"><img src="..." alt="..." width="480" /></p>` or `<img src="..." />`.
fn parse_html_image(html: &str) -> Option<Attrs> {
    let trimmed = html.trim();
    let lower = trimmed.to_ascii_lowercase();
    let img_start = lower.find("<img")?;
    let img_end_rel = lower[img_start..].find('>')?;
    let img_tag = &trimmed[img_start..=img_start + img_end_rel];

    // Only accept pure standalone image wrappers (no arbitrary extra text)
    let before = trimmed[..img_start].trim();
    let after = trimmed[img_start + img_end_rel + 1..].trim();
    let mut align: Option<String> = None;
    if !before.is_empty() || !after.is_empty() {
        let before_l = before.to_ascii_lowercase();
        let after_l = after.to_ascii_lowercase();
        let valid_p = before_l.starts_with("<p") && before_l.ends_with('>') && after_l == "</p>";
        let valid_div =
            before_l.starts_with("<div") && before_l.ends_with('>') && after_l == "</div>";
        if !valid_p && !valid_div {
            return None;
        }
        if let Some(a) = extract_html_attr(before, "align") {
            let al = a.trim().to_ascii_lowercase();
            if matches!(al.as_str(), "left" | "center" | "right") {
                align = Some(al);
            }
        }
    }

    let src = extract_html_attr(img_tag, "src")?;
    if src.trim().is_empty() {
        return None;
    }
    let alt = extract_html_attr(img_tag, "alt").unwrap_or_default();
    let title = extract_html_attr(img_tag, "title");
    if align.is_none()
        && let Some(a) = extract_html_attr(img_tag, "align")
    {
        let al = a.trim().to_ascii_lowercase();
        if matches!(al.as_str(), "left" | "center" | "right") {
            align = Some(al);
        }
    }
    let width = extract_html_attr(img_tag, "width")
        .and_then(|w| w.trim().trim_end_matches("px").parse::<u64>().ok());

    let mut attrs = Attrs::new();
    attrs.insert("src".into(), Value::String(src));
    attrs.insert("alt".into(), Value::String(alt));
    attrs.insert("title".into(), title.map_or(Value::Null, Value::String));
    if let Some(w) = width {
        attrs.insert("width".into(), Value::from(w));
    }
    if let Some(a) = align
        && a != "left"
    {
        attrs.insert("align".into(), Value::String(a));
    }
    Some(attrs)
}

fn escape_html_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

fn is_block(node: &mdast::Node) -> bool {
    matches!(
        node,
        mdast::Node::Paragraph(_)
            | mdast::Node::Heading(_)
            | mdast::Node::Blockquote(_)
            | mdast::Node::Code(_)
            | mdast::Node::List(_)
            | mdast::Node::ThematicBreak(_)
            | mdast::Node::Table(_)
            | mdast::Node::TableRow(_)
            | mdast::Node::TableCell(_)
    )
}

/// Writes documents as Markdown.
struct Writer<'a> {
    names: &'a MarkdownNames,
    /// Escape only what would read as syntax where it stands.
    minimal: bool,
}

impl Writer<'_> {
    /// A container's blocks, separated by blank lines.
    fn blocks(&self, node: &Node) -> String {
        self.fragment(node.content())
    }

    /// Blocks separated by blank lines, or inline content as one line.
    fn fragment(&self, fragment: &Fragment) -> String {
        if fragment.child_count() > 0 && fragment.child(0).is_inline() {
            return self.inline(fragment);
        }
        let mut parts = Vec::new();
        for i in 0..fragment.child_count() {
            parts.push(self.block(fragment.child(i)));
        }
        parts.join("\n\n")
    }

    fn block(&self, node: &Node) -> String {
        let n = self.names;
        let name = node.ty().name();
        if name == n.heading {
            let level = node
                .attrs()
                .get(&n.heading_level)
                .and_then(Value::as_u64)
                .unwrap_or(1)
                .clamp(1, 6);
            format!(
                "{} {}",
                "#".repeat(level as usize),
                self.inline(node.content())
            )
        } else if name == n.blockquote {
            prefix_lines(&self.blocks(node), "> ", ">")
        } else if name == n.code_block
            && let Some(kind) = node.attrs().get(RAW).and_then(Value::as_str)
        {
            let text = node.text_content();
            match kind {
                "frontmatter" => format!("---\n{text}\n---"),
                "math" => format!("$$\n{text}\n$$"),
                _ => text,
            }
        } else if name == n.code_block {
            let text = node.text_content();
            let fence_char = match node.attrs().get("fence").and_then(Value::as_str) {
                Some("~") => '~',
                _ => '`',
            };
            let fence: String =
                std::iter::repeat_n(fence_char, longest_run(&text, fence_char).max(2) + 1)
                    .collect();
            let lang = node
                .attrs()
                .get(&n.code_language)
                .and_then(Value::as_str)
                .unwrap_or("");
            let meta = node
                .attrs()
                .get("meta")
                .and_then(Value::as_str)
                .unwrap_or("");
            let info = match (lang.is_empty(), meta.is_empty()) {
                (false, false) => format!("{lang} {meta}"),
                (false, true) => lang.to_owned(),
                (true, false) => meta.to_owned(),
                (true, true) => String::new(),
            };
            format!("{fence}{info}\n{text}\n{fence}")
        } else if name == n.horizontal_rule {
            "---".into()
        } else if name == n.bullet_list || name == n.ordered_list || name == n.task_list {
            self.list(node, name == n.ordered_list)
        } else if table_role(node.ty()) == Some(TableRole::Table) {
            self.table(node)
        } else if node.is_textblock() {
            self.inline(node.content())
        } else if node.is_leaf() {
            String::new()
        } else {
            self.blocks(node)
        }
    }

    // A pipe table when GFM can express it, else the table's HTML (one
    // line, so it stays one HTML block).
    fn table(&self, table: &Node) -> String {
        match self.pipe_table(table) {
            Some(text) => text,
            None => DomSerializer::from_schema(table.ty().schema())
                .serialize_node(table)
                .replace('\n', " "),
        }
    }

    fn pipe_table(&self, table: &Node) -> Option<String> {
        let mut lines = Vec::new();
        let mut width = None;
        // Each column's alignment: its first row's cell's paragraph's.
        let mut aligns = Vec::new();
        for i in 0..table.child_count() {
            let row = table.child(i);
            let mut cells = Vec::new();
            for j in 0..row.child_count() {
                let cell = row.child(j);
                let header = table_role(cell.ty()) == Some(TableRole::HeaderCell);
                if header != (i == 0) || colspan(cell) != 1 || rowspan(cell) != 1 {
                    return None;
                }
                let paragraph = cell.first_child()?;
                if cell.child_count() != 1
                    || paragraph.ty().name() != self.names.paragraph
                    || (0..paragraph.child_count()).any(|k| {
                        let ch = paragraph.child(k);
                        !ch.is_text()
                            && ch.ty().name() != self.names.hard_break
                            && ch.ty().name() != self.names.image
                    })
                {
                    return None;
                }
                let text = self.inline_with_opts(paragraph.content(), true);
                if text.contains('\n') {
                    return None;
                }
                if i == 0 {
                    aligns.push(
                        match paragraph.attrs().get(TEXT_ALIGN).and_then(Value::as_str) {
                            Some("left") => ":---",
                            Some("center") => ":---:",
                            Some("right") => "---:",
                            _ => "---",
                        },
                    );
                }
                cells.push(escape_cell_pipes(&text));
            }
            match width {
                None => width = Some(cells.len()),
                Some(w) if w != cells.len() => return None,
                _ => {}
            }
            lines.push(format!("| {} |", cells.join(" | ")));
            if i == 0 {
                lines.push(format!("| {} |", aligns.join(" | ")));
            }
        }
        (width? > 0).then(|| lines.join("\n"))
    }

    fn list(&self, node: &Node, ordered: bool) -> String {
        let start = node
            .attrs()
            .get(&self.names.list_start)
            .and_then(Value::as_u64)
            .unwrap_or(1);
        let delimiter = node
            .attrs()
            .get("delimiter")
            .and_then(Value::as_str)
            .filter(|d| *d == ")")
            .unwrap_or(".");
        let bullet = node
            .attrs()
            .get("marker")
            .and_then(Value::as_str)
            .filter(|m| matches!(*m, "*" | "+" | "-"))
            .unwrap_or("-");
        // A list whose items are one block each is tight; otherwise loose,
        // so items' paragraphs read back as such either way.
        let tight = (0..node.child_count()).all(|i| node.child(i).child_count() <= 1);
        let mut items = Vec::new();
        for i in 0..node.child_count() {
            let child = node.child(i);
            let marker = if ordered {
                format!("{}{delimiter} ", start + i as u64)
            } else {
                format!("{bullet} ")
            };
            let indent = " ".repeat(marker.len());
            let marker = if child.ty().name() == self.names.task_item {
                let done = child
                    .attrs()
                    .get(&self.names.task_checked)
                    .and_then(Value::as_bool)
                    == Some(true);
                format!("{marker}[{}] ", if done { 'x' } else { ' ' })
            } else {
                marker
            };
            let body = self.blocks(node.child(i));
            let mut item = String::new();
            for (j, line) in body.split('\n').enumerate() {
                if j == 0 {
                    item.push_str(&marker);
                } else {
                    item.push('\n');
                    if !line.is_empty() {
                        item.push_str(&indent);
                    }
                }
                item.push_str(line);
            }
            items.push(item);
        }
        items.join(if tight { "\n" } else { "\n\n" })
    }

    /// A textblock's inline content with its marks.
    fn inline(&self, block: &Fragment) -> String {
        self.inline_with_opts(block, false)
    }

    fn inline_with_opts(&self, block: &Fragment, in_table_cell: bool) -> String {
        let n = self.names;
        let mut out = String::new();
        let mut open: Vec<Mark> = Vec::new();
        let mut line_start = true;
        for i in 0..block.child_count() {
            let child = block.child(i);
            let mut marks: Vec<Mark> = child
                .marks()
                .iter()
                .filter(|m| {
                    let name = m.ty.name();
                    name != n.code
                        && name != n.raw
                        && (n.mark_names().contains(&name) || name == n.strike)
                })
                .cloned()
                .collect();
            // Emit HTML wrapper marks (`<u>`, `<span style="...">`) outside Markdown
            // delimiter marks (`**`, `*`, `~~`, `==`) so CommonMark flanking rules never
            // break when e.g. `这是**<u>一段</u>**文字` appears without spaces around CJK.
            marks.sort_by_key(|m| {
                let name = m.ty.name();
                if name == n.link {
                    0u8
                } else if name == n.underline || name == n.text_style {
                    1u8
                } else {
                    2u8
                }
            });
            let code = child.marks().iter().any(|m| m.ty.name() == n.code);
            let raw = child.marks().iter().any(|m| m.ty.name() == n.raw);
            // Marks already open stay open: they go first, so `*a **b***`
            // does not close and reopen the emphasis around `b`.
            let keep = open
                .iter()
                .take_while(|m| marks.iter().any(|x| x.eq(m)))
                .count();
            marks.retain(|m| !open[..keep].iter().any(|o| o.eq(m)));
            marks.splice(0..0, open[..keep].iter().cloned());
            // Close the open marks this child does not continue, from the
            // innermost, with trailing whitespace moved after them.
            if keep < open.len() {
                let trimmed = out.trim_end_matches([' ', '\t']).len();
                let ws = out.split_off(trimmed);
                for mark in open.drain(keep..).rev() {
                    out.push_str(&self.close(&mark));
                }
                out.push_str(&ws);
            }
            let content = if let Some(text) = child.text() {
                if raw {
                    text.to_owned()
                } else if code {
                    code_span(text)
                } else {
                    escape(text, line_start, self.minimal)
                }
            } else if child.ty().name() == n.hard_break {
                if in_table_cell {
                    "<br>".to_string()
                } else {
                    "\\\n".to_string()
                }
            } else if child.ty().name() == n.image {
                let attr = |k: &str| {
                    child
                        .attrs()
                        .get(k)
                        .and_then(Value::as_str)
                        .unwrap_or("")
                        .to_string()
                };
                let align = attr("align");
                let width_px = child.attrs().get("width").and_then(|v| {
                    v.as_u64().or_else(|| {
                        v.as_str()
                            .and_then(|s| s.trim().trim_end_matches("px").parse().ok())
                    })
                });
                let has_align = matches!(align.as_str(), "center" | "right");
                if has_align || width_px.is_some() {
                    let src = escape_html_attr(&attr("src"));
                    let alt = escape_html_attr(&attr("alt"));
                    let title = attr("title");
                    let mut img_html = format!("<img src=\"{src}\"");
                    if !alt.is_empty() {
                        img_html.push_str(&format!(" alt=\"{alt}\""));
                    }
                    if !title.is_empty() {
                        img_html.push_str(&format!(" title=\"{}\"", escape_html_attr(&title)));
                    }
                    if let Some(w) = width_px {
                        img_html.push_str(&format!(" width=\"{w}\""));
                    }
                    img_html.push_str(" />");
                    if has_align {
                        format!("<p align=\"{align}\">{img_html}</p>")
                    } else {
                        img_html
                    }
                } else {
                    format!(
                        "![{}]({})",
                        escape(&attr("alt"), false, self.minimal),
                        destination(&attr("src"), &attr("title"))
                    )
                }
            } else {
                String::new()
            };
            if keep < marks.len() {
                // Leading whitespace stays outside the delimiters, which
                // must touch the text to open.
                let trimmed = content.trim_start_matches([' ', '\t']);
                out.push_str(&content[..content.len() - trimmed.len()]);
                for mark in &marks[keep..] {
                    out.push_str(&self.open(mark));
                }
                open.extend_from_slice(&marks[keep..]);
                out.push_str(trimmed);
            } else {
                out.push_str(&content);
            }
            line_start = out.ends_with('\n');
        }
        let trimmed = out.trim_end_matches([' ', '\t']).len();
        let ws = out.split_off(trimmed);
        for mark in open.drain(..).rev() {
            out.push_str(&self.close(&mark));
        }
        out.push_str(&ws);
        out
    }

    fn open(&self, mark: &Mark) -> String {
        let n = self.names;
        let name = mark.ty.name();
        if name == n.strong {
            "**".into()
        } else if name == n.emphasis {
            "*".into()
        } else if name == n.strike {
            "~~".into()
        } else if name == n.highlight {
            "==".into()
        } else if name == n.underline {
            "<u>".into()
        } else if name == n.text_style {
            format_span_style_open(&mark.attrs)
        } else if name == n.link {
            "[".into()
        } else {
            String::new()
        }
    }

    fn close(&self, mark: &Mark) -> String {
        let n = self.names;
        let name = mark.ty.name();
        if name == n.underline {
            "</u>".into()
        } else if name == n.text_style {
            if format_span_style_open(&mark.attrs).is_empty() {
                String::new()
            } else {
                "</span>".into()
            }
        } else if name == n.link {
            let attr = |k: &str| {
                mark.attrs
                    .get(k)
                    .and_then(Value::as_str)
                    .unwrap_or("")
                    .to_string()
            };
            let href = attr("href");
            // A reference link stays one while its URL is the one its
            // definition gave; edited, it is written inline.
            if let Some(label) = mark.attrs.get("reference").and_then(Value::as_str)
                && mark.attrs.get("referenceHref").and_then(Value::as_str) == Some(href.as_str())
            {
                return match mark.attrs.get("referenceKind").and_then(Value::as_str) {
                    Some("collapsed") => "][]".into(),
                    Some("shortcut") => "]".into(),
                    _ => format!("][{label}]"),
                };
            }
            format!("]({})", destination(&href, &attr("title")))
        } else {
            self.open(mark)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum InlineHtmlMark {
    Underline,
    SpanStyle,
}

fn is_open_u_tag(s: &str) -> bool {
    s.eq_ignore_ascii_case("<u>")
}

fn is_close_u_tag(s: &str) -> bool {
    s.eq_ignore_ascii_case("</u>")
}

fn is_close_span_tag(s: &str) -> bool {
    s.eq_ignore_ascii_case("</span>")
}

fn parse_open_span_style(s: &str) -> Option<Attrs> {
    let inner = s
        .get(..5)
        .filter(|p| p.eq_ignore_ascii_case("<span"))
        .and_then(|_| s.strip_suffix('>'))
        .and_then(|rest| rest.get(5..))?;
    if inner.len() < 2 {
        return None;
    }
    let lower = inner.to_ascii_lowercase();
    let style_pos = lower.find("style=")?;
    let after = inner.get(style_pos + 6..)?.trim_start();
    let quote = after.chars().next().filter(|&c| c == '"' || c == '\'')?;
    let rest = &after[1..];
    let end = rest.find(quote)?;
    let decls = &rest[..end];
    let mut attrs = Attrs::new();
    for part in decls.split(';') {
        let Some((k, v)) = part.split_once(':') else {
            continue;
        };
        let key = k.trim().to_ascii_lowercase();
        let val = v.trim();
        if val.is_empty() || val.contains(['"', '\'', '<', '>']) {
            continue;
        }
        match key.as_str() {
            "color" => {
                attrs.insert("color".into(), Value::String(val.to_owned()));
            }
            "background-color" => {
                attrs.insert("backgroundColor".into(), Value::String(val.to_owned()));
            }
            _ => {}
        }
    }
    if attrs.is_empty() { None } else { Some(attrs) }
}

fn has_matching_close_tag(rest: &[mdast::Node], kind: InlineHtmlMark) -> bool {
    let mut depth = 0usize;
    for node in rest {
        if let mdast::Node::Html(h) = node {
            let trimmed = h.value.trim();
            match kind {
                InlineHtmlMark::Underline => {
                    if is_open_u_tag(trimmed) {
                        depth += 1;
                    } else if is_close_u_tag(trimmed) {
                        if depth == 0 {
                            return true;
                        }
                        depth -= 1;
                    }
                }
                InlineHtmlMark::SpanStyle => {
                    if trimmed.len() > 5
                        && trimmed
                            .get(..5)
                            .is_some_and(|p| p.eq_ignore_ascii_case("<span"))
                        && trimmed.ends_with('>')
                    {
                        depth += 1;
                    } else if is_close_span_tag(trimmed) {
                        if depth == 0 {
                            return true;
                        }
                        depth -= 1;
                    }
                }
            }
        }
    }
    false
}

fn format_span_style_open(attrs: &Attrs) -> String {
    let mut parts = Vec::new();
    if let Some(color) = attrs
        .get("color")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("color:{color}"));
    }
    if let Some(bg) = attrs
        .get("backgroundColor")
        .and_then(Value::as_str)
        .filter(|s| !s.is_empty())
    {
        parts.push(format!("background-color:{bg}"));
    }
    if parts.is_empty() {
        String::new()
    } else {
        format!("<span style=\"{}\">", parts.join(";"))
    }
}

fn prefix_lines(text: &str, prefix: &str, empty: &str) -> String {
    text.split('\n')
        .map(|line| {
            if line.is_empty() {
                empty.to_string()
            } else {
                format!("{prefix}{line}")
            }
        })
        .collect::<Vec<_>>()
        .join("\n")
}

fn longest_run(text: &str, c: char) -> usize {
    let (mut best, mut run) = (0, 0);
    for ch in text.chars() {
        run = if ch == c { run + 1 } else { 0 };
        best = best.max(run);
    }
    best
}

/// A code span whose fence is longer than the backtick runs inside, padded
/// when the text starts or ends with a backtick.
fn code_span(text: &str) -> String {
    let fence = "`".repeat(longest_run(text, '`') + 1);
    let pad = if text.starts_with('`') || text.ends_with('`') {
        " "
    } else {
        ""
    };
    format!("{fence}{pad}{text}{pad}{fence}")
}

/// A link destination and title: angle brackets when the URL has spaces
/// or parentheses, the title quoted with its quotes escaped.
fn destination(url: &str, title: &str) -> String {
    let url = if url.contains([' ', '(', ')', '<', '>']) || url.is_empty() {
        format!("<{}>", url.replace('<', "\\<").replace('>', "\\>"))
    } else {
        url.to_string()
    };
    if title.is_empty() {
        url
    } else {
        format!(
            "{url} \"{}\"",
            title.replace('\\', "\\\\").replace('"', "\\\"")
        )
    }
}

/// Escapes text so it reads back as the same text: the characters that
/// open inline syntax everywhere, and what starts a block at a line's
/// start (`#`, `>`, list markers, setext underlines).
///
/// `minimal` escapes only what would read as syntax where it stands (an
/// underscore inside a word, `a < b`, `~/path`, a lone `[x]` stay bare).
/// That reading depends on the rest of the document (a definition makes
/// `[x]` a link), so minimal output must be checked by reading it back.
fn escape(text: &str, mut line_start: bool, minimal: bool) -> String {
    let mut out = String::with_capacity(text.len());
    let chars: Vec<char> = text.chars().collect();
    let at = |i: usize| chars.get(i).copied();
    let blank = |c: Option<char>| c.is_none_or(|c| c == ' ' || c == '\t' || c == '\n');
    let mut i = 0;
    while i < chars.len() {
        let c = chars[i];
        let mut escaped = false;
        if line_start {
            let line_end = chars[i..]
                .iter()
                .position(|&c| c == '\n')
                .map_or(chars.len(), |p| i + p);
            let line: String = chars[i..line_end].iter().collect();
            let rule_like = {
                let t = line.trim_end();
                !t.is_empty()
                    && t.chars().all(|ch| ch == c || ch == ' ' || ch == '\t')
                    && matches!(c, '-' | '=' | '*' | '_')
            };
            let starts_block = match c {
                '>' => true,
                '#' => {
                    let run = chars[i..].iter().take_while(|&&c| c == '#').count();
                    !minimal || (run <= 6 && blank(at(i + run)))
                }
                '-' | '+' => !minimal || blank(at(i + 1)) || rule_like,
                '=' => !minimal || rule_like,
                _ => false,
            };
            if starts_block {
                out.push('\\');
                escaped = true;
            } else if c.is_ascii_digit() {
                let end = chars[i..]
                    .iter()
                    .position(|c| !c.is_ascii_digit())
                    .map_or(chars.len(), |p| i + p);
                if matches!(at(end), Some('.' | ')')) && (!minimal || blank(at(end + 1))) {
                    out.extend(&chars[i..end]);
                    out.push('\\');
                    out.push(chars[end]);
                    i = end + 1;
                    line_start = false;
                    continue;
                }
            }
        }
        let alnum = |c: Option<char>| c.is_some_and(char::is_alphanumeric);
        let needs = if minimal {
            match c {
                '\\' => at(i + 1).is_none_or(|n| n.is_ascii_punctuation()),
                '*' | '`' => true,
                '_' => !(i > 0 && alnum(at(i - 1)) && alnum(at(i + 1))),
                '[' => at(i + 1) == Some('^'),
                ']' => matches!(at(i + 1), Some('(' | '[' | ':')),
                '<' => at(i + 1).is_some_and(|n| n.is_ascii_alphabetic() || "/!?".contains(n)),
                '~' => !blank(at(i + 1)) && at(i + 1) != Some('/'),
                '&' => at(i + 1).is_some_and(|n| n.is_ascii_alphanumeric() || n == '#'),
                _ => false,
            }
        } else {
            match c {
                '\\' | '*' | '_' | '`' | '[' | ']' | '<' | '~' | '|' | '$' => true,
                '&' => at(i + 1).is_some_and(|n| n.is_ascii_alphanumeric() || n == '#'),
                '!' => at(i + 1) == Some('['),
                '=' => at(i + 1) == Some('='),
                _ => false,
            }
        };
        if needs && !escaped {
            out.push('\\');
        }
        out.push(c);
        line_start = c == '\n';
        i += 1;
    }
    out
}

/// `text` with each pipe the inline writer left bare escaped (in code
/// spans), so a GFM table cell ends only at its own pipes: pipes already
/// escaped (after an odd run of backslashes) stay as they are.
fn escape_cell_pipes(text: &str) -> String {
    let mut out = String::with_capacity(text.len());
    let mut backslashes = 0;
    for c in text.chars() {
        if c == '|' && backslashes % 2 == 0 {
            out.push('\\');
        }
        backslashes = if c == '\\' { backslashes + 1 } else { 0 };
        out.push(c);
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::extensions::starter;

    fn round_trip(md: &str) -> (Node, String) {
        let schema = starter::schema();
        let f = MarkdownFormat::default();
        let doc = f.parse(&schema, md).unwrap();
        let out = f.serialize(&doc).unwrap();
        let again = f.parse(&schema, &out).unwrap();
        assert!(doc.eq(&again), "not stable: {md:?} -> {out:?}");
        (doc, out)
    }

    /// Deeply nested Markdown (pasted or set by the app) is read with a
    /// bounded depth: deeper content is kept as text, and the tree is
    /// dropped without recursion, so no input runs the stack out on a
    /// thread of a common size.
    #[test]
    fn deeply_nested_markdown_is_read_without_running_the_stack_out() {
        let deep = |depth: usize| {
            // Each list item opens with its text: the starter schema's list
            // items start with a paragraph.
            let list: String = (0..depth / 10)
                .map(|i| format!("{}- deep\n", "  ".repeat(i)))
                .collect();
            [format!("{}deep\n", "> ".repeat(depth)), list]
        };
        std::thread::Builder::new()
            .stack_size(2 * 1024 * 1024)
            .spawn(move || {
                let schema = starter::schema();
                let f = MarkdownFormat::default();
                for md in deep(5_000) {
                    let doc = f.parse(&schema, &md).unwrap();
                    assert!(doc.text_content().contains("deep"), "{md:.20}");
                    f.serialize(&doc).unwrap();
                }
                // Shallow nesting is read as before.
                let doc = f.parse(&schema, "> > > quoted\n").unwrap();
                assert_eq!(doc.child(0).child(0).child(0).ty().name(), "blockquote");
            })
            .unwrap()
            .join()
            .unwrap();
    }

    #[test]
    fn blocks_round_trip() {
        let md =
            "# One\n\n### Three\n\n> quote\n>\n> more\n\n```rust\nfn x() {}\n```\n\n---\n\nend\n";
        let (doc, out) = round_trip(md);
        assert_eq!(out, md);
        assert_eq!(doc.child(0).ty().name(), "heading");
        assert_eq!(doc.child(1).attrs().get("level"), Some(&Value::from(3)));
        assert_eq!(
            doc.child(3).attrs().get("language"),
            Some(&Value::from("rust"))
        );
        assert_eq!(doc.child(4).ty().name(), "horizontalRule");
    }

    #[test]
    fn lists_round_trip() {
        let (doc, out) = round_trip("- a\n- b\n  - nested\n\n3. three\n4. four\n");
        assert_eq!(out, "- a\n\n- b\n\n  - nested\n\n3. three\n4. four\n");
        assert_eq!(doc.child(0).ty().name(), "bulletList");
        assert_eq!(doc.child(1).attrs().get("start"), Some(&Value::from(3)));
    }

    #[test]
    fn task_lists_round_trip() {
        let (doc, out) = round_trip("- a\n\n- [x] done\n- [ ] todo\n");
        assert_eq!(doc.child(0).ty().name(), "bulletList");
        let tasks = doc.child(1);
        assert_eq!(tasks.ty().name(), "taskList");
        assert_eq!(
            tasks.child(0).attrs().get("checked"),
            Some(&Value::Bool(true))
        );
        assert_eq!(
            tasks.child(1).attrs().get("checked"),
            Some(&Value::Bool(false))
        );
        assert!(out.ends_with("- [x] done\n- [ ] todo\n"), "{out:?}");
    }

    #[test]
    fn marks_round_trip() {
        let md = "**bold** and *it **both*** ``co`de`` ~~gone~~ [link](https://x.y \"T\")\n";
        let (doc, out) = round_trip(md);
        assert_eq!(out, md);
        let para = doc.child(0);
        assert!(para.child(0).marks().iter().any(|m| m.ty.name() == "bold"));
    }

    #[test]
    fn hard_breaks_round_trip() {
        let (doc, out) = round_trip("one\\\ntwo\n");
        assert_eq!(out, "one\\\ntwo\n");
        assert_eq!(doc.child(0).child(1).ty().name(), "hardBreak");
    }

    #[test]
    fn whitespace_moves_outside_marks() {
        let schema = starter::schema();
        let bold = schema.mark("bold", None).unwrap();
        let para = schema
            .node(
                "paragraph",
                None,
                Fragment::from(vec![
                    schema.text("a", Vec::new()),
                    schema.text(" b ", vec![bold]),
                    schema.text("c", Vec::new()),
                ]),
                Vec::new(),
            )
            .unwrap();
        let doc = schema
            .node("doc", None, Fragment::from(vec![para]), Vec::new())
            .unwrap();
        assert_eq!(
            MarkdownFormat::default().serialize(&doc).unwrap(),
            "a **b** c\n"
        );
    }

    #[test]
    fn text_is_escaped() {
        let schema = starter::schema();
        let tricky = "# not *a* _heading_ [x](y) `z` <b> &amp; 1. \\ ~~s~~ ![i]";
        let para = schema
            .node(
                "paragraph",
                None,
                Fragment::from(vec![schema.text(tricky, Vec::new())]),
                Vec::new(),
            )
            .unwrap();
        let doc = schema
            .node("doc", None, Fragment::from(vec![para]), Vec::new())
            .unwrap();
        let f = MarkdownFormat::default();
        let out = f.serialize(&doc).unwrap();
        let again = f.parse(&schema, &out).unwrap();
        assert_eq!(again.text_content(), tricky, "{out}");
        for start in ["- item", "+ item", "> q", "12. x", "=", "3) y"] {
            let p = schema
                .node(
                    "paragraph",
                    None,
                    Fragment::from(vec![schema.text(start, Vec::new())]),
                    Vec::new(),
                )
                .unwrap();
            let doc = schema
                .node("doc", None, Fragment::from(vec![p]), Vec::new())
                .unwrap();
            let back = f.parse(&schema, &f.serialize(&doc).unwrap()).unwrap();
            assert!(doc.eq(&back), "{start:?}");
        }
    }

    #[test]
    fn losses_are_reported() {
        let schema = starter::schema();
        let f = MarkdownFormat::default();
        assert!(!f.is_lossless_for(&schema));
        let subscript = schema.mark("subscript", None).unwrap();
        let para = schema
            .node(
                "paragraph",
                None,
                Fragment::from(vec![schema.text("u", vec![subscript])]),
                Vec::new(),
            )
            .unwrap();
        let doc = schema
            .node("doc", None, Fragment::from(vec![para]), Vec::new())
            .unwrap();
        assert_eq!(f.losses(&doc), vec!["subscript".to_string()]);
        assert_eq!(f.serialize(&doc).unwrap(), "u\n");
        let plain = f.parse(&schema, "plain").unwrap();
        assert!(f.losses(&plain).is_empty());
    }

    #[test]
    fn gfm_tables_round_trip() {
        use crate::tables::test_util::schema;
        let schema = schema();
        let f = MarkdownFormat::default();
        let md = "| a | **b** |\n| --- | --- |\n| c \\| d |  |\n";
        let doc = f.parse(&schema, md).unwrap();
        let table = doc.child(0);
        assert_eq!(table.ty().name(), "table");
        assert_eq!(table.child(0).child(0).ty().name(), "tableHeader");
        assert_eq!(table.child(1).child(0).ty().name(), "tableCell");
        assert_eq!(table.child(1).child(0).text_content(), "c | d");
        let out = f.serialize(&doc).unwrap();
        assert_eq!(out, md);
        assert!(f.losses(&doc).is_empty());
        // Rows short of cells are filled.
        let doc = f.parse(&schema, "| a | b |\n| - | - |\n| c |\n").unwrap();
        assert_eq!(doc.child(0).child(1).child_count(), 2);
    }

    #[test]
    fn gfm_column_alignment_is_its_paragraphs_text_align() {
        let schema = crate::tables::test_util::schema();
        let schema = &schema;
        let f = MarkdownFormat::default();
        let md = "| a | b | c |\n| :--- | :---: | --- |\n| 1 | 2 | 3 |\n";
        let doc = f.parse(schema, md).unwrap();
        let align = |row: usize, col: usize| {
            doc.child(0)
                .child(row)
                .child(col)
                .child(0)
                .attrs()
                .get("textAlign")
                .cloned()
        };
        assert_eq!(align(1, 0), Some(Value::from("left")));
        assert_eq!(align(0, 1), Some(Value::from("center")));
        assert_eq!(align(1, 2), Some(Value::Null));
        assert_eq!(f.serialize(&doc).unwrap(), md);
    }

    #[test]
    fn other_tables_are_written_as_html() {
        use crate::tables::test_util::{doc, table, td, tds, tr};
        let schema = crate::tables::test_util::schema();
        let f = MarkdownFormat::default();
        // Merged cells and no header row: GFM cannot hold them.
        let d = doc(vec![table(vec![
            tr(vec![tds("a", 2, 1)]),
            tr(vec![td("c"), td("d")]),
        ])]);
        let out = f.serialize(&d).unwrap();
        assert!(out.starts_with("<table"), "{out}");
        let back = f.parse(&schema, &out).unwrap();
        assert!(back.eq(&d), "{out}");
        // Without tables in the schema, a pipe table keeps its text.
        let plain = f
            .parse(&starter::schema(), "| a | b |\n| - | - |\n| c | d |\n")
            .unwrap();
        assert!(plain.text_content().contains('c'));
    }

    #[test]
    fn empty_input_is_one_paragraph() {
        let schema = starter::schema();
        let doc = MarkdownFormat::default().parse(&schema, "").unwrap();
        assert_eq!(doc.child_count(), 1);
    }

    #[test]
    fn non_ascii_inline_html_comments_do_not_panic() {
        let schema = starter::schema();
        let md = "hello <!--注--> world\n\n<span style=\"color:red\">前 <!--注--> 后</span>\n";
        let doc = MarkdownFormat::default().parse(&schema, md).unwrap();
        let text = doc.text_content();
        assert!(text.contains("hello"));
        assert!(text.contains("world"));
        assert!(text.contains("前"));
        assert!(text.contains("后"));
        // Directly verify helper edge cases where byte index 5 falls mid-character.
        assert!(parse_open_span_style("<!--注-->").is_none());
        assert!(parse_open_span_style("<中文标签>").is_none());
    }
}
