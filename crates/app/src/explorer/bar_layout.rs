//! The pane bar as the user arranged it (`layout.rs`): the navigation group at its start when it
//! was moved here (#707), the menu each arrangeable button opens with a right click (Shift+F10 or
//! the Menu key from the keyboard), and Shift+Alt with Left or Right moving the button the
//! keyboard is on (R-2), with what screen readers are told ("Cut, 3 of 7").
//!
//! Both panes of a split tab draw the same arrangement. The menus themselves are the window's
//! (`workspace/arrange.rs`): the pane asks for one with [`ExplorerEvent::LayoutMenu`].

use gpui::{
    AnyElement, App, ClickEvent, Context, MouseButton, MouseDownEvent, Pixels, Point, Window, div,
    prelude::*,
};

use super::toolbar::ToolbarStop as _;
use crate::workspace::TooltipBelowExt as _;
use super::view::buttons::{ghost_button, ghost_button_signal};
use super::{Explorer, ExplorerEvent, GoBack, GoForward, Refresh};
use crate::assets::Icon;
use crate::key_reorder::KeyMove;
use crate::layout::marks::{self, Mark};
use crate::layout::{EditLayout, Item, Region};
use crate::settings::SettingsStore;
use crate::theme;

/// The pen that opens the layout editor ([`EditLayout`]), last in the navigation group wherever
/// it is.
pub(crate) fn edit_layout_button() -> impl IntoElement {
    ghost_button(
        "edit-layout",
        Icon::Rename,
        true,
        t!("layout.edit"),
        |_: &ClickEvent, window: &mut Window, cx: &mut App| {
            window.dispatch_action(Box::new(EditLayout), cx);
        },
    )
}

impl Explorer {
    /// Whether this pane notes where it draws what the layout editor arranges: the active side
    /// of a split tab only, which the editor's handles go over.
    pub(super) const fn marks_here(&self) -> bool {
        !self.pane.split || self.pane.active
    }

    /// `el`, noting where it is drawn as `mark` for the layout editor, from this pane only when
    /// it is the one the editor arranges ([`Self::marks_here`]).
    fn mark_here<E: ParentElement + Styled>(&self, el: E, mark: Mark) -> E {
        if self.marks_here() {
            marks::mark(el, mark)
        } else {
            el
        }
    }

    /// The pane's first row (`top_bar.rs`), after the navigation group while it was moved here
    /// (#707). The group's buttons are the row's first stops for the keyboard (`toolbar.rs`).
    pub(super) fn render_pane_bar(
        &mut self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let bar = if self.has_pane_nav(window, cx) {
            let held = self.toolbar.focus.is_focused(window);
            self.toolbar
                .begin_lead(held, held && window.last_input_was_keyboard());
            let nav = self.render_pane_nav(window, cx);
            let row = self.render_pane_row(window, cx);
            div()
                .flex()
                .flex_none()
                .items_center()
                .pl(theme::s_8())
                .children(nav)
                // The row as it is drawn alone, stretched over the rest.
                .child(div().flex_1().min_w_0().flex().flex_col().child(row))
                .into_any_element()
        } else {
            self.render_pane_row(window, cx)
        };
        // Where the pages put their search box (`top_bar.rs`), from the bar's own edge.
        let measured = self.measure_pane_bar(cx);
        let wrap = || div().relative().flex().flex_col().flex_none();
        // The layout editor's place for the navigation group, and where it draws its own bar
        // (the other side of a split tab too, `layout/marks.rs`).
        if marks::on() {
            let mark = if self.marks_here() {
                Mark::PaneBar
            } else {
                Mark::OtherPaneBar
            };
            // As tall as the editor's bar over it, which wraps in a narrow pane, with the margin
            // it keeps above and below (`edit_layout.rs`, `bar_area`).
            let room = marks::bar_room() + theme::s_8();
            marks::mark(wrap().min_h(room).children(measured).child(bar), mark).into_any_element()
        } else if let Some(measured) = measured {
            wrap().child(measured).child(bar).into_any_element()
        } else {
            bar
        }
    }

    /// Keep a window-wide control on the active side only. In particular the operations
    /// panel and its live region must never have two owners or an empty wrapper.
    fn pane_buttons(&self, window: &Window, cx: &App) -> Vec<Item> {
        let editing = marks::on_in(window);
        let mut drawn = self.display.bar.nav_drawn(editing);
        drawn.retain(|item| {
            (!item.window_button() || self.marks_here())
                && (editing || *item != Item::FileOperations || !crate::op_center::OpCenter::jobs(cx).is_empty())
        });
        drawn
    }

    pub(super) fn has_pane_nav(&self, window: &Window, cx: &App) -> bool {
        !self.pane_buttons(window, cx).is_empty()
    }

    pub(crate) fn navigation_button(
        &self,
        item: Item,
        cx: &Context<Self>,
    ) -> Option<AnyElement> {
        let (can_back, can_forward, can_refresh) = self.nav_state();
        let history = |back: bool| {
            cx.listener(move |_, e: &MouseDownEvent, _, cx| {
                cx.stop_propagation();
                cx.emit(ExplorerEvent::HistoryMenu {
                    back,
                    position: e.position,
                });
            })
        };
        let el = match item {
            Item::Back | Item::Forward => {
                let back = item == Item::Back;
                let (id, icon, enabled, name, command) = if back {
                    ("back", Icon::ArrowLeft, can_back, t!("nav.back"), "go_back")
                } else {
                    ("forward", Icon::ArrowRight, can_forward, t!("nav.forward"), "go_forward")
                };
                let tip = crate::commands::with_key(&name, command, cx);
                let click = cx.listener(move |this, _: &ClickEvent, window, cx| {
                    if back {
                        this.go_back(&GoBack, window, cx);
                    } else {
                        this.go_forward(&GoForward, window, cx);
                    }
                });
                let button = crate::components::IconButton::new(id, icon, tip.clone())
                    .disabled(!enabled)
                    .into_div()
                    .when_some(crate::commands::key_now(command, cx), |d, key| d.aria_keyshortcuts(key))
                    .when(enabled, |d| d.toolbar_button(id, click))
                    .tooltip_below(tip);
                self.mark_here(div(), Mark::Item(item))
                    .map(crate::workspace::mouse_input::shield)
                    .on_mouse_down(MouseButton::Right, history(back))
                    .child(button)
                    .into_any_element()
            }
            Item::Refresh => self.bar_item(
                Item::Refresh,
                ghost_button_signal(
                    "refresh",
                    Icon::Refresh,
                    self.refresh_tinted(),
                    can_refresh,
                    crate::commands::with_key(t!("nav.refresh"), "refresh", cx),
                    cx.listener(|this, _: &ClickEvent, window, cx| {
                        this.refresh(&Refresh, window, cx);
                    }),
                ),
                cx,
            ),
            Item::EditLayout => self.bar_item(item, edit_layout_button(), cx),
            _ => return None,
        };
        Some(if self.display.bar.shows(item) {
            el
        } else {
            div().opacity(0.35).child(el).into_any_element()
        })
    }

    pub(super) fn render_pane_nav(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let buttons: Vec<_> = self.pane_buttons(window, cx)
            .into_iter()
            .filter_map(|item| self.render_header_item(item, super::OpButton::Sidebar, window, cx))
            .collect();
        if buttons.is_empty() {
            return None;
        }
        Some(
            div()
                .debug_selector(|| "pane-nav".to_owned())
                .flex()
                .flex_none()
                .items_center()
                .gap(theme::s_2())
                .children(buttons)
                .into_any_element(),
        )
    }

    /// `el`, the pane bar's button for `item`, with the right click that opens its menu.
    pub(super) fn bar_item(
        &self,
        item: Item,
        el: impl IntoElement,
        cx: &Context<Self>,
    ) -> AnyElement {
        // Where the layout editor finds it (`layout/marks.rs`).
        self.mark_here(div(), Mark::Item(item))
            .map(crate::workspace::mouse_input::shield)
            .flex()
            .flex_none()
            .items_center()
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(move |this, e: &MouseDownEvent, _, cx| {
                    cx.stop_propagation();
                    this.open_bar_menu(Some(item), e.position, false, cx);
                }),
            )
            .child(el)
            .into_any_element()
    }

    /// A right click on the pane bar where no button of its own takes it (the room between its
    /// buttons, the folder's "⋯"): the bar's menu, without the rows for one button.
    pub(super) fn bar_space(el: gpui::Div, cx: &Context<Self>) -> gpui::Div {
        use crate::mouse::MouseRegion::Toolbar;
        el.on_mouse_down(
            MouseButton::Right,
            cx.listener(|this, e: &MouseDownEvent, window, cx| {
                if !this.mouse_space(Toolbar, e, window, cx) {
                    cx.stop_propagation();
                    this.open_bar_menu(None, e.position, false, cx);
                }
            }),
        )
        .on_mouse_down(
            MouseButton::Middle,
            cx.listener(|this, e, window, cx| {
                this.mouse_space(Toolbar, e, window, cx);
            }),
        )
        .on_mouse_down(
            MouseButton::Left,
            cx.listener(|this, e, window, cx| {
                this.mouse_space(Toolbar, e, window, cx);
            }),
        )
    }

    pub(super) fn mouse_space(
        &mut self,
        region: crate::mouse::MouseRegion,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        use crate::mouse::{self, MouseAction as A, MouseRegion as R};
        let Some(gesture) = mouse::blank_gesture(event) else {
            return false;
        };
        let Some(action) = mouse::action(region, gesture, event.modifiers, cx) else {
            return false;
        };
        if (region == R::Toolbar && crate::workspace::mouse_input::over_control(window, cx))
            || self.shows_shelf()
            || cx.has_active_drag()
            || cx.has_global::<crate::touch_hold::TouchPress>()
        {
            return false;
        }
        cx.stop_propagation();
        match action {
            A::Up => self.go_up(&super::GoUp, window, cx),
            A::Refresh => self.refresh(&Refresh, window, cx),
            A::Back | A::Forward => {
                if SettingsStore::global(cx).read(cx).settings.nav_scope
                    == crate::settings::NavScope::AcrossTabs
                {
                    if action == A::Back {
                        window.dispatch_action(Box::new(GoBack), cx);
                    } else {
                        window.dispatch_action(Box::new(GoForward), cx);
                    }
                } else if action == A::Back {
                    self.go_back(&GoBack, window, cx);
                } else {
                    self.go_forward(&GoForward, window, cx);
                }
            }
            A::NewFolder if self.folder_buttons().1 => {
                self.new_folder(&super::NewFolder, window, cx)
            }
            A::Paste if self.folder_buttons().0 => self.paste_files(&super::PasteFiles, window, cx),
            A::NewTab => window.dispatch_action(Box::new(crate::workspace::OpenPalette), cx),
            A::NewWindow => {
                crate::instance::open_new_window(self.current_path().map(std::path::Path::to_owned))
            }
            A::Menu if region == R::List => self.on_list_right_down(event, window, cx),
            A::Menu => self.open_bar_menu(None, event.position, false, cx),
            _ => {}
        }
        true
    }

    /// The buttons of `region` drawn in this pane now, in their order, whether or not they fit
    /// (what folds into "⋯" keeps its place): where Shift+Alt and "Move left" or "Move right"
    /// move a button among them.
    pub(super) fn bar_shown(&self, region: Region) -> Vec<Item> {
        let bar = &self.display.bar;
        match region {
            Region::PaneActions => {
                let present = self.actions_present();
                bar.actions
                    .iter()
                    .copied()
                    .filter(|item| present.contains(item) && bar.shows(*item))
                    .collect()
            }
            Region::PaneTools => bar
                .tools
                .iter()
                .copied()
                .filter(|item| {
                    let present = match item {
                        Item::Sort => !self.search.mode,
                        Item::View => {
                            !self.pane.split && self.row_fold.row.is_none_or(|row| row.switcher())
                        }
                        Item::Sync => self.pane.pair_toggles && self.pane.syncable,
                        Item::Compare => self.pane.pair_toggles,
                        _ => true,
                    };
                    present && bar.shows(*item)
                })
                .collect(),
            // The navigation group's buttons put here, which move among themselves.
            Region::Nav => bar.nav.iter().copied().filter(|i| bar.shows(*i)).collect(),
            Region::Sidebar => Vec::new(),
        }
    }

    /// Asks the window for the pane bar's menu at `position`, for `item` (or the bar itself).
    pub(super) fn open_bar_menu(
        &mut self,
        item: Option<Item>,
        position: Point<Pixels>,
        by_key: bool,
        cx: &mut Context<Self>,
    ) {
        let shown = item
            .filter(|item| item.orderable())
            .map_or_else(Vec::new, |item| self.bar_shown(item.region()));
        cx.emit(ExplorerEvent::LayoutMenu {
            item,
            shown,
            position,
            by_key,
        });
    }

    /// Shift+Alt with Left, Right, Home or End on the pane bar's button `id`: it moves among the
    /// buttons of its segment drawn now, the keyboard stays on it, and screen readers are told
    /// where it went. `false` for a button that doesn't move (Up, the navigation group, "⋯").
    pub(super) fn move_bar_button(
        &mut self,
        id: &'static str,
        to: KeyMove,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(item) = Item::of_button(id).filter(|item| item.orderable()) else {
            return false;
        };
        let shown = self.bar_shown(item.region());
        let mut moved = None;
        SettingsStore::global(cx).update(cx, |s, cx| {
            s.update(
                |st| moved = crate::layout::move_among(st, item, &shown, to),
                cx,
            );
        });
        if let Some((place, count)) = moved {
            self.tell_bar(crate::layout::moved_text(item, place, count), cx);
        }
        true
    }

    /// Tells screen readers `text` from the pane bar (a button moved, hidden or shown, the bar
    /// reset).
    pub(crate) fn tell_bar(&mut self, text: String, cx: &mut Context<Self>) {
        self.toolbar.said = Some(text);
        cx.notify();
    }
}
