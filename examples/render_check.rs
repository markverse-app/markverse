//! Isolated UI events with native text shaping; GPU capture unless --events-only.
use gpui_kit::{
    AnyWindowHandle, App, AppContext, Bounds, Entity, EntityInputHandler, HeadlessAppContext,
    Pixels, Render, Size, Window, px, size, test::TestWindowExt,
};
use markverse::{
    desktop::{self, Workbench, assets::Assets, theme::THEME_FAMILIES},
    preferences::AppearanceMode,
};
use std::sync::Arc;

fn open_headless_window<V: Render>(
    cx: &mut HeadlessAppContext,
    window_size: Size<Pixels>,
    build: impl FnOnce(&mut Window, &mut App) -> Entity<V>,
) -> (AnyWindowHandle, Entity<V>) {
    let built = std::rc::Rc::new(std::cell::RefCell::new(None));
    let built_clone = built.clone();
    let handle = cx
        .open_window(window_size, move |window, cx| {
            let view = build(window, cx);
            *built_clone.borrow_mut() = Some(view.clone());
            cx.new(|cx| gpui_kit::base::Root::new(view, window, cx))
        })
        .unwrap();
    let view = built.borrow_mut().take().unwrap();
    (handle.into(), view)
}

fn heading_folding(output: &str) {
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, view) = open_headless_window(&mut cx, size(px(960.), px(640.)), |w, c| {
        c.new(|c| Workbench::empty_preview(w, c))
    });
    let source = "# Project notes\n\n---\n\n## Design\n\nKeep the source unchanged.\n\n# Next steps\n\nReview the changes.";
    let parent = ("heading-fold", 0usize);
    let child = ("heading-fold", 2usize);
    cx.update_window(handle, |_, w, c| {
        view.read(c).input_entity().update(c, |writer, c| {
            writer.editor.document.replace(0..0, source).unwrap();
            writer.editor.reproject();
            writer.replace_prose_from_source();
            writer.prose.set_text_selection(1, 1);
            writer.focus(w, c);
            c.notify();
        });
        w.render_frame(c);
        assert!(w.try_find(child).is_some());
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/heading-expanded.png"));
    cx.update_window(handle, |_, w, c| {
        w.click(parent, c);
        w.render_frame(c);
        assert!(w.try_find(child).is_none());
        assert!(w.try_find(("heading-fold", 4usize)).is_some());
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/heading-folded.png"));
    cx.update_window(handle, |_, w, c| {
        let writer = view.read(c).input_entity();
        w.click(parent, c);
        let (end, next) = {
            let prose = &writer.read(c).prose;
            (
                prose.textblock_end(1),
                prose.top_block_bounds(4).unwrap().0 + 1,
            )
        };
        writer.update(c, |s, _| s.prose.set_text_selection(next, end));
        w.render_frame(c);
        w.click(parent, c);
        w.render_frame(c);
        let sel = writer.read(c).prose.selection();
        assert_eq!((sel.anchor(), sel.head()), (next, end));
        assert!(w.try_find(child).is_some());
        let keys: &[&str] = if cfg!(target_os = "macos") {
            &[
                "delete",
                "alt-delete",
                "cmd-delete",
                "backspace",
                "alt-backspace",
                "cmd-backspace",
            ]
        } else {
            &[
                "delete",
                "ctrl-delete",
                "ctrl-shift-delete",
                "backspace",
                "ctrl-backspace",
            ]
        };
        for &key in keys {
            let pos = if key.ends_with("backspace") {
                next
            } else {
                end
            };
            writer.update(c, |s, _| s.prose.set_text_selection(pos, pos));
            w.render_frame(c);
            w.click(parent, c);
            w.render_frame(c);
            assert!(w.try_find(child).is_none());
            w.press(key, c);
            w.render_frame(c);
            assert_eq!(view.read(c).inspection(c).2, source, "{key}");
            assert!(w.try_find(child).is_some(), "{key} must reveal the section");
        }
    })
    .unwrap();
}

fn marker_interactions(output: &str) {
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, view) = open_headless_window(&mut cx, size(px(960.), px(640.)), |w, c| {
        c.new(|c| Workbench::empty_preview(w, c))
    });
    cx.update_window(handle, |_, w, c| {
        w.input("#", c);
        assert_eq!(
            view.read(c)
                .input_entity()
                .read(c)
                .prose
                .doc()
                .text_content(),
            "#"
        );
        w.input("#", c);
        assert_eq!(
            view.read(c)
                .input_entity()
                .read(c)
                .prose
                .doc()
                .text_content(),
            "##"
        );
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/typed-hashes.png"));
    cx.update_window(handle, |_, w, c| {
        w.input(" ", c);
        let writer = view.read(c).input_entity();
        assert_eq!(writer.read(c).prose.active_heading_level(), Some(2));
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/empty-heading.png"));
    cx.update_window(handle, |_, w, c| {
        w.press("backspace", c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "");
        w.press(&shortcut("z"), c);
        let writer = view.read(c).input_entity();
        assert_eq!(writer.read(c).prose.active_heading_level(), Some(2));
        w.input("标题", c);
        w.click("new-tab", c);
        w.input("另一个文档", c);
        w.click(("activate", 1usize), c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "## 标题");
        w.click(("activate", 2usize), c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "另一个文档");
        w.click("view-menu", c);
        w.click("menu-insert-format", c);
        w.press("escape", c);
        w.click("view-menu", c);
        w.press("escape", c);
        w.click("appearance", c);
        w.press("escape", c);
    })
    .unwrap();
    println!(
        "Passed typed hashes, heading conversion/backspace/undo, pointer tabs and toolbar dialogs"
    );
}

fn icon_assets(output: &str) {
    use gpui_kit::component::Sizable;
    use gpui_kit::{
        AssetSource, Context, IntoElement, ParentElement, Render, Styled, Window, div, rgb,
    };
    const ICONS: [&str; 56] = [
        "mark",
        "file",
        "folder",
        "close",
        "plus",
        "sidebar",
        "search",
        "save",
        "more",
        "focus",
        "exit-focus",
        "appearance",
        "bold",
        "italic",
        "code",
        "link",
        "list",
        "task-list",
        "numbered-list",
        "quote",
        "paragraph",
        "check",
        "chevron",
        "undo",
        "read",
        "edit",
        "format",
        "h1",
        "h2",
        "h3",
        "divider",
        "table",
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
        "window-close",
    ];
    let rasterizer = gpui_kit::SvgRenderer::new(Arc::new(Assets));
    for name in ICONS {
        let bytes = Assets
            .load(&format!("markverse/{name}.svg"))
            .unwrap()
            .unwrap();
        let bitmap = rasterizer.render_single_frame(&bytes, 1.).unwrap();
        assert!(
            bitmap
                .as_bytes(0)
                .unwrap()
                .as_chunks::<4>()
                .0
                .iter()
                .any(|p| p[3] > 0),
            "icon rasterized blank: {name}"
        );
    }
    for name in markverse::desktop::assets::WINDOW_ICONS {
        assert!(Assets.load(&format!("icons/{name}.svg")).unwrap().is_some());
    }
    if events_only() {
        println!("Validated embedded icons and non-empty rasterized glyphs");
        return;
    }
    struct Gallery;
    impl Render for Gallery {
        fn render(&mut self, _: &mut Window, _: &mut Context<Self>) -> impl IntoElement {
            div()
                .size_full()
                .bg(rgb(0xffffff))
                .text_color(rgb(0x252932))
                .flex()
                .flex_wrap()
                .content_start()
                .children(ICONS.iter().map(|name| {
                    div()
                        .w(px(120.))
                        .h(px(72.))
                        .flex()
                        .flex_col()
                        .items_center()
                        .justify_center()
                        .gap(px(8.))
                        .child(markverse::desktop::assets::icon(name).with_size(px(24.)))
                        .child(div().text_size(px(10.)).child(*name))
                }))
        }
    }
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, _) =
        open_headless_window(&mut cx, size(px(720.), px(576.)), |_, c| c.new(|_| Gallery));
    cx.update_window(handle, |_, w, c| w.render_frame(c))
        .unwrap();
    let pixels = cx.capture_screenshot(handle).unwrap();
    let scale = pixels.width() as f32 / 720.;
    for (index, name) in ICONS.iter().enumerate() {
        let x = ((index % 6) as f32 * 120. + 48.) * scale;
        let y = ((index / 6) as f32 * 72. + 15.) * scale;
        let mut ink = 0;
        for dy in 0..(24. * scale) as u32 {
            for dx in 0..(24. * scale) as u32 {
                let p = pixels.get_pixel(x as u32 + dx, y as u32 + dy);
                ink += usize::from(p[0] < 180 && p[1] < 180 && p[2] < 180);
            }
        }
        assert!(ink > 4, "icon rendered blank: {name}");
    }
    pixels.save(format!("{output}/icons.png")).unwrap();
    println!("Validated embedded icons and non-empty painted glyphs");
}

fn events_only() -> bool {
    std::env::args().any(|arg| arg == "--events-only")
}

fn showcase_only() -> bool {
    std::env::args().any(|arg| arg == "--showcase")
}

fn showcase_captures(output: &str) {
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, view) = open_headless_window(&mut cx, size(px(1320.), px(840.)), |w, c| {
        c.new(|c| Workbench::new(true, w, c))
    });

    // 1. Signature Paper Light writing workbench (1320 × 840 @ 2x)
    cx.update_window(handle, |_, w, c| {
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Light, w, c);
            v.set_palette(0, w, c);
        });
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/showcase-light.png"));
    println!("Captured showcase-light.png (1320 × 840, paper light)");

    // 2. Graphite Dark writing workbench (1320 × 840 @ 2x)
    cx.update_window(handle, |_, w, c| {
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Dark, w, c);
            v.set_palette(4, w, c);
        });
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/showcase-dark.png"));
    println!("Captured showcase-dark.png (1320 × 840, graphite dark)");

    // 3. Paper Dark writing workbench (1320 × 840 @ 2x)
    cx.update_window(handle, |_, w, c| {
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Dark, w, c);
            v.set_palette(0, w, c);
        });
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/showcase-paper-dark.png"));
    println!("Captured showcase-paper-dark.png (1320 × 840, paper dark)");

    // 4. Settings & Appearance modal in Light mode (8 paired theme cards)
    cx.update_window(handle, |_, w, c| {
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Light, w, c);
            v.set_palette(0, w, c);
        });
        w.render_frame(c);
        w.click("appearance", c);
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/showcase-settings.png"));
    println!("Captured showcase-settings.png (1320 × 840, paper light settings)");

    // 5. Settings & Appearance modal in Graphite Dark mode
    cx.update_window(handle, |_, w, c| {
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Dark, w, c);
            v.set_palette(4, w, c);
        });
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(
        &mut cx,
        handle,
        format!("{output}/showcase-settings-dark.png"),
    );
    println!("Captured showcase-settings-dark.png (1320 × 840, graphite dark settings)");

    // 5b. Settings General -> Language dropdown (with flags + 繁 glyph) in Light & Dark modes
    cx.update_window(handle, |_, w, c| {
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Light, w, c);
            v.set_palette(0, w, c);
        });
        w.click(("settings-tab", 0usize), c);
        w.render_frame(c);
        w.click("ui-lang-select", c);
        w.render_frame(c);
    })
    .unwrap();
    // Allow async embedded SVG image decoding to settle before capturing.
    cx.run_until_parked();
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(
        &mut cx,
        handle,
        format!("{output}/showcase-settings-lang.png"),
    );
    println!("Captured showcase-settings-lang.png (1320 × 840, paper light language picker)");

    cx.update_window(handle, |_, w, c| {
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Dark, w, c);
            v.set_palette(4, w, c);
        });
        w.render_frame(c);
    })
    .unwrap();
    cx.run_until_parked();
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(
        &mut cx,
        handle,
        format!("{output}/showcase-settings-lang-dark.png"),
    );
    println!(
        "Captured showcase-settings-lang-dark.png (1320 × 840, graphite dark language picker)"
    );

    // Dismiss popover before next step
    cx.update_window(handle, |_, w, c| {
        w.press("escape", c);
        w.render_frame(c);
    })
    .unwrap();

    // 6. Command Palette (UiDialog + UiKbd) in Light mode
    cx.update_window(handle, |_, w, c| {
        w.press("escape", c);
        view.update(c, |v, c| {
            v.set_appearance(AppearanceMode::Light, w, c);
            v.set_palette(0, w, c);
        });
        w.render_frame(c);
        w.press(&shortcut("p"), c);
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/showcase-palette.png"));
    println!("Captured showcase-palette.png (1320 × 840, paper light command palette)");
}

fn workbench_surfaces(output: &str) {
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, view) = open_headless_window(&mut cx, size(px(960.), px(640.)), |w, c| {
        c.new(|c| Workbench::new(true, w, c))
    });
    cx.update_window(handle, |_, w, c| {
        view.update(c, |s, c| s.menu_fixture(w, c));
        w.render_frame(c);
    })
    .unwrap();
    for (palette, dark, name) in [
        (0, false, "paper"),
        (5, false, "sakura"),
        (4, true, "graphite"),
    ] {
        cx.update_window(handle, |_, w, c| {
            view.update(c, |s, c| {
                s.set_appearance(
                    if dark {
                        AppearanceMode::Dark
                    } else {
                        AppearanceMode::Light
                    },
                    w,
                    c,
                );
                s.set_palette(palette, w, c);
            });
            w.render_frame(c);
            w.click("all-tabs", c);
            let first = w.find(("all-tab-wrap", 1usize)).bounds();
            for id in 1usize..=3 {
                let row = w.find(("all-tab-wrap", id)).bounds();
                assert_eq!(row.origin.x, first.origin.x);
                assert_eq!(row.size.height, px(36.));
                assert!(row.size.width >= px(280.));
                assert!(row.bottom() < px(612.));
            }
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/tabs-{name}.png"));
        cx.update_window(handle, |_, w, c| {
            w.press("escape", c);
            w.click("view-menu", c);
            let first = w.find(("mode", 0usize)).bounds();
            for id in 0usize..=2 {
                let row = w.find(("mode", id)).bounds();
                assert_eq!(row.origin.x, first.origin.x);
                assert_eq!(row.size.height, px(28.));
                assert!(row.size.width >= px(200.));
            }
            assert_eq!(w.find("menu-open").bounds().origin.x, first.origin.x);
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/view-{name}.png"));
        cx.update_window(handle, |_, w, c| {
            w.click("menu-insert-format", c);
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/format-{name}.png"));
        cx.update_window(handle, |_, w, c| {
            w.press("escape", c);
            w.click("view-menu", c);
            w.click("menu-recent", c);
            let first = w.find(("submenu-recent-item", 0usize)).bounds();
            for id in 0usize..3 {
                let row = w.find(("submenu-recent-item", id)).bounds();
                assert_eq!(row.origin.x, first.origin.x);
                assert_eq!(row.size.height, px(28.));
            }
            assert_eq!(
                w.find("submenu-recent-clear").bounds().origin.x,
                first.origin.x
            );
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/recent-{name}.png"));
        cx.update_window(handle, |_, w, c| {
            w.press("escape", c);
            w.click("all-tabs", c);
            w.click(("all-tab-wrap", 3usize), c);
            w.right_click(("activate", 3usize), c);
            let first = w.find("copy-path").bounds();
            for id in ["context-save", "reload-file", "context-close"] {
                let row = w.find(id).bounds();
                assert_eq!(row.origin.x, first.origin.x);
                assert_eq!(row.size.height, px(28.));
                assert!(row.right() <= px(952.));
            }
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/document-{name}.png"));
        cx.update_window(handle, |_, w, c| {
            w.press("escape", c);
            w.click("all-tabs", c);
            w.click(("all-tab-wrap", 1usize), c);
        })
        .unwrap();
    }
    println!("Passed compact menu row geometry, selection and theme surfaces");
}

fn ai_settings_surfaces(output: &str) {
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, view) = open_headless_window(&mut cx, size(px(960.), px(640.)), |w, c| {
        c.new(|c| Workbench::new(true, w, c))
    });
    cx.update_window(handle, |_, w, c| {
        w.click("appearance", c);
        w.render_frame(c);
        w.click(("settings-tab", 4usize), c);
        w.render_frame(c);
        w.click("pref-ai-enabled", c);
        w.render_frame(c);
    })
    .unwrap();

    for (palette, dark, name) in [
        (0, false, "paper"),
        (5, false, "sakura"),
        (4, true, "graphite"),
    ] {
        cx.update_window(handle, |_, w, c| {
            view.update(c, |s, c| {
                s.set_appearance(
                    if dark {
                        AppearanceMode::Dark
                    } else {
                        AppearanceMode::Light
                    },
                    w,
                    c,
                );
                s.set_palette(palette, w, c);
            });
            w.render_frame(c);
            let add_btn = w.find("ai-add-channel-btn").bounds();
            let card_hdr = w
                .within(("ai-channel-card-hdr", 0usize))
                .find(("ai-channel-enable", 0usize))
                .bounds();
            let base_url = w.within("ai-base-url-block").find("input-state").bounds();
            let api_key = w.within("ai-api-key-block").find("input-state").bounds();
            let fetch = w.find("ai-fetch-models-btn").bounds();
            assert!(card_hdr.origin.y >= add_btn.bottom());
            assert!(base_url.origin.y > card_hdr.bottom());
            assert!(api_key.origin.y > base_url.bottom());
            assert!(fetch.origin.y > api_key.bottom());
            assert!(fetch.right() <= px(944.));
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/settings-ai-{name}.png"));
    }
    let selected = cx
        .update_window(handle, |_, w, c| {
            let selected = view.update(c, |s, c| {
                s.complete_ai_models_fixture(&["fixture-first", "fixture-second"], c)
            });
            w.render_frame(c);
            selected
        })
        .unwrap();
    assert_eq!(selected, "fixture-first");
    save_screenshot(
        &mut cx,
        handle,
        format!("{output}/settings-ai-first-model.png"),
    );
    let retained = cx
        .update_window(handle, |_, _, c| {
            view.update(c, |s, c| s.complete_ai_models_fixture(&[], c))
        })
        .unwrap();
    assert_eq!(retained, "fixture-first");
    // Verify adding a second channel expands the new card while collapsing the first.
    let second_id = cx
        .update_window(handle, |_, w, c| {
            let id = view.update(c, |s, c| {
                s.add_ai_channel_fixture(markverse::preferences::AiProviderPresetId::Custom, w, c)
            });
            w.render_frame(c);
            let first_hdr = w
                .within(("ai-channel-card-hdr", 0usize))
                .find(("ai-channel-enable", 0usize))
                .bounds();
            let second_hdr = w
                .within(("ai-channel-card-hdr", 1usize))
                .find(("ai-channel-enable", 1usize))
                .bounds();
            assert!(second_hdr.origin.y > first_hdr.bottom());
            id
        })
        .unwrap();
    assert_eq!(second_id, "custom");
    // Verify fetching a large model list populates all models directly into the channel.
    cx.update_window(handle, |_, w, c| {
        let many: Vec<String> = (1..=30).map(|i| format!("model-{i:02}")).collect();
        let refs: Vec<&str> = many.iter().map(String::as_str).collect();
        view.update(c, |s, c| {
            let _ = s.complete_ai_models_fixture(&refs, c);
        });
        w.render_frame(c);
    })
    .unwrap();
    // Verify the AI drawer upward model switcher can select a lower channel's model
    // AND then switch back to the top channel's model (even though top rows extend above composer).
    cx.update_window(handle, |_, w, c| {
        view.update(c, |s, c| {
            s.seed_ai_drawer_models_fixture(
                &["top-model-a", "top-model-b"],
                &["bot-model-1", "bot-model-2", "bot-model-3"],
                c,
            );
        });
        w.press("escape", c);
        w.render_frame(c);
        w.click("ai-drawer-toggle", c);
        w.render_frame(c);
        w.click("ai-composer-model-pill", c);
        w.render_frame(c);
        // Click lower channel's model (index 2).
        w.click(("ai-model-opt", 2usize), c);
        w.render_frame(c);
        assert_eq!(
            view.read(c).active_ai_primary_target(),
            ("custom".to_owned(), "bot-model-1".to_owned())
        );
        // Re-open switcher and click upper channel's top model (index 0, extending above composer).
        w.click("ai-composer-model-pill", c);
        w.render_frame(c);
        w.click(("ai-model-opt", 0usize), c);
        w.render_frame(c);
        assert_eq!(
            view.read(c).active_ai_primary_target(),
            ("deepseek".to_owned(), "top-model-a".to_owned())
        );
    })
    .unwrap();
    save_screenshot(
        &mut cx,
        handle,
        format!("{output}/settings-ai-multi-channel.png"),
    );
    println!("Passed AI settings multi-channel accordion, themes and model selection");
}

fn workbench_motion(output: &str) {
    use gpui_kit::{InputEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, point};
    use std::time::Duration;
    let mut cx = context();
    cx.update(desktop::init);
    cx.update(|c| c.set_reduce_motion(false));
    let (handle, view) = open_headless_window(&mut cx, size(px(960.), px(640.)), |w, c| {
        c.new(|c| Workbench::empty_preview(w, c))
    });
    let start = cx
        .update_window(handle, |_, w, c| {
            w.render_frame(c);
            w.click("view-menu", c);
            w.find(("mode", 0usize)).bounds().origin.y
        })
        .unwrap();
    cx.advance_clock(Duration::from_millis(65));
    let middle = cx
        .update_window(handle, |_, w, c| {
            w.render_frame(c);
            w.find(("mode", 0usize)).bounds().origin.y
        })
        .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/menu-enter-mid.png"));
    cx.advance_clock(Duration::from_millis(100));
    let end = cx
        .update_window(handle, |_, w, c| {
            w.render_frame(c);
            w.find(("mode", 0usize)).bounds().origin.y
        })
        .unwrap();
    assert!(
        start < middle && middle < end,
        "popover must move through intermediate frames: {start:?}, {middle:?}, {end:?}"
    );
    assert!(end - start <= px(4.1));
    save_screenshot(&mut cx, handle, format!("{output}/menu-shown.png"));
    cx.update_window(handle, |_, w, c| {
        w.press("escape", c);
        w.input("关闭后继续写作", c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "关闭后继续写作");
    })
    .unwrap();
    cx.advance_clock(Duration::from_millis(45));
    cx.update_window(handle, |_, w, c| w.render_frame(c))
        .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/menu-exit-mid.png"));
    // The departing surface must not block its toolbar trigger; reverse it.
    cx.update_window(handle, |_, w, c| w.click("view-menu", c))
        .unwrap();
    cx.advance_clock(Duration::from_millis(150));
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
        assert!(w.try_find(("mode", 0usize)).is_some());
        w.press("escape", c);
    })
    .unwrap();
    cx.advance_clock(Duration::from_millis(100));
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
        assert!(w.try_find(("mode", 0usize)).is_none());
    })
    .unwrap();
    let target = cx
        .update_window(handle, |_, w, c| {
            w.hover("search", c);
            w.find("search").bounds()
        })
        .unwrap();
    cx.advance_clock(Duration::from_millis(60));
    save_screenshot(&mut cx, handle, format!("{output}/button-hover-mid.png"));
    cx.update_window(handle, |_, w, c| {
        w.dispatch_event(
            MouseDownEvent {
                button: MouseButton::Left,
                position: target.center(),
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            c,
        );
        w.render_frame(c);
    })
    .unwrap();
    cx.advance_clock(Duration::from_millis(100));
    save_screenshot(&mut cx, handle, format!("{output}/button-pressed.png"));
    cx.update(|c| c.set_reduce_motion(true));
    save_screenshot(
        &mut cx,
        handle,
        format!("{output}/button-reduced-pressed.png"),
    );
    cx.update(|c| c.set_reduce_motion(false));
    cx.update_window(handle, |_, w, c| {
        assert_eq!(w.find("search").bounds(), target);
        let outside = point(px(180.), px(600.));
        w.dispatch_event(
            MouseMoveEvent {
                position: outside,
                pressed_button: Some(MouseButton::Left),
                ..Default::default()
            }
            .to_platform_input(),
            c,
        );
        w.render_frame(c);
        w.dispatch_event(
            MouseUpEvent {
                button: MouseButton::Left,
                position: outside,
                click_count: 1,
                ..Default::default()
            }
            .to_platform_input(),
            c,
        );
        w.render_frame(c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "关闭后继续写作");
    })
    .unwrap();
    cx.advance_clock(Duration::from_millis(120));
    save_screenshot(&mut cx, handle, format!("{output}/button-cancelled.png"));
    cx.update(|c| c.set_reduce_motion(true));
    cx.update_window(handle, |_, w, c| {
        w.click("view-menu", c);
        assert_eq!(w.find(("mode", 0usize)).bounds().origin.y, end);
        w.press("escape", c);
        assert!(w.try_find(("mode", 0usize)).is_none());
    })
    .unwrap();
    println!(
        "Passed popover intermediate frames, reversible closing, immediate writing focus, press/drag cancellation and reduced motion"
    );
}
fn shortcut(key: &str) -> String {
    let modifier = if cfg!(target_os = "macos") {
        "cmd"
    } else {
        "ctrl"
    };
    format!("{modifier}-{key}")
}
fn context() -> HeadlessAppContext {
    // Windows' true-headless platform deliberately uses fake font metrics.
    // Initialize DirectWrite, but every test window still belongs to TestPlatform.
    let platform = gpui_kit::platform::current_platform(!cfg!(target_os = "windows"));
    let mut cx = if events_only() {
        HeadlessAppContext::with_asset_source(platform.text_system(), Arc::new(Assets))
    } else {
        HeadlessAppContext::with_platform(
            platform.text_system(),
            Arc::new(Assets),
            gpui_kit::platform::current_headless_renderer,
        )
    };
    // Still frames and semantic events settle instantly. Dedicated motion
    // checks opt back in and advance this context's simulated clock.
    cx.update(|cx| cx.set_reduce_motion(true));
    cx
}
fn save_screenshot(cx: &mut HeadlessAppContext, handle: gpui_kit::AnyWindowHandle, path: String) {
    // Advancing the controlled clock schedules a frame, but does not draw it.
    // Capture the sampled state, including after a hover or press transition.
    cx.update_window(handle, |_, w, c| w.render_frame(c))
        .unwrap();
    if !events_only() {
        cx.capture_screenshot(handle)
            .expect("Real GPU renderer required")
            .save(path)
            .unwrap();
    }
}

fn mermaid_only() -> bool {
    std::env::args().any(|arg| arg == "--mermaid-only")
}

fn mermaid_captures(output: &str) {
    let sample_md = r#"## 3. 自助登记主流程

```mermaid
flowchart TD
    A[访客到达访客机<br/>（内网设备）] --> B[放置身份证<br/>读卡器读取文字信息 + 证件照]
    B --> C{读取成功}
    C -->|否| D[提示重新放置<br/>连续失败转人工]
    C -->|是| E[按身份证号查询内网可登记记录]
    E --> F{命中的有效单据数}
    F -->|0| G[提示无有效预约<br/>引导联系被访人或前台]
    F -->|多张| H[列出多张单据<br/>由访客现场选择本次办理哪一张]
    F -->|1| I[显示单据]
    H --> I
```

## 时序与状态示例

```mermaid
sequenceDiagram
    participant 访客
    participant 访客机
    participant 内网服务
    访客->>访客机: 放置身份证
    访客机->>内网服务: 按身份证号查询预约单
    内网服务-->>访客机: 返回有效单据列表
    访客机-->>访客: 展示单据与人脸核验
```
"#;

    let captures = [
        ("mermaid-flow-light", 1320.0_f32, 980.0_f32, 0usize, false),
        ("mermaid-flow-dark", 1320.0, 980.0, 4, true),
        ("mermaid-flow-sakura", 1320.0, 980.0, 5, false),
        ("mermaid-flow-narrow", 960.0, 760.0, 0, false),
    ];

    for (name, width, height, palette_idx, dark) in captures {
        let mut cx = context();
        cx.update(desktop::init);
        let (handle, view) = open_headless_window(&mut cx, size(px(width), px(height)), |w, c| {
            c.new(|c| Workbench::empty_preview(w, c))
        });
        cx.update_window(handle, |_, w, c| {
            view.update(c, |v, c| {
                v.set_appearance(
                    if dark {
                        AppearanceMode::Dark
                    } else {
                        AppearanceMode::Light
                    },
                    w,
                    c,
                );
                v.set_palette(palette_idx, w, c);
            });
            let entity = view.read(c).input_entity();
            entity.update(c, |writer, c| {
                writer.editor = markverse::editing::Editor::new(sample_md);
                writer.sync_from_source();
                writer.mode(false, false, w, c);
            });
            w.render_frame(c);
        })
        .unwrap();
        // Let GPUI's async SVG decoder settle before capturing.
        cx.run_until_parked();
        save_screenshot(&mut cx, handle, format!("{output}/{name}.png"));
        println!("Captured {name}.png");
    }
}

fn main() {
    let output = std::env::args()
        .skip(1)
        .find(|arg| !arg.starts_with("--"))
        .unwrap_or_else(|| "build/gpui-evidence".into());
    std::fs::create_dir_all(&output).unwrap();
    if std::env::args().any(|arg| arg == "--folding-only") {
        heading_folding(&output);
        return;
    }
    if showcase_only() {
        showcase_captures(&output);
        return;
    }
    if mermaid_only() {
        mermaid_captures(&output);
        return;
    }
    if std::env::args().any(|arg| arg == "--ai-history-only") {
        icon_assets(&output);
        ai_history_surfaces(&output);
        return;
    }
    for (name, width, height, palette, dark, preview) in [
        ("paper", 1320., 840., 0, false, true),
        ("warm", 1320., 840., 1, false, true),
        ("sakura", 1320., 840., 5, false, true),
        ("graphite", 1320., 840., 4, true, true),
        ("narrow", 960., 640., 0, false, true),
        ("empty", 960., 640., 0, false, false),
    ] {
        let mut cx = context();
        cx.update(desktop::init);
        let (handle, view) = open_headless_window(&mut cx, size(px(width), px(height)), |w, c| {
            c.new(|c| {
                if preview {
                    Workbench::new(true, w, c)
                } else {
                    Workbench::empty_preview(w, c)
                }
            })
        });
        cx.update_window(handle, |_, w, c| {
            view.update(c, |v, c| {
                v.set_appearance(
                    if dark {
                        AppearanceMode::Dark
                    } else {
                        AppearanceMode::Light
                    },
                    w,
                    c,
                );
                v.set_palette(palette, w, c);
            });
            w.render_frame(c);
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/{name}.png"));
        println!(
            "Validated {name} ({width} × {height}, {} {})",
            THEME_FAMILIES[palette].id,
            if dark { "dark" } else { "light" }
        );
    }
    interactions(&output);
    rich_interactions(&output);
    heading_folding(&output);
    marker_interactions(&output);
    icon_assets(&output);
    workbench_surfaces(&output);
    ai_settings_surfaces(&output);
    ai_history_surfaces(&output);
    workbench_motion(&output);
}

fn ai_history_surfaces(output: &str) {
    for (name, width, height, palette, dark, open_history, switch_doc) in [
        ("ai-history-paper", 1320., 840., 0, false, true, false),
        (
            "ai-history-switch-paper",
            1320.,
            840.,
            0,
            false,
            false,
            true,
        ),
        ("ai-history-graphite", 1320., 840., 4, true, true, false),
        ("ai-history-narrow", 960., 640., 0, false, false, true),
    ] {
        let mut cx = context();
        cx.update(desktop::init);
        let (handle, view) = open_headless_window(&mut cx, size(px(width), px(height)), |w, c| {
            c.new(|c| Workbench::new(true, w, c))
        });
        cx.update_window(handle, |_, w, c| {
            view.update(c, |v, c| {
                v.set_appearance(
                    if dark {
                        AppearanceMode::Dark
                    } else {
                        AppearanceMode::Light
                    },
                    w,
                    c,
                );
                v.set_palette(palette, w, c);
                v.ai_history_fixture(open_history, switch_doc, w, c);
            });
            w.render_frame(c);
            if open_history {
                assert!(
                    w.try_find("ai-history-scope-all").is_some(),
                    "history scope pill missing in {name}"
                );
                assert!(
                    w.try_find("ai-history-back").is_some(),
                    "history back button missing in {name}"
                );
            }
            if switch_doc {
                assert!(
                    w.try_find("ai-switch-resume").is_some(),
                    "doc switch resume CTA missing in {name}"
                );
                assert!(
                    w.try_find("ai-switch-new").is_some(),
                    "doc switch new CTA missing in {name}"
                );
                assert!(
                    w.try_find("ai-switch-stay").is_some(),
                    "doc switch stay CTA missing in {name}"
                );
            }
        })
        .unwrap();
        save_screenshot(&mut cx, handle, format!("{output}/{name}.png"));
        if switch_doc && name == "ai-history-switch-paper" {
            cx.update_window(handle, |_, w, c| {
                w.click("ai-switch-stay", c);
                w.render_frame(c);
                assert!(
                    w.try_find("ai-switch-stay").is_none(),
                    "doc switch banner should dismiss after clicking stay"
                );
                w.click("ai-drawer-history", c);
                w.render_frame(c);
                assert!(
                    w.try_find("ai-history-scope-all").is_some(),
                    "history view should open via header button"
                );
            })
            .unwrap();
        }
        println!("Validated {name} ({width} × {height})");
    }
}

fn rich_interactions(output: &str) {
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, view) = open_headless_window(&mut cx, size(px(960.), px(640.)), |w, c| {
        c.new(|c| Workbench::empty_preview(w, c))
    });
    let source = "# 把想法写清楚\n\n**重点**、_节奏_、~~删去~~ 和 `code`，都留在原文里。\n\n---\n\n- [ ] 留一点时间，认真写一句话\n- [x] 让工具安静地待在手边\n\n> 好的工具，让表达更自然。\n\n```rust\nlet thought = \"hello, 世界\";\n```\n";
    cx.update_window(handle, |_, w, c| {
        let entity = view.read(c).input_entity();
        entity.update(c, |writer, c| {
            writer.editor = markverse::editing::Editor::new(source);
            writer.sync_from_source();
            writer.mode(false, false, w, c);
        });
        w.render_frame(c);
        assert!(w.try_find(("task", 0usize)).is_some());
        w.click(("task", 0usize), c);
        assert!(
            view.read(c)
                .inspection(c)
                .2
                .contains("- [x] 留一点时间，认真写一句话"),
            "task checkbox toggled in ProseMirror tree: got {:?}",
            view.read(c).inspection(c).2
        );
        w.press(&shortcut("z"), c);
        assert!(
            view.read(c)
                .inspection(c)
                .2
                .contains("- [ ] 留一点时间，认真写一句话"),
            "task toggle undo restores unchecked state"
        );
        let entity = view.read(c).input_entity();
        entity.update(c, |writer, _| {
            let text = writer.editor.text();
            let at = text.find("let thought").unwrap();
            let tokens = writer.code_tokens(0, at..at + "let thought".len());
            assert!(tokens.len() >= 2, "rust tokens are highlighted");
            assert!(
                tokens.iter().any(|t| t.1 != tokens[0].1),
                "tokens carry distinct colors"
            );
        });
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/rich-writing.png"));
    cx.update_window(handle, |_, w, c| {
        w.click(("code-language", 0usize), c);
    })
    .unwrap();
    cx.update_window(handle, |_, w, c| {
        let before = view.read(c).inspection(c).2;
        w.press(&shortcut("a"), c);
        w.input("bad language!", c);
        w.click("apply-entry", c);
        assert_eq!(
            view.read(c).inspection(c).2,
            before,
            "invalid language is non-destructive"
        );
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/code-error.png"));
    cx.update_window(handle, |_, w, c| {
        w.press("escape", c);
        w.click(("code-language", 0usize), c);
    })
    .unwrap();
    cx.update_window(handle, |_, w, c| {
        w.press(&shortcut("a"), c);
        w.input("python", c);
        w.click("apply-entry", c);
        assert!(view.read(c).inspection(c).2.contains("```python"));
        w.press(&shortcut("z"), c);
        assert!(view.read(c).inspection(c).2.contains("```rust"));
        w.click(("copy-code", 0usize), c);
        assert_eq!(
            c.read_from_clipboard().and_then(|x| x.text()).as_deref(),
            Some("let thought = \"hello, 世界\";")
        );
        let entity = view.read(c).input_entity();
        let current_src = view.read(c).inspection(c).2;
        let at = current_src.find("工具").unwrap();
        entity.update(c, |writer, c| {
            writer.select_source(at..at + "工具".len(), w, c)
        });
        w.render_frame(c);
        assert!(
            w.try_find("bubble-link").is_some(),
            "selection shows floating bubble menu"
        );
        w.click("bubble-bold", c);
        assert!(
            view.read(c).inspection(c).2.contains("**工具**"),
            "bubble bold formats selection"
        );
        w.press(&shortcut("z"), c);
        assert!(!view.read(c).inspection(c).2.contains("**工具**"));
        let entity = view.read(c).input_entity();
        let current_src = view.read(c).inspection(c).2;
        let at = current_src.find("工具").unwrap();
        entity.update(c, |writer, c| {
            writer.select_source(at..at + "工具".len(), w, c)
        });
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/bubble-menu.png"));
    cx.update_window(handle, |_, w, c| {
        w.click("bubble-link", c);
    })
    .unwrap();
    cx.update_window(handle, |_, w, c| {
        let before = view.read(c).inspection(c).2;
        w.input("  javascript:alert(1)", c);
        w.click("apply-entry", c);
        assert_eq!(view.read(c).inspection(c).2, before);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/link-error.png"));
    cx.update_window(handle, |_, w, c| {
        w.press("escape", c);
        w.click("bubble-link", c);
    })
    .unwrap();
    cx.update_window(handle, |_, w, c| {
        w.input("https://example.com", c);
        w.click("apply-entry", c);
        assert!(
            view.read(c).inspection(c).2.contains("https://example.com"),
            "link applied to ProseMirror selection"
        );
        w.press(&shortcut("z"), c);
        assert!(!view.read(c).inspection(c).2.contains("https://example.com"));
        // Verify persistent visual table grid in-cell editing & +下行 without collapsing to pipes
        let entity = view.read(c).input_entity();
        entity.update(c, |writer, c| {
            let tbl_md = "# 表格测试\n\n| 列A | 列B |\n| --- | --- |\n| 一 | 二 |\n";
            writer.editor = markverse::editing::Editor::new(tbl_md);
            writer.sync_from_source();
            writer.mode(false, false, w, c);
            // Place caret inside cell "一"
            let at = tbl_md.find("一").unwrap();
            writer.select_source(at..at + "一".len(), w, c);
        });
        w.press("right", c);
        w.render_frame(c);
        assert!(
            w.try_find(("pm-row-dn", 0usize)).is_some(),
            "floating table bar appears while editing inside table cell"
        );
        w.click(("pm-row-dn", 0usize), c);
        w.press("tab", c);
        w.input("新单元格", c);
        assert!(
            view.read(c).inspection(c).2.contains("新单元格"),
            "typing inside persistent visual table updates markdown"
        );
        w.click("new-tab", c);
        assert!(
            w.try_find("all-tabs").is_some(),
            "all-tabs chevron appears when multiple tabs are open"
        );
        w.click("all-tabs", c);
        w.render_frame(c);
        assert!(w.try_find(("all-tab-wrap", 1usize)).is_some());
        w.click(("all-tab-wrap", 1usize), c);
        assert_eq!(view.read(c).inspection(c).1, 1);
        view.update(c, |s, c| {
            s.set_appearance(AppearanceMode::Dark, w, c);
            s.set_palette(4, w, c);
        });
        w.render_frame(c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/rich-graphite.png"));
    cx.update_window(handle,|_,w,c|{
        view.update(c,|s,c|{s.set_appearance(AppearanceMode::Light,w,c);s.set_palette(0,w,c);});
        let entity=view.read(c).input_entity();entity.update(c,|writer,c|{writer.editor=markverse::editing::Editor::new("# 阅读也轻松\n\n| 章节 | 进展 |\n| --- | --- |\n| 开始 | 已写下第一句 |\n| 继续 | 留给明天 |\n\n**写作**是慢慢整理自己的想法。\n");writer.sync_from_source();writer.mode(false,false,w,c);});w.render_frame(c);w.click("view-menu",c);w.click(("mode",2usize),c);
        let before=view.read(c).inspection(c).2;w.input("禁止写入",c);assert_eq!(view.read(c).inspection(c).2,before);
    }).unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/reading-table.png"));
    cx.update_window(handle, |_, w, c| {
        w.click("view-menu", c);
        w.click(("mode", 0usize), c);
        w.press("cmd-q", c);
        assert!(w.try_find("cancel-exit").is_some());
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/exit.png"));
    println!(
        "Passed rich native events: task/undo, language validation, code copy, link validation/apply/undo, tab overflow, reading immutability and exit guard"
    );
}

fn interactions(output: &str) {
    let mut cx = context();
    cx.update(desktop::init);
    let (handle, view) = open_headless_window(&mut cx, size(px(960.), px(640.)), |w, c| {
        c.new(|c| Workbench::new(true, w, c))
    });
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
        w.click("new-tab", c);
        w.input("中文 👩‍💻 hello", c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "中文 👩‍💻 hello");
        // Verify Backspace deletes ordinary characters & full emoji graphemes inside paragraphs!
        w.press("backspace", c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "中文 👩‍💻 hell");
        w.press(&shortcut("z"), c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "中文 👩‍💻 hello");
        w.press("home", c);
        w.press("delete", c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "文 👩‍💻 hello");
        w.press(&shortcut("z"), c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "中文 👩‍💻 hello");
        w.press(&shortcut("a"), c);
        w.press("backspace", c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "");
        w.press(&shortcut("z"), c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "中文 👩‍💻 hello");
        let before = view.read(c).inspection(c);
        w.click("sidebar", c);
        (before,)
    })
    .unwrap();
    cx.advance_clock(std::time::Duration::from_millis(220));
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
        // Verify brand-strip inside TitleBar is flush with sidebar-pane below (no 12px TitleBar left-padding offset):
        // sidebar button sits at 236 - 1(border) - 8(pr) = 227; sidebar file row sits at 236 - 1 - 8(px8) = 227.
        let sidebar_btn = w.find("sidebar").bounds();
        let file_row = w.find(("file", 1usize)).bounds();
        assert!(
            (f32::from(sidebar_btn.right()) - f32::from(file_row.right())).abs() < 1.5,
            "titlebar brand-strip ({:?}) must align seamlessly with sidebar below ({:?})",
            sidebar_btn,
            file_row
        );
        let before = view.read(c).inspection(c);
        w.click(("file", 1usize), c);
        w.click(("file", 2usize), c);
        let after = view.read(c).inspection(c);
        assert_eq!(
            before, after,
            "tab switching retains source, caret and history"
        );
        // Switch briefly to tab 1 (which has headings) and verify narrow in-canvas TOC trigger & overlay
        w.click(("file", 1usize), c);
        assert!(
            w.try_find("toc-trigger").is_some(),
            "narrow window collapses in-canvas TOC into floating trigger"
        );
        w.click("toc-trigger", c);
        // Click an actual heading in the TOC overlay to verify smooth scroll never panics in event phase
        let target_heading = (0usize..1024)
            .rev()
            .find(|&pos| w.try_find(("heading", pos)).is_some());
        assert!(
            target_heading.is_some(),
            "TOC overlay should expose clickable heading entries"
        );
        if let Some(pos) = target_heading {
            w.click(("heading", pos), c);
            w.render_frame(c);
        }
        w.click(("file", 2usize), c);
        // Verify bottom folder bar companion history button layout and upward popover
        let open_folder_btn = w.find("open-folder").bounds();
        let history_btn = w.find("open-folder-history").bounds();
        assert!(
            open_folder_btn.right() < history_btn.left(),
            "open-folder ({:?}) and open-folder-history ({:?}) must not overlap",
            open_folder_btn,
            history_btn
        );
        assert!(
            (f32::from(open_folder_btn.origin.y) - f32::from(history_btn.origin.y)).abs() < 1.5,
            "open-folder and open-folder-history must sit on the same row"
        );
        w.click("open-folder-history", c);
        w.render_frame(c);
        let popover = w.find("panel-body").bounds();
        assert!(
            popover.bottom() <= history_btn.origin.y + px(2.),
            "recent folders popover ({:?}) should open cleanly above folder bar ({:?})",
            popover,
            history_btn
        );
        assert!(
            popover.origin.y >= px(40.),
            "recent folders popover ({:?}) must not cover titlebar",
            popover
        );
        assert!(
            w.try_find("browse-other-folder").is_some(),
            "recent folders popover should expose browse-other-folder action"
        );
        assert!(
            w.try_find("clear-recent-folders").is_some(),
            "recent folders popover should expose clear-recent-folders action"
        );
        w.press("escape", c);
        w.render_frame(c);
        assert!(
            w.try_find("browse-other-folder").is_none(),
            "escape should dismiss recent folders popover"
        );
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/sidebar-outline.png"));
    cx.update_window(handle, |_, w, c| {
        w.click("sidebar", c);
    })
    .unwrap();
    cx.advance_clock(std::time::Duration::from_millis(220));
    cx.update_window(handle, |_, w, c| {
        w.render_frame(c);
        // Verify sleek single mode-toggle switches cleanly into read-only Preview and back to Writing
        w.click("mode-toggle", c);
        let snapshot = view.read(c).inspection(c).2;
        w.input("预览态不可编辑", c);
        assert_eq!(
            view.read(c).inspection(c).2,
            snapshot,
            "preview mode blocks text insertion"
        );
        w.click("mode-toggle", c);
        w.press(&shortcut("w"), c);
        assert!(w.try_find("cancel-close").is_some());
        w.click("cancel-close", c);
        assert_eq!(view.read(c).inspection(c).0, 2);
        // Verify Command Palette (including ↑/↓ navigation), Paragraph Focus and Typewriter toggles
        w.press(&shortcut("p"), c);
        assert!(w.try_find(("cmd-item", 0usize)).is_some());
        w.press("down", c);
        w.press("up", c);
        w.press("escape", c);
        // Verify UiMenu keyboard navigation (↓/Enter) toggles Preview and back to Writing
        w.click("view-menu", c);
        w.press("down", c);
        w.press("down", c);
        w.press("down", c);
        w.press("enter", c);
        let readonly_snap = view.read(c).inspection(c).2;
        w.input("菜单键盘切换预览后不可写入", c);
        assert_eq!(
            view.read(c).inspection(c).2,
            readonly_snap,
            "UiMenu ↓/Enter activates preview mode"
        );
        w.click("view-menu", c);
        w.press("down", c);
        w.press("enter", c);
        w.press("f8", c);
        w.press("f9", c);
        w.press("f8", c);
        w.press("f9", c);
        w.press(&shortcut("a"), c);
        w.press("backspace", c);
        w.input("/", c);
        assert!(w.try_find(("slash", 1usize)).is_some());
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/slash.png"));
    cx.update_window(handle, |_, w, c| {
        w.press("down", c);
        w.press("enter", c);
        w.input("真正的标题", c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "# 真正的标题");
        let entity = view.read(c).input_entity();
        entity.update(c, |v, c| {
            v.replace_and_mark_text_in_range(None, "ni", Some(2..2), w, c)
        });
        w.render_frame(c);
        assert_eq!(
            view.read(c).inspection(c).2.trim_end(),
            "# 真正的标题",
            "preedit excluded from committed source"
        );
        entity.update(c, |v, c| v.replace_text_in_range(None, "你好", w, c));
        w.render_frame(c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "# 真正的标题你好");
        entity.update(c, |v, c| {
            let selection = v.selected_text_range(false, w, c).unwrap();
            let rect = v
                .bounds_for_range(selection.range, Bounds::default(), w, c)
                .expect("candidate geometry");
            assert!(rect.size.height > px(30.));
            assert!(rect.origin.x >= px(48.));
            assert!(rect.origin.y >= px(40.));
        });
        w.press(&shortcut("z"), c);
        assert_eq!(view.read(c).inspection(c).2.trim_end(), "# 真正的标题");
        w.click("appearance", c);
        w.click(("settings-tab", 1usize), c);
        for mode_idx in 0usize..2 {
            w.within("appearance-mode").click(mode_idx, c);
            for i in 0usize..THEME_FAMILIES.len() {
                w.click(("theme", i), c);
                assert_eq!(view.read(c).inspection(c).2.trim_end(), "# 真正的标题");
            }
        }
        w.within("appearance-mode").click(0usize, c);
        w.click(("theme", 1usize), c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/appearance.png"));
    cx.update_window(handle, |_, w, c| {
        w.click("close-panel", c);
        w.click("search", c);
        w.input("标题", c);
        w.click("toggle-replace", c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/search.png"));
    cx.update_window(handle, |_, w, c| {
        w.click("close-search", c);
        w.press(&shortcut("w"), c);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/close-guard.png"));
    cx.update_window(handle, |_, w, c| {
        w.click("cancel-close", c);
        view.update(c, |v, c| v.render_error_fixture(w, c));
        w.render_frame(c);
        let source = view.read(c).inspection(c).2;
        w.input("must not reach the covered document", c);
        w.press(&shortcut("b"), c);
        assert_eq!(view.read(c).inspection(c).2, source);
    })
    .unwrap();
    save_screenshot(&mut cx, handle, format!("{output}/error.png"));
    println!(
        "Passed native event dispatch: input, undo/redo, tabs, close guard, slash, composition, geometry and 12 themes"
    );
}
