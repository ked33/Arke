// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Buttons drawn with the pane's look that other views use too: the ghost icon buttons, the
//! window's caption buttons and the bars' vertical divider.

use gpui::{
    App, ClickEvent, Pixels, SharedString, Window, WindowControlArea, div, prelude::*, px, svg,
};

use super::super::toolbar::ToolbarStop as _;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::chrome::ChromeExt as _;
use crate::layout::marks::{self, Mark};
use crate::layout::{self, Item};
use crate::settings::{Settings, SettingsStore};
use crate::theme;
use crate::workspace::TooltipBelowExt as _;

pub(crate) fn vertical_divider() -> impl IntoElement {
    div()
        .w(px(1.))
        .h(theme::s_16())
        .mx(theme::s_4())
        .flex_none()
        .bg(theme::line())
}

/// One segment of the view switcher's segmented toggle: a folder's, and the Recycle Bin's
/// (#1042).
pub(crate) fn view_segment(
    id: &'static str,
    icon: Icon,
    active: bool,
    tip: impl std::fmt::Display,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    div()
        .id(id)
        .w(crate::theme::scaled_px(28.))
        .h(super::super::viewopts::segment_h())
        .flex()
        .items_center()
        .justify_center()
        .cursor_pointer()
        .map(|d| crate::components::segment(d, active, theme::text_subtle()))
        .toolbar_button(id, on_click)
        .child(
            svg()
                .path(icon.path())
                .size(theme::icon())
                .text_color(if active {
                    theme::text()
                } else {
                    theme::text_subtle()
                }),
        )
        .a11y_lazy(gpui::Role::RadioButton, || tip.to_string())
        .aria_toggled(crate::a11y::toggled(active))
        .tooltip_below(tip.to_string())
}

/// Top bar icon button: no background until hover.
pub(crate) fn ghost_button(
    id: &'static str,
    icon: Icon,
    enabled: bool,
    tip: impl std::fmt::Display,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    ghost_button_turned(id, icon, 0., enabled, tip, on_click)
}

/// [`ghost_button`] that tells the key doing the same (`keys`, as UI Automation's
/// AcceleratorKey), for a button Quick Look's keys also reach (#795).
pub(crate) fn ghost_button_keyed(
    id: &'static str,
    icon: Icon,
    enabled: bool,
    tip: impl std::fmt::Display,
    keys: Option<&'static str>,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tip = SharedString::from(tip.to_string());
    crate::components::IconButton::new(id, icon, tip.clone())
        .disabled(!enabled)
        .into_div()
        .when_some(keys, |d, keys| d.aria_keyshortcuts(keys))
        .when(enabled, |d| d.toolbar_button(id, on_click))
        .tooltip_below(tip)
}

/// [`ghost_button`] with its icon rotated by `turn` radians (a chevron pointing up or down).
pub(crate) fn ghost_button_turned(
    id: &'static str,
    icon: Icon,
    turn: f32,
    enabled: bool,
    tip: impl std::fmt::Display,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    ghost_button_inked(id, icon, turn, None, enabled, tip, on_click)
}

/// [`ghost_button`] with its icon in the accent color while `signal` (the refresh button just
/// after a refresh landed, with animations off: #612).
pub(crate) fn ghost_button_signal(
    id: &'static str,
    icon: Icon,
    signal: bool,
    enabled: bool,
    tip: impl std::fmt::Display,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let ink = (signal && enabled).then(theme::signal);
    ghost_button_inked(id, icon, 0., ink, enabled, tip, on_click)
}

/// [`ghost_button_turned`], its icon drawn in `ink` instead of the muted text color. The top
/// bar's icon button ([`crate::components::IconButton`] at its full size), with the toolbar's
/// keys and its tooltip below it.
fn ghost_button_inked(
    id: &'static str,
    icon: Icon,
    turn: f32,
    ink: Option<gpui::Rgba>,
    enabled: bool,
    tip: impl std::fmt::Display,
    on_click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
) -> impl IntoElement {
    let tip = SharedString::from(tip.to_string());
    crate::components::IconButton::new(id, icon, tip.clone())
        .disabled(!enabled)
        .turn(turn)
        .when_some(ink, crate::components::IconButton::icon_color)
        .into_div()
        .when(enabled, |d| d.toolbar_button(id, on_click))
        .tooltip_below(tip)
}

/// The independent Properties window always keeps all three buttons.
pub(crate) fn caption_buttons(window: &Window) -> impl IntoElement {
    caption_row(window, None, false).0.pl(theme::s_8())
}

/// The main window's caption and its width, excluding the title row's drag margins.
/// An empty group must not introduce a gap in the parent row.
pub(crate) fn caption_group(window: &Window, cx: &App) -> (Option<gpui::Div>, Pixels) {
    let store = SettingsStore::try_global(cx);
    let settings = store.as_ref().map(|store| &store.read(cx).settings);
    let (row, width) = caption_row(window, settings, marks::on_in(window));
    ((width > Pixels::ZERO).then_some(row), width)
}

/// Use the same visible sequence for spacing, drag bands and maximized edge hits.
fn caption_row(window: &Window, settings: Option<&Settings>, editing: bool) -> (gpui::Div, Pixels) {
    let hidden = |item| settings.is_some_and(|s| layout::is_hidden(item, s));
    let maximized = window.is_maximized();
    let gap = theme::s_2();
    let max_icon = if maximized {
        Icon::WinRestore
    } else {
        Icon::WinMax
    };
    let mut buttons = [
        (Item::WindowMinimize, "win-min", Icon::WinMin, WindowControlArea::Min),
        (Item::WindowMaximize, "win-max", max_icon, WindowControlArea::Max),
        (Item::WindowClose, "win-close", Icon::WinClose, WindowControlArea::Close),
    ]
    .into_iter()
    .filter(|(item, ..)| editing || !hidden(*item))
    .peekable();
    let mut row = div().flex().flex_none().items_center().gap(gap);
    let mut width = Pixels::ZERO;
    while let Some((item, id, icon, area)) = buttons.next() {
        let after = if buttons.peek().is_some() {
            gap
        } else {
            Pixels::ZERO
        };
        width += theme::h_ctl() + after;
        let base = div()
            .id(id)
            .debug_selector(move || id.to_owned())
            .size(theme::h_ctl())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(theme::r_8());
        let icon = svg().path(icon.path()).size(theme::icon());
        // A system caption hit takes precedence over the editor's overlay on Windows.
        // Only the editor handle may act here, including via assistive technology.
        if editing {
            row = row.child(
                marks::mark(base, Mark::Item(item))
                    .when(hidden(item), |d| d.opacity(0.35))
                    .child(icon.text_color(theme::text_muted())),
            );
            continue;
        }
        // Windows owns these clicks so Maximize keeps the system snap layouts menu.
        let close = area == WindowControlArea::Close;
        let button = base
            .a11y_button(match area {
                WindowControlArea::Min => t!("window.minimize"),
                WindowControlArea::Max if maximized => t!("window.restore"),
                WindowControlArea::Max => t!("window.maximize"),
                _ => t!("window.close"),
            })
            // The system handles the mouse here; a screen reader's Enter comes this way (#322).
            .a11y_on_click(move |window, _| match area {
                WindowControlArea::Min => window.minimize_window(),
                WindowControlArea::Max if maximized => {
                    if let Some(hwnd) = super::super::Explorer::owner_from(window) {
                        crate::platform::sys::restore_window(hwnd);
                    }
                }
                WindowControlArea::Max => window.zoom_window(),
                _ => window.remove_window(),
            })
            .group(id)
            .map(|button| {
                #[cfg(target_family = "wasm")]
                let button = button.on_click(move |_, _, _| crate::web::caption(area));
                #[cfg(not(target_family = "wasm"))]
                let button = button.caption_area(area);
                button
            })
            .when(!close, |d| d.hover(|s| s.bg(theme::wash_strong())))
            .when(close, |d| d.hover(|s| s.bg(theme::danger())))
            .child(crate::caption::edge_hit(area, after))
            .child(
                icon.text_color(if close && crate::caption::close_edge_hovered() {
                    theme::on_signal()
                } else {
                    theme::text_muted()
                })
                .when(close, |d| {
                    d.group_hover(id, |s| s.text_color(theme::on_signal()))
                }),
            );
        row = row.child(button);
    }
    (row, width)
}
