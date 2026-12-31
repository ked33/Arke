//! The expanded regions and the chord being edited belong to this panel only.
//! The settings store is shared by all windows.
use std::borrow::Cow;
use std::cell::Cell;

use gpui::{AnyElement, ClickEvent, Context, SharedString, div, prelude::*};

use super::{Page, SettingsPanel, rows, search};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::components::{Button, IconButton, IconButtonSize};
use crate::mouse::{self, MouseAction as A, MouseGesture as G, MouseRegion as R};
use crate::theme;

#[derive(Default)]
pub(super) struct Editor {
    expanded: Cell<u32>,
    editing: Option<(R, G, u8)>,
}

fn name(r: R) -> Cow<'static, str> {
    match r {
        R::Window => t!("mouse.window"),
        R::Tab => t!("sidebar.tabs"),
        R::Strip => t!("mouse.strip"),
        R::Plus => Cow::Owned(format!("{} (+)", t!("sidebar.new_tab"))),
        R::Title => t!("mouse.title"),
        R::Brand => t!("mouse.brand"),
        R::Toolbar => t!("mouse.toolbar"),
        R::List => t!("mouse.list"),
        R::Crumb => t!("mouse.crumb"),
        R::Favorite => t!("sidebar.favorites"),
        R::Tree => t!("mouse.tree"),
        R::Location => t!("mouse.location"),
        R::Item => t!("mouse.item"),
        R::Page => t!("mouse.page"),
        R::Shelf => t!("shelf.title"),
        R::Sidebar => t!("mouse.sidebar"),
        R::Recent => t!("home.recent"),
    }
}

fn gesture(g: G) -> Cow<'static, str> {
    match g {
        G::Click => t!("mouse.click"),
        G::Double => t!("mouse.double"),
        G::Middle => t!("mouse.middle"),
        G::Right => t!("mouse.right"),
        G::Back => t!("mouse.back"),
        G::Forward => t!("mouse.forward"),
    }
}

fn label(action: A) -> Cow<'static, str> {
    match action {
        A::None => t!("mouse.none"),
        A::Back => t!("cmd.go_back"),
        A::Forward => t!("cmd.go_forward"),
        A::Up => t!("cmd.go_up"),
        A::Refresh => t!("cmd.refresh"),
        A::PrevTab => t!("cmd.prev_tab"),
        A::NextTab => t!("cmd.next_tab"),
        A::RecentTab => t!("cmd.switch_to_recent_tab"),
        A::Restore => t!("cmd.reopen_closed_tab"),
        A::Activate => t!("mouse.activate"),
        A::Close | A::ClassicClose => t!("cmd.close_tab"),
        A::CloseOthers => t!("cmd.close_other_tabs"),
        A::CloseBefore => t!("cmd.close_tabs_before"),
        A::CloseAfter => t!("cmd.close_tabs_after"),
        A::Pin => t!("cmd.toggle_pin_tab"),
        A::Duplicate => t!("cmd.duplicate_tab"),
        A::CopyPath => t!("menu.copy_path"),
        A::Menu => t!("settings.context_menu"),
        A::Detach => t!("cmd.move_tab_to_new_window"),
        A::NewTab => t!("sidebar.new_tab"),
        A::Here => t!("cmd.new_tab"),
        A::Home => t!("settings.new_tab_home"),
        A::NewWindow => t!("cmd.new_window"),
        A::AllTabs => t!("tabs.all"),
        A::Settings => t!("settings.title"),
        A::Zoom => Cow::Owned(format!(
            "{} / {}",
            t!("window.maximize"),
            t!("window.restore")
        )),
        A::Minimize => t!("window.minimize"),
        A::NewFolder => t!("cmd.new_folder"),
        A::Paste => t!("cmd.paste"),
        A::Open => t!("menu.open"),
        A::Foreground => t!("mouse.front"),
        A::Background => t!("mouse.behind"),
        A::Properties => t!("menu.properties"),
        A::Expand | A::ToggleShelf => t!("mouse.expand"),
        A::OtherPane => t!("menu.open_in_split"),
        A::CopyName => t!("cmd.copy_file_name"),
        A::ShelfTab => t!("shelf.open_tab"),
        A::ToggleSidebar => t!("cmd.toggle_sidebar"),
        A::EditLayout => t!("cmd.edit_layout"),
        A::Locate => t!("menu.open_file_location"),
    }
}

const KEYS: [(u8, &str); 3] = [(1, "Ctrl"), (2, "Shift"), (4, "Alt")];

fn chord(g: G, bits: u8) -> String {
    let mut text = String::new();
    for (mask, key) in KEYS {
        if bits & mask != 0 {
            text.push_str(key);
            text.push('+');
        }
    }
    text.push_str(&gesture(g));
    text
}

fn restore(id: String, what: &str, enabled: bool) -> IconButton {
    let tip = t!("settings.reset_row", name = what).into_owned();
    IconButton::new(SharedString::from(id.clone()), Icon::Restore, tip.clone())
        .selector(id)
        .size(IconButtonSize::Medium)
        .key_stop()
        .quiet()
        .disabled(!enabled)
        .tooltip(crate::workspace::tooltip(tip))
}

fn binding(
    p: &Page<'_>,
    r: R,
    g: G,
    bits: u8,
    value: Option<A>,
    cx: &mut Context<SettingsPanel>,
) -> AnyElement {
    let id = format!("mouse-{}-{}-{bits}", r as usize, g as usize);
    let text = chord(g, bits);
    let what = format!("{} · {text}", name(r));
    let editing = p.panel.mouse.editing == Some((r, g, bits));
    let current = value.map(|a| if a == A::ClassicClose { A::Close } else { a });
    let title = current.map_or_else(|| t!("mouse.default"), label);
    let toggle = move |panel: &mut SettingsPanel, cx: &mut Context<SettingsPanel>| {
        panel.mouse.editing = (!editing).then_some((r, g, bits));
        cx.notify();
    };
    let edit = Button::new(SharedString::from(id.clone()), title.to_string())
        .selector(id.clone())
        .key_stop()
        .tooltip(crate::workspace::tooltip(format!("{what} · {title}")))
        .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| toggle(panel, cx)))
        .into_div()
        .aria_label(format!("{what} · {title}"))
        .max_w_full()
        .overflow_hidden()
        .a11y_open_close(editing, cx.entity().downgrade(), move |panel, _, cx| {
            toggle(panel, cx);
        });
    let mut line = div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s_8())
        .child(div().flex_grow_1().min_w(gpui::px(64.)).child(text))
        .child(edit);
    if bits == 0 {
        let free = (1..8).find(|&n| mouse::table(cx).is_none_or(|t| t.get(r, g, n).is_none()));
        let tip = t!("shortcuts.add", name = what.clone()).into_owned();
        line = line.child(
            IconButton::new(
                SharedString::from(format!("{id}-add")),
                Icon::Plus,
                tip.clone(),
            )
            .selector(format!("{id}-add"))
            .key_stop()
            .quiet()
            .disabled(free.is_none())
            .tooltip(crate::workspace::tooltip(tip))
            .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                panel.mouse.editing = free.map(|n| (r, g, n));
                cx.notify();
            })),
        );
    }
    line = line.child(
        restore(format!("{id}-reset"), &what, value.is_some()).on_click(cx.listener(
            move |panel, _: &ClickEvent, _, cx| {
                if bits != 0 && panel.mouse.editing == Some((r, g, bits)) {
                    panel.mouse.editing = None;
                }
                rows::set(cx, |s| s.bind_mouse(r, g, bits, None));
            },
        )),
    );
    let mut row = div()
        .flex()
        .flex_col()
        .gap(theme::s_8())
        .px(theme::s_16())
        .py(theme::s_8())
        .when(value.is_some(), |d| {
            d.border_l_2().border_color(theme::signal())
        })
        .child(line);
    if editing {
        let mut editor = div().flex().flex_wrap().gap(theme::s_8()).items_center();
        for (mask, key) in KEYS {
            let on = bits & mask != 0;
            editor = editor.child(
                Button::new(("mouse-modifier", usize::from(mask)), key)
                    .selector(format!("mouse-key-{key}"))
                    .key_stop()
                    .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| {
                        // Switch to the existing slot when it is already bound. Never overwrite a
                        // neighbour as a side effect of pressing a modifier.
                        panel.mouse.editing = Some((r, g, bits ^ mask));
                        cx.notify();
                    }))
                    .into_div()
                    .aria_toggled(crate::a11y::toggled(on))
                    .when(on, |d| d.bg(theme::signal_wash())),
            );
        }
        let mut choices = vec![(None, t!("mouse.default")), (Some(A::None), label(A::None))];
        choices.extend(r.actions().iter().map(|&a| (Some(a), label(a))));
        let a11y = crate::a11y::active();
        row = row.child(
            editor
                .when(a11y, |d| d.child(crate::a11y::label_scope(what.into())))
                .child(rows::choice(
                    "mouse-action",
                    &choices,
                    current,
                    move |s, v| s.bind_mouse(r, g, bits, v),
                    p.ui,
                ))
                .when(a11y, |d| d.child(crate::a11y::end_label_scope())),
        );
    }
    row.into_any_element()
}

pub(super) fn draw(p: &Page<'_>, cx: &mut Context<SettingsPanel>) -> AnyElement {
    let editor = &p.panel.mouse;
    let mut content = div().flex().flex_col().gap(theme::s_8()).child(
        div()
            .flex()
            .flex_wrap()
            .items_center()
            .justify_between()
            .px(theme::s_16())
            .gap(theme::s_8())
            .child(
                div()
                    .id("mouse-bindings")
                    .a11y(gpui::Role::Heading, t!("mouse.bindings"))
                    .aria_level(2)
                    .min_w_0()
                    .child(t!("mouse.bindings").into_owned()),
            )
            .child(
                Button::new("mouse-reset-all", t!("shortcuts.reset_all").into_owned())
                    .key_stop()
                    .disabled(p.s.mouse_shortcuts.is_empty())
                    .on_click(cx.listener(|panel, _: &ClickEvent, _, cx| {
                        panel.mouse.editing = None;
                        rows::set(cx, |s| s.mouse_shortcuts.clear());
                    })),
            ),
    );
    for r in R::ALL {
        let region = name(r);
        let bit = 1u32 << (r as u32);
        let words = search::collecting().then(|| {
            let mut words = String::from("Ctrl Shift Alt ");
            // The search index can translate a whole label, but not a string of joined labels.
            let mut add = |label: &str| {
                words.push_str(label);
                words.push(' ');
                for en in search::english(label) {
                    words.push_str(&en);
                    words.push(' ');
                }
            };
            if r == R::Plus {
                add(&t!("sidebar.new_tab"));
            }
            for &g in r.gestures() {
                add(&gesture(g));
            }
            for a in std::iter::once(A::None).chain(r.actions().iter().copied()) {
                add(&label(a));
                if a == A::Zoom {
                    add(&t!("window.maximize"));
                    add(&t!("window.restore"));
                }
            }
            add(&t!("mouse.default"));
            words
        });
        let mut lit = search::note(&region, words.as_deref());
        let old = match r {
            R::Tab => Some(t!("settings.double_click_closes_tab")),
            R::List => Some(t!("settings.double_click_up")),
            _ => None,
        };
        if let Some(title) = old {
            lit = lit.or(search::note(&title, Some(&region)));
        }
        if lit.is_some() {
            editor.expanded.set(editor.expanded.get() | bit);
        }
        let changed = p.s.mouse_shortcuts.iter().any(|b| b.region == r);
        let open = editor.expanded.get() & bit != 0;
        let id = format!("mouse-region-{}", r as usize);
        let toggle = move |panel: &mut SettingsPanel, cx: &mut Context<SettingsPanel>| {
            let state = &mut panel.mouse;
            state.expanded.set(state.expanded.get() ^ bit);
            if open && state.editing.is_some_and(|(region, _, _)| region == r) {
                state.editing = None;
            }
            cx.notify();
        };
        let head =
            Button::new(SharedString::from(id.clone()), region.to_string())
                .selector(id.clone())
                .key_stop()
                .tooltip(crate::workspace::tooltip(region.to_string()))
                .on_click(cx.listener(move |panel, _: &ClickEvent, _, cx| toggle(panel, cx)))
                .into_div()
                .a11y_open_close(open, cx.entity().downgrade(), move |panel, _, cx| {
                    toggle(panel, cx);
                })
                .min_w_0()
                .flex_shrink_1()
                .overflow_hidden()
                .child(
                    gpui::svg()
                        .path(Icon::ChevronRight.path())
                        .size(theme::icon_sm())
                        .flex_none()
                        .with_transformation(gpui::Transformation::rotate(gpui::percentage(
                            if open { 0.25 } else { 0. },
                        ))),
                );
        let header = div()
            .flex()
            .items_center()
            .gap(theme::s_8())
            .px(theme::s_16())
            .py(theme::s_8())
            .child(head)
            .child(div().flex_1().min_w_0())
            .when(changed, |d| {
                d.child(
                    div()
                        .text_color(theme::signal())
                        .child(t!("mouse.modified").into_owned()),
                )
            })
            .child(
                restore(format!("{id}-reset"), &region, changed).on_click(cx.listener(
                    move |panel, _: &ClickEvent, _, cx| {
                        if panel
                            .mouse
                            .editing
                            .is_some_and(|(region, _, _)| region == r)
                        {
                            panel.mouse.editing = None;
                        }
                        rows::set(cx, |s| s.mouse_shortcuts.retain(|b| b.region != r));
                    },
                )),
            );
        let mut lines = vec![search::light(header, lit)];
        if open {
            for &g in r.gestures() {
                for bits in 0..8 {
                    let value = mouse::table(cx).and_then(|t| t.get(r, g, bits));
                    if bits == 0 || value.is_some() || editor.editing == Some((r, g, bits)) {
                        lines.push(binding(p, r, g, bits, value, cx));
                    }
                }
            }
        }
        content = content.child(rows::group(None, lines));
    }
    content.into_any_element()
}
