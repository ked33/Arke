//! The 12-05 top layout: the tab strip in the title bar (tabs on top) and the navigation group
//! at the title bar's start (`workspace/title_bar.rs`). With the tabs there the title row holds
//! them, the strip's own row goes, and the search moves into each pane's path box
//! (`explorer/top_bar.rs`). The default layouts keep the search box in the title row.

use std::sync::Arc;

use gpui::{Modifiers, MouseButton, Pixels, Point, px, size};

use super::kit::{bounds, change_and_settle, click_and_settle, drawn, searching, settle};
use super::*;
use crate::op_center::OpCenter;
use crate::settings::{EditLayoutSwap, LogoPlace, NavPlace, TabLayout, TabStripPlace};
use crate::theme;
use gpui::Focusable as _;

const DEEP: &str = r"C:\top1\projects\clients\acme\reports";
const OTHER: &str = r"C:\other";

fn near(a: Pixels, b: Pixels, within: f32) -> bool {
    (a - b).abs() <= px(within)
}

fn click(cx: &mut VisualTestContext, at: Point<Pixels>) {
    cx.simulate_click(at, Modifiers::none());
    settle(cx);
}

/// Where the tabs and the navigation group are drawn.
fn place(cx: &mut VisualTestContext, layout: TabLayout, strip: TabStripPlace, nav: NavPlace) {
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| {
                    st.tab_layout = layout;
                    st.tab_strip_place = strip;
                    crate::layout::put_nav_at(st, nav);
                },
                cx,
            );
        });
    });
    settle(cx);
}

/// A window `width` wide on [`DEEP`], in the default layout (tabs in the sidebar).
fn open(
    cx: &mut TestAppContext,
    width: f32,
) -> (Entity<Workspace>, Entity<Explorer>, &mut VisualTestContext) {
    rust_i18n::set_locale("en");
    let fs = FakeFs::new();
    fs.insert_many(DEEP, 3);
    fs.insert_many(OTHER, 2);
    for i in 0..TABS {
        fs.insert_many(tab_folder(i), 1);
    }
    let (ws, cx) = setup_workspace_with(cx, fs, Arc::new(FakeShell::default()), DEEP);
    let view = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &view, "load", loaded(DEEP));
    cx.simulate_resize(size(px(width), px(650.)));
    settle(cx);
    (ws, view, cx)
}

/// [`open`] with the tabs on top in the title bar, the navigation group at `nav`.
fn open_in_title(
    cx: &mut TestAppContext,
    width: f32,
    nav: NavPlace,
) -> (Entity<Workspace>, Entity<Explorer>, &mut VisualTestContext) {
    let (ws, view, cx) = open(cx, width);
    place(cx, TabLayout::Horizontal, TabStripPlace::TitleBar, nav);
    (ws, view, cx)
}

/// Whether `view`'s path box is being typed in.
fn editing_path(cx: &mut VisualTestContext, view: &Entity<Explorer>) -> bool {
    cx.update(|window, cx| {
        view.read(cx)
            .path_input_for_test()
            .read(cx)
            .focus_handle(cx)
            .is_focused(window)
    })
}

/// How many more tabs [`open_tabs`] can open.
const TABS: usize = 8;

/// The folder of the `i`th tab [`open_tabs`] opens.
fn tab_folder(i: usize) -> String {
    format!(r"C:\tabs\tab{i}")
}

/// Opens tabs on `count` more folders (at most [`TABS`]).
fn open_tabs(ws: &Entity<Workspace>, cx: &mut VisualTestContext, count: usize) {
    for i in 0..count {
        ws.update_in(cx, |ws, window, cx| {
            let at = ws.tab_views().count();
            ws.open_tab(PathBuf::from(tab_folder(i)), at, true, window, cx);
        });
    }
    settle(cx);
}

// ───────────────────────── The rows of each layout ─────────────────────────

/// Mockup Ⓐ: the title row holds the tabs, the drag area right after them and the window
/// buttons; the pane row comes right under it, its path box ending in a magnifier; no search box
/// in the title row and no row of its own for the strip. The workspaces are in the sidebar's
/// bottom row.
#[gpui::test]
fn tabs_in_the_title_bar_share_its_row(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    let title = bounds(cx, "title-row");
    let strip = bounds(cx, "tab-strip");
    assert_eq!(title.top(), px(0.));
    assert!(
        strip.top() >= title.top() - px(0.5) && strip.bottom() <= title.bottom() + px(0.5),
        "the tabs are in the title row: {strip:?} in {title:?}"
    );
    assert!(!drawn(cx, "open-workspaces") && drawn(cx, "foot-save-workspace"));
    let tab = bounds(cx, "tab-0");
    assert!(!drawn(cx, "strip-new-tab"));
    let drag = bounds(cx, "title-drag");
    assert!(near(drag.left(), tab.right(), 1.), "no slot left for +");
    assert!(drag.size.width >= theme::s_8() - px(0.5));
    assert!(
        near(bounds(cx, "title-end").right(), px(1500.), 1.),
        "the window buttons end the row"
    );
    assert!(!drawn(cx, "filter-box"), "no search box in the title row");
    assert!(!drawn(cx, "toggle-tab-layout"));
    assert!(!drawn(cx, "all-tabs"), "one tab fits");
    let row = bounds(cx, "pane-row");
    assert!(
        row.top() >= title.bottom() - px(0.5) && row.top() < title.bottom() + theme::h_bar() / 2.,
        "the pane row is right under the title row: {row:?}, {title:?}"
    );
    let path = bounds(cx, "path-bar");
    let magnifier = bounds(cx, "path-search");
    assert!(
        path.contains(&magnifier.center()) && near(magnifier.right(), path.right(), 8.),
        "the magnifier ends the path box: {magnifier:?} in {path:?}"
    );
}

/// The default layouts stay as they were: the search box in the middle of the title row, no
/// magnifier in the path box; with the tabs on top in their own row, the strip under it.
#[gpui::test]
fn the_default_layouts_keep_the_search_in_the_title_row(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open(cx, 1500.);
    for strip_row in [false, true] {
        if strip_row {
            place(
                cx,
                TabLayout::Horizontal,
                TabStripPlace::OwnRow,
                NavPlace::SidebarTop,
            );
        }
        let title = bounds(cx, "title-row");
        let search = bounds(cx, "filter-box");
        assert!(
            title.contains(&search.center()),
            "the search box is in the title row"
        );
        assert!(!drawn(cx, "path-search"), "no magnifier in the path box");
        assert!(
            !drawn(cx, "title-drag"),
            "the window's own title row isn't drawn"
        );
        assert_eq!(drawn(cx, "tab-strip"), strip_row);
        assert_eq!(drawn(cx, "toggle-tab-layout"), !strip_row);
        assert_eq!(drawn(cx, "new-tab"), !strip_row);
        assert!(!drawn(cx, "strip-new-tab"));
        if strip_row {
            assert!(bounds(cx, "tab-strip").top() >= title.bottom() - px(0.5));
        }
    }
}

/// Swapping uses one window-wide button even if the pen normally lives in the pane bar.
/// The sidebar's reverse button still works, and the saved arrangement survives both moves.
#[gpui::test]
fn move_to_sidebar_and_edit_trade_places_on_both_top_strips(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1500., NavPlace::PaneBar);
    change_and_settle(cx, |s| {
        s.hide_tabs_to_side_button = false;
        s.arke_logo_place = LogoPlace::AfterNavigation;
    });
    for strip in [TabStripPlace::OwnRow, TabStripPlace::TitleBar] {
        change_and_settle(cx, |s| s.tab_strip_place = strip);
        let pen = bounds(cx, "edit-layout");
        assert!(bounds(cx, "pane-nav").contains(&pen.center()));
        let side = bounds(cx, "toggle-tab-layout");
        assert_eq!(side.center().y, bounds(cx, "tab-0").center().y);
        change_and_settle(cx, |s| s.edit_layout_swap = EditLayoutSwap::TabsToSide);
        assert_eq!(bounds(cx, "edit-layout").center(), side.center());
        assert!(bounds(cx, "toggle-tab-layout").right() <= bounds(cx, "arke-logo").left());
        change_and_settle(cx, |s| s.hide_tabs_to_side_button = true);
        assert!(!drawn(cx, "toggle-tab-layout"));
        assert_eq!(bounds(cx, "edit-layout").center(), side.center());
        change_and_settle(cx, |s| s.hide_tabs_to_side_button = false);
        click_and_settle(cx, "toggle-tab-layout");
        assert!(!drawn(cx, "tab-strip"));
        assert!(bounds(cx, "pane-nav").contains(&bounds(cx, "edit-layout").center()));
        click_and_settle(cx, "toggle-tab-layout");
        assert_eq!(bounds(cx, "edit-layout").center(), side.center());
        change_and_settle(cx, |s| s.edit_layout_swap = EditLayoutSwap::None);
        assert_eq!(bounds(cx, "edit-layout"), pen);
    }
}

#[gpui::test]
fn swapped_operations_follow_the_pen_and_fall_back_with_the_rail(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    change_and_settle(cx, |s| s.sidebar_width = 340.);
    let pen = bounds(cx, "edit-layout");
    change_and_settle(cx, |s| s.edit_layout_swap = EditLayoutSwap::FileOperations);
    assert!(!drawn(cx, "op-center"));
    let _running = cx.update(|_, cx| OpCenter::begin(cx, "op.copy", None).1);
    settle(cx);
    let button = bounds(cx, "op-center");
    assert_eq!(button.center(), pen.center());
    click(cx, button.center());
    let panel = bounds(cx, "op-center-panel");
    assert!(near(panel.left(), button.left(), 1.) && panel.top() >= button.bottom());
    click(cx, button.center());
    click_and_settle(cx, "sidebar-toggle");
    let right = bounds(cx, "op-center");
    assert!(bounds(cx, "title-row").contains(&right.center()));
    click(cx, right.center());
    assert!(near(bounds(cx, "op-center-panel").right(), right.right(), 1.));
    click(cx, right.center());
    change_and_settle(cx, |s| s.hide_file_operations_button = true);
    assert!(!drawn(cx, "op-center"));
    assert!(bounds(cx, "title-row").contains(&bounds(cx, "edit-layout").center()));
}

/// A job takes one slot beside Collapse, even at the sidebar's minimum width. It leaves the
/// title row and the administrator shield in place. Clearing the list frees the slot.
#[gpui::test]
fn file_operations_share_the_sidebar_row_with_collapse(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1200., NavPlace::SidebarTop);
    cx.update(|_, cx| cx.set_global(crate::explorer::AdminAlone));
    change_and_settle(cx, |s| s.sidebar_width = 180.);
    let toggle = bounds(cx, "sidebar-toggle");
    let drag = bounds(cx, "title-drag");
    let shield = bounds(cx, "admin-mark");
    assert!(bounds(cx, "title-row").contains(&shield.center()));
    assert!(!drawn(cx, "op-center") && drawn(cx, "forward"));

    let (id, _progress) = cx.update(|_, cx| OpCenter::begin(cx, "op.copy", None));
    cx.run_until_parked();
    let button = bounds(cx, "op-center");
    assert_eq!(bounds(cx, "sidebar-toggle"), toggle);
    assert!(near(button.right() + theme::s_2(), toggle.left(), 1.));
    assert_eq!(button.center().y, toggle.center().y);
    assert_eq!(button.size, toggle.size);
    assert!(drawn(cx, "back") && !drawn(cx, "forward"));
    assert_eq!(bounds(cx, "title-drag"), drag);
    assert_eq!(bounds(cx, "admin-mark"), shield);

    click(cx, button.center());
    let panel = bounds(cx, "op-center-panel");
    let viewport = cx.update(|window, _| window.viewport_size());
    assert!(panel.top() >= button.bottom() && panel.bottom() <= viewport.height);
    assert!(near(panel.left(), button.left(), 1.), "opens down and right");
    assert!(panel.left() >= px(0.) && panel.right() <= viewport.width);
    cx.update(|_, cx| {
        OpCenter::finish::<String>(cx, id, "op.copy", &Ok(crate::shell::OpOutcome::Done));
    });
    click_drawn(cx, "op-center-clear");
    assert!(!drawn(cx, "op-center-panel") && !drawn(cx, "op-center"));
    assert!(drawn(cx, "forward"));
}

/// The title row keeps a working entry when there is nowhere to put the ring beside Collapse.
#[gpui::test]
fn file_operations_follow_the_visible_sidebar(cx: &mut TestAppContext) {
    use crate::settings::SidebarSection;
    let (_ws, _view, cx) = open_in_title(cx, 1200., NavPlace::SidebarTop);
    let _running = cx.update(|_, cx| OpCenter::begin(cx, "op.copy", None).1);
    let in_title = |cx: &mut VisualTestContext| {
        let button = bounds(cx, "op-center");
        bounds(cx, "title-row").contains(&button.center())
    };
    change_and_settle(cx, |s| s.tab_strip_place = TabStripPlace::OwnRow);
    assert!(in_title(cx));
    change_and_settle(cx, |s| s.tab_strip_place = TabStripPlace::TitleBar);
    assert!(!in_title(cx));
    click_and_settle(cx, "sidebar-toggle");
    assert!(drawn(cx, "sidebar-rail") && in_title(cx));
    click_and_settle(cx, "op-center");
    assert!(drawn(cx, "op-center-panel"));
    click_and_settle(cx, "op-center");
    click_and_settle(cx, "sidebar-toggle");
    assert!(!in_title(cx));

    cx.simulate_resize(size(px(360.), px(480.)));
    settle(cx);
    assert!(drawn(cx, "sidebar-rail") && in_title(cx));
    click_and_settle(cx, "op-center");
    let panel = bounds(cx, "op-center-panel");
    assert!(panel.left() >= px(0.) && panel.right() <= px(360.));
    click_and_settle(cx, "op-center");
    cx.simulate_resize(size(px(1200.), px(650.)));
    settle(cx);
    assert!(!in_title(cx));
    change_and_settle(cx, |s| {
        crate::layout::set_hidden(s, crate::layout::Item::SidebarToggle, true);
    });
    assert!(!drawn(cx, "sidebar-toggle") && in_title(cx));
    change_and_settle(cx, |s| {
        crate::layout::set_hidden(s, crate::layout::Item::SidebarToggle, false);
        for section in [
            SidebarSection::Home,
            SidebarSection::Favorites,
            SidebarSection::RecycleBin,
            SidebarSection::Shelf,
            SidebarSection::ThisPc,
            SidebarSection::Network,
        ] {
            s.set_hidden(section, true);
        }
    });
    assert!(!drawn(cx, "sidebar-column") && in_title(cx));
}

// ───────────────────────── The search in the path box ─────────────────────────

/// Mockup Ⓑ: Ctrl+F turns the path box into the search box, at the same place and width, with
/// the scope chip at its start; Esc in the empty box brings the path back.
#[gpui::test]
fn ctrl_f_turns_the_path_box_into_the_search_box(cx: &mut TestAppContext) {
    let (_ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    let path = bounds(cx, "path-bar");
    let row = bounds(cx, "pane-row");
    cx.dispatch_action(FocusFilter);
    settle(cx);
    assert!(searching(cx, &view));
    assert!(
        !drawn(cx, "path-bar"),
        "the path gives the box to the search"
    );
    let search = bounds(cx, "path-search-box");
    assert!(
        near(search.left(), path.left(), 1.) && near(search.size.width, path.size.width, 1.),
        "the same box, as wide: {path:?}, {search:?}"
    );
    assert_eq!(bounds(cx, "pane-row"), row, "nothing in the row moves");
    assert!(
        search.contains(&bounds(cx, "path-search-close").center()),
        "the × ends it"
    );

    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!searching(cx, &view), "the keyboard is back on the list");
    assert!(!drawn(cx, "path-search-box"));
    assert_eq!(bounds(cx, "path-bar"), path);
}

/// Esc from the subfolder shortcut restores the path in one step, before or after typing.
#[gpui::test]
fn escape_closes_a_subfolder_shortcut_search(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let (_ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    for query in ["", "item"] {
        cx.simulate_keystrokes("ctrl-shift-f");
        settle(cx);
        if !query.is_empty() {
            cx.simulate_input(query);
            settle(cx);
        }
        assert!(searching(cx, &view) && drawn(cx, "path-search-box"));
        view.read_with(cx, |v, _| {
            assert_eq!(v.scope(), Scope::Subfolders);
            assert_eq!(v.query, query);
        });

        cx.simulate_keystrokes("escape");
        settle(cx);
        assert!(!searching(cx, &view));
        assert!(drawn(cx, "path-bar") && !drawn(cx, "path-search-box"));
        view.read_with(cx, |v, _| {
            assert!(v.query.is_empty());
            assert_eq!(v.scope(), Scope::Here);
        });
    }
}

/// The magnifier opens the search, as Ctrl+F does; the × clears it and brings the path back.
#[gpui::test]
fn the_magnifier_and_the_close_button(cx: &mut TestAppContext) {
    let (_ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    let at = bounds(cx, "path-search").center();
    click(cx, at);
    assert!(searching(cx, &view));
    cx.simulate_input("item");
    settle(cx);
    assert_eq!(view.read_with(cx, |v, _| v.query.clone()), "item");
    let at = bounds(cx, "path-search-close").center();
    click(cx, at);
    assert!(view.read_with(cx, |v, _| v.query.is_empty()), "cleared");
    assert!(!searching(cx, &view));
    assert!(drawn(cx, "path-bar"), "the path is back");
}

/// The magnifier opens the search in the path box on the default scope, as Ctrl+F does (#896).
#[gpui::test]
fn the_magnifier_starts_on_the_default_scope(cx: &mut TestAppContext) {
    use crate::explorer::scope::Scope;
    let (_ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    cx.update(|_, cx| {
        crate::settings::SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(|st| st.search_default = Scope::Subfolders, cx);
        });
    });
    settle(cx);
    let at = bounds(cx, "path-search").center();
    click(cx, at);
    assert!(searching(cx, &view));
    assert_eq!(view.read_with(cx, |v, _| v.scope()), Scope::Subfolders);
}

/// With a query the box stays the search, even without the keyboard; Ctrl+L shows the path
/// (the query kept), and leaving it brings the search back. Esc in the box clears it first, and
/// in the empty box brings the path back.
#[gpui::test]
fn a_query_keeps_the_search_box(cx: &mut TestAppContext) {
    let (_ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("item");
    settle(cx);
    // Down goes to the list.
    cx.simulate_keystrokes("down");
    settle(cx);
    assert!(!searching(cx, &view));
    assert!(drawn(cx, "path-search-box"), "the query keeps it");

    cx.dispatch_action(FocusPathBar);
    settle(cx);
    assert!(editing_path(cx, &view));
    assert!(drawn(cx, "path-bar") && !drawn(cx, "path-search-box"));
    assert_eq!(view.read_with(cx, |v, _| v.query.clone()), "item");
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(drawn(cx, "path-search-box"), "back to the search it holds");

    cx.dispatch_action(FocusFilter);
    settle(cx);
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(
        view.read_with(cx, |v, _| v.query.is_empty()),
        "Esc clears it first"
    );
    assert!(searching(cx, &view) && drawn(cx, "path-search-box"));
    cx.simulate_keystrokes("escape");
    settle(cx);
    assert!(!searching(cx, &view));
    assert!(drawn(cx, "path-bar"));
}

/// Opened and left empty (a click in the list), the box goes back to the path.
#[gpui::test]
fn an_empty_search_left_shows_the_path(cx: &mut TestAppContext) {
    let (_ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    cx.dispatch_action(FocusFilter);
    settle(cx);
    cx.simulate_keystrokes("down");
    settle(cx);
    assert!(!searching(cx, &view));
    assert!(drawn(cx, "path-bar") && !drawn(cx, "path-search-box"));
}

/// Dragging the search box in the path box selects or clicks; only the title row's search box
/// moves the window.
#[gpui::test]
fn the_search_box_in_the_path_box_does_not_move_the_window(cx: &mut TestAppContext) {
    let (_ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("item");
    cx.simulate_keystrokes("down");
    settle(cx);
    cx.set_drag_threshold(size(px(4.), px(4.)));
    let at = bounds(cx, "path-search-box").center();
    let to = at + gpui::point(px(30.), px(0.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    settle(cx);
    assert_eq!(cx.window_moves(), 0);
    assert!(searching(cx, &view));
}

/// Mockup Ⓒ: each pane of a split has its own box; Ctrl+F searches the active one, and the
/// other's magnifier searches that one, each keeping its own query.
#[gpui::test]
fn each_pane_searches_in_its_own_path_box(cx: &mut TestAppContext) {
    let (ws, left, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    left.update(cx, |_, cx| cx.emit(ExplorerEvent::ToggleSplit));
    cx.run_until_parked();
    let right = ws.update(cx, |ws, _| ws.pane_views()[1].clone());
    right.update(cx, |e, cx| {
        e.navigate(PathBuf::from(OTHER), NavKind::New, cx);
    });
    wait_until(cx, &right, "right pane", loaded(OTHER));
    settle(cx);

    right.update_in(cx, |e, window, cx| e.focus_filter(&FocusFilter, window, cx));
    cx.simulate_input("item");
    settle(cx);
    assert_eq!(right.read_with(cx, |v, _| v.query.clone()), "item");
    assert!(left.read_with(cx, |v, _| v.query.is_empty()));
    // The left pane still shows its path, with its own magnifier.
    assert!(drawn(cx, "path-bar") && drawn(cx, "path-search-box"));
    let magnifier = bounds(cx, "path-search");
    assert!(bounds(cx, "path-bar").contains(&magnifier.center()));

    click(cx, magnifier.center());
    assert!(
        searching(cx, &left),
        "the left pane's box searches the left pane"
    );
    assert!(!drawn(cx, "path-bar"), "both boxes are searches now");
    assert_eq!(
        right.read_with(cx, |v, _| v.query.clone()),
        "item",
        "the right pane keeps its query"
    );
}

/// With the tabs in the title bar the pages draw their search box under the window's title row:
/// the Recycle Bin where a folder tab's path box is (it lists files as a folder does), Settings
/// at the head of its own column, as wide as its cards, and Home at the end of its path row.
#[gpui::test]
fn the_pages_search_under_the_title_row(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    let path = bounds(cx, "path-bar");
    let title = bounds(cx, "title-row");
    let under = |cx: &mut VisualTestContext, selector: &'static str, page: &str| {
        settle(cx);
        let search = bounds(cx, selector);
        assert!(
            search.top() >= title.bottom() - px(0.5),
            "{page}: under the title row: {title:?}, {search:?}"
        );
        assert!(
            near(search.size.height, path.size.height, 1.),
            "{page}: as tall as the path box: {path:?}, {search:?}"
        );
        search
    };
    cx.dispatch_action(crate::workspace::OpenSettings);
    let search = under(cx, "settings-search", "Settings");
    let heading = bounds(cx, "settings-page-title");
    assert!(
        near(search.left(), heading.left(), 2.) && search.bottom() <= heading.top(),
        "Settings: over its own column: {heading:?}, {search:?}"
    );
    close_settings(cx);
    settle(cx);
    open_home(cx, false);
    let search = under(cx, "page-search", "Home");
    let home_path = bounds(cx, "path-bar");
    assert!(
        near(home_path.left(), path.left(), 2.)
            && near(search.center().y, home_path.center().y, 1.)
            && search.left() >= home_path.right(),
        "Home: one row, the path box where a folder's is and the search after it: \
         {path:?}, {home_path:?}, {search:?}"
    );
    super::recycle_bin::read_bin(cx);
    open_recycle(cx);
    let search = under(cx, "page-search", "Recycle Bin");
    assert!(
        near(search.left(), path.left(), 2.) && near(search.size.width, path.size.width, 2.),
        "Recycle Bin: the search box is the path box's: {path:?}, {search:?}"
    );
}

/// With the navigation group in the pane bar, Home draws it before its path box as a folder does,
/// so its path box is where a folder's is.
#[gpui::test]
fn home_has_the_navigation_group_in_the_bar_too(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1500., NavPlace::PaneBar);
    let path = bounds(cx, "path-bar");
    open_home(cx, false);
    settle(cx);
    assert!(drawn(cx, "pane-nav"), "Home has the navigation group too");
    let home_path = bounds(cx, "path-bar");
    assert!(
        near(home_path.left(), path.left(), 2.),
        "Home: the folder's {path:?}, Home's path box {home_path:?}"
    );
}

/// The pages' search box in their own title row is where a folder tab's is, as wide: switching
/// tabs leaves it in place.
#[gpui::test]
fn the_pages_search_where_the_folders_search_is(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open(cx, 1500.);
    let folder = bounds(cx, "filter-box");
    let check = |cx: &mut VisualTestContext, selector: &'static str, page: &str| {
        settle(cx);
        let search = bounds(cx, selector);
        assert!(
            near(search.left(), folder.left(), 2.)
                && near(search.size.width, folder.size.width, 2.),
            "{page}: the folder's {folder:?}, the page's {search:?}"
        );
    };
    cx.dispatch_action(crate::workspace::OpenSettings);
    check(cx, "settings-search", "Settings");
    close_settings(cx);
    settle(cx);
    open_home(cx, false);
    check(cx, "page-search", "Home");
}

/// A press at the middle of what `selector` draws, a move by `by` with the button down, and the
/// release.
fn drag_by(cx: &mut VisualTestContext, selector: &'static str, by: f32) {
    cx.set_drag_threshold(size(px(4.), px(4.)));
    let at = bounds(cx, selector).center();
    let to = at + gpui::point(px(by), px(0.));
    cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_move(to, MouseButton::Left, Modifiers::none());
    cx.simulate_mouse_up(to, MouseButton::Left, Modifiers::none());
    settle(cx);
}

/// Whether the keyboard is in a search box, as a screen reader tells it: on a text box named
/// "Search…".
fn page_searching(cx: &mut VisualTestContext) -> bool {
    super::screen::connect(cx);
    super::screen::Screen::read(cx)
        .focused()
        .is_some_and(|n| n.label().starts_with("Search"))
}

/// Home's search box in the window's title row moves the window when dragged, as a folder's
/// does there; a small move is still a click into it.
#[gpui::test]
fn dragging_homes_search_box_moves_the_window(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open(cx, 1500.);
    open_home(cx, false);
    settle(cx);
    drag_by(cx, "page-search", 20.);
    assert_eq!(cx.window_moves(), 1);
    assert!(!page_searching(cx), "the drag doesn't enter the search");
    drag_by(cx, "page-search", 3.);
    assert_eq!(cx.window_moves(), 1, "a small move is a click");
    assert!(page_searching(cx), "the click enters the search");
}

/// Settings' search box in the window's title row moves the window when dragged too; once it is
/// being typed in, a drag there doesn't.
#[gpui::test]
fn dragging_settings_search_box_moves_the_window(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open(cx, 1500.);
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    // Leave the initially focused box before dragging the caption.
    cx.simulate_keystrokes("escape");
    settle(cx);
    drag_by(cx, "settings-search", 20.);
    assert_eq!(cx.window_moves(), 1);
    drag_by(cx, "settings-search", 3.);
    cx.simulate_input("theme");
    settle(cx);
    drag_by(cx, "settings-search", -20.);
    assert_eq!(cx.window_moves(), 1, "typing, a drag selects text");
}

/// With the tabs in the title bar the pages' search box is in the paper, not the window's title
/// row: a drag on it doesn't move the window.
#[gpui::test]
fn a_page_search_box_under_the_title_row_does_not_move_the_window(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    open_home(cx, false);
    settle(cx);
    drag_by(cx, "page-search", 20.);
    assert_eq!(cx.window_moves(), 0);
}

/// A window resized on Home (maximized there) keeps Home's search box where a folder's is at the
/// new size, centered as before, not where the folder's was before the resize.
#[gpui::test]
fn a_page_search_box_follows_the_window_resized_on_the_page(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open(cx, 1200.);
    settle(cx);
    open_home(cx, false);
    settle(cx);
    cx.simulate_resize(size(px(1800.), px(900.)));
    settle(cx);
    let home = bounds(cx, "page-search");
    cx.simulate_keystrokes("alt-left");
    settle(cx);
    let folder = bounds(cx, "filter-box");
    assert!(
        near(home.left(), folder.left(), 2.) && near(home.size.width, folder.size.width, 2.),
        "Home's {home:?}, the folder's {folder:?}"
    );
}

/// Outside the title bar the pages keep their search box in their own title row.
#[gpui::test]
fn the_pages_keep_their_search_in_the_title_row_otherwise(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open(cx, 1500.);
    cx.dispatch_action(crate::workspace::OpenSettings);
    settle(cx);
    let search = bounds(cx, "settings-search");
    assert!(
        search.top() < theme::h_bar(),
        "the search box is in the page's title row: {search:?}"
    );
}

// ───────────────────────── Narrow windows and the empty title bar ─────────────────────────

/// Short labels stay compact and leave the rest of the row free to drag.
#[gpui::test]
fn the_tabs_take_their_width_before_the_drag_area_does(cx: &mut TestAppContext) {
    let (ws, _view, cx) = open_in_title(cx, 1600., NavPlace::SidebarTop);
    change_and_settle(cx, |s| s.hide_new_tab_button = false);
    open_tabs(&ws, cx, 2);
    assert_eq!(ws.update(cx, |ws, _| ws.tab_views().count()), 3);
    let first = bounds(cx, "tab-0");
    let last = bounds(cx, "tab-2");
    assert!(first.size.width >= last.size.width);
    assert!(near(last.size.width, theme::scaled_px(80.), 1.));
    let plus = bounds(cx, "strip-new-tab");
    let drag = bounds(cx, "title-drag");
    assert!(near(plus.left(), last.right() + theme::s_4(), 1.));
    assert!(near(drag.left(), plus.right(), 1.));
    cx.simulate_resize(size(px(1160.), px(650.)));
    settle(cx);
    assert_eq!(bounds(cx, "tab-0").size.width, first.size.width);
    assert_eq!(bounds(cx, "tab-2").size.width, last.size.width);
    assert!(bounds(cx, "title-drag").size.width < drag.size.width);
    assert!(!drawn(cx, "all-tabs"), "everything fits");
}

/// The actual tab viewport grows by the width of removed controls. An idle
/// operations button and the empty drop targets have no width after editing.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn hidden_title_controls_return_their_width_to_tabs(cx: &mut TestAppContext) {
    use crate::layout::{Item, move_nav};
    let (ws, _view, cx) = open_in_title(cx, 900., NavPlace::SidebarTop);
    change_and_settle(cx, |s| {
        s.wrap_tabs = false;
        move_nav(s, Item::FileOperations, NavPlace::TitleEnd, None);
    });
    open_tabs(&ws, cx, TABS);
    let viewport = |cx: &mut VisualTestContext| bounds(cx, "tab-strip-tabs").size.width;
    let full = viewport(cx);
    assert!(near(bounds(cx, "win-min").left() - bounds(cx, "all-tabs").right(), theme::s_8(), 1.));
    let _running = cx.update(|_, cx| OpCenter::begin(cx, "op.copy", None).1);
    settle(cx);
    assert!(viewport(cx) < full);
    change_and_settle(cx, |s| s.hide_file_operations_button = true);
    assert_eq!(viewport(cx), full);
    change_and_settle(cx, |s| {
        s.hide_tabs_to_side_button = false;
        s.hide_new_tab_button = false;
    });
    assert!(near(full - viewport(cx), theme::h_ctl() * 2., 1.));
    change_and_settle(cx, |s| {
        s.hide_tabs_to_side_button = true;
        s.hide_new_tab_button = true;
    });
    assert_eq!(viewport(cx), full);
}

/// All eight combinations keep the buttons in order and return every unused slot
/// and gap to an overflowing strip, including the outer margin when the tail goes.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn caption_visibility_changes_the_tab_viewport(cx: &mut TestAppContext) {
    use crate::layout::{Item, set_hidden};
    let (ws, _view, cx) = open_in_title(cx, 720., NavPlace::SidebarTop);
    change_and_settle(cx, |s| s.wrap_tabs = false);
    open_tabs(&ws, cx, TABS);
    let buttons = [
        (Item::WindowMinimize, "win-min"),
        (Item::WindowMaximize, "win-max"),
        (Item::WindowClose, "win-close"),
    ];
    let before = bounds(cx, "tab-strip-tabs").size.width;
    let full = theme::h_ctl() * 3. + theme::s_2() * 2. + theme::s_8();
    for mask in 0..8 {
        change_and_settle(cx, |s| {
            for (i, (item, _)) in buttons.into_iter().enumerate() {
                set_hidden(s, item, mask & (1 << i) != 0);
            }
        });
        let mut right = bounds(cx, "title-row").right();
        let mut used = px(0.);
        for (i, (_, id)) in buttons.into_iter().enumerate().rev() {
            let shown = mask & (1 << i) == 0;
            assert_eq!(drawn(cx, id), shown, "mask {mask}, {id}");
            if shown {
                let gap = if used == px(0.) {
                    theme::s_8()
                } else {
                    theme::s_2()
                };
                assert!(near(bounds(cx, id).right(), right - gap, 1.));
                used += theme::h_ctl() + gap;
                right = bounds(cx, id).left();
            }
        }
        assert!(near(bounds(cx, "title-drag").right(), right, 1.));
        let gain = bounds(cx, "tab-strip-tabs").size.width - before;
        assert!(near(gain, full - used, 1.), "mask {mask}, gained {gain:?}");
    }
}

/// With wrapping off, a narrow window scrolls and offers the list while keeping the
/// drag area and window buttons in place.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_narrow_window_keeps_the_drag_area(cx: &mut TestAppContext) {
    let (ws, _view, cx) = open_in_title(cx, 720., NavPlace::SidebarTop);
    change_and_settle(cx, |s| s.wrap_tabs = false);
    let width = bounds(cx, "tab-0").size.width;
    open_tabs(&ws, cx, 7);
    let check = |cx: &mut VisualTestContext| {
        assert!(
            bounds(cx, "title-drag").size.width >= theme::s_8() - px(0.5),
            "the drag area keeps its room"
        );
        let gap = bounds(cx, "win-min").left() - bounds(cx, "all-tabs").right();
        assert!(near(gap, theme::s_8(), 1.), "only the drag gap remains: {gap:?}");
        assert!(near(bounds(cx, "title-end").right(), px(720.), 1.));
        assert!(
            drawn(cx, "all-tabs"),
            "the tabs don't all fit: the list shows"
        );
    };
    check(cx);
    assert_eq!(bounds(cx, "tab-0").size.width, width);
    assert_eq!(bounds(cx, "tab-0").top(), bounds(cx, "tab-7").top());

    let at = bounds(cx, "all-tabs").center();
    click(cx, at);
    let labels = super::side_menus::labels(cx).expect("the list opens");
    assert_eq!(
        labels.iter().filter(|l| l.starts_with("tab")).count(),
        7,
        "every tab is listed: {labels:?}"
    );
    assert!(labels.iter().any(|l| l == "reports"), "{labels:?}");

    // A tab picked in the list becomes the active one.
    let pick = labels
        .iter()
        .find(|l| l.contains("tab3"))
        .expect("tab3 is listed")
        .clone();
    super::side_menus::pick(cx, &pick);
    settle(cx);
    let active = ws.update(cx, |ws, cx| {
        ws.active_view().read(cx).tab_title().to_string()
    });
    assert!(active.contains("tab3"), "{active}");
}

/// U-2-3: the empty title bar is the window's drag area, which the system maximizes on a double
/// click (a live check); nothing in the app takes the double click there, so no tab opens.
#[gpui::test]
fn the_empty_title_bar_is_left_to_the_system(cx: &mut TestAppContext) {
    let (ws, _view, cx) = open_in_title(cx, 1200., NavPlace::SidebarTop);
    let drag = bounds(cx, "title-drag");
    let at = drag.center();
    for control in ["open-workspaces", "tab-strip", "strip-new-tab", "title-end"] {
        if let Some(b) = cx.debug_bounds(control) {
            assert!(!b.contains(&at), "{control} covers the drag area");
        }
    }
    let tabs = ws.update(cx, |ws, _| ws.tab_views().count());
    for _ in 0..2 {
        cx.simulate_mouse_down(at, MouseButton::Left, Modifiers::none());
        cx.simulate_mouse_up(at, MouseButton::Left, Modifiers::none());
    }
    settle(cx);
    assert_eq!(ws.update(cx, |ws, _| ws.tab_views().count()), tabs);
}

// ───────────────────────── Screen readers ─────────────────────────

/// The switch between the path and the search is said, and the search box is read as where it
/// searches.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn screen_readers_hear_the_switch(cx: &mut TestAppContext) {
    let (_ws, _view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    screen::connect(cx);
    let told = |cx: &mut VisualTestContext| -> Vec<String> {
        screen::Screen::read(cx)
            .with_role("Status")
            .map(|n| n.label().to_owned())
            .collect()
    };
    cx.dispatch_action(FocusFilter);
    settle(cx);
    let search_in = t!("search.in_place", place = "reports").into_owned();
    assert!(told(cx).contains(&search_in), "{:?}", told(cx));
    assert!(
        screen::Screen::read(cx)
            .with_role("Group")
            .any(|n| n.label() == search_in),
        "the box is read as {search_in:?}"
    );
    cx.simulate_keystrokes("escape");
    settle(cx);
    let address = t!("a11y.address").into_owned();
    assert!(told(cx).contains(&address), "{:?}", told(cx));
}

/// The setting frees the button and its gap on both strips. The keyboard command stays live.
#[gpui::test]
fn hiding_the_plus_releases_its_space_and_keeps_ctrl_t(cx: &mut TestAppContext) {
    let (ws, view, cx) = open_in_title(cx, 1500., NavPlace::SidebarTop);
    view.update(cx, |_, cx| cx.emit(ExplorerEvent::ToggleSplit));
    settle(cx);
    for (strip, drag) in [
        (TabStripPlace::OwnRow, "strip-drag"),
        (TabStripPlace::TitleBar, "title-drag"),
    ] {
        place(cx, TabLayout::Horizontal, strip, NavPlace::SidebarTop);
        let free = bounds(cx, drag).size.width;
        assert!(drawn(cx, "tab-strip-right") && !drawn(cx, "strip-new-tab-right"));
        assert!(!drawn(cx, "strip-new-tab") && !drawn(cx, "all-tabs"));
        change_and_settle(cx, |s| s.hide_new_tab_button = false);
        let plus = bounds(cx, "strip-new-tab");
        assert!(drawn(cx, "strip-new-tab-right"));
        let taken = free - bounds(cx, drag).size.width;
        assert!(near(taken, plus.size.width + theme::s_4(), 1.));
        change_and_settle(cx, |s| s.hide_new_tab_button = true);
        assert_eq!(bounds(cx, drag).size.width, free);
        assert!(!drawn(cx, "strip-new-tab") && !drawn(cx, "strip-new-tab-right"));
        cx.simulate_keystrokes("ctrl-t");
        settle(cx);
        assert!(ws.update(cx, |ws, _| ws.palette.open.is_some()));
        cx.simulate_keystrokes("escape");
        settle(cx);
    }
}

/// #1080: "+" does what Ctrl+T is set to, wherever the tabs are.
#[gpui::test]
fn the_plus_follows_the_new_tab_setting(cx: &mut TestAppContext) {
    let (ws, _view, cx) = open(cx, 1500.);
    change_and_settle(cx, |s| {
        s.hide_new_tab_button = false;
        s.new_tab = crate::settings::NewTabAction::Home;
    });
    let nav = NavPlace::SidebarTop;
    for (layout, strip, plus) in [
        (TabLayout::Vertical, TabStripPlace::OwnRow, "new-tab"),
        (
            TabLayout::Horizontal,
            TabStripPlace::OwnRow,
            "strip-new-tab",
        ),
        (
            TabLayout::Horizontal,
            TabStripPlace::TitleBar,
            "strip-new-tab",
        ),
    ] {
        place(cx, layout, strip, nav);
        ws.update_in(cx, |ws, window, cx| ws.activate(0, window, cx));
        settle(cx);
        let at = bounds(cx, plus).center();
        click(cx, at);
        ws.update(cx, |ws, _| {
            assert!(ws.palette.open.is_none(), "{layout:?} {strip:?}: no box");
            assert_eq!(ws.tab_views().count(), 2, "{layout:?} {strip:?}");
            assert_eq!(ws.active, 1);
        });
        assert_eq!(shown_page(cx), Some(t!("home.title").into_owned()));
    }
}

/// #873: a pinned tab is drawn narrow, so hovering it shows a tooltip, and a screen reader reads
/// its full title and that it is pinned. Checked on the strip in its own row and in the title bar.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pinned_tab_shows_its_full_name_on_hover_in_its_own_row(cx: &mut TestAppContext) {
    pinned_tab_names(cx, TabStripPlace::OwnRow);
}

/// [`a_pinned_tab_shows_its_full_name_on_hover_in_its_own_row`], with the strip in the title bar.
#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_pinned_tab_shows_its_full_name_on_hover_in_the_title_bar(cx: &mut TestAppContext) {
    pinned_tab_names(cx, TabStripPlace::TitleBar);
}

fn pinned_tab_names(cx: &mut TestAppContext, strip: TabStripPlace) {
    {
        let (ws, _view, cx) = open(cx, 1500.);
        open_tabs(&ws, cx, 2);
        ws.update(cx, |ws, cx| ws.toggle_pin(0, cx));
        place(cx, TabLayout::Horizontal, strip, NavPlace::SidebarTop);
        let tab = bounds(cx, "tab-0");
        cx.simulate_mouse_move(
            Point {
                x: tab.left() + px(24.),
                y: tab.center().y,
            },
            None,
            Modifiers::none(),
        );
        cx.executor()
            .advance_clock(std::time::Duration::from_millis(800));
        settle(cx);
        assert!(
            drawn(cx, "tooltip-card"),
            "{strip:?}: the pinned tab's tooltip"
        );
        let read = tabs_read(cx);
        assert_eq!(read[0].0, "reports", "{strip:?}: the full title");
        let pinned = t!("sidebar.tab_pinned").into_owned();
        let screen = screen::Screen::read(cx);
        assert!(
            screen
                .with_role("Tab")
                .any(|n| n.label() == "reports" && n.description().contains(&pinned)),
            "{strip:?}: read as pinned"
        );
    }
}
