// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! A separate editing mode keeps the drag targets and the keyboard navigation of the layout
//! intact. Rows that move as one and children of built-in submenus get separate controls here.

use gpui::{
    AnyElement, App, ClickEvent, Keystroke, SharedString, Subscription, WeakEntity, Window, div,
    prelude::*,
};

use super::{Editor, SettingsPanel, edit};
use crate::a11y::A11yExt as _;
use crate::components::{Button, ButtonVariant};
use crate::explorer::menu_bindings::{Change, Row, chord, letter, sections};
use crate::settings::{Settings, SettingsStore};
use crate::theme;

type Panel = WeakEntity<SettingsPanel>;

pub(super) struct Recording {
    id: String,
    combo: bool,
    conflict: Option<Change>,
    _keys: Subscription,
}

// Conflict controls disappear when a choice is made. Return focus before the redraw.
fn focus_page(panel: &Panel, window: &mut Window, cx: &mut App) {
    if let Some(panel) = panel.upgrade()
        && let Some(editor) = &panel.read(cx).menu_editor
    {
        let page = editor.page.clone();
        window.focus(&page, cx);
    }
}

fn cancel(panel: &Panel, window: &mut Window, cx: &mut App) {
    focus_page(panel, window, cx);
    let _ = panel.update(cx, |panel, cx| {
        if let Some(editor) = &mut panel.menu_editor {
            editor.recording = None;
            cx.notify();
        }
    });
}

fn display(change: &Change, cx: &App) -> String {
    if change.combo {
        change.value.as_deref().map(|key| crate::commands::display(key, cx))
    } else {
        change.key().map(|c| c.to_string())
    }.unwrap_or_else(|| t!("shortcuts.none").into_owned())
}

fn save(panel: &Panel, change: &Change, swap: bool, cx: &mut App) {
    let key = display(change, cx);
    edit(panel, cx, |s, _| {
        change.save_into(s, swap);
        Some(format!("{}  {key}", change.row.label))
    });
}

fn propose(panel: &Panel, row: Row, value: Option<String>, combo: bool, window: &mut Window, cx: &mut App) {
    focus_page(panel, window, cx);
    let settings = &SettingsStore::global(cx).read(cx).settings;
    let change = Change::for_key(settings, row, value, combo);
    if change.taken.is_empty() {
        save(panel, &change, false, cx);
    } else {
        record(panel, change.row.clone(), combo, Some(change), window, cx);
    }
}

/// Capture the character the open menu would receive, including non-Latin keyboard layouts.
fn pressed(key: &Keystroke) -> Option<String> {
    let mods = key.modifiers;
    if mods.control || mods.alt || mods.platform || mods.function {
        return None;
    }
    match key.key.as_str() {
        "delete" | "backspace" if !mods.shift => Some(String::new()),
        _ => letter(key.key_char.as_deref().unwrap_or(&key.key)).map(|c| c.to_string()),
    }
}

fn record(panel: &Panel, row: Row, combo: bool, conflict: Option<Change>, window: &mut Window, cx: &mut App) {
    let id = row.id.clone();
    let choosing = conflict.is_some();
    let owner = window.window_handle().window_id();
    let weak = panel.clone();
    let keys = cx.intercept_keystrokes(move |event, window, cx| {
        if window.window_handle().window_id() != owner {
            return;
        }
        let key = &event.keystroke;
        if key.key == "escape" {
            cx.stop_propagation();
            cancel(&weak, window, cx);
        } else if !choosing {
            if key.key == "tab" && !key.modifiers.control && !key.modifiers.alt {
                cancel(&weak, window, cx);
                return;
            }
            cx.stop_propagation();
            let value = if combo {
                if !key.modifiers.modified() && matches!(key.key.as_str(), "delete" | "backspace") {
                    Some(String::new())
                } else {
                    chord(key)
                }
            } else {
                pressed(key)
            };
            if let Some(value) = value {
                propose(&weak, row.clone(), Some(value), combo, window, cx);
            }
        }
    });
    let _ = panel.update(cx, |panel, cx| {
        if let Some(editor) = &mut panel.menu_editor {
            editor.said = Some(
                conflict
                    .as_ref()
                    .map_or_else(|| t!("shortcuts.press").into_owned(), |c| conflict_text(c, cx)),
            );
            editor.turn = editor.turn.wrapping_add(1);
            editor.recording = Some(Recording {
                id,
                combo,
                conflict,
                _keys: keys,
            });
            cx.notify();
        }
    });
}

fn conflict_text(change: &Change, cx: &App) -> String {
    let names = change
        .taken
        .values()
        .map(ToString::to_string)
        .collect::<Vec<_>>()
        .join(", ");
    let key = display(change, cx);
    t!("shortcuts.taken", key = key, command = names).into_owned()
}

fn conflict_row(panel: &Panel, change: &Change, cx: &App) -> AnyElement {
    let take = |swap| {
        let panel = panel.clone();
        let pending = change.clone();
        move |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            // Re-check in case another window changed the layout or a binding in the meantime.
            let settings = &SettingsStore::global(cx).read(cx).settings;
            let now = Change::for_key(settings, pending.row.clone(), pending.value.clone(), pending.combo);
            if now.taken == pending.taken && now.swap == pending.swap && now.swap_chord == pending.swap_chord {
                focus_page(&panel, window, cx);
                save(&panel, &now, swap, cx);
            } else {
                propose(&panel, now.row, now.value, now.combo, window, cx);
            }
        }
    };
    let cancel_panel = panel.clone();
    let old = change.swap.map(|c| c.to_string()).or_else(|| {
        change.swap_chord.as_deref().map(|key| crate::commands::display(key, cx))
    });
    div()
        .flex()
        .flex_wrap()
        .items_center()
        .gap(theme::s_8())
        .py(theme::s_8())
        .child(conflict_text(change, cx))
        .when_some(old, |d, old| {
            let key = display(change, cx);
            let text = format!("{}  {old} ↔ {key}", t!("shortcuts.swap"));
            d.child(
                Button::new("access-swap", text)
                    .key_stop()
                    .on_click(take(true)),
            )
        })
        .child(
            Button::new("access-take", t!("shortcuts.take").into_owned())
                .key_stop()
                .on_click(take(false)),
        )
        .child(
            Button::new("access-cancel", t!("shortcuts.cancel").into_owned())
                .key_stop()
                .on_click(move |_, window, cx| cancel(&cancel_panel, window, cx)),
        )
        .into_any_element()
}

fn row_view(row: Row, s: &Settings, editor: &Editor, panel: &Panel, cx: &App) -> AnyElement {
    let recording = editor.recording.as_ref().filter(|r| r.id == row.id);
    let conflict = recording.and_then(|r| r.conflict.as_ref());
    let listening = recording.is_some_and(|r| !r.combo) && conflict.is_none();
    let capturing = recording.is_some_and(|r| r.combo) && conflict.is_none();
    let current = row.current(&s.menu_access_keys);
    let cap = if listening {
        t!("shortcuts.press").into_owned()
    } else {
        current.map_or_else(|| "+".to_owned(), |c| c.to_string())
    };
    let shortcut = row
        .shortcut
        .and_then(|id| crate::commands::key_now(id, cx));
    let combo = s.menu_shortcuts.get(&row.id);
    let combo_button = {
        let panel = panel.clone();
        let row = row.clone();
        let text = if capturing {
            t!("shortcuts.press").into_owned()
        } else {
            combo.map_or_else(|| "+".to_owned(), |b| crate::commands::display(&b.chord, cx))
        };
        let title = t!("menuorder.shortcut");
        let name = format!("{}  {title}  {text}", row.label);
        Button::new(SharedString::from(format!("menu-chord-{}", row.id)), text)
            .key_stop()
            .tooltip(crate::workspace::tooltip(title.into_owned()))
            .on_click(move |_, window, cx| {
                if capturing {
                    cancel(&panel, window, cx);
                } else {
                    record(&panel, row.clone(), true, None, window, cx);
                }
            })
            .into_div()
            .a11y_button(name)
            .min_w(crate::theme::scaled_px(96.))
    };
    let default = row
        .default
        .map_or_else(|| t!("shortcuts.none").into_owned(), |c| c.to_string());
    let tip = t!("menuorder.access_default", key = default).into_owned();
    let reset = s.menu_access_keys.contains_key(&row.id);
    let button = {
        let panel = panel.clone();
        let row = row.clone();
        let name = format!("{}  {}  {cap}", row.label, t!("menuorder.access"));
        Button::new(SharedString::from(format!("access-key-{}", row.id)), cap)
            .key_stop()
            .tooltip(crate::workspace::tooltip(tip))
            .on_click(move |_, window, cx| {
                if listening {
                    cancel(&panel, window, cx);
                } else {
                    record(&panel, row.clone(), false, None, window, cx);
                }
            })
            .into_div()
            .a11y_button(name)
            .min_w(theme::s_32())
    };
    let reset_button = {
        let panel = panel.clone();
        let row = row.clone();
        let name = format!("{}  {}", t!("menupref.reset"), row.label);
        Button::new(
            SharedString::from(format!("access-reset-{}", row.id)),
            t!("menupref.reset").into_owned(),
        )
        .variant(ButtonVariant::Quiet)
        .disabled(!reset)
        .key_stop()
        .on_click(move |_, window, cx| propose(&panel, row.clone(), None, false, window, cx))
        .into_div()
        .a11y_button(name)
    };
    div()
        .flex()
        .flex_col()
        .py(theme::s_4())
        .border_b_1()
        .border_color(theme::line())
        .child(
            div()
                .flex()
                .items_center()
                .gap(theme::s_8())
                .child(div().flex_1().min_w_0().truncate().child(row.label.clone()))
                .when_some(shortcut, |d, text| {
                    d.child(div().text_color(theme::text_muted()).child(text))
                })
                .child(combo_button)
                .when(combo.is_some(), |d| {
                    let panel = panel.clone();
                    let name = format!("{}  {}  {}", row.label, t!("menuorder.shortcut"), t!("menupref.reset"));
                    d.child(
                        Button::new(SharedString::from(format!("menu-chord-reset-{}", row.id)), "×")
                            .variant(ButtonVariant::Quiet)
                            .key_stop()
                            .on_click(move |_, window, cx| propose(&panel, row.clone(), None, true, window, cx))
                            .into_div()
                            .a11y_button(name),
                    )
                })
                .child(button)
                .child(reset_button),
        )
        .children(conflict.map(|change| conflict_row(panel, change, cx)))
        .into_any_element()
}

pub(super) fn draw(editor: &Editor, s: &Settings, panel: &Panel, cx: &App) -> AnyElement {
    let mut body = div().flex().flex_col().px(theme::s_24()).pb(theme::s_16())
        .child(div().text_size(theme::fs_12()).text_color(theme::text_muted())
            .child(t!("menuorder.shortcut_hint").into_owned()));
    // Shared commands participate in every level's conflict checks, but need only one control.
    let mut seen = std::collections::HashSet::new();
    for mut section in sections(editor.kind, s) {
        section.rows.retain(|row| seen.insert(row.id.clone()));
        if section.rows.is_empty() {
            continue;
        }
        let title = section.title;
        body = body
            .child(
                div()
                    .pt(theme::s_16())
                    .pb(theme::s_8())
                    .text_color(theme::text_muted())
                    .child(title),
            )
            .children(
                section
                    .rows
                    .into_iter()
                    .map(|row| row_view(row, s, editor, panel, cx)),
            );
    }
    body.into_any_element()
}

pub(super) fn toggle(editor: &Editor, panel: &Panel) -> Button {
    let panel = panel.clone();
    let label = if editor.access_mode {
        t!("layout.done")
    } else {
        t!("menuorder.access")
    };
    Button::new("menu-editor-access", label.into_owned())
        .key_stop()
        .on_click(move |_, window, cx| {
            let _ = panel.update(cx, |panel, cx| {
                if let Some(editor) = &mut panel.menu_editor {
                    editor.access_mode = !editor.access_mode;
                    editor.recording = None;
                    window.focus(&editor.page, cx);
                    cx.notify();
                }
            });
        })
}
