use gpui_kit::{AssetSource, SharedString, component::Icon};
use std::borrow::Cow;

pub struct Assets;
pub const WINDOW_ICONS: [&str; 4] = [
    "window-minimize",
    "window-maximize",
    "window-restore",
    "window-close",
];
impl AssetSource for Assets {
    fn load(&self, path: &str) -> anyhow::Result<Option<Cow<'static, [u8]>>> {
        if path == "markverse/brand-icon.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-icon.png"
            ))));
        }
        if path == "markverse/brand-icon-light.png" {
            return Ok(Some(Cow::Borrowed(include_bytes!(
                "../../assets/brand-icon-light.png"
            ))));
        }
        // TitleBar requests toolkit paths; supply the same embedded vectors as
        // the rest of MarkVerse instead of relying on a second window icon family.
        let path = match path {
            "icons/window-minimize.svg" => "markverse/window-minimize.svg",
            "icons/window-maximize.svg" => "markverse/window-maximize.svg",
            "icons/window-restore.svg" => "markverse/window-restore.svg",
            "icons/window-close.svg" => "markverse/window-close.svg",
            path => path,
        };
        macro_rules! icons { ($($name:literal),*) => { match path {
            $(concat!("markverse/",$name,".svg") => return Ok(Some(Cow::Borrowed(include_bytes!(concat!("../../assets/icons/",$name,".svg")))))),*,
            _=>{}
        } } }
        icons!(
            "mark",
            "file",
            "lock",
            "folder",
            "close",
            "plus",
            "sidebar",
            "search",
            "save",
            "more",
            "menu",
            "focus",
            "exit-focus",
            "appearance",
            "sun",
            "moon",
            "settings",
            "keyboard",
            "github",
            "bold",
            "italic",
            "underline",
            "math",
            "diagram",
            "text-color",
            "bg-color",
            "no-color",
            "code",
            "link",
            "list",
            "task-list",
            "numbered-list",
            "quote",
            "paragraph",
            "check",
            "chevron",
            "chevron-right",
            "chevrons-left",
            "undo",
            "read",
            "eye",
            "export",
            "export-pdf",
            "export-word",
            "export-html",
            "edit",
            "format",
            "h1",
            "h2",
            "h3",
            "divider",
            "table",
            "image",
            "sparkles",
            "wand",
            "align-left",
            "align-center",
            "align-right",
            "copy",
            "outline",
            "graph",
            "grip",
            "highlight",
            "history",
            "pin",
            "trash",
            "row-above",
            "row-below",
            "row-delete",
            "col-before",
            "col-after",
            "col-delete",
            "previous",
            "next",
            "refresh",
            "minus",
            "dirty",
            "strikethrough",
            "recovery",
            "window-minimize",
            "window-maximize",
            "window-restore",
            "window-close",
            "ai-deepseek",
            "ai-openai",
            "ai-claude",
            "ai-gemini",
            "ai-qwen",
            "ai-kimi",
            "ai-openrouter",
            "ai-aiapi-network",
            "ai-ollama",
            "ai-claude-cli",
            "ai-codex-cli",
            "ai-gemini-cli",
            "ai-antigravity-cli",
            "ai-opencode-cli",
            "ai-custom"
        );
        gpui_kit::assets::Assets.load(path)
    }
    fn list(&self, path: &str) -> anyhow::Result<Vec<SharedString>> {
        gpui_kit::assets::Assets.list(path)
    }
}
pub fn icon(name: &str) -> Icon {
    Icon::default().path(format!("markverse/{name}.svg"))
}

/// Theme-aware brand tint color for AI provider preset marks (`None` = inherit theme ink).
pub fn ai_preset_icon_color(
    preset: crate::preferences::AiProviderPresetId,
    dark: bool,
) -> Option<u32> {
    use crate::preferences::AiProviderPresetId as P;
    match preset {
        P::DeepSeek => Some(if dark { 0x7599FF } else { 0x5786FE }),
        P::ClaudeCli => Some(if dark { 0xE58B6D } else { 0xD97757 }),
        P::Gemini | P::GeminiCli => Some(if dark { 0xA892CE } else { 0x8E75B2 }),
        P::Qwen => Some(if dark { 0xFF8533 } else { 0xFF6A00 }),
        P::CodexCli => Some(if dark { 0x8C9EFF } else { 0x6D82FF }),
        P::AntigravityCli => Some(if dark { 0x60A5FA } else { 0x4285F4 }),
        P::OpenRouter => Some(if dark { 0x94A3B8 } else { 0x475569 }),
        P::AiApiNetwork => Some(if dark { 0x7C99FF } else { 0x2050FF }),
        P::Anthropic | P::OpenAi | P::Moonshot | P::Ollama | P::OpenCodeCli | P::Custom => None,
    }
}
