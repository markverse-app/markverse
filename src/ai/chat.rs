//! Pure-Rust multi-turn companion chat state (`ChatConversation`), visible
//! `@` context attachments, and Markdown proposal extraction for M4.

use super::{
    ChatMessage, ChatRole, ContextBudget, ContextItem, ContextKind, assemble_context_block,
    inline::strip_accidental_markdown_fence,
};
use std::path::PathBuf;

/// One user-visible `@` context attachment staged for the next chat turn.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatAttachment {
    pub id: String,
    pub kind: ContextKind,
    pub label: String,
    pub path: Option<PathBuf>,
    pub content: String,
}

impl ChatAttachment {
    pub fn char_count(&self) -> usize {
        self.content.chars().count()
    }
}

/// One rendered turn in the companion chat timeline.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ChatTurn {
    pub id: u64,
    pub role: ChatRole,
    pub content: String,
    pub reasoning: String,
    pub show_reasoning: bool,
    pub attachment_labels: Vec<String>,
    pub streaming: bool,
    pub error: Option<String>,
}

/// Complete state of a workspace-local companion chat conversation.
#[derive(Clone, Debug, Default)]
pub struct ChatConversation {
    next_turn_id: u64,
    pub turns: Vec<ChatTurn>,
    pub attachments: Vec<ChatAttachment>,
}

impl ChatConversation {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn add_attachment(&mut self, att: ChatAttachment) {
        if let Some(existing) = self.attachments.iter_mut().find(|a| a.id == att.id) {
            *existing = att;
        } else {
            self.attachments.push(att);
        }
    }

    pub fn remove_attachment(&mut self, id: &str) {
        self.attachments.retain(|a| a.id != id);
    }

    pub fn has_attachment(&self, id: &str) -> bool {
        self.attachments.iter().any(|a| a.id == id)
    }

    pub fn clear(&mut self) {
        self.turns.clear();
        self.attachments.clear();
    }

    /// Push a user turn + placeholder streaming assistant turn, returning `(assistant_turn_id, extra_system, messages)`.
    pub fn begin_turn(&mut self, user_text: String) -> (u64, String, Vec<ChatMessage>) {
        let labels: Vec<String> = self.attachments.iter().map(|a| a.label.clone()).collect();
        let ctx_items: Vec<ContextItem> = self
            .attachments
            .iter()
            .map(|a| ContextItem {
                kind: a.kind.clone(),
                label: a.label.clone(),
                path: a.path.clone(),
                content: a.content.clone(),
            })
            .collect();
        let assembled_ctx = assemble_context_block(&ctx_items, ContextBudget::default());

        self.next_turn_id += 1;
        let user_id = self.next_turn_id;
        self.turns.push(ChatTurn {
            id: user_id,
            role: ChatRole::User,
            content: user_text.clone(),
            reasoning: String::new(),
            show_reasoning: false,
            attachment_labels: labels,
            streaming: false,
            error: None,
        });

        // Build bounded history (up to last 16 completed turns) + latest user message with visible context.
        let mut messages: Vec<ChatMessage> = Vec::new();
        let prior = &self.turns[..self.turns.len().saturating_sub(1)];
        let start = prior.len().saturating_sub(16);
        for turn in &prior[start..] {
            if turn.error.is_some() || turn.content.trim().is_empty() {
                continue;
            }
            messages.push(ChatMessage {
                role: turn.role,
                content: turn.content.clone(),
            });
        }
        let latest_content = if assembled_ctx.is_empty() {
            user_text
        } else {
            format!("{assembled_ctx}\n用户请求：\n{user_text}")
        };
        messages.push(ChatMessage::user(latest_content));

        self.next_turn_id += 1;
        let assistant_id = self.next_turn_id;
        self.turns.push(ChatTurn {
            id: assistant_id,
            role: ChatRole::Assistant,
            content: String::new(),
            reasoning: String::new(),
            show_reasoning: false,
            attachment_labels: Vec::new(),
            streaming: true,
            error: None,
        });

        let extra_system = "You are MarkVerse's persistent Markdown writing companion in the side drawer. \
Reference any attached `<context>` blocks accurately without hallucinating unseen files. \
When proposing document rewrites or sections to insert, format them as clean, ready-to-paste GitHub-Flavored Markdown.";

        (assistant_id, extra_system.to_owned(), messages)
    }

    pub fn push_delta(&mut self, turn_id: u64, delta: &str, reasoning: bool) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            if reasoning {
                turn.reasoning.push_str(delta);
            } else {
                turn.content.push_str(delta);
            }
        }
    }

    pub fn finish_turn(&mut self, turn_id: u64, error: Option<String>) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.streaming = false;
            if let Some(err) = error {
                turn.error = Some(err);
            } else if turn.content.trim().is_empty() && turn.reasoning.trim().is_empty() {
                turn.error = Some("模型未返回有效回复，请重试".into());
            }
        }
    }

    pub fn toggle_reasoning(&mut self, turn_id: u64) {
        if let Some(turn) = self.turns.iter_mut().find(|t| t.id == turn_id) {
            turn.show_reasoning = !turn.show_reasoning;
        }
    }
}

/// Extract clean Markdown from an assistant reply suitable for direct document insertion.
pub fn extract_insertable_markdown(reply: &str) -> String {
    strip_accidental_markdown_fence(reply).trim().to_owned()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn conversation_deduplicates_attachments_and_assembles_history() {
        let mut conv = ChatConversation::new();
        conv.add_attachment(ChatAttachment {
            id: "doc:a".into(),
            kind: ContextKind::File,
            label: "需求.md".into(),
            path: Some(PathBuf::from("需求.md")),
            content: "# 需求\n初版".into(),
        });
        conv.add_attachment(ChatAttachment {
            id: "doc:a".into(),
            kind: ContextKind::File,
            label: "需求.md".into(),
            path: Some(PathBuf::from("需求.md")),
            content: "# 需求\n修订版".into(),
        });
        assert_eq!(conv.attachments.len(), 1);
        assert!(conv.attachments[0].content.contains("修订版"));

        let (aid, _sys, msgs) = conv.begin_turn("帮我总结重点".into());
        assert_eq!(msgs.len(), 1);
        assert!(msgs[0].content.contains("修订版"));
        assert!(msgs[0].content.contains("帮我总结重点"));

        conv.push_delta(aid, "核心重点如下：", false);
        conv.push_delta(aid, "\n- 支持多文件上下文", false);
        conv.finish_turn(aid, None);
        assert_eq!(conv.turns.len(), 2);
        assert!(!conv.turns[1].streaming);
        assert_eq!(
            extract_insertable_markdown("```markdown\n- 要点\n```"),
            "- 要点"
        );
    }
}
