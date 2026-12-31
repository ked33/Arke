//! GPUI tests for "More options" on the menu order's page (#2394): what other programs have in it
//! is listed beside the menu, pinned from there and unpinned again, with the mouse and the
//! keyboard.

use gpui::Modifiers;

use super::kit::drawn as is_drawn;
use super::menu_customize::{change, drag, drawn, menu_order_page, on_row, reads, refresh, told};
use super::*;
use crate::menu_rows::{Place, Row, remember};

const LIST: &str = "menu-editor-group";
const MORE: &str = "menu-editor entry more_options";

fn item(text: &str, submenu: bool) -> Place {
    Place::Row(Row {
        text: text.to_owned(),
        submenu,
        enabled: true,
        access: None,
        icon: None,
        identity: None,
        apart: false,
    })
}

/// The page, once a text file's menu had "Print", "Send to" and "Sign it" in it.
fn page(cx: &mut TestAppContext) -> &mut VisualTestContext {
    let items = vec![
        item("Print", false),
        item("Send to", true),
        item("Sign it", false),
    ];
    remember(".txt", None, items, true);
    menu_order_page(cx)
}

fn click(cx: &mut VisualTestContext, selector: &str) {
    let at = drawn(cx, selector).center();
    cx.simulate_mouse_move(at, None, Modifiers::none());
    cx.simulate_click(at, Modifiers::none());
    refresh(cx);
}

#[gpui::test]
fn built_in_buttons_and_core_rows_move_to_more_and_back(cx: &mut TestAppContext) {
    let cx = menu_order_page(cx);
    let (from, more) = (drawn(cx, "menu-editor icon 1"), drawn(cx, MORE));
    drag(cx, from, more);
    assert_eq!(settings(cx).menu_more_items, ["copy"]);
    let copy = drawn(cx, "menu-editor entry copy");
    assert!(drawn(cx, LIST).contains(&copy.center()));
    let (open, more) = (drawn(cx, "menu-editor entry open"), drawn(cx, MORE));
    drag(cx, open, more);
    assert_eq!(settings(cx).menu_more_items, ["copy", "open"]);
    on_row(cx, "menu-editor entry open");
    cx.simulate_keystrokes("alt-left");
    refresh(cx);
    assert_eq!(settings(cx).menu_more_items, ["copy"]);
    on_row(cx, "menu-editor entry copy");
    cx.simulate_keystrokes("alt-left");
    refresh(cx);
    assert!(settings(cx).menu_more_items.is_empty());
    assert!(is_drawn(cx, "menu-editor icon 3"));
    cx.simulate_keystrokes("ctrl-z");
    refresh(cx);
    assert_eq!(settings(cx).menu_more_items, ["copy"]);
    assert!(settings(cx).menu_layout.is_empty());
}

/// A pin puts an item right above "More options"; its own pin takes it back, and Ctrl+Z undoes
/// each. The settings are otherwise as they were: a menu as built stays one.
#[gpui::test]
fn a_pin_puts_an_item_into_the_menu_and_back(cx: &mut TestAppContext) {
    let cx = page(cx);
    let (menu, list, tray) = (
        drawn(cx, "menu-editor-menu"),
        drawn(cx, LIST),
        drawn(cx, "menu-editor-hidden"),
    );
    assert!(list.left() > menu.center().x && list.right() < tray.left());
    assert!(
        !is_drawn(cx, "menu-editor-group-tools"),
        "nothing to rename"
    );
    let rows = ["Print", "Send to", "Sign it"].map(|name| {
        let row = drawn(cx, &format!("menu-editor item {name}"));
        assert!(list.contains(&row.center()), "{name}");
        row.top()
    });
    assert!(rows.is_sorted(), "in Windows' order: {rows:?}");

    click(cx, "menu-editor-pin item Send to");
    let s = settings(cx);
    assert_eq!(s.menu_pinned, ["Send to"]);
    assert!(s.menu_layout.is_empty(), "{:?}", s.menu_layout);
    assert!(!is_drawn(cx, "menu-editor item Send to"));
    let (pinned, more) = (drawn(cx, "menu-editor pin Send to"), drawn(cx, MORE));
    assert_eq!(pinned.bottom(), more.top(), "right above More options");
    assert!(is_drawn(cx, LIST), "still open, for the next one");
    click(cx, "menu-editor-pin item Print");
    assert_eq!(settings(cx).menu_pinned, ["Send to", "Print"]);

    // What was learned of a pinned command goes with its pin, and comes back with it.
    change(cx, |s| {
        s.menu_pin_verbs.insert("Send to".into(), "sendto".into());
    });
    refresh(cx);
    click(cx, "menu-editor-pin pin Send to");
    let s = settings(cx);
    assert_eq!(s.menu_pinned, ["Print"]);
    assert!(s.menu_pin_verbs.is_empty());
    assert!(is_drawn(cx, "menu-editor item Send to"));
    cx.simulate_keystrokes("ctrl-z");
    refresh(cx);
    let s = settings(cx);
    assert_eq!(s.menu_pinned, ["Send to", "Print"]);
    assert_eq!(s.menu_pin_verbs["Send to"], "sendto");
}

/// Dragged out, an item is pinned where it is let go; let go on "More options" or in its list, a
/// pinned one is unpinned. Arke's own entries go above the Windows commands.
#[gpui::test]
fn items_are_dragged_out_of_more_options_and_back(cx: &mut TestAppContext) {
    let cx = page(cx);
    let (from, to) = (
        drawn(cx, "menu-editor item Sign it"),
        drawn(cx, "menu-editor entry shelf"),
    );
    drag(cx, from, to);
    let s = settings(cx);
    assert_eq!(s.menu_pinned, ["Sign it"]);
    let at = |text: &str| s.menu_layout.iter().position(|t| t == text).unwrap();
    assert_eq!(at("pin:Sign it").abs_diff(at("shelf")), 1, "beside it");

    let (from, to) = (drawn(cx, "menu-editor pin Sign it"), drawn(cx, LIST));
    drag(cx, from, to);
    let s = settings(cx);
    assert!(s.menu_pinned.is_empty() && s.menu_layout.is_empty());
    assert!(is_drawn(cx, "menu-editor item Sign it"));

    let (from, to) = (
        drawn(cx, "menu-editor item Print"),
        drawn(cx, "menu-editor entry open"),
    );
    drag(cx, from, to);
    let (from, to) = (drawn(cx, "menu-editor pin Print"), drawn(cx, MORE));
    drag(cx, from, to);
    assert!(settings(cx).menu_pinned.is_empty());

    let (from, to) = (drawn(cx, "menu-editor entry shelf"), drawn(cx, LIST));
    drag(cx, from, to);
    let s = settings(cx);
    assert!(s.menu_pinned.is_empty() && s.menu_layout.is_empty());
    assert_eq!(s.menu_more_items, ["shelf"]);
    assert!(drawn(cx, LIST).contains(&drawn(cx, "menu-editor entry shelf").center()));

    // No verb was learned for Print. Neither a drag nor Delete may hide it by name.
    let tray = drawn(cx, "menu-editor-hidden");
    let from = drawn(cx, "menu-editor item Print");
    drag(cx, from, tray);
    assert!(is_drawn(cx, "menu-editor-ambiguous"));
    assert!(settings(cx).menu_hidden.is_empty());
    on_row(cx, "menu-editor item Print");
    cx.simulate_keystrokes("delete");
    refresh(cx);
    assert!(settings(cx).menu_hidden.is_empty());
    assert!(told(cx, &t!("menuorder.ambiguous")));
    click(cx, "menu-editor-pin item Print");
    let from = drawn(cx, "menu-editor pin Print");
    let tray = drawn(cx, "menu-editor-hidden");
    drag(cx, from, tray);
    assert_eq!(settings(cx).menu_hidden, ["item:Print"]);
}

/// Right or Enter on "More options" goes into its list, Enter on an item pins it and on a pinned
/// one unpins it, the keyboard on it all the while; Left goes back. A screen reader is told the
/// keys and what happened.
#[gpui::test]
fn more_options_is_used_from_the_keyboard(cx: &mut TestAppContext) {
    let cx = page(cx);
    on_row(cx, MORE);
    cx.simulate_keystrokes("enter");
    refresh(cx);
    assert_eq!(reads(cx).as_deref(), Some("Print"));
    cx.simulate_keystrokes("down");
    refresh(cx);
    assert_eq!(reads(cx).as_deref(), Some("Send to"));
    // Its order is Windows'.
    cx.simulate_keystrokes("alt-up");
    refresh(cx);
    assert!(settings(cx).menu_pinned.is_empty());

    let more = t!("menu.more_options").into_owned();
    cx.simulate_keystrokes("enter");
    refresh(cx);
    assert_eq!(settings(cx).menu_pinned, ["Send to"]);
    assert_eq!(reads(cx).as_deref(), Some("Send to"), "still on it");
    assert!(told(cx, &t!("menuorder.group_out", name = more)));
    cx.simulate_keystrokes("enter");
    refresh(cx);
    assert!(settings(cx).menu_pinned.is_empty());
    assert_eq!(reads(cx).as_deref(), Some("Send to"));
    assert!(told(cx, &t!("menuorder.group_in", name = more)));

    cx.simulate_keystrokes("left");
    refresh(cx);
    assert_eq!(reads(cx), Some(more));
}

/// A menu that never had items of other programs says when they come; one whose items are all
/// pinned says that. Inline Windows items leave a drop destination for Arke rows.
#[gpui::test]
fn an_empty_more_options_says_why(cx: &mut TestAppContext) {
    let cx = menu_order_page(cx);
    assert!(!is_drawn(cx, LIST), "nothing to show");
    click(cx, MORE);
    assert!(is_drawn(cx, "menu-editor-group-empty"));

    remember(".txt", None, vec![item("Print", false)], true);
    refresh(cx);
    assert!(!is_drawn(cx, "menu-editor-group-empty"));
    click(cx, "menu-editor-pin item Print");
    assert!(is_drawn(cx, "menu-editor-group-empty"));

    click(cx, "menu-editor-pin pin Print");
    // The setting is on another page, so the keyboard isn't on the row that goes.
    on_row(cx, "menu-editor entry open");
    change(cx, |s| s.expand_more_options = true);
    refresh(cx);
    assert!(is_drawn(cx, MORE));
    assert!(drawn(cx, "menu-editor-menu").contains(&drawn(cx, "menu-editor item Print").center()));
    click(cx, "menu-editor-pin item Print");
    assert_eq!(settings(cx).menu_pinned, ["Print"]);
}

#[gpui::test]
fn a_verified_item_can_go_back_or_be_pinned_at_the_drop(cx: &mut TestAppContext) {
    use crate::menu_rows::MoreId;
    let mut share = item("Share", false);
    let Place::Row(row) = &mut share else { unreachable!() };
    row.identity = MoreId::command("Windows.Share");
    remember(".txt", None, vec![item("Print", false), share, item("Sign", false)], true);
    let cx = menu_order_page(cx);
    let selector = "menu-editor more:cmd:windows.share:Share";
    let hidden = "menu-editor hidden more:cmd:windows.share:Share";
    let from = drawn(cx, selector);
    let tray = drawn(cx, "menu-editor-hidden");
    drag(cx, from, tray);
    assert_eq!(settings(cx).menu_hidden, ["more:cmd:windows.share:Share"]);
    assert!(!is_drawn(cx, selector));
    let back = drawn(cx, hidden);
    let list = drawn(cx, LIST);
    drag(cx, back, list);
    assert!(settings(cx).menu_hidden.is_empty());
    assert!(settings(cx).menu_pinned.is_empty());
    assert_eq!(drawn(cx, selector).top(), from.top());

    on_row(cx, selector);
    cx.simulate_keystrokes("delete");
    refresh(cx);
    let back = drawn(cx, hidden);
    let to = drawn(cx, "menu-editor entry shelf");
    drag(cx, back, to);
    let s = settings(cx);
    assert!(s.menu_hidden.is_empty());
    assert_eq!(s.menu_pinned, ["Share"]);
    assert_eq!(s.menu_pin_verbs["Share"], "windows.share");
    let at = |key: &str| s.menu_layout.iter().position(|k| k == key).unwrap();
    assert_eq!(at("pin:Share").abs_diff(at("shelf")), 1);
    cx.simulate_keystrokes("ctrl-z");
    refresh(cx);
    assert!(is_drawn(cx, hidden));
    assert!(settings(cx).menu_pinned.is_empty());
    on_row(cx, hidden);
    cx.simulate_keystrokes("space");
    refresh(cx);
    assert!(settings(cx).menu_hidden.is_empty());
    assert!(is_drawn(cx, selector));
    on_row(cx, selector);
    cx.simulate_keystrokes("enter");
    refresh(cx);
    assert_eq!(settings(cx).menu_pinned, ["Share"]);
    cx.simulate_keystrokes("enter");
    refresh(cx);
    assert!(settings(cx).menu_pinned.is_empty());
    assert_eq!(reads(cx).as_deref(), Some("Share"));
}

#[gpui::test]
fn duplicate_names_in_the_editor_cannot_be_hidden(cx: &mut TestAppContext) {
    let command = |verb: &str| {
        let mut place = item("Share", false);
        let Place::Row(row) = &mut place else { unreachable!() };
        row.identity = crate::menu_rows::MoreId::command(verb);
        place
    };
    remember(".txt", None, vec![command("first"), command("second")], true);
    let cx = menu_order_page(cx);
    on_row(cx, "menu-editor item Share");
    cx.simulate_keystrokes("space");
    refresh(cx);
    assert!(is_drawn(cx, "menu-editor-ambiguous"));
    assert!(settings(cx).menu_hidden.is_empty());
    assert_eq!(reads(cx).as_deref(), Some("Share"));
}
