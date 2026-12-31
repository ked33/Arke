//! One virtual list per visible popup. Older layers keep their geometry on a turn.

use std::cell::Cell;
use std::rc::Rc;
use std::sync::Arc;

use gpui::{
    AnyElement, AnyView, App, Bounds, Context, MouseButton, MouseDownEvent, MouseMoveEvent, Pixels,
    SharedString, Window, canvas, div, prelude::*, svg,
};

use super::{Contents, ContextMenu, Explorer, Level, input::Hit, popup};
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::explorer::menu::submenu_chevron;
use crate::explorer::view::shells;
use crate::theme::{self, UiFont as _};

fn height() -> Pixels {
    theme::h_ctl_sm() + theme::s_4()
}

fn width() -> Pixels {
    theme::scaled_px(304.)
}

/// Each menu level is a native window. Keep GPUI's hover delay and dismissal,
/// but draw the name in a mouse-transparent popup above the open levels.
fn name_tooltip(
    label: SharedString,
    row: Rc<Cell<Option<Bounds<Pixels>>>>,
) -> impl Fn(&mut Window, &mut App) -> AnyView + 'static {
    move |window, cx| {
        let lifetime = cx.new(|_| gpui::Empty);
        let Some(bounds) = row.get().filter(|b| b.contains(&window.mouse_position())) else {
            return lifetime.into();
        };
        let owner = window.window_handle();
        let anchor = popup::Anchor::Below {
            control: popup::rect_to_screen(window, bounds),
            align_right: false,
        };
        let weak = lifetime.downgrade();
        let label = label.clone();
        cx.defer(move |cx| {
            let Some(lifetime) = weak.upgrade() else {
                return;
            };
            let content: popup::Content = Rc::new(move |_, window, _| {
                popup::pass_mouse_through(window);
                Some(
                    div()
                        .id("folder-tooltip")
                        .role(gpui::Role::Tooltip)
                        .aria_label(label.clone())
                        .max_w(theme::tooltip_max_w())
                        .child(crate::workspace::tooltip_text(&label))
                        .into_any_element(),
                )
            });
            let state = popup::open(
                owner,
                anchor,
                &popup::Group::default(),
                content,
                Rc::new(|_| {}),
                false,
                cx,
            );
            if let Some(handle) = state.and_then(|s| s.window()) {
                cx.observe_release(&lifetime, move |_, cx| {
                    let _ = handle.update(cx, |_, window, _| window.remove_window());
                })
                .detach();
            }
        });
        lifetime.into()
    }
}

impl ContextMenu {
    pub(in crate::explorer::menu) fn folder_a11y(&self) -> Option<(SharedString, AnyElement)> {
        let level = self.browse.levels.last()?;
        let (label, folder) = match &level.state {
            Contents::Reading { .. } => (t!("menu.loading").into_owned(), false),
            Contents::Failed(error) => (format!("{}  {}", error, t!("toast.retry")), false),
            Contents::Ready(entries) => entries.get(level.selected.unwrap_or(0))
                .map_or_else(|| (t!("list.empty").into_owned(), false), |e| (e.shown_name().to_owned(), e.is_dir_like())),
        };
        let row = div().id("folder-active-row")
            .a11y_menu_item(label, true, false, true)
            .when(folder, |d| d.aria_expanded(false))
            .into_any_element();
        Some((level.path.to_string_lossy().into_owned().into(), row))
    }

    /// Once two turns have been made, earlier windows behind the chain can be dropped.
    /// Keep their states as anchors. The user can return through every logical level.
    fn retire_windows(&mut self) {
        if !cfg!(windows) { return }
        let levels = &mut self.browse.levels;
        let turns = levels.windows(2).enumerate().rev().filter_map(|(i, pair)| {
            let (a, b) = (pair[0].popup.as_ref()?, pair[1].popup.as_ref()?);
            (a.on_screen() && b.on_screen() && a.opens_left() != b.opens_left()).then_some(i)
        }).nth(1);
        if let Some(before) = turns {
            for level in &mut levels[..=before] {
                level.retired = true;
            }
        }
    }
}

impl Explorer {
    pub(in crate::explorer::menu) fn sync_folder_popups(&mut self, cx: &mut Context<Self>) {
        let Some(menu) = self.context_menu.open.as_mut().filter(|m| m.browse.active()) else { return };
        if menu.browse.opening || menu.popup_failed || menu.popups.len() <= menu.open.len() { return }
        // A Shell refresh can move a containing submenu, replacing its popup. Its
        // children need fresh anchors, but keep their reads, snapshots and scroll handles.
        let mounted_on = Rc::downgrade(&menu.popups[menu.open.len()].state);
        if !menu.browse.mounted_on.ptr_eq(&mounted_on) {
            menu.browse.mounted_on = mounted_on.clone();
            for level in &mut menu.browse.levels {
                if !level.retired {
                    level.popup = None;
                }
            }
        }
        menu.retire_windows();
        let Some(depth) = menu.browse.levels.iter().position(|l| !l.retired && l.popup.is_none())
            else { return };
        let Some(owner) = menu.owner else { return };
        let (parent, row) = if depth == 0 {
            (&menu.popups[menu.open.len()].state, &menu.browse.trigger)
        } else {
            let previous = &menu.browse.levels[depth - 1];
            let Some(state) = &previous.popup else { return };
            (state, &previous.anchor)
        };
        let row = Rc::clone(row);
        let anchor = popup::Anchor::Beside {
            parent: Rc::downgrade(parent),
            row: Rc::new(move || row.get()),
            pad: theme::s_4(),
        };
        let (serial, id, group) = (menu.serial, menu.browse.levels[depth].id, menu.group.clone());
        menu.browse.opening = true;
        let view = cx.weak_entity();
        App::defer(cx, move |cx| {
            let draw = view.clone();
            let content: popup::Content = Rc::new(move |max_h, _, cx| {
                draw.update(cx, |view, cx| {
                    view.folder_panel(serial, id, &mounted_on, max_h, cx)
                }).ok().flatten()
            });
            let close = view.clone();
            let dismiss: popup::Dismiss = Rc::new(move |cx| {
                let _ = owner.update(cx, |_, window, cx| {
                    close.update(cx, |view, cx| {
                        if view.context_menu.open.as_ref().is_some_and(|m| m.serial == serial) {
                            view.close_menu(window, cx);
                        }
                    })
                });
            });
            let state = popup::open(owner, anchor, &group, content, dismiss, true, cx);
            let _ = view.update(cx, |view, cx| {
                let Some(active) = view.context_menu.open.as_mut() else { return };
                let Some(menu) = active.with_serial_mut(serial) else { return };
                menu.browse.opening = false;
                if let Some(level) = menu.browse.levels.get_mut(depth).filter(|l| l.id == id) {
                    if state.is_none() {
                        menu.stop_browsing();
                        menu.popup_failed = true;
                    } else {
                        level.popup = state;
                    }
                }
                cx.notify();
            });
        });
    }

    fn folder_panel(
        &self,
        serial: u64,
        id: u64,
        mounted_on: &std::rc::Weak<popup::PopupState>,
        max_h: Pixels,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let active = self.context_menu.open.as_ref()?;
        let frozen = active.serial != serial;
        let menu = if frozen { active.parent_menu.as_deref()? } else { active };
        if menu.serial != serial || !menu.browse.mounted_on.ptr_eq(mounted_on) { return None }
        let depth = menu.browse.levels.iter().position(|l| l.id == id && !l.retired)?;
        let level = &menu.browse.levels[depth];
        let title = arke_core::path::shown_name(&level.path);
        let count = level.entries().map_or(0, |e| e.len());
        let h = height();
        let total = (h * count.clamp(1, 36) as f32 + theme::s_8()).min(max_h);
        let mut panel = div().id("folder-panel")
            .debug_selector(move || format!("folder-panel-{depth}"))
            .role(gpui::Role::Menu)
            .aria_label(title)
            .relative().occlude()
            .on_mouse_move(cx.listener(move |view, _, _, _| {
                // Even the empty area cancels a pending switch in the original menu.
                if let Some(menu) = view.context_menu.open.as_mut().filter(|m| m.serial == serial)
                    && menu.browse.crossing.take().is_some()
                {
                    menu.hover_task = None;
                }
            }))
            .w(width())
            .h(total)
            .flex().flex_col().py(theme::s_4())
            .rounded(theme::r_12()).bg(theme::overlay()).shadow(theme::elev_menu())
            .ui_font()
            .text_size(theme::fs_14())
            .text_color(theme::text());
        let message = || div().h(h).mx(theme::s_4()).px(theme::s_8()).flex().items_center()
            .gap(theme::s_8()).text_color(theme::text_subtle()).rounded(theme::r_8());
        panel = match &level.state {
            Contents::Reading { .. } => panel.child(message().child(t!("menu.loading").into_owned())),
            Contents::Failed(error) => panel.child(message().id("folder-retry")
                .debug_selector(|| "folder-retry".to_owned())
                .a11y_button(t!("toast.retry")).cursor_pointer().hover(|s| s.bg(theme::wash()))
                .tooltip(crate::workspace::tooltip(error.clone()))
                .on_click(cx.listener(move |view, _, _, cx| view.retry_folder(serial, id, cx)))
                .child(div().flex_1().min_w_0().truncate().child(error.clone()))
                .child(div().text_color(theme::text()).child(t!("toast.retry").into_owned()))),
            Contents::Ready(entries) if entries.is_empty() => panel.child(message().child(t!("list.empty").into_owned())),
            Contents::Ready(_) => {
                let view = cx.weak_entity();
                let list = shells::item_list("folder-list", count, &level.scroll, move |range, _, cx| {
                    view.update(cx, |view, cx| {
                        let Some(active) = view.context_menu.open.as_ref() else { return Vec::new() };
                        let Some(menu) = Some(active).filter(|m| m.serial == serial)
                            .or_else(|| active.parent_menu.as_deref().filter(|m| m.serial == serial)) else { return Vec::new() };
                        let Some(level) = menu.browse.levels.get(depth).filter(|l| l.id == id) else { return Vec::new() };
                        let next = menu.browse.levels.get(depth + 1);
                        let left = next.and_then(|l| l.popup.as_ref()).or(level.popup.as_ref()).is_some_and(|p| p.opens_left());
                        range
                            .filter_map(|ix| {
                                Self::folder_row(menu, level, ix, left, frozen, cx)
                            })
                            .collect()
                    }).unwrap_or_default()
                });
                let scroll = level.scroll.0.borrow().base_handle.clone();
                let last_offset = Rc::clone(&level.last_offset);
                let view = cx.weak_entity();
                let selected = level.selected;
                let child = menu.browse.levels.get(depth + 1).map(|l| l.id);
                panel.child(shells::scrolled(list, &level.scroll, &level.drag))
                    .child(canvas(move |_, _, cx| {
                        let offset = scroll.offset().y;
                        if frozen || last_offset.replace(offset) == offset { return }
                        let top = offset + h * selected.unwrap_or(0) as f32;
                        let outside = top + h <= gpui::px(0.) || top >= scroll.bounds().size.height;
                        cx.defer(move |cx| {
                            let _ = view.update(cx, |view, cx| {
                                let Some(menu) = view.context_menu.open.as_mut().filter(|m| m.serial == serial) else { return };
                                if !menu.browse.levels.get(depth).is_some_and(|l| l.id == id) { return }
                                menu.hover_task = None;
                                menu.browse.reset_pointer();
                                if outside && child.is_some() && child == menu.browse.levels.get(depth + 1).map(|l| l.id) {
                                    menu.browse.truncate(depth + 1);
                                    menu.group.refresh(cx);
                                    cx.notify();
                                }
                            });
                        });
                    }, |_, (), _, _| {}).absolute().size_full())
            }
        };
        if frozen {
            panel = panel.child(Self::resume_layer(active.owner, serial, cx));
        }
        Some(panel.into_any_element())
    }

    fn folder_row(
        menu: &ContextMenu,
        level: &Level,
        index: usize,
        left: bool,
        frozen: bool,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let (path, entry) = level.item(index)?;
        let folder = entry.is_dir_like();
        let icon = if folder { Icon::Folder } else { Icon::PageLine };
        let label = SharedString::from(entry.shown_name().to_owned());
        let selected = level.selected == Some(index);
        let (serial, id) = (menu.serial, level.id);
        let expanded = menu.browse.levels.windows(2)
            .any(|pair| pair[0].id == id && pair[1].from == Some(index));
        let hit = Hit { serial, level: id, index, entries: Arc::clone(level.entries()?), path };
        let (hover, click, middle) = (hit.clone(), hit.clone(), hit.clone());
        let anchor = Rc::clone(&level.anchor);
        let row = Rc::new(Cell::new(None));
        let measured = Rc::clone(&row);
        let group = menu.group.clone();
        let owner = menu.owner?;
        let weak = cx.weak_entity();
        Some(div().id(("folder-item", index))
            .debug_selector(move || format!("folder-item-{id}-{index}"))
            .a11y_menu_item(label.clone(), true, false, selected)
            .when(folder, |d| d.aria_expanded(expanded))
            // Uniform-list items lay out as roots. Constrain the row before measuring its name.
            .relative().w(width() - theme::s_4() * 2.).h(height()).mx(theme::s_4())
            .pl(theme::s_8()).pr(theme::s_16())
            .flex().items_center().gap(theme::s_8()).rounded(theme::r_8())
            .cursor_pointer()
            .when(selected, |d| d.bg(theme::wash_strong()))
            .child(canvas(move |bounds, _, cx| {
                measured.set(Some(bounds));
                if selected && anchor.replace(Some(bounds)) != Some(bounds) { group.refresh(cx) }
            }, |_, (), _, _| {}).absolute().top_0().left_0().size_full())
            .on_mouse_move(cx.listener(move |view, e: &MouseMoveEvent, window, cx| {
                view.hover_folder_item(&hover, popup::to_screen(window, e.position), cx);
            }))
            .on_hover(cx.listener(move |view, on: &bool, window, _| {
                if !on {
                    view.leave_browse_row(serial, id, index);
                    // Crossing into another window can leave without a final mouse move.
                    window.refresh();
                }
            }))
            .on_click(popup::listener_in(Some(owner), cx, move |view, _, window, cx| {
                view.folder_press(&click, None, window, cx);
            }))
            .on_mouse_down(MouseButton::Middle, popup::listener_in(Some(owner), cx, move |view, e: &MouseDownEvent, window, cx| {
                view.folder_press(&middle, Some(e.modifiers.control), window, cx);
            }))
            .on_mouse_down(MouseButton::Right, move |e, window, cx| {
                let at = popup::to_screen(window, e.position);
                let _ = owner.update(cx, |_, window, cx| {
                    weak.update(cx, |view, cx| view.folder_context(&hit, at, e.modifiers.shift, window, cx))
                });
            })
            .when(!frozen, |d| d.tooltip(name_tooltip(label.clone(), row)))
            .child(svg().path(icon.path()).size(theme::icon()).flex_none().text_color(theme::text_muted()))
            .child(div().debug_selector(move || format!("folder-name-{id}-{index}"))
                .flex_1().min_w_0().overflow_hidden().whitespace_nowrap()
                .text_overflow(gpui::TextOverflow::Truncate("...".into())).child(label))
            .when(folder, |d| d.child(submenu_chevron(left)))
            .into_any_element())
    }
}
