//! Read-only local workspace tools and editorial style memory for MarkVerse AI Studio.
//!
//! Design invariants:
//! - **100% read-only**: tools may inspect workspace files, never create/modify/delete them.
//! - **Strict workspace confinement**: every resolved path is canonicalized and verified to stay
//!   within the canonicalized workspace root.
//! - **Bounded I/O**: strict caps on file count, file size, line count, and output characters.
//! - **Provider-agnostic XML protocol**: `<mv_tool name="..." .../>` works identically across
//!   OpenAI, Anthropic, Gemini, DeepSeek, Qwen, OpenRouter, and local Ollama.

use std::{
    fs,
    path::{Path, PathBuf},
};

/// Maximum number of autonomous tool-call rounds per user turn.
pub const MAX_AGENT_TOOL_ROUNDS: usize = 4;

/// Maximum number of tool calls executed in a single round.
const MAX_CALLS_PER_ROUND: usize = 4;

/// Maximum number of files returned by `list_files`.
const MAX_LIST_FILES: usize = 80;

/// Maximum number of search matches returned by `search_workspace`.
const MAX_SEARCH_MATCHES: usize = 20;

/// Maximum file size scanned or read by workspace tools (512 KiB).
const MAX_TOOL_FILE_BYTES: u64 = 512 * 1024;

/// Maximum lines returned by a single `read_file` call.
const MAX_READ_LINES: usize = 160;

/// Maximum UTF-8 bytes returned by a single `read_file` call.
const MAX_READ_OUTPUT_BYTES: usize = 16 * 1024;

/// Maximum UTF-8 bytes loaded from `.markverse/style.md`.
pub const MAX_STYLE_GUIDE_BYTES: usize = 4096;

/// Relative path of the optional workspace editorial style guide.
pub const STYLE_GUIDE_REL_PATH: &str = ".markverse/style.md";

/// One transparent tool execution record shown as a compact pill in AI Studio.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct AgentToolTrace {
    pub tool: String,
    pub target: String,
    pub summary: String,
    pub ok: bool,
}

/// Parsed read-only tool invocation emitted by the AI Studio agent.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum ToolCall {
    ListFiles {
        subdir: Option<String>,
    },
    SearchWorkspace {
        query: String,
    },
    ReadFile {
        path: String,
        start_line: Option<usize>,
        end_line: Option<usize>,
    },
}

/// Lightweight snapshot of one currently open editor tab so workspace tools
/// can inspect open/unsaved documents even when no workspace folder is open.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct OpenTabDoc {
    pub name: String,
    pub path: Option<PathBuf>,
    pub content: String,
}

/// Read-only execution context for workspace tools: optional folder root + live open tabs.
#[derive(Clone, Debug, Default)]
pub struct ToolContext {
    pub workspace_root: Option<PathBuf>,
    pub open_tabs: Vec<OpenTabDoc>,
}

/// Result of executing one [`ToolCall`] against a local workspace root.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ToolExecution {
    pub trace: AgentToolTrace,
    pub xml_result: String,
}

/// Parse `<mv_tool name="..." .../>` invocations from an assistant response (ignoring `<think>`).
/// Also tolerates Qwen/Hermes-style `<function=mv_tool name="..." .../>` wrappers.
pub fn parse_tool_calls(reply: &str) -> Vec<ToolCall> {
    let cleaned = super::chat::strip_think_blocks(reply);
    let mut calls = Vec::new();
    let mut rest = cleaned.as_str();

    while let Some((rel, marker_len)) = find_next_tool_open(rest) {
        let candidate = &rest[rel..];
        let Some(gt) = candidate.find('>') else {
            break;
        };
        let tag_header = &candidate[..=gt];
        let after_open = &candidate[gt + 1..];

        if let Some(name) = parse_attr(tag_header, "name") {
            match name.to_ascii_lowercase().as_str() {
                "list_files" => {
                    let subdir = parse_attr(tag_header, "subdir")
                        .or_else(|| parse_attr(tag_header, "path"))
                        .filter(|s| !s.trim().is_empty());
                    calls.push(ToolCall::ListFiles { subdir });
                }
                "search_workspace" => {
                    if let Some(query) = parse_attr(tag_header, "query")
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                    {
                        calls.push(ToolCall::SearchWorkspace { query });
                    }
                }
                "read_file" => {
                    if let Some(path) = parse_attr(tag_header, "path")
                        .map(|s| s.trim().to_owned())
                        .filter(|s| !s.is_empty())
                    {
                        let start_line = parse_attr(tag_header, "start_line")
                            .and_then(|v| v.parse::<usize>().ok());
                        let end_line = parse_attr(tag_header, "end_line")
                            .and_then(|v| v.parse::<usize>().ok());
                        calls.push(ToolCall::ReadFile {
                            path,
                            start_line,
                            end_line,
                        });
                    }
                }
                _ => {}
            }
            if calls.len() >= MAX_CALLS_PER_ROUND {
                break;
            }
        }

        let _ = marker_len;
        // Advance past optional `</mv_tool>` closing tag if not self-closing.
        if !tag_header[..tag_header.len() - 1].trim_end().ends_with('/')
            && let Some(close_rel) = find_ascii_ci(after_open, "</mv_tool>")
        {
            rest = &after_open[close_rel + "</mv_tool>".len()..];
        } else {
            rest = after_open;
        }
    }

    calls
}

fn find_next_tool_open(haystack: &str) -> Option<(usize, usize)> {
    let lower = haystack.to_ascii_lowercase();
    let a = lower.find("<mv_tool").map(|p| (p, "<mv_tool".len()));
    let b = lower
        .find("<function=mv_tool")
        .map(|p| (p, "<function=mv_tool".len()));
    match (a, b) {
        (Some(x), Some(y)) => Some(if x.0 <= y.0 { x } else { y }),
        (Some(x), None) => Some(x),
        (None, Some(y)) => Some(y),
        (None, None) => None,
    }
}

/// Remove `<mv_tool .../>` tags, Qwen `<tool_call>...</tool_call>` wrappers, and incomplete
/// trailing prefixes during streaming so raw XML tool calls never flash into visible chat prose.
pub fn strip_tool_calls(raw: &str) -> String {
    let mut s = raw.to_owned();
    // First strip any `<tool_call>...</tool_call>` blocks (including unclosed trailing `<tool_call`).
    while let Some(start) = find_ascii_ci(&s, "<tool_call") {
        if let Some(close_rel) = find_ascii_ci(&s[start..], "</tool_call>") {
            let end = start + close_rel + "</tool_call>".len();
            s.replace_range(start..end, "");
        } else {
            s.truncate(start);
            break;
        }
    }

    let mut out = String::with_capacity(s.len());
    let mut rest = s.as_str();

    while let Some((rel, _)) = find_next_tool_open(rest) {
        out.push_str(&rest[..rel]);
        let candidate = &rest[rel..];
        let Some(gt) = candidate.find('>') else {
            // Incomplete `<mv_tool...` still streaming: hide tail.
            rest = "";
            break;
        };
        let tag_header = &candidate[..=gt];
        let after_open = &candidate[gt + 1..];
        if !tag_header[..tag_header.len() - 1].trim_end().ends_with('/')
            && let Some(close_rel) = find_ascii_ci(after_open, "</mv_tool>")
        {
            rest = &after_open[close_rel + "</mv_tool>".len()..];
        } else {
            rest = after_open;
        }
    }
    out.push_str(rest);
    for stray in ["</tool_call>", "</parameter>", "</invoke>"] {
        if out.contains(stray) {
            out = out.replace(stray, "");
        }
    }
    out
}

/// Execute a single read-only [`ToolCall`] confined strictly to `workspace_root`.
pub fn execute_tool_call(workspace_root: &Path, call: &ToolCall) -> ToolExecution {
    execute_tool_call_in_context(
        &ToolContext {
            workspace_root: Some(workspace_root.to_path_buf()),
            open_tabs: Vec::new(),
        },
        call,
    )
}

/// Execute a single read-only [`ToolCall`] across both live open editor tabs and
/// an optional workspace folder root.
pub fn execute_tool_call_in_context(ctx: &ToolContext, call: &ToolCall) -> ToolExecution {
    let canon_root = ctx
        .workspace_root
        .as_deref()
        .and_then(|p| fs::canonicalize(p).ok());

    if canon_root.is_none() && ctx.open_tabs.is_empty() {
        return ToolExecution {
            trace: AgentToolTrace {
                tool: call_name(call).into(),
                target: String::new(),
                summary: "workspace unavailable".into(),
                ok: false,
            },
            xml_result: format!(
                "<mv_tool_result name=\"{}\" status=\"error\">No workspace folder or open tabs available.</mv_tool_result>",
                call_name(call)
            ),
        };
    }

    match call {
        ToolCall::ListFiles { subdir } => {
            execute_list_files(canon_root.as_deref(), &ctx.open_tabs, subdir.as_deref())
        }
        ToolCall::SearchWorkspace { query } => {
            execute_search_workspace(canon_root.as_deref(), &ctx.open_tabs, query)
        }
        ToolCall::ReadFile {
            path,
            start_line,
            end_line,
        } => execute_read_file(
            canon_root.as_deref(),
            &ctx.open_tabs,
            path,
            *start_line,
            *end_line,
        ),
    }
}

/// Load `<workspace>/.markverse/style.md` if present, bounded to [`MAX_STYLE_GUIDE_BYTES`].
pub fn load_workspace_style_guide(workspace_root: &Path) -> Option<String> {
    let path = workspace_root.join(".markverse").join("style.md");
    let meta = fs::metadata(&path).ok()?;
    if !meta.is_file() || meta.len() == 0 {
        return None;
    }
    let raw = fs::read_to_string(&path).ok()?;
    let trimmed = raw.trim();
    if trimmed.is_empty() {
        return None;
    }
    if trimmed.len() <= MAX_STYLE_GUIDE_BYTES {
        Some(trimmed.to_owned())
    } else {
        let mut end = MAX_STYLE_GUIDE_BYTES;
        while end > 0 && !trimmed.is_char_boundary(end) {
            end -= 1;
        }
        Some(trimmed[..end].to_owned())
    }
}

fn call_name(call: &ToolCall) -> &'static str {
    match call {
        ToolCall::ListFiles { .. } => "list_files",
        ToolCall::SearchWorkspace { .. } => "search_workspace",
        ToolCall::ReadFile { .. } => "read_file",
    }
}

fn execute_list_files(
    canon_root: Option<&Path>,
    open_tabs: &[OpenTabDoc],
    subdir: Option<&str>,
) -> ToolExecution {
    let target_label = subdir.unwrap_or(".").to_owned();
    let mut entries: Vec<String> = Vec::new();

    // Include currently open tabs when listing workspace root.
    if subdir
        .map(str::trim)
        .is_none_or(|s| s.is_empty() || s == ".")
    {
        for tab in open_tabs {
            let line_count = tab.content.lines().count();
            entries.push(format!("{} (open tab, {line_count} lines)", tab.name));
        }
    }

    let mut disk_files = Vec::new();
    if let Some(root) = canon_root {
        let base_dir = match subdir.map(str::trim).filter(|s| !s.is_empty() && *s != ".") {
            Some(rel) => match resolve_contained_path(root, rel) {
                Ok(p) if p.is_dir() => Some(p),
                _ => None,
            },
            None => Some(root.to_path_buf()),
        };
        if let Some(dir) = base_dir {
            collect_markdown_files(root, &dir, &mut disk_files, MAX_LIST_FILES + 1);
            disk_files.sort();
        } else if entries.is_empty() {
            return ToolExecution {
                trace: AgentToolTrace {
                    tool: "list_files".into(),
                    target: target_label,
                    summary: "folder not found".into(),
                    ok: false,
                },
                xml_result:
                    "<mv_tool_result name=\"list_files\" status=\"error\">Directory not found inside workspace.</mv_tool_result>"
                        .into(),
            };
        }
    }

    let mut truncated = false;
    for rel in disk_files {
        if entries.len() >= MAX_LIST_FILES {
            truncated = true;
            break;
        }
        entries.push(rel);
    }

    let count = entries.len();
    let mut body = entries.join("\n");
    if truncated {
        body.push_str("\n... (truncated)");
    }
    if body.is_empty() {
        body = "(no Markdown files found)".into();
    }

    ToolExecution {
        trace: AgentToolTrace {
            tool: "list_files".into(),
            target: target_label,
            summary: format!("{count} files"),
            ok: true,
        },
        xml_result: format!(
            "<mv_tool_result name=\"list_files\" count=\"{count}\">\n{body}\n</mv_tool_result>"
        ),
    }
}

fn execute_search_workspace(
    canon_root: Option<&Path>,
    open_tabs: &[OpenTabDoc],
    query: &str,
) -> ToolExecution {
    let needle = query.to_lowercase();
    let mut matches = Vec::new();

    // 1. Search open tabs first (both tab title/filename and live in-memory lines).
    for tab in open_tabs {
        if matches.len() >= MAX_SEARCH_MATCHES {
            break;
        }
        if tab.name.to_lowercase().contains(&needle) {
            let preview: String = tab
                .content
                .lines()
                .find(|l| !l.trim().is_empty())
                .unwrap_or("(empty)")
                .trim()
                .chars()
                .take(120)
                .collect();
            matches.push(format!("{} (open tab): {preview}", tab.name));
            if matches.len() >= MAX_SEARCH_MATCHES {
                break;
            }
        }
        for (idx, line) in tab.content.lines().enumerate() {
            if line.to_lowercase().contains(&needle) {
                let snippet: String = line.trim().chars().take(160).collect();
                matches.push(format!("{}:{}: {snippet}", tab.name, idx + 1));
                if matches.len() >= MAX_SEARCH_MATCHES {
                    break;
                }
            }
        }
    }

    // 2. Search disk files inside workspace root.
    if let Some(root) = canon_root
        && matches.len() < MAX_SEARCH_MATCHES
    {
        let mut files = Vec::new();
        collect_markdown_files(root, root, &mut files, 400);
        files.sort();

        for rel in files {
            if matches.len() >= MAX_SEARCH_MATCHES {
                break;
            }
            if rel.to_lowercase().contains(&needle) {
                matches.push(format!("{rel}: (filename match)"));
                if matches.len() >= MAX_SEARCH_MATCHES {
                    break;
                }
            }
            let full = root.join(&rel);
            let Ok(meta) = fs::metadata(&full) else {
                continue;
            };
            if meta.len() > MAX_TOOL_FILE_BYTES {
                continue;
            }
            let Ok(content) = fs::read_to_string(&full) else {
                continue;
            };
            for (idx, line) in content.lines().enumerate() {
                if line.to_lowercase().contains(&needle) {
                    let snippet: String = line.trim().chars().take(160).collect();
                    matches.push(format!("{rel}:{}: {snippet}", idx + 1));
                    if matches.len() >= MAX_SEARCH_MATCHES {
                        break;
                    }
                }
            }
        }
    }

    let count = matches.len();
    let body = if matches.is_empty() {
        format!("No matches for \"{query}\".")
    } else {
        matches.join("\n")
    };

    ToolExecution {
        trace: AgentToolTrace {
            tool: "search_workspace".into(),
            target: query.to_owned(),
            summary: format!("{count} matches"),
            ok: true,
        },
        xml_result: format!(
            "<mv_tool_result name=\"search_workspace\" query=\"{}\" count=\"{count}\">\n{body}\n</mv_tool_result>",
            escape_attr(query)
        ),
    }
}

fn find_matching_open_tab<'a>(open_tabs: &'a [OpenTabDoc], query: &str) -> Option<&'a OpenTabDoc> {
    let q = query
        .trim()
        .trim_start_matches("tab:")
        .trim_start_matches("./")
        .replace('\\', "/");
    let q_lower = q.to_lowercase();
    let q_stem = Path::new(&q_lower)
        .file_stem()
        .and_then(|s| s.to_str())
        .unwrap_or(&q_lower);

    open_tabs.iter().find(|tab| {
        let name_lower = tab.name.to_lowercase();
        let name_stem = Path::new(&name_lower)
            .file_stem()
            .and_then(|s| s.to_str())
            .unwrap_or(&name_lower);
        name_lower == q_lower
            || name_stem == q_stem
            || tab.path.as_ref().is_some_and(|p| {
                let p_norm = p.to_string_lossy().replace('\\', "/").to_lowercase();
                p_norm == q_lower || p_norm.ends_with(&format!("/{q_lower}"))
            })
    })
}

fn format_read_lines(
    label: &str,
    content: &str,
    start_line: Option<usize>,
    end_line: Option<usize>,
) -> ToolExecution {
    let lines: Vec<&str> = content.lines().collect();
    let total_lines = lines.len();
    let lo = start_line.unwrap_or(1).max(1);
    let hi = end_line
        .unwrap_or(lo.saturating_add(MAX_READ_LINES - 1))
        .min(lo.saturating_add(MAX_READ_LINES - 1))
        .min(total_lines.max(1));

    let mut out = String::new();
    let mut shown = 0usize;
    if total_lines > 0 && lo <= total_lines {
        for (idx, line) in lines[lo - 1..hi].iter().enumerate() {
            let formatted = format!("{}: {line}\n", lo + idx);
            if out.len() + formatted.len() > MAX_READ_OUTPUT_BYTES {
                out.push_str("... (output truncated)\n");
                break;
            }
            out.push_str(&formatted);
            shown += 1;
        }
    }

    let summary = if shown == total_lines {
        format!("{total_lines} lines")
    } else {
        format!("L{lo}–{} / {total_lines}", lo + shown.saturating_sub(1))
    };

    ToolExecution {
        trace: AgentToolTrace {
            tool: "read_file".into(),
            target: label.to_owned(),
            summary,
            ok: true,
        },
        xml_result: format!(
            "<mv_tool_result name=\"read_file\" path=\"{}\" total_lines=\"{total_lines}\">\n{}</mv_tool_result>",
            escape_attr(label),
            out
        ),
    }
}

fn execute_read_file(
    canon_root: Option<&Path>,
    open_tabs: &[OpenTabDoc],
    rel_path: &str,
    start_line: Option<usize>,
    end_line: Option<usize>,
) -> ToolExecution {
    // 1. Check live open tabs first (handles unsaved tabs and files outside folder root).
    if let Some(tab) = find_matching_open_tab(open_tabs, rel_path) {
        return format_read_lines(&tab.name, &tab.content, start_line, end_line);
    }

    // 2. Fall back to reading a contained file under the workspace folder root.
    let Some(root) = canon_root else {
        return ToolExecution {
            trace: AgentToolTrace {
                tool: "read_file".into(),
                target: rel_path.to_owned(),
                summary: "not found".into(),
                ok: false,
            },
            xml_result: format!(
                "<mv_tool_result name=\"read_file\" path=\"{}\" status=\"error\">No matching open tab or workspace folder file found.</mv_tool_result>",
                escape_attr(rel_path)
            ),
        };
    };

    let Ok(full) = resolve_contained_path(root, rel_path) else {
        return ToolExecution {
            trace: AgentToolTrace {
                tool: "read_file".into(),
                target: rel_path.to_owned(),
                summary: "not found".into(),
                ok: false,
            },
            xml_result: format!(
                "<mv_tool_result name=\"read_file\" path=\"{}\" status=\"error\">File not found or outside workspace.</mv_tool_result>",
                escape_attr(rel_path)
            ),
        };
    };

    let Ok(meta) = fs::metadata(&full) else {
        return ToolExecution {
            trace: AgentToolTrace {
                tool: "read_file".into(),
                target: rel_path.to_owned(),
                summary: "unreadable".into(),
                ok: false,
            },
            xml_result: format!(
                "<mv_tool_result name=\"read_file\" path=\"{}\" status=\"error\">Unable to read file metadata.</mv_tool_result>",
                escape_attr(rel_path)
            ),
        };
    };
    if !meta.is_file() || meta.len() > MAX_TOOL_FILE_BYTES {
        return ToolExecution {
            trace: AgentToolTrace {
                tool: "read_file".into(),
                target: rel_path.to_owned(),
                summary: "too large".into(),
                ok: false,
            },
            xml_result: format!(
                "<mv_tool_result name=\"read_file\" path=\"{}\" status=\"error\">File is not a regular file or exceeds 512 KiB limit.</mv_tool_result>",
                escape_attr(rel_path)
            ),
        };
    }

    let Ok(content) = fs::read_to_string(&full) else {
        return ToolExecution {
            trace: AgentToolTrace {
                tool: "read_file".into(),
                target: rel_path.to_owned(),
                summary: "not UTF-8".into(),
                ok: false,
            },
            xml_result: format!(
                "<mv_tool_result name=\"read_file\" path=\"{}\" status=\"error\">File is not valid UTF-8 text.</mv_tool_result>",
                escape_attr(rel_path)
            ),
        };
    };

    format_read_lines(rel_path, &content, start_line, end_line)
}

fn resolve_contained_path(canon_root: &Path, rel: &str) -> Result<PathBuf, ()> {
    let cleaned = rel.trim().trim_start_matches(['/', '\\']);
    if cleaned.is_empty() {
        return Err(());
    }
    let joined = canon_root.join(cleaned);
    let canon = fs::canonicalize(&joined).map_err(|_| ())?;
    if canon.starts_with(canon_root) {
        Ok(canon)
    } else {
        Err(())
    }
}

fn collect_markdown_files(root: &Path, dir: &Path, out: &mut Vec<String>, limit: usize) {
    if out.len() >= limit {
        return;
    }
    let Ok(entries) = fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        if out.len() >= limit {
            break;
        }
        let path = entry.path();
        let name = entry.file_name();
        let name_str = name.to_string_lossy();
        if should_skip_dir(&name_str) {
            continue;
        }
        if path.is_dir() {
            collect_markdown_files(root, &path, out, limit);
        } else if is_readable_text_file(&path)
            && let Ok(rel) = path.strip_prefix(root)
        {
            out.push(rel.to_string_lossy().replace('\\', "/"));
        }
    }
}

fn should_skip_dir(name: &str) -> bool {
    matches!(
        name,
        ".git" | "target" | "node_modules" | ".next" | ".openidea" | "dist" | "build" | ".cache"
    ) || (name.starts_with('.') && name != ".markverse")
}

fn is_readable_text_file(path: &Path) -> bool {
    let Some(ext) = path.extension().and_then(|e| e.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "md" | "markdown" | "mdx" | "txt" | "toml" | "yaml" | "yml" | "json"
    )
}

fn find_ascii_ci(haystack: &str, needle: &str) -> Option<usize> {
    haystack
        .to_ascii_lowercase()
        .find(&needle.to_ascii_lowercase())
}

fn parse_attr(tag_header: &str, name: &str) -> Option<String> {
    let needle = format!("{name}=");
    let lower = tag_header.to_ascii_lowercase();
    let pos = lower.find(&needle)?;
    let rest = tag_header[pos + needle.len()..].trim_start();
    let quote = rest.chars().next()?;
    if quote == '"' || quote == '\'' {
        let inner = &rest[quote.len_utf8()..];
        let end = inner.find(quote)?;
        Some(inner[..end].to_owned())
    } else {
        let end = rest
            .find(|c: char| c.is_whitespace() || c == '>' || c == '/')
            .unwrap_or(rest.len());
        Some(rest[..end].to_owned())
    }
}

fn escape_attr(s: &str) -> String {
    s.replace('&', "&amp;")
        .replace('"', "&quot;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn parses_and_strips_mv_tool_calls_cleanly() {
        let reply = "Let me check your docs.\n<mv_tool name=\"search_workspace\" query=\"Quick Look\" />\n<mv_tool name=\"read_file\" path=\"docs/api.md\" start_line=\"1\" end_line=\"40\"></mv_tool>";
        let calls = parse_tool_calls(reply);
        assert_eq!(
            calls,
            vec![
                ToolCall::SearchWorkspace {
                    query: "Quick Look".into()
                },
                ToolCall::ReadFile {
                    path: "docs/api.md".into(),
                    start_line: Some(1),
                    end_line: Some(40),
                },
            ]
        );
        assert_eq!(strip_tool_calls(reply).trim(), "Let me check your docs.");
    }

    #[test]
    fn workspace_tools_read_search_and_block_path_traversal() {
        let tmp = std::env::temp_dir().join(format!("mv-tools-test-{}", std::process::id()));
        let _ = fs::remove_dir_all(&tmp);
        fs::create_dir_all(tmp.join("docs")).unwrap();
        fs::create_dir_all(tmp.join(".markverse")).unwrap();
        fs::write(
            tmp.join("docs/api.md"),
            "# API\n\nEndpoint: `/v1/export`\nSupports PDF and HTML.\n",
        )
        .unwrap();
        fs::write(tmp.join(".markverse/style.md"), "- Keep headings concise\n").unwrap();

        let listed = execute_tool_call(&tmp, &ToolCall::ListFiles { subdir: None });
        assert!(listed.trace.ok);
        assert!(listed.xml_result.contains("docs/api.md"));

        let searched = execute_tool_call(
            &tmp,
            &ToolCall::SearchWorkspace {
                query: "export".into(),
            },
        );
        assert!(searched.trace.ok);
        assert!(searched.xml_result.contains("docs/api.md:3:"));

        let read = execute_tool_call(
            &tmp,
            &ToolCall::ReadFile {
                path: "docs/api.md".into(),
                start_line: Some(1),
                end_line: Some(3),
            },
        );
        assert!(read.trace.ok);
        assert!(read.xml_result.contains("3: Endpoint: `/v1/export`"));

        let traversal = execute_tool_call(
            &tmp,
            &ToolCall::ReadFile {
                path: "../../etc/passwd".into(),
                start_line: None,
                end_line: None,
            },
        );
        assert!(!traversal.trace.ok);

        let style = load_workspace_style_guide(&tmp).expect("style guide should load");
        assert!(style.contains("Keep headings concise"));

        let _ = fs::remove_dir_all(&tmp);
    }

    #[test]
    fn parses_qwen_tool_call_wrappers_and_reads_open_tabs_without_folder() {
        let qwen_reply = "<tool_call>\n<function=mv_tool name=\"list_files\" />\n</tool_call>\
            <tool_call>\n<function=mv_tool name=\"search_workspace\" query=\"markverse-demo\" />\n</parameter>\n</invoke>\n</tool_call>";
        let calls = parse_tool_calls(qwen_reply);
        assert_eq!(
            calls,
            vec![
                ToolCall::ListFiles { subdir: None },
                ToolCall::SearchWorkspace {
                    query: "markverse-demo".into()
                },
            ]
        );
        assert_eq!(strip_tool_calls(qwen_reply).trim(), "");

        let ctx = ToolContext {
            workspace_root: None,
            open_tabs: vec![OpenTabDoc {
                name: "markverse-demo.md".into(),
                path: None,
                content: "# MarkVerse Demo\n\nPure Rust & GPUI.\n".into(),
            }],
        };
        let listed = execute_tool_call_in_context(&ctx, &ToolCall::ListFiles { subdir: None });
        assert!(listed.trace.ok);
        assert!(listed.xml_result.contains("markverse-demo.md"));

        let searched = execute_tool_call_in_context(
            &ctx,
            &ToolCall::SearchWorkspace {
                query: "markverse-demo".into(),
            },
        );
        assert!(searched.trace.ok);
        assert!(searched.xml_result.contains("markverse-demo.md"));

        let read = execute_tool_call_in_context(
            &ctx,
            &ToolCall::ReadFile {
                path: "markverse-demo".into(),
                start_line: None,
                end_line: None,
            },
        );
        assert!(read.trace.ok);
        assert!(read.xml_result.contains("Pure Rust & GPUI."));
    }
}
