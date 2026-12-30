// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tabs on top when there are many (#533, #541): titles stay readable, the strip scrolls with
//! buttons at its ends, and an inactive tab's hidden close button takes no room from its title
//! (`workspace/tabstrip.rs`).

use std::sync::Arc;

use gpui::{Modifiers, Pixels, Point, px, size};

use super::kit::{bounds, click_at_and_settle as press, come_to_rest, settle};
use super::*;
use crate::theme;

/// Every tab shows this folder name, the title measured in #533.
const NAME: &str = "Quarterly Reports 2026";
const LONG: &str = "Quarterly financial reports and charts for the whole year";

fn folder_named(name: &str, ix: usize) -> String {
    format!(r"C:\q{ix}\{name}")
}

fn folder(ix: usize) -> String {
    folder_named(NAME, ix)
}

/// `debug_bounds` takes static names.
fn tab_part(part: &str, ix: usize) -> &'static str {
    Box::leak(format!("{part}-{ix}").into_boxed_str())
}

/// Opens tabs on folders `from..to` after the ones already open, each waited on to list.
fn open_more(ws: &Entity<Workspace>, cx: &mut VisualTestContext, from: usize, to: usize) {
    open_more_named(ws, cx, NAME, from, to);
}

/// [`open_more`] on folders named `name`.
fn open_more_named(
    ws: &Entity<Workspace>,
    cx: &mut VisualTestContext,
    name: &str,
    from: usize,
    to: usize,
) {
    for ix in from..to {
        let path = folder_named(name, ix);
        ws.update_in(cx, |ws, window, cx| {
            let at = ws.tab_views().count();
            ws.open_tab(PathBuf::from(&path), at, true, window, cx);
        });
        let view = ws.update(cx, |ws, _| ws.active_view().clone());
        wait_until(cx, &view, "load", loaded(&path));
    }
}

/// Tabs on top with `tabs` tabs open (of `folders` folders named [`NAME`]) in a window `width`
/// wide; the first tab is active.
fn strip_with_tabs(
    cx: &mut TestAppContext,
    folders: usize,
    tabs: usize,
    width: f32,
) -> (Entity<Workspace>, &mut VisualTestContext) {
    strip_with_names(cx, NAME, folders, tabs, width)
}

/// [`strip_with_tabs`] on folders named `name`.
fn strip_with_names<'a>(
    cx: &'a mut TestAppContext,
    name: &str,
    folders: usize,
    tabs: usize,
    width: f32,
) -> (Entity<Workspace>, &'a mut VisualTestContext) {
    let fs = FakeFs::new();
    for ix in 0..folders {
        fs.insert_many(folder_named(name, ix), 1);
    }
    let (ws, cx) = setup_workspace_with(
        cx,
        fs,
        Arc::new(FakeShell::default()),
        &folder_named(name, 0),
    );
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(&folder_named(name, 0)));
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.tab_layout = crate::settings::TabLayout::Horizontal;
                    st.wrap_tabs = false;
                },
                cx,
            );
        });
    });
    open_more_named(&ws, cx, name, 1, tabs);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    cx.simulate_resize(size(px(width), px(700.)));
    settle(cx);
    (ws, cx)
}

/// How wide `text` is in the UI font at the tabs' size.
fn text_width(cx: &mut VisualTestContext, text: &str) -> Pixels {
    cx.update(|window, _| {
        let run = gpui::TextRun {
            len: text.len(),
            font: theme::ui_font_at(gpui::FontWeight::NORMAL),
            color: gpui::Hsla::default(),
            background_color: None,
            underline: None,
            strikethrough: None,
        };
        window
            .text_system()
            .shape_line(
                gpui::SharedString::from(text.to_owned()),
                theme::fs_14(),
                &[run],
                None,
            )
            .width
    })
}

fn offset(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> Pixels {
    ws.update(cx, |ws, _| ws.strip_offset_for_test())
}

/// Turning wrapping off scrolls the strip without squeezing any titles.
#[gpui::test]
fn many_tabs_keep_readable_titles(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 12, 12, 1200.);
    assert!(
        ws.update(cx, |ws, _| ws.strip_max_offset_for_test()) > px(0.),
        "twelve tabs overflow the strip"
    );
    let text = text_width(cx, NAME);
    let width = text.ceil() + theme::s_8() * 2. + theme::icon() + theme::s_6();
    for ix in 0..12 {
        let tab = bounds(cx, tab_part("tab", ix));
        assert!((tab.size.width - width).abs() < px(1.), "tab {ix}: {tab:?}");
        let title = bounds(cx, tab_part("tab-title", ix)).size.width;
        assert!(title >= text - px(0.5), "tab {ix}: {title:?} for {text:?}");
    }
}

/// An inactive tab's close button is hidden and leaves the title its room; it takes it only
/// while the pointer rests on the tab (#533).
#[gpui::test]
fn an_inactive_tab_keeps_the_close_buttons_room(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_tabs(cx, 3, 3, 1200.);
    super::kit::change_and_settle(cx, |st| st.hide_tab_close_button = false);
    let active = bounds(cx, "tab-title-0").size.width;
    let inactive = bounds(cx, "tab-title-1").size.width;
    let tab_active = bounds(cx, "tab-0").size.width;
    let tab_inactive = bounds(cx, "tab-1").size.width;
    assert!(
        (tab_active - tab_inactive).abs() < px(0.5),
        "the tabs are as wide: {tab_active:?} and {tab_inactive:?}"
    );
    assert!(
        inactive >= active + theme::s_20(),
        "the inactive title ({inactive:?}) has the close button's room the active one ({active:?}) gives up"
    );

    // The pointer on the inactive tab: its close button shows and the title gives way.
    let tab = bounds(cx, "tab-1");
    let at = Point::new(tab.left() + px(20.), tab.center().y);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    settle(cx);
    let hovered = bounds(cx, "tab-title-1").size.width;
    assert!(
        (hovered - active).abs() < px(0.5),
        "under the pointer the title is as wide as the active one's: {hovered:?}, {active:?}"
    );

    // And back once the pointer leaves the strip.
    cx.simulate_mouse_move(Point::new(px(600.), px(500.)), None, Modifiers::none());
    settle(cx);
    let left = bounds(cx, "tab-title-1").size.width;
    assert!(
        (left - inactive).abs() < px(0.5),
        "the room comes back: {left:?}, {inactive:?}"
    );
}

/// The hidden button has no hit area, including on hover. Turning it back on restores
/// both its space and its action.
#[gpui::test]
fn hiding_close_buttons_gives_the_title_the_whole_end(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 3, 3, 1200.);
    // Keep the slot capped so turning the button on takes room from the title.
    super::kit::change_and_settle(cx, |s| s.tab_max_width = 120);
    let full = bounds(cx, "tab-title-0").size.width;
    let tab = bounds(cx, "tab-1");
    let at = Point::new(tab.right() - theme::s_16(), tab.center().y);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    settle(cx);
    assert_eq!(bounds(cx, "tab-title-1").size.width, full);
    press(cx, at);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 1);
    assert_eq!(ws.update(cx, |ws, _| ws.tab_views().count()), 3);
    super::kit::change_and_settle(cx, |s| s.hide_tab_close_button = false);
    assert!(bounds(cx, "tab-title-1").size.width + theme::s_20() <= full);
    press(cx, at);
    assert_eq!(ws.update(cx, |ws, _| ws.tab_views().count()), 2);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_width_limit_applies_to_both_strips_and_pins(cx: &mut TestAppContext) {
    use crate::settings::TabStripPlace;
    let paths = [
        r"C:\Pinned financial reports and charts for the whole year",
        r"C:\a",
        r"C:\Project files",
        r"C:\Quarterly financial reports and charts",
    ];
    let (ws, cx) = setup_workspace(cx, super::kit::folders(&paths), paths[0]);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "first folder", loaded(paths[0]));
    super::kit::open_tabs(&ws, cx, &paths[1..]);
    cx.simulate_resize(size(px(1600.), px(700.)));
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    for place in [TabStripPlace::OwnRow, TabStripPlace::TitleBar] {
        super::kit::change_and_settle(cx, |s| {
            s.tab_layout = crate::settings::TabLayout::Horizontal;
            s.tab_strip_place = place;
            s.tab_max_width = 160;
        });
        let short = bounds(cx, "tab-1").size.width;
        let medium = bounds(cx, "tab-2").size.width;
        assert_eq!(short, theme::scaled_px(80.));
        assert!(medium > short && medium < theme::scaled_px(160.));
        for tab in ["tab-0", "tab-3"] {
            assert_eq!(bounds(cx, tab).size.width, theme::scaled_px(160.));
        }
        assert_eq!(bounds(cx, "tab-1").top(), bounds(cx, "tab-3").top());
        super::kit::change_and_settle(cx, |s| s.tab_max_width = 0);
        assert_eq!(bounds(cx, "tab-1").size.width, short);
        assert_eq!(bounds(cx, "tab-2").size.width, medium);
        for tab in ["tab-0", "tab-3"] {
            assert!(bounds(cx, tab).size.width > theme::scaled_px(200.));
        }
    }
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn closing_a_wide_tab_holds_only_its_slot_until_the_pointer_leaves(cx: &mut TestAppContext) {
    let paths = [
        r"C:\a",
        r"C:\A very long quarterly financial report with charts",
        r"C:\b",
        r"C:\Another project folder",
    ];
    let (ws, cx) = setup_workspace(cx, super::kit::folders(&paths), paths[0]);
    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &first, "first folder", loaded(paths[0]));
    super::kit::open_tabs(&ws, cx, &paths[1..]);
    cx.simulate_resize(size(px(1600.), px(700.)));
    super::kit::change_and_settle(cx, |s| {
        s.tab_layout = crate::settings::TabLayout::Horizontal;
        s.tab_max_width = 320;
        s.hide_tab_close_button = false;
    });
    let short = bounds(cx, "tab-0");
    let wide = bounds(cx, "tab-1");
    assert!(wide.size.width > short.size.width);
    let fourth = bounds(cx, "tab-3").size.width;
    let at = Point::new(wide.right() - theme::s_16(), wide.center().y);
    cx.simulate_mouse_move(at, None, Modifiers::none());
    settle(cx);
    press(cx, at);
    assert_eq!(ws.update(cx, |ws, _| ws.tab_views().count()), 3);
    assert_eq!(bounds(cx, "tab-2").size.width, fourth);
    assert_eq!(bounds(cx, "tab-0"), short);
    assert_eq!(bounds(cx, "tab-1"), wide);
    cx.simulate_mouse_move(Point::new(px(600.), px(500.)), None, Modifiers::none());
    settle(cx);
    assert_eq!(bounds(cx, "tab-1").size.width, short.size.width);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn wrapping_moves_the_paper_and_hits_the_tab_on_the_clicked_row(cx: &mut TestAppContext) {
    use crate::settings::TabStripPlace;
    let (ws, cx) = strip_with_names(cx, LONG, 10, 10, 1200.);
    let before = bounds(cx, "paper").top();
    super::kit::change_and_settle(cx, |s| {
        s.tab_max_width = 160;
        s.wrap_tabs = true;
        s.hide_new_tab_button = false;
    });
    let strip = bounds(cx, "tab-strip");
    let last = bounds(cx, "tab-9");
    assert!(last.top() > bounds(cx, "tab-0").bottom());
    assert!(strip.contains(&last.center()));
    assert_eq!(last.size.width, theme::scaled_px(160.));
    assert!(cx.debug_bounds("strip-scroll-right").is_none());
    let shift = bounds(cx, "paper").top() - before;
    assert!((shift - (strip.size.height - theme::h_bar())).abs() < px(1.));
    press(cx, last.center());
    assert_eq!(ws.update(cx, |ws, _| ws.active), 9);
    super::kit::change_and_settle(cx, |s| s.tab_strip_place = TabStripPlace::TitleBar);
    let title = bounds(cx, "title-row");
    let first = bounds(cx, "tab-0");
    let last = bounds(cx, "tab-9");
    assert_eq!(bounds(cx, "tab-strip").size.height, title.size.height);
    assert!(last.top() > first.bottom());
    assert!(title.contains(&last.center()));
    assert!(bounds(cx, "pane-row").top() >= title.bottom() - px(1.));
    assert!(cx.debug_bounds("all-tabs").is_none());
    for button in ["win-min", "win-max", "win-close", "strip-new-tab"] {
        assert!((bounds(cx, button).center().y - first.center().y).abs() < px(1.));
    }
    let target = bounds(cx, "tab-8").center();
    press(cx, target);
    assert_eq!(ws.update(cx, |ws, _| ws.active), 8);
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    assert!(bounds(cx, "settings-nav").top() >= bounds(cx, "tab-strip").bottom() - px(1.));
    super::kit::change_and_settle(cx, |s| s.wrap_tabs = false);
    assert_eq!(bounds(cx, "tab-0").top(), bounds(cx, "tab-9").top());
    assert!(cx.debug_bounds("all-tabs").is_some());
    assert!(ws.update(cx, |ws, _| ws.strip_max_offset_for_test()) > px(0.));
    super::kit::change_and_settle(cx, |s| {
        s.tab_strip_place = TabStripPlace::OwnRow;
        s.wrap_tabs = true;
    });
    assert!(bounds(cx, "settings-nav").top() >= bounds(cx, "tab-strip").bottom() - px(1.));
    super::kit::change_and_settle(cx, |s| s.wrap_tabs = false);
    assert!((bounds(cx, "tab-strip").size.height - theme::h_bar()).abs() < px(1.));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn wrapped_overflow_reveals_the_active_row_and_allows_wheeling_away(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_names(cx, LONG, 24, 24, 1200.);
    super::kit::change_and_settle(cx, |s| {
        s.tab_strip_place = crate::settings::TabStripPlace::TitleBar;
        s.tab_max_width = 240;
        s.wrap_tabs = true;
        s.hide_tab_close_button = false;
    });
    ws.update_in(cx, |ws, window, cx| ws.activate(23, window, cx));
    come_to_rest(cx);
    let view = bounds(cx, "tab-strip-tabs");
    assert!(view.contains(&bounds(cx, "tab-23").center()));
    assert!(!view.contains(&bounds(cx, "tab-0").center()));
    assert!(cx.debug_bounds("all-tabs").is_some());
    // Hover must follow the scrolled row, even with another row at the same x.
    let full = bounds(cx, "tab-title-22").size.width;
    let over = bounds(cx, "tab-22").center();
    assert!(view.contains(&over));
    cx.simulate_mouse_move(over, None, Modifiers::none());
    settle(cx);
    assert!(bounds(cx, "tab-title-22").size.width + theme::s_20() <= full);
    cx.simulate_event(gpui::ScrollEvent {
        position: view.center(),
        delta: gpui::ScrollDelta::Lines(gpui::point(0., 100.)),
        ..gpui::ScrollEvent::default()
    });
    settle(cx);
    assert!(view.contains(&bounds(cx, "tab-0").center()));
    ws.update_in(cx, |ws, window, cx| ws.activate(22, window, cx));
    cx.simulate_resize(size(px(850.), px(500.)));
    come_to_rest(cx);
    let view = bounds(cx, "tab-strip-tabs");
    assert!(view.contains(&bounds(cx, "tab-22").center()));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_wrapped_drop_uses_the_row_scrolled_under_the_pointer(cx: &mut TestAppContext) {
    use gpui::MouseButton;

    let (ws, cx) = strip_with_names(cx, LONG, 24, 24, 1200.);
    super::kit::change_and_settle(cx, |s| {
        s.tab_strip_place = crate::settings::TabStripPlace::TitleBar;
        s.tab_max_width = 240;
        s.wrap_tabs = true;
    });
    let start = bounds(cx, "tab-0").center();
    let at = start + gpui::point(px(12.), px(1.));
    cx.simulate_mouse_down(start, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(at, Some(MouseButton::Left), Modifiers::none());
    settle(cx);
    cx.update(|_, cx| assert!(cx.has_active_drag()));
    cx.simulate_event(gpui::ScrollEvent {
        position: at,
        delta: gpui::ScrollDelta::Lines(gpui::point(0., -100.)),
        ..gpui::ScrollEvent::default()
    });
    settle(cx);
    // The pointer is past the midpoint of a different tab. Release without moving it.
    let target = (1..24)
        .find(|&ix| bounds(cx, tab_part("tab", ix)).contains(&at))
        .expect("a later row is under the pointer");
    cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    settle(cx);
    let paths = ws.update(cx, |ws, cx| tab_paths(ws, cx));
    assert_eq!(paths[target], Some(PathBuf::from(folder_named(LONG, 0))));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn wrapped_height_fits_four_whole_rows_at_fractional_scales(cx: &mut TestAppContext) {
    let (_ws, cx) = strip_with_names(cx, LONG, 24, 24, 1200.);
    for (ui, display) in [(80, 1.), (90, 1.25)] {
        cx.simulate_scale_factor_change(display);
        super::kit::change_and_settle(cx, |s| {
            s.ui_scale = ui;
            s.wrap_tabs = true;
        });
        come_to_rest(cx);
        let height = bounds(cx, "tab-strip-tabs").size.height;
        let expected = cx.update(|window, _| {
            window.pixel_snap(theme::h_row()) * 4. + window.pixel_snap(theme::s_4()) * 3.
        });
        assert!((height - expected).abs() < px(0.1), "{ui}% at {display}");
    }
}

/// Whether the strip can scroll back and forward, as its buttons show it.
fn edges(ws: &Entity<Workspace>, cx: &mut VisualTestContext) -> (bool, bool) {
    ws.update(cx, |ws, _| ws.strip_edges_for_test())
}

/// #541: the scroll buttons show only while the tabs overflow, sit at both ends of the tabs, are
/// dimmed at the ends, and step the strip about a tab at a time.
#[gpui::test]
fn scroll_buttons_show_when_the_tabs_overflow(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 14, 3, 1200.);
    super::kit::change_and_settle(cx, |s| s.hide_new_tab_button = false);
    assert!(
        cx.debug_bounds("strip-scroll-left").is_none()
            && cx.debug_bounds("strip-scroll-right").is_none(),
        "three tabs fit: no buttons"
    );

    open_more(&ws, cx, 3, 14);
    ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
    settle(cx);
    let tabs = bounds(cx, "tab-strip-tabs");
    let left = bounds(cx, "strip-scroll-left");
    let right = bounds(cx, "strip-scroll-right");
    assert!(
        left.right() <= tabs.left() + px(0.5) && right.left() >= tabs.right() - px(0.5),
        "the buttons at both ends of the tabs: {left:?} {tabs:?} {right:?}"
    );
    assert_eq!(offset(&ws, cx), px(0.), "the first tab, active, is in view");
    assert_eq!(edges(&ws, cx), (false, true), "only forward at the start");
    // "All tabs" right after them, before "+", as in the title bar (#318).
    let all = bounds(cx, "all-tabs");
    let new_tab = bounds(cx, "strip-new-tab");
    assert!(
        all.left() >= right.right() - px(0.5) && all.right() <= new_tab.left() + px(0.5),
        "between the forward button and +: {right:?} {all:?} {new_tab:?}"
    );

    // Back at the start does nothing.
    press(cx, left.center());
    assert_eq!(offset(&ws, cx), px(0.));

    // Forward: about one tab.
    let step = bounds(cx, "tab-1").size.width + theme::s_4();
    press(cx, right.center());
    let moved = -offset(&ws, cx);
    assert!(
        moved > px(0.) && moved <= step + px(1.),
        "one press moves about a tab: {moved:?} of {step:?}"
    );
    assert_eq!(edges(&ws, cx), (true, true));

    // On to the end, where forward stops.
    let max = ws.update(cx, |ws, _| ws.strip_max_offset_for_test());
    for _ in 0..20 {
        if offset(&ws, cx) <= -max + px(0.5) {
            break;
        }
        let at = bounds(cx, "strip-scroll-right").center();
        press(cx, at);
    }
    assert!(offset(&ws, cx) <= -max + px(0.5), "the end is reached");
    assert_eq!(edges(&ws, cx), (true, false), "only back at the end");
    let end = offset(&ws, cx);
    let at = bounds(cx, "strip-scroll-right").center();
    press(cx, at);
    assert_eq!(offset(&ws, cx), end, "forward at the end does nothing");
    let last = tab_part("tab", 13);
    let last_tab = bounds(cx, last);
    assert!(
        last_tab.right() <= tabs.right() + px(1.),
        "the last tab shows: {last_tab:?} in {tabs:?}"
    );

    // Back steps toward the start again.
    let at = bounds(cx, "strip-scroll-left").center();
    press(cx, at);
    assert!(offset(&ws, cx) > end, "back moves toward the start");

    // Switching tabs still brings the active one into view.
    for ix in [5, 0] {
        ws.update_in(cx, |ws, window, cx| ws.activate(ix, window, cx));
        settle(cx);
    }
    let first = bounds(cx, "tab-0");
    assert!(
        first.left() >= tabs.left() - px(1.),
        "the active tab is scrolled into view: {first:?} in {tabs:?}"
    );

    // Fewer tabs again: the buttons go.
    for _ in 0..11 {
        ws.update_in(cx, |ws, window, cx| {
            let last = ws.tab_views().count() - 1;
            ws.close_tab(last, window, cx);
        });
    }
    settle(cx);
    assert!(
        cx.debug_bounds("strip-scroll-left").is_none()
            && cx.debug_bounds("strip-scroll-right").is_none(),
        "three tabs fit again: no buttons"
    );
    assert!(cx.debug_bounds("all-tabs").is_none(), "nor the list");
}

/// The wheel over the tabs scrolls them all the way to both ends, wherever on them the pointer
/// rests, just above and below them in their row too: nothing happened there.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_wheel_scrolls_the_tabs_to_both_ends(cx: &mut TestAppContext) {
    use crate::settings::TabStripPlace;
    let (ws, cx) = strip_with_tabs(cx, 30, 30, 1200.);
    let mut stuck = Vec::new();
    for place in [TabStripPlace::OwnRow, TabStripPlace::TitleBar] {
        super::kit::change(cx, |st| st.tab_strip_place = place);
        for active in [0, 15] {
            ws.update_in(cx, |ws, window, cx| ws.activate(active, window, cx));
            settle(cx);
            let tabs = bounds(cx, "tab-strip-tabs");
            let row = bounds(cx, "tab-strip");
            for (share, y) in [
                (0.02, tabs.center().y),
                (0.55, row.top() + px(1.)),
                (0.55, row.bottom() - px(1.)),
            ] {
                let at = Point::new(tabs.left() + tabs.size.width * share, y);
                cx.simulate_mouse_move(at, None, Modifiers::none());
                settle(cx);
                for way in [-9., 9.] {
                    let max = ws.update(cx, |ws, _| ws.strip_max_offset_for_test());
                    let end = if way < 0. { -max } else { px(0.) };
                    let mut notches = 0;
                    while (offset(&ws, cx) - end).abs() > px(0.5) {
                        let before = offset(&ws, cx);
                        cx.simulate_event(gpui::ScrollEvent {
                            position: at,
                            delta: gpui::ScrollDelta::Lines(gpui::point(0., way)),
                            ..gpui::ScrollEvent::default()
                        });
                        // Draw the new hit areas before the next notch. Settle fully at
                        // each end instead of forcing four layouts of 30 tabs per event.
                        super::kit::draw(cx);
                        notches += 1;
                        let now = offset(&ws, cx);
                        if (now - before).abs() < px(0.5) || notches > 400 {
                            stuck.push(format!(
                                "{place:?} active {active} at {at:?} way {way}: at {now:?} of {end:?} after {notches}"
                            ));
                            break;
                        }
                    }
                    settle(cx);
                    let final_offset = offset(&ws, cx);
                    if (final_offset - end).abs() > px(0.5) {
                        stuck.push(format!(
                            "{place:?} active {active} at {at:?} way {way}: settled at {final_offset:?}, expected {end:?}"
                        ));
                    }
                }
            }
        }
    }
    assert!(stuck.is_empty(), "{stuck:#?}");
}

/// #2376: once enough tabs are closed, the scroll buttons and "All tabs" go by themselves, with
/// nothing else to draw the window again, and then the window comes to rest.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn the_buttons_go_by_themselves_once_the_tabs_fit(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 14, 14, 1100.);
    settle(cx);
    assert!(cx.debug_bounds("all-tabs").is_some(), "too many to fit");

    ws.update_in(cx, |ws, window, cx| {
        while ws.tab_views().count() > 3 {
            let last = ws.tab_views().count() - 1;
            ws.close_tab(last, window, cx);
        }
    });
    come_to_rest(cx);
    assert!(cx.debug_bounds("all-tabs").is_none(), "the list goes");
    assert!(
        cx.debug_bounds("strip-scroll-left").is_none()
            && cx.debug_bounds("strip-scroll-right").is_none(),
        "and the scroll buttons"
    );
}

/// A tab on the strip shows its folder's full path on hover, as a tab in the sidebar does; the
/// tabs keep their width and the strip its scroll buttons.
#[gpui::test]
fn a_tab_on_the_strip_shows_its_path_on_hover(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 14, 14, 1200.);
    let tab = bounds(cx, "tab-1");
    assert!(bounds(cx, "tab-title-1").size.width >= text_width(cx, NAME) - px(0.5));
    assert!(cx.debug_bounds("strip-scroll-right").is_some());
    assert_eq!(
        ws.update(cx, |ws, cx| ws.tab_tip(1, cx)),
        Some(folder(1)),
        "the full path"
    );
    // Over the title, clear of the close button at the tab's end.
    let at = Point {
        x: tab.left() + px(24.),
        y: tab.center().y,
    };
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.executor()
        .advance_clock(std::time::Duration::from_millis(800));
    settle(cx);
    assert!(
        cx.debug_bounds("tooltip-card").is_some(),
        "the path, on hover"
    );
    let away = Point {
        x: px(1100.),
        y: px(650.),
    };
    cx.simulate_mouse_move(away, None, Modifiers::none());
    settle(cx);
    assert!(
        cx.debug_bounds("tooltip-card").is_none(),
        "gone with the pointer"
    );
}

/// #1513: a pinned tab fits the whole name and its pin.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pinned_tab_on_top_shows_its_whole_title_while_there_is_room(cx: &mut TestAppContext) {
    const TITLE: &str = "Reports 2026";
    let (ws, cx) = strip_with_names(cx, TITLE, 2, 2, 1400.);
    ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
    settle(cx);
    let wanted = text_width(cx, TITLE);
    let title = bounds(cx, tab_part("tab-title", 0)).size.width;
    assert!(
        title >= wanted - px(0.5),
        "the pinned tab's title has {title:?}, the whole name takes {wanted:?}"
    );
    assert!(
        title <= wanted + px(4.),
        "and no more than it needs: {title:?} for {wanted:?}"
    );
}

/// Splitting and unsplitting a tab, at any window width, never moves the tabs off the top: only
/// a click on a tab layout control writes the layout (#2105).
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn splitting_a_tab_never_moves_the_tabs_to_the_sidebar(cx: &mut TestAppContext) {
    let (ws, cx) = strip_with_tabs(cx, 2, 2, 1400.);
    let layout = |cx: &mut VisualTestContext| {
        cx.update(|_, cx| {
            let s = &crate::settings::SettingsStore::global(cx).read(cx).settings;
            (s.tab_layout, s.tab_strip_place)
        })
    };
    let before = layout(cx);
    assert_eq!(before.0, crate::settings::TabLayout::Horizontal);
    for width in [1400., 700., 420.] {
        cx.simulate_resize(size(px(width), px(700.)));
        settle(cx);
        for _ in 0..3 {
            let view = ws.update(cx, |ws, _| ws.active_view().clone());
            view.update(cx, |_, cx| cx.emit(ExplorerEvent::ToggleSplit));
            settle(cx);
            assert_eq!(layout(cx), before, "split at {width} px wide");
            let view = ws.update(cx, |ws, _| ws.active_view().clone());
            view.update(cx, |_, cx| cx.emit(ExplorerEvent::ToggleSplit));
            settle(cx);
            assert_eq!(layout(cx), before, "unsplit at {width} px wide");
        }
    }
}
