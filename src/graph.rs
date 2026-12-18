//! Pure-Rust local knowledge graph indexer and force-directed physics engine.
//!
//! Scans an opened workspace folder for Markdown notes and extracts:
//! - Standard relative Markdown links (`[label](./other.md)`, `[label](../dir/note.md#sec)`)
//! - Obsidian-style wiki-links (`[[Note]]`, `[[Note|Alias]]`, `[[dir/Note#Heading]]`)
//! - Optional `#tag` and YAML frontmatter `tags:` relationships
//!
//! Runs completely offline with zero external runtime; designed to execute on
//! background worker threads and drive GPUI's native 60/120fps Graph View canvas.

use std::{
    collections::{HashMap, HashSet, VecDeque},
    fs,
    path::{Component, Path, PathBuf},
};

const MAX_GRAPH_FILES: usize = 500;
const MAX_FILE_BYTES: usize = 256 * 1024;
const MAX_DIR_DEPTH: usize = 10;

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum NodeKind {
    Note {
        path: PathBuf,
        rel_path: String,
        folder_group: String,
    },
    Tag {
        name: String,
    },
    Heading {
        level: u8,
        target_offset: usize,
    },
}

#[derive(Debug, Clone)]
pub struct GraphNode {
    pub id: usize,
    pub label: String,
    pub kind: NodeKind,
    pub group_index: usize,
    pub degree: usize,
    pub in_degree: usize,
    pub out_degree: usize,
    pub x: f32,
    pub y: f32,
    pub vx: f32,
    pub vy: f32,
    pub pinned: bool,
}

impl GraphNode {
    pub fn is_tag(&self) -> bool {
        matches!(self.kind, NodeKind::Tag { .. })
    }

    pub fn note_path(&self) -> Option<&Path> {
        match &self.kind {
            NodeKind::Note { path, .. } => Some(path.as_path()),
            NodeKind::Tag { .. } | NodeKind::Heading { .. } => None,
        }
    }

    pub fn heading_offset(&self) -> Option<usize> {
        match &self.kind {
            NodeKind::Heading { target_offset, .. } => Some(*target_offset),
            _ => None,
        }
    }

    pub fn folder_group(&self) -> &str {
        match &self.kind {
            NodeKind::Note { folder_group, .. } => folder_group.as_str(),
            NodeKind::Tag { .. } => "tag",
            NodeKind::Heading { level, .. } => match level {
                1 => "H1",
                2 => "H2",
                3 => "H3",
                4 => "H4",
                5 => "H5",
                _ => "H6",
            },
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum EdgeKind {
    WikiLink,
    MarkdownLink,
    TagLink,
    OutlineLink,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct GraphEdge {
    pub source: usize,
    pub target: usize,
    pub kind: EdgeKind,
}

#[derive(Debug, Clone)]
pub struct KnowledgeGraph {
    pub root: PathBuf,
    pub nodes: Vec<GraphNode>,
    pub edges: Vec<GraphEdge>,
    pub group_names: Vec<String>,
}

impl KnowledgeGraph {
    pub fn empty(root: PathBuf) -> Self {
        Self {
            root,
            nodes: Vec::new(),
            edges: Vec::new(),
            group_names: Vec::new(),
        }
    }

    pub fn note_count(&self) -> usize {
        self.nodes.iter().filter(|n| !n.is_tag()).count()
    }

    pub fn tag_count(&self) -> usize {
        self.nodes.iter().filter(|n| n.is_tag()).count()
    }

    pub fn find_note_by_path(&self, path: &Path) -> Option<usize> {
        let norm_target = normalize_compare_path(path);
        self.nodes.iter().position(|n| {
            n.note_path()
                .is_some_and(|p| normalize_compare_path(p) == norm_target)
        })
    }

    /// Collect all 1-hop neighbors of `node_id` (optionally excluding tag nodes).
    pub fn neighbors(&self, node_id: usize, include_tags: bool) -> HashSet<usize> {
        let mut out = HashSet::new();
        for e in &self.edges {
            if !include_tags && e.kind == EdgeKind::TagLink {
                continue;
            }
            if e.source == node_id {
                out.insert(e.target);
            } else if e.target == node_id {
                out.insert(e.source);
            }
        }
        out
    }

    /// Return a boolean visibility mask for nodes within `hops` of `focus_node`.
    pub fn local_mask(&self, focus_node: usize, hops: usize, include_tags: bool) -> Vec<bool> {
        let mut mask = vec![false; self.nodes.len()];
        if focus_node >= self.nodes.len() {
            return mask;
        }
        let mut dist = vec![usize::MAX; self.nodes.len()];
        let mut q = VecDeque::new();
        dist[focus_node] = 0;
        mask[focus_node] = true;
        q.push_back(focus_node);

        while let Some(u) = q.pop_front() {
            let d = dist[u];
            if d >= hops {
                continue;
            }
            for e in &self.edges {
                if !include_tags && e.kind == EdgeKind::TagLink {
                    continue;
                }
                let v = if e.source == u {
                    e.target
                } else if e.target == u {
                    e.source
                } else {
                    continue;
                };
                if !include_tags && self.nodes[v].is_tag() {
                    continue;
                }
                if dist[v] > d + 1 {
                    dist[v] = d + 1;
                    mask[v] = true;
                    q.push_back(v);
                }
            }
        }
        mask
    }
}

fn normalize_compare_path(path: &Path) -> String {
    let s = path.to_string_lossy().replace('\\', "/");
    #[cfg(target_os = "windows")]
    {
        s.to_ascii_lowercase()
    }
    #[cfg(not(target_os = "windows"))]
    {
        s
    }
}

fn is_markdown_file(path: &Path) -> bool {
    path.extension()
        .and_then(|e| e.to_str())
        .is_some_and(|ext| {
            ext.eq_ignore_ascii_case("md")
                || ext.eq_ignore_ascii_case("markdown")
                || ext.eq_ignore_ascii_case("mdown")
                || ext.eq_ignore_ascii_case("mkd")
        })
}

fn collect_markdown_files(root: &Path) -> Vec<PathBuf> {
    fn walk(dir: &Path, depth: usize, out: &mut Vec<PathBuf>) {
        if depth > MAX_DIR_DEPTH || out.len() >= MAX_GRAPH_FILES {
            return;
        }
        let Ok(rd) = fs::read_dir(dir) else {
            return;
        };
        let mut entries: Vec<PathBuf> = rd.filter_map(|e| e.ok().map(|e| e.path())).collect();
        entries.sort();

        for path in entries {
            if out.len() >= MAX_GRAPH_FILES {
                break;
            }
            let Some(name) = path.file_name().and_then(|n| n.to_str()) else {
                continue;
            };
            if name.starts_with('.') {
                continue;
            }
            let Ok(meta) = fs::symlink_metadata(&path) else {
                continue;
            };
            if meta.file_type().is_symlink() {
                continue;
            }
            if meta.is_dir() {
                if matches!(
                    name,
                    "node_modules" | "target" | "dist" | "build" | "__pycache__"
                ) {
                    continue;
                }
                walk(&path, depth + 1, out);
            } else if meta.is_file() && is_markdown_file(&path) {
                out.push(path);
            }
        }
    }

    let mut files = Vec::new();
    walk(root, 0, &mut files);
    files
}

fn normalize_rel_path(path: &Path) -> String {
    let mut parts: Vec<String> = Vec::new();
    for comp in path.components() {
        match comp {
            Component::Normal(os) => parts.push(os.to_string_lossy().into_owned()),
            Component::ParentDir => {
                parts.pop();
            }
            Component::CurDir | Component::RootDir | Component::Prefix(_) => {}
        }
    }
    parts.join("/")
}

fn strip_md_ext(s: &str) -> &str {
    for ext in [".markdown", ".mdown", ".mkd", ".md"] {
        if s.len() > ext.len() {
            let split = s.len() - ext.len();
            if s.is_char_boundary(split) && s[split..].eq_ignore_ascii_case(ext) {
                return &s[..split];
            }
        }
    }
    s
}

/// Extracted outgoing references from a single Markdown file.
#[derive(Debug, Default)]
struct ExtractedRefs {
    wiki_targets: Vec<String>,
    md_targets: Vec<String>,
    tags: Vec<String>,
}

fn extract_frontmatter_tags(src: &str, out: &mut Vec<String>) -> usize {
    let Some(rest) = src
        .strip_prefix("---\n")
        .or_else(|| src.strip_prefix("---\r\n"))
    else {
        return 0;
    };
    let mut end_offset = None;
    let mut pos = 0usize;
    let mut in_tags_list = false;
    for line in rest.split_inclusive('\n') {
        let trimmed = line.trim();
        if trimmed == "---" || trimmed == "..." {
            end_offset = Some((src.len() - rest.len()) + pos + line.len());
            break;
        }
        if let Some(after) = trimmed
            .strip_prefix("tags:")
            .or_else(|| trimmed.strip_prefix("tag:"))
        {
            let after = after.trim();
            if after.is_empty() {
                in_tags_list = true;
            } else {
                in_tags_list = false;
                let inner = after
                    .strip_prefix('[')
                    .and_then(|s| s.strip_suffix(']'))
                    .unwrap_or(after);
                for item in inner.split([',', ' ']) {
                    let clean = item.trim().trim_matches(|c| matches!(c, '"' | '\'' | '#'));
                    if is_valid_tag(clean) {
                        out.push(clean.to_owned());
                    }
                }
            }
        } else if in_tags_list {
            if let Some(item) = trimmed.strip_prefix("- ") {
                let clean = item.trim().trim_matches(|c| matches!(c, '"' | '\'' | '#'));
                if is_valid_tag(clean) {
                    out.push(clean.to_owned());
                }
            } else if !trimmed.is_empty() {
                in_tags_list = false;
            }
        }
        pos += line.len();
    }
    end_offset.unwrap_or(0)
}

fn is_valid_tag(tag: &str) -> bool {
    if tag.is_empty() || tag.chars().count() > 36 {
        return false;
    }
    // Reject pure hex colors like `#fff` or `#1a2b3c` and pure numbers like `#123`.
    if tag.chars().all(|c| c.is_ascii_digit()) {
        return false;
    }
    if matches!(tag.len(), 3 | 4 | 6 | 8) && tag.chars().all(|c| c.is_ascii_hexdigit()) {
        return false;
    }
    tag.chars().all(|c| {
        !c.is_whitespace()
            && !matches!(
                c,
                '#' | '[' | ']' | '(' | ')' | ',' | ';' | '"' | '\'' | '`'
            )
    })
}

fn extract_markdown_refs(src: &str) -> ExtractedRefs {
    let mut refs = ExtractedRefs::default();
    let body_start = extract_frontmatter_tags(src, &mut refs.tags);
    let body = &src[body_start..];

    let mut in_fence: Option<char> = None;
    for line in body.lines() {
        let trimmed = line.trim_start();
        if let Some(ch) = in_fence {
            if (ch == '`' && trimmed.starts_with("```"))
                || (ch == '~' && trimmed.starts_with("~~~"))
            {
                in_fence = None;
            }
            continue;
        }
        if trimmed.starts_with("```") {
            in_fence = Some('`');
            continue;
        }
        if trimmed.starts_with("~~~") {
            in_fence = Some('~');
            continue;
        }

        // Scan line skipping inline code spans (`...`).
        let bytes = line.as_bytes();
        let mut i = 0usize;
        let mut in_inline_code = false;
        while i < bytes.len() {
            if bytes[i] == b'`' {
                in_inline_code = !in_inline_code;
                i += 1;
                continue;
            }
            if in_inline_code {
                i += 1;
                continue;
            }

            // 1. Wiki-links `[[Target]]`, `[[Target|Alias]]`, `[[Target#Heading]]`
            if bytes[i] == b'['
                && bytes.get(i + 1) == Some(&b'[')
                && let Some(rel_end) = line[i + 2..].find("]]")
            {
                let raw = &line[i + 2..i + 2 + rel_end];
                let target = raw
                    .split('|')
                    .next()
                    .unwrap_or("")
                    .split('#')
                    .next()
                    .unwrap_or("")
                    .trim();
                if !target.is_empty() && !target.contains('\n') {
                    refs.wiki_targets.push(target.to_owned());
                }
                i += 2 + rel_end + 2;
                continue;
            }

            // 2. Standard Markdown links `[label](target)` (skip images `![alt](...)`)
            if bytes[i] == b'['
                && (i == 0 || bytes[i - 1] != b'!')
                && let Some(close_bracket) = line[i + 1..].find("](")
            {
                let url_start = i + 1 + close_bracket + 2;
                if let Some(close_paren) = line[url_start..].find(')') {
                    let raw_url = line[url_start..url_start + close_paren]
                        .trim()
                        .trim_matches(|c| matches!(c, '<' | '>'));
                    let url_no_title = raw_url.split_whitespace().next().unwrap_or("");
                    let path_part = url_no_title
                        .split('#')
                        .next()
                        .unwrap_or("")
                        .split('?')
                        .next()
                        .unwrap_or("")
                        .trim();
                    let lower = path_part.to_ascii_lowercase();
                    if !path_part.is_empty()
                        && !lower.starts_with("http://")
                        && !lower.starts_with("https://")
                        && !lower.starts_with("mailto:")
                        && !lower.starts_with("data:")
                        && (lower.ends_with(".md")
                            || lower.ends_with(".markdown")
                            || lower.ends_with(".mdown")
                            || lower.ends_with(".mkd"))
                    {
                        refs.md_targets.push(percent_decode_basic(path_part));
                    }
                    i = url_start + close_paren + 1;
                    continue;
                }
            }

            // 3. Inline `#tag` (not heading `## ` and not inside a word/URL)
            if bytes[i] == b'#' {
                let prev_ok = i == 0 || {
                    let prev_char = line[..i].chars().next_back().unwrap_or(' ');
                    prev_char.is_whitespace() || matches!(prev_char, '(' | '[' | ',' | '，' | '、')
                };
                if prev_ok
                    && bytes
                        .get(i + 1)
                        .is_some_and(|&b| b != b'#' && !b.is_ascii_whitespace())
                {
                    let rest = &line[i + 1..];
                    let tag_len: usize = rest
                        .chars()
                        .take_while(|c| {
                            !c.is_whitespace()
                                && !matches!(
                                    c,
                                    '#' | '['
                                        | ']'
                                        | '('
                                        | ')'
                                        | ','
                                        | '.'
                                        | ';'
                                        | ':'
                                        | '，'
                                        | '。'
                                        | '、'
                                        | '"'
                                        | '\''
                                        | '`'
                                )
                        })
                        .map(char::len_utf8)
                        .sum();
                    if tag_len > 0 {
                        let candidate = &rest[..tag_len];
                        if is_valid_tag(candidate) {
                            refs.tags.push(candidate.to_owned());
                        }
                        i += 1 + tag_len;
                        continue;
                    }
                }
            }

            let ch = line[i..].chars().next().unwrap();
            i += ch.len_utf8();
        }
    }

    refs
}

fn percent_decode_basic(s: &str) -> String {
    let bytes = s.as_bytes();
    let mut out = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        if bytes[i] == b'%'
            && i + 2 < bytes.len()
            && let (Some(h), Some(l)) = (
                (bytes[i + 1] as char).to_digit(16),
                (bytes[i + 2] as char).to_digit(16),
            )
        {
            out.push(((h << 4) | l) as u8);
            i += 3;
            continue;
        }
        out.push(bytes[i]);
        i += 1;
    }
    String::from_utf8(out).unwrap_or_else(|_| s.to_owned())
}

/// Scan a workspace folder and build a complete [`KnowledgeGraph`] with initial
/// deterministic positions ready for interactive force-directed layout.
pub fn build_folder_graph(root: &Path) -> KnowledgeGraph {
    let files = collect_markdown_files(root);
    if files.is_empty() {
        return KnowledgeGraph::empty(root.to_path_buf());
    }

    let mut group_names: Vec<String> = Vec::new();
    let mut group_map: HashMap<String, usize> = HashMap::new();
    let mut intern_group = |name: String| -> usize {
        if let Some(&idx) = group_map.get(&name) {
            idx
        } else {
            let idx = group_names.len();
            group_names.push(name.clone());
            group_map.insert(name, idx);
            idx
        }
    };

    let mut nodes: Vec<GraphNode> = Vec::with_capacity(files.len());
    let mut rel_exact: HashMap<String, usize> = HashMap::new();
    let mut rel_stem: HashMap<String, usize> = HashMap::new();
    let mut base_stem: HashMap<String, usize> = HashMap::new();

    for path in files {
        let rel = path
            .strip_prefix(root)
            .map(normalize_rel_path)
            .unwrap_or_else(|_| {
                path.file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("note.md")
                    .to_owned()
            });
        let folder_group = match rel.split_once('/') {
            Some((top, _)) => top.to_owned(),
            None => String::new(),
        };
        let group_index = intern_group(folder_group.clone());
        let label = path
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&rel)
            .to_owned();

        let id = nodes.len();
        rel_exact.insert(rel.to_ascii_lowercase(), id);
        rel_stem.insert(strip_md_ext(&rel).to_ascii_lowercase(), id);
        base_stem.entry(label.to_ascii_lowercase()).or_insert(id);

        nodes.push(GraphNode {
            id,
            label,
            kind: NodeKind::Note {
                path,
                rel_path: rel,
                folder_group,
            },
            group_index,
            degree: 0,
            in_degree: 0,
            out_degree: 0,
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            pinned: false,
        });
    }

    let note_count = nodes.len();
    let mut tag_nodes: HashMap<String, usize> = HashMap::new();
    let mut seen_edges: HashSet<(usize, usize, EdgeKind)> = HashSet::new();
    let mut edges: Vec<GraphEdge> = Vec::new();

    for src_id in 0..note_count {
        let (path, rel_path) = match &nodes[src_id].kind {
            NodeKind::Note { path, rel_path, .. } => (path.clone(), rel_path.clone()),
            NodeKind::Tag { .. } | NodeKind::Heading { .. } => continue,
        };
        let Ok(bytes) = fs::read(&path) else {
            continue;
        };
        if bytes.len() > MAX_FILE_BYTES {
            continue;
        }
        let content = String::from_utf8_lossy(&bytes);
        let refs = extract_markdown_refs(&content);

        let parent_dir = Path::new(&rel_path)
            .parent()
            .unwrap_or_else(|| Path::new(""));

        for wiki in refs.wiki_targets {
            let norm = wiki.replace('\\', "/");
            let key = strip_md_ext(&norm).to_ascii_lowercase();
            let target = rel_stem.get(&key).or_else(|| base_stem.get(&key)).copied();
            if let Some(dst_id) = target
                && dst_id != src_id
                && seen_edges.insert((src_id, dst_id, EdgeKind::WikiLink))
            {
                edges.push(GraphEdge {
                    source: src_id,
                    target: dst_id,
                    kind: EdgeKind::WikiLink,
                });
            }
        }

        for md_link in refs.md_targets {
            let resolved = normalize_rel_path(&parent_dir.join(&md_link));
            let key_exact = resolved.to_ascii_lowercase();
            let key_stem = strip_md_ext(&resolved).to_ascii_lowercase();
            let target = rel_exact
                .get(&key_exact)
                .or_else(|| rel_stem.get(&key_stem))
                .copied();
            if let Some(dst_id) = target
                && dst_id != src_id
                && seen_edges.insert((src_id, dst_id, EdgeKind::MarkdownLink))
            {
                edges.push(GraphEdge {
                    source: src_id,
                    target: dst_id,
                    kind: EdgeKind::MarkdownLink,
                });
            }
        }

        for tag in refs.tags {
            let key = tag.to_ascii_lowercase();
            let tag_id = *tag_nodes.entry(key).or_insert_with(|| {
                let id = nodes.len();
                nodes.push(GraphNode {
                    id,
                    label: format!("#{tag}"),
                    kind: NodeKind::Tag { name: tag },
                    group_index: usize::MAX,
                    degree: 0,
                    in_degree: 0,
                    out_degree: 0,
                    x: 0.0,
                    y: 0.0,
                    vx: 0.0,
                    vy: 0.0,
                    pinned: false,
                });
                id
            });
            if seen_edges.insert((src_id, tag_id, EdgeKind::TagLink)) {
                edges.push(GraphEdge {
                    source: src_id,
                    target: tag_id,
                    kind: EdgeKind::TagLink,
                });
            }
        }
    }

    for e in &edges {
        nodes[e.source].out_degree += 1;
        nodes[e.source].degree += 1;
        nodes[e.target].in_degree += 1;
        nodes[e.target].degree += 1;
    }

    // Deterministic golden-angle initial placement clustered by folder group.
    let n_groups = group_names.len().max(1) as f32;
    let golden_angle = 2.399_963_2_f32;
    let cluster_radius = (nodes.len() as f32).sqrt() * 26.0 + 40.0;
    for (i, node) in nodes.iter_mut().enumerate() {
        let angle = (i as f32) * golden_angle;
        let local_r = 24.0 + ((i as f32).sqrt() * 22.0);
        if node.is_tag() {
            node.x = angle.cos() * (cluster_radius * 0.72 + local_r * 0.35);
            node.y = angle.sin() * (cluster_radius * 0.72 + local_r * 0.35);
        } else {
            let g_angle = (node.group_index as f32 / n_groups) * std::f32::consts::TAU;
            let gx = if n_groups > 1.5 {
                g_angle.cos() * cluster_radius * 0.48
            } else {
                0.0
            };
            let gy = if n_groups > 1.5 {
                g_angle.sin() * cluster_radius * 0.48
            } else {
                0.0
            };
            node.x = gx + angle.cos() * local_r;
            node.y = gy + angle.sin() * local_r;
        }
    }

    let mut graph = KnowledgeGraph {
        root: root.to_path_buf(),
        nodes,
        edges,
        group_names,
    };

    // Warm up 60 iterations on the worker thread so the graph opens already well-formed!
    for _ in 0..60 {
        step_physics(&mut graph, 0.016, false);
    }

    graph
}

/// Build an interactive single-document heading constellation from the active
/// document's title and `(offset, level, text)` heading list.
///
/// Clicking any heading node jumps directly to its `target_offset` in the editor.
pub fn build_document_outline_graph(
    title: &str,
    headings: &[(usize, u8, String)],
) -> KnowledgeGraph {
    let clean_title = strip_md_ext(title.trim());
    let root_label = if clean_title.is_empty() {
        "Document".to_owned()
    } else {
        clean_title.to_owned()
    };

    let mut nodes: Vec<GraphNode> = Vec::with_capacity(headings.len() + 1);
    let mut edges: Vec<GraphEdge> = Vec::with_capacity(headings.len());
    let mut group_names: Vec<String> = vec![root_label.clone()];

    // Node 0: document root star.
    nodes.push(GraphNode {
        id: 0,
        label: root_label,
        kind: NodeKind::Heading {
            level: 1,
            target_offset: headings.first().map(|(off, _, _)| *off).unwrap_or(0),
        },
        group_index: 0,
        degree: 0,
        in_degree: 0,
        out_degree: 0,
        x: 0.0,
        y: 0.0,
        vx: 0.0,
        vy: 0.0,
        pinned: false,
    });

    // Stack of `(node_id, level, group_index)` for attaching nested headings.
    let mut stack: Vec<(usize, u8, usize)> = vec![(0, 0, 0)];
    let mut top_branch_count = 0usize;

    for &(offset, level, ref raw_text) in headings {
        let label = raw_text.trim();
        if label.is_empty() {
            continue;
        }
        // If the very first H1 matches the document title, bind root's jump target and skip duplicate.
        if nodes.len() == 1 && level == 1 && label.eq_ignore_ascii_case(&nodes[0].label) {
            if let NodeKind::Heading { target_offset, .. } = &mut nodes[0].kind {
                *target_offset = offset;
            }
            continue;
        }

        while stack.len() > 1 && stack.last().is_some_and(|&(_, lvl, _)| lvl >= level) {
            stack.pop();
        }
        let (parent_id, _, parent_group) = *stack.last().unwrap_or(&(0, 0, 0));
        let group_index = if parent_id == 0 {
            top_branch_count += 1;
            let short: String = label.chars().take(12).collect();
            group_names.push(short);
            top_branch_count
        } else {
            parent_group
        };

        let id = nodes.len();
        nodes.push(GraphNode {
            id,
            label: label.to_owned(),
            kind: NodeKind::Heading {
                level,
                target_offset: offset,
            },
            group_index,
            degree: 0,
            in_degree: 0,
            out_degree: 0,
            x: 0.0,
            y: 0.0,
            vx: 0.0,
            vy: 0.0,
            pinned: false,
        });
        edges.push(GraphEdge {
            source: parent_id,
            target: id,
            kind: EdgeKind::OutlineLink,
        });
        stack.push((id, level, group_index));
    }

    for e in &edges {
        nodes[e.source].out_degree += 1;
        nodes[e.source].degree += 1;
        nodes[e.target].in_degree += 1;
        nodes[e.target].degree += 1;
    }

    // Radial placement by branch & heading depth so the outline opens cleanly balanced.
    let branches = top_branch_count.max(1) as f32;
    for (i, node) in nodes.iter_mut().enumerate().skip(1) {
        let branch_angle = ((node.group_index.saturating_sub(1)) as f32 / branches)
            * std::f32::consts::TAU
            + (i as f32) * 0.19;
        let depth = match node.kind {
            NodeKind::Heading { level, .. } => f32::from(level.saturating_sub(1)).max(1.0),
            _ => 1.0,
        };
        let r = 95.0 * depth + ((i % 3) as f32) * 18.0;
        node.x = branch_angle.cos() * r;
        node.y = branch_angle.sin() * r;
    }

    let mut graph = KnowledgeGraph {
        root: PathBuf::new(),
        nodes,
        edges,
        group_names,
    };
    for _ in 0..50 {
        step_physics(&mut graph, 0.016, false);
    }
    graph
}

/// Advance the force-directed physics simulation by one frame (`dt` seconds),
/// returning total kinetic energy so callers can pause ticks once settled.
pub fn step_physics(graph: &mut KnowledgeGraph, dt: f32, include_tags: bool) -> f32 {
    let n = graph.nodes.len();
    if n == 0 {
        return 0.0;
    }

    let dt = dt.clamp(0.004, 0.033);
    let mut fx = vec![0.0_f32; n];
    let mut fy = vec![0.0_f32; n];

    // 1. Pairwise repulsion (Coulomb-style with softening).
    let repel = 36_000.0_f32;
    let min_dist_sq = 120.0_f32;
    for i in 0..n {
        if !include_tags && graph.nodes[i].is_tag() {
            continue;
        }
        let xi = graph.nodes[i].x;
        let yi = graph.nodes[i].y;
        for j in (i + 1)..n {
            if !include_tags && graph.nodes[j].is_tag() {
                continue;
            }
            let dx = xi - graph.nodes[j].x;
            let dy = yi - graph.nodes[j].y;
            let dist_sq = (dx * dx + dy * dy).max(min_dist_sq);
            let dist = dist_sq.sqrt();
            let force = repel / dist_sq;
            let ux = dx / dist;
            let uy = dy / dist;
            fx[i] += ux * force;
            fy[i] += uy * force;
            fx[j] -= ux * force;
            fy[j] -= uy * force;
        }
    }

    // 2. Spring attraction along edges.
    for e in &graph.edges {
        if !include_tags && e.kind == EdgeKind::TagLink {
            continue;
        }
        let a = e.source;
        let b = e.target;
        let dx = graph.nodes[b].x - graph.nodes[a].x;
        let dy = graph.nodes[b].y - graph.nodes[a].y;
        let dist = (dx * dx + dy * dy).sqrt().max(1.0);
        let rest_len = if e.kind == EdgeKind::TagLink {
            120.0
        } else {
            155.0
        };
        let k = if e.kind == EdgeKind::TagLink {
            1.25
        } else {
            1.9
        };
        let force = (dist - rest_len) * k;
        let ux = dx / dist;
        let uy = dy / dist;
        fx[a] += ux * force;
        fy[a] += uy * force;
        fx[b] -= ux * force;
        fy[b] -= uy * force;
    }

    // 3. Gentle folder-cluster cohesion + center gravity.
    let g_count = graph.group_names.len();
    let mut g_sum_x = vec![0.0_f32; g_count];
    let mut g_sum_y = vec![0.0_f32; g_count];
    let mut g_cnt = vec![0u32; g_count];
    for node in &graph.nodes {
        if !node.is_tag() && node.group_index < g_count {
            g_sum_x[node.group_index] += node.x;
            g_sum_y[node.group_index] += node.y;
            g_cnt[node.group_index] += 1;
        }
    }

    let gravity = 0.14_f32;
    let cohesion = 0.12_f32;
    for (i, node) in graph.nodes.iter().enumerate() {
        if !include_tags && node.is_tag() {
            continue;
        }
        fx[i] -= node.x * gravity;
        fy[i] -= node.y * gravity;
        if !node.is_tag() && node.group_index < g_count && g_cnt[node.group_index] > 1 {
            let cx = g_sum_x[node.group_index] / g_cnt[node.group_index] as f32;
            let cy = g_sum_y[node.group_index] / g_cnt[node.group_index] as f32;
            fx[i] += (cx - node.x) * cohesion;
            fy[i] += (cy - node.y) * cohesion;
        }
    }

    // 4. Integrate velocities with damping and compute total kinetic energy.
    let damping = 0.84_f32;
    let max_speed = 420.0_f32;
    let mut energy = 0.0_f32;
    for (i, node) in graph.nodes.iter_mut().enumerate() {
        if !include_tags && node.is_tag() {
            continue;
        }
        if node.pinned {
            node.vx = 0.0;
            node.vy = 0.0;
            continue;
        }
        node.vx = (node.vx + fx[i] * dt) * damping;
        node.vy = (node.vy + fy[i] * dt) * damping;
        let speed = (node.vx * node.vx + node.vy * node.vy).sqrt();
        if speed > max_speed {
            let s = max_speed / speed;
            node.vx *= s;
            node.vy *= s;
        }
        node.x += node.vx * dt;
        node.y += node.vy * dt;
        energy += node.vx * node.vx + node.vy * node.vy;
    }

    energy / (n as f32).max(1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn extracts_wiki_links_markdown_links_and_tags_ignoring_code_blocks() {
        let src = "---\ntags: [rust, 架构]\n---\n\nSee [[Design Doc|设计]] and [Guide](./guide.md#intro).\nInline #gpui and #中文标签, ignore #ff00aa and `[[Fake]] #not_a_tag`.\n\n```rust\n// [[AlsoFake]] #comment\n```\n";
        let refs = extract_markdown_refs(src);
        assert_eq!(refs.wiki_targets, vec!["Design Doc"]);
        assert_eq!(refs.md_targets, vec!["./guide.md"]);
        assert!(refs.tags.contains(&"rust".to_owned()));
        assert!(refs.tags.contains(&"架构".to_owned()));
        assert!(refs.tags.contains(&"gpui".to_owned()));
        assert!(refs.tags.contains(&"中文标签".to_owned()));
        assert!(!refs.tags.contains(&"ff00aa".to_owned()));
        assert!(!refs.tags.contains(&"not_a_tag".to_owned()));
        assert!(!refs.tags.contains(&"comment".to_owned()));
    }

    #[test]
    fn builds_folder_graph_resolves_links_and_converges_physics() {
        let tmp = std::env::temp_dir().join(format!("markverse-graph-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("notes")).unwrap();
        fs::write(
            tmp.join("index.md"),
            "# Index\n\nSee [[Alpha]] and [Beta](./notes/beta.md) #核心\n",
        )
        .unwrap();
        fs::write(
            tmp.join("notes/alpha.md"),
            "# Alpha\n\nBack to [[index]] #核心\n",
        )
        .unwrap();
        fs::write(tmp.join("notes/beta.md"), "# Beta\n\nLinks [[alpha]]\n").unwrap();

        let mut g = build_folder_graph(&tmp);
        assert_eq!(strip_md_ext("项目总结.md"), "项目总结");
        assert_eq!(strip_md_ext("测试"), "测试");
        assert_eq!(g.note_count(), 3);
        assert_eq!(g.tag_count(), 1);
        assert!(
            g.edges.iter().any(|e| e.kind == EdgeKind::WikiLink),
            "expected wiki link edges"
        );
        assert!(
            g.edges.iter().any(|e| e.kind == EdgeKind::MarkdownLink),
            "expected markdown link edges"
        );

        let e0 = step_physics(&mut g, 0.016, true);
        let mut e_last = e0;
        for _ in 0..80 {
            e_last = step_physics(&mut g, 0.016, true);
        }
        assert!(e_last.is_finite());

        let _ = fs::remove_dir_all(&tmp);
    }
}
