//! Floating windows: every `egui::Window` the shell opens comes from [`new`], which keeps it
//! inside the work area below the menu bar, so no dialog's title bar covers File, Edit, View
//! (a window dragged up stops under the bar; one placed or anchored over it is moved down).
//! `guidelines_tests` checks that no other code opens a window directly.

/// Where the area below the menu bar is kept for this frame.
fn key() -> egui::Id {
    egui::Id::unique("anicraft_work_area")
}

/// Records the work area: the window's content below the menu bar (`bar_bottom`).
pub fn set_work_area(ctx: &egui::Context, bar_bottom: f32) {
    let mut r = ctx.content_rect();
    if bar_bottom.is_finite() {
        r.min.y = bar_bottom.clamp(r.min.y, r.max.y);
    }
    ctx.data_mut(|d| d.insert_temp(key(), r));
}

/// The area floating windows stay in (the whole window before the menu bar has been laid out).
pub fn work_area(ctx: &egui::Context) -> egui::Rect {
    ctx.data(|d| d.get_temp::<egui::Rect>(key())).unwrap_or_else(|| ctx.content_rect())
}

/// A floating window kept below the menu bar.
pub fn new(ctx: &egui::Context, title: impl Into<egui::WidgetText>) -> egui::Window<'static> {
    egui::Window::new(title).constrain_to(work_area(ctx))
}

fn settings_id() -> egui::ViewportId {
    egui::ViewportId::from_hash_of("anicraft_settings")
}

pub fn settings_open(ctx: &egui::Context) -> bool {
    ctx.data(|d| d.get_temp::<bool>(settings_id().0).unwrap_or_default())
}

/// Close requests arrive in the viewport metadata even when the editor's events are filtered.
pub fn allow_close(ctx: &egui::Context, requested: bool, settings: bool) -> bool {
    if requested && settings {
        ctx.send_viewport_cmd(egui::ViewportCommand::CancelClose);
        return false;
    }
    requested
}

/// A click in the editor must not edit the document behind a native settings dialog.
pub fn guard_settings(ctx: &egui::Context, raw: &mut egui::RawInput) {
    if raw.viewport_id != settings_id() && settings_open(ctx) {
        raw.events.retain(|e| {
            matches!(
                e,
                egui::Event::WindowFocused(_)
                    | egui::Event::ModifiersChanged(_)
                    | egui::Event::PointerGone
                    | egui::Event::Key { pressed: false, .. }
                    | egui::Event::PointerButton { pressed: false, .. }
            )
        });
        raw.dropped_files.clear();
        raw.hovered_files.clear();
    }
}

/// Show the same form in a native window when available. Returns true on a native dismissal.
pub fn settings(
    ctx: &egui::Context,
    title: &str,
    size: egui::Vec2,
    screenshot: bool,
    fallback: egui::Window<'_>,
    mut body: impl FnMut(&mut egui::Ui),
) -> bool {
    // A failed native window can still have an entry in RawInput::viewports.
    ctx.data_mut(|d| d.remove::<bool>(settings_id().0));
    if crate::platform::native_settings(ctx, screenshot) {
        let id = settings_id();
        let mut builder = egui::ViewportBuilder::default()
            .with_title(title)
            .with_decorations(true)
            .with_resizable(false)
            .with_minimize_button(false)
            .with_maximize_button(false);
        let (opening, active, root) =
            ctx.input(|i| (!i.raw.viewports.contains_key(&id), i.raw.viewports.values().any(|v| v.focused == Some(true)), i.viewport().outer_rect));
        // Keep the dialog above the editor through a focus change, but never above other apps.
        builder = builder.with_window_level(if crate::platform::settings_active(active) {
            egui::WindowLevel::AlwaysOnTop
        } else {
            egui::WindowLevel::Normal
        });
        if opening {
            builder = builder.with_inner_size(size).with_clamp_size_to_monitor_size(true);
            if let Some(rect) = root {
                builder = builder.with_position(rect.center() - size / 2.0);
            }
        }
        let mut close = false;
        let _paused = crate::gpu_stage::paused();
        if ctx
            .try_show_viewport_immediate(id, builder, |ui, class| {
                if class == egui::ViewportClass::EmbeddedWindow {
                    crate::a11y::name_own_title_bar(ui, title);
                    body(ui);
                } else {
                    ctx.data_mut(|d| d.insert_temp(id.0, true));
                    egui::CentralPanel::default().frame(egui::Frame::NONE.fill(crate::theme::T.panel).inner_margin(10)).show(ui, &mut body);
                }
                close |= ui.input_mut(|i| {
                    i.viewport().close_requested()
                        || i.consume_key(egui::Modifiers::COMMAND, egui::Key::W)
                        || i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)
                });
            })
            .is_some()
        {
            if close {
                ctx.request_repaint();
            } else if ctx.input(|i| i.focused) {
                ctx.send_viewport_cmd_to(id, egui::ViewportCommand::Focus);
            }
            return close;
        }
    }
    let shown = fallback.show(ctx, body);
    crate::a11y::name_title_bar(&shown, title);
    false
}

#[cfg(test)]
pub(crate) use tests::dismiss_settings;

#[cfg(test)]
mod tests {
    use super::*;

    pub(crate) fn dismiss_settings(show: impl FnOnce(&egui::Context, egui::RawInput)) {
        use egui::{Event, Key, ViewportId, ViewportInfo, WindowLevel};
        if crate::platform::OS != crate::platform::Os::Mac {
            return;
        }
        let ctx = egui::Context::default();
        ctx.set_embed_viewports(false);
        let id = settings_id();
        let mut root = egui::RawInput::default();
        root.viewports.insert(id, ViewportInfo::default());
        let press =
            Event::PointerButton { pos: egui::pos2(5.0, 5.0), button: egui::PointerButton::Primary, pressed: true, modifiers: Default::default() };
        root.events.push(press.clone());
        guard_settings(&ctx, &mut root);
        assert_eq!(root.events.len(), 1, "a viewport entry alone must leave the fallback usable");
        root.events.clear();
        let opened = std::rc::Rc::new(std::cell::Cell::new(false));
        let seen = opened.clone();
        egui::Context::set_immediate_viewport_renderer(move |ctx, vp| {
            seen.set(true);
            assert_eq!(vp.ids.this, id);
            assert_eq!(vp.builder.window_level, Some(WindowLevel::AlwaysOnTop));
            assert_eq!(vp.builder.minimize_button, Some(false));
            assert_eq!(vp.builder.maximize_button, Some(false));
            assert_eq!(vp.builder.decorations, Some(true));
            let mut raw = egui::RawInput { viewport_id: id, ..Default::default() };
            raw.viewports.insert(id, ViewportInfo::default());
            raw.events.push(Event::Key { key: Key::Escape, physical_key: None, pressed: true, repeat: false, modifiers: Default::default() });
            guard_settings(ctx, &mut raw);
            let mut out = ctx.run_ui(raw, vp.viewport_ui_cb);
            out.textures_delta.clear();
        });
        root.viewports.entry(ViewportId::ROOT).or_default().focused = Some(true);
        show(&ctx, root.clone());
        assert!(opened.get());
        for viewport in [ViewportId::ROOT, ViewportId::from_hash_of("floating_panel"), id] {
            root.viewport_id = viewport;
            root.events = vec![press.clone(), Event::ModifiersChanged(egui::Modifiers::NONE)];
            guard_settings(&ctx, &mut root);
            assert!(matches!(root.events.last(), Some(Event::ModifiersChanged(_))));
            assert_eq!(root.events.len(), 1 + usize::from(viewport == id));
            root.events.retain(|e| !matches!(e, Event::ModifiersChanged(_)));
        }
        let dock = ViewportId::from_hash_of("floating_panel");
        root.viewport_id = dock;
        root.viewports.entry(dock).or_default().events.push(egui::ViewportEvent::Close);
        for blocked in [true, false] {
            let mut out = ctx.run_ui(root.clone(), |ui| {
                let close = ui.input(|i| i.viewport().close_requested());
                assert_eq!(allow_close(ui.ctx(), close, blocked), !blocked);
            });
            assert_eq!(out.viewport_output[&dock].commands.contains(&egui::ViewportCommand::CancelClose), blocked);
            out.textures_delta.clear();
        }
        egui::Context::set_immediate_viewport_renderer(|_, _| {});
        root.viewport_id = ViewportId::ROOT;
        let mut out = ctx.run_ui(root.clone(), |_| {
            settings(&ctx, "Test", egui::vec2(200.0, 100.0), false, new(&ctx, "Test"), |_| {});
        });
        out.textures_delta.clear();
        guard_settings(&ctx, &mut root);
        assert_eq!(root.events.len(), 1, "failed creation must restore fallback input");
    }

    /// Runs one frame of a 800 × 600 window with a 24 px bar, a window asked to sit at the very
    /// top, and returns where it was drawn.
    fn frame(ctx: &egui::Context, at: egui::Pos2) -> egui::Rect {
        let input = egui::RawInput { screen_rect: Some(egui::Rect::from_min_size(egui::Pos2::ZERO, egui::vec2(800.0, 600.0))), ..Default::default() };
        let mut shown = egui::Rect::NOTHING;
        let mut out = ctx.run_ui(input, |ui| {
            let ctx = ui.ctx().clone();
            set_work_area(&ctx, 24.0);
            if let Some(r) = new(&ctx, "Custom Ease").id(egui::Id::unique("t")).current_pos(at).show(&ctx, |ui| {
                ui.label("graph");
            }) {
                shown = r.response.rect;
            }
        });
        out.textures_delta.clear();
        shown
    }

    #[test]
    fn windows_never_open_over_the_menu_bar() {
        let ctx = egui::Context::default();
        for at in [egui::pos2(100.0, 0.0), egui::pos2(100.0, -50.0), egui::pos2(-20.0, 10.0)] {
            let r = frame(&ctx, at);
            let r = frame(&ctx, at).union(r);
            assert!(r.min.y >= 24.0 - 0.5, "{at:?} → {r:?}");
            assert!(r.min.x >= -0.5);
        }
        // Lower down, a window stays where it was put.
        let lower = egui::Context::default();
        frame(&lower, egui::pos2(100.0, 200.0));
        let r = frame(&lower, egui::pos2(100.0, 200.0));
        assert!((r.min.y - 200.0).abs() < 1.0, "{r:?}");
        // Before a bar was laid out, the whole window is the area.
        assert_eq!(work_area(&egui::Context::default()), egui::Context::default().content_rect());
    }
}
