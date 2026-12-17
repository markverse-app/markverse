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
        macro_rules! flags { ($($name:literal),*) => { match path {
            $(concat!("markverse/flags/",$name,".svg") => return Ok(Some(Cow::Borrowed(include_bytes!(concat!("../../assets/flags/",$name,".svg")))))),*,
            _=>{}
        } } }
        flags!("zh-cn", "en", "ja", "ko");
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
            "window-close"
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

pub fn language_flag_asset(lang: crate::preferences::UiLanguage) -> Option<&'static str> {
    match lang {
        crate::preferences::UiLanguage::ZhCn | crate::preferences::UiLanguage::ZhTw => {
            Some("markverse/flags/zh-cn.svg")
        }
        crate::preferences::UiLanguage::En => Some("markverse/flags/en.svg"),
        crate::preferences::UiLanguage::Ja => Some("markverse/flags/ja.svg"),
        crate::preferences::UiLanguage::Ko => Some("markverse/flags/ko.svg"),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::preferences::UiLanguage;

    #[test]
    fn language_flag_assets_load_for_all_languages() {
        assert_eq!(
            language_flag_asset(UiLanguage::ZhTw),
            Some("markverse/flags/zh-cn.svg")
        );
        for lang in [
            UiLanguage::ZhCn,
            UiLanguage::ZhTw,
            UiLanguage::En,
            UiLanguage::Ja,
            UiLanguage::Ko,
        ] {
            let path = language_flag_asset(lang).expect("expected flag SVG asset");
            let bytes = Assets
                .load(path)
                .expect("asset load error")
                .expect("embedded flag SVG missing");
            let text = std::str::from_utf8(&bytes).expect("valid UTF-8 SVG");
            assert!(text.contains("<svg"), "{path} should contain <svg root");
        }
    }
}
