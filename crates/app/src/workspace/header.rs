//! Resolve each window-wide control once by role. The sidebar, tab strip and title row
//! use the same rules, including when a narrow window temporarily loses the full sidebar.

use crate::workspace::mouse_input::{Hit, bind, pass};
use gpui::{AnyElement, App, ClickEvent, Context, Pixels, Window, div, prelude::*};

use super::{OpenPalette, TooltipBelowExt as _, Workspace, sidebar, tabstrip::StripPart};
use crate::assets::Icon;
use crate::explorer::{Explorer, OpButton};
use crate::layout::marks::{self, Mark};
use crate::layout::{self, Item, Navigation};
use crate::settings::{NavPlace, Settings, SettingsStore, TabLayout};
use crate::theme;

use NavPlace::{AfterTabs, SidebarEnd, SidebarTop, StripEnd, TitleEnd};

pub(crate) struct Header {
    pub(super) top: Vec<Item>,
    pub(super) end: Vec<Item>,
    pub(super) after: Vec<Item>,
    pub(super) strip: Vec<Item>,
    pub(crate) title: Vec<Item>,
    pub(super) room: Pixels,
    pub(crate) editing: bool,
}

impl Header {
    pub(crate) fn get(window: &Window, cx: &App) -> Self {
        Self::new(marks::on_in(window), cx)
    }

    pub(super) fn new(editing: bool, cx: &App) -> Self {
        let store = SettingsStore::try_global(cx);
        let defaults;
        let s = match &store {
            Some(store) => &store.read(cx).settings,
            None => {
                defaults = Settings::default();
                &defaults
            }
        };
        Self::resolve(s, editing, !crate::op_center::OpCenter::jobs(cx).is_empty())
    }

    fn resolve(s: &Settings, editing: bool, jobs: bool) -> Self {
        let nav = Navigation::of(s);
        let group = |place| {
            let mut items = nav.active(place, s);
            if !editing {
                items.retain(|i| !layout::is_hidden(*i, s) && (*i != Item::FileOperations || jobs));
            }
            items
        };
        let mut top = group(SidebarTop);
        let mut end = group(SidebarEnd);
        let mut after = group(AfterTabs);
        let mut strip = group(StripEnd);
        let mut title = group(TitleEnd);
        // Controls assigned to a strip stay reachable when the tabs move to the sidebar.
        if s.tab_layout == TabLayout::Vertical {
            title.splice(0..0, after.drain(..).chain(strip.drain(..)));
        }
        let toggle = if editing || !layout::is_hidden(Item::SidebarToggle, s) {
            theme::s_2() + theme::h_ctl() + theme::s_8()
        } else {
            Pixels::ZERO
        };
        let room = theme::sidebar_full_width() - theme::s_12() - toggle;
        if theme::sidebar_gone() || theme::sidebar_collapsed() {
            // The rail owns its navigation and the window lead owns the mark.
            for &item in &top {
                if item.window_button() && item != Item::ArkeLogo {
                    title.push(item);
                }
            }
            top.retain(|i| !i.window_button() || *i == Item::ArkeLogo);
            title.append(&mut end);
        } else if !editing {
            // Never let a narrow sidebar overlap the tabs. Move excess window controls
            // to the caption after making the usual room for Back and the toggle.
            let fits = |top: &[Item], end: &[Item]| {
                let slot = theme::h_ctl() + theme::s_2();
                let logo = theme::s_4() + theme::icon() + theme::s_8() + theme::s_2();
                top.iter().chain(end).fold(Pixels::ZERO, |w, item| {
                    w + if *item == Item::ArkeLogo { logo } else { slot }
                }) <= room
            };
            for item in [Item::EditLayout, Item::Refresh, Item::Forward] {
                if fits(&top, &end) {
                    break;
                }
                top.retain(|i| *i != item);
            }
            while !fits(&top, &end) {
                if let Some(item) = end.pop() {
                    title.insert(0, item);
                } else if let Some(ix) = top.iter().rposition(|i| *i != Item::Back) {
                    title.insert(0, top.remove(ix));
                } else {
                    break;
                }
            }
        }
        Self { top, end, after, strip, title, room, editing }
    }

    pub(super) fn show_new(&self) -> bool {
        self.after.contains(&Item::NewTab)
    }
}

/// No wrapper (and thus no extra gap) for an empty group outside the editor.
pub(crate) fn empty_slot(place: NavPlace) -> AnyElement {
    marks::mark(div(), Mark::EmptyNav(place))
        .flex_none()
        .size(theme::h_ctl())
        .into_any_element()
}

/// The only shared button with two owners is the default per-side "+". The last
/// strip owns its editor handle. Other placements act on the active side.
impl Workspace {
    pub(super) fn strip_controls(
        &self,
        part: &StripPart,
        header: &Header,
        place: NavPlace,
        plus: bool,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Vec<AnyElement> {
        let items = if place == AfterTabs { &header.after } else { &header.strip };
        let mut buttons = Vec::new();
        for &item in items {
            if item == Item::NewTab && place == AfterTabs {
                if plus {
                    let button = Self::strip_new_tab(part, cx);
                    buttons.push(if part.ends_row() {
                        marked(item, button, cx)
                    } else if header.editing && SettingsStore::global(cx).read(cx).settings.hide_new_tab_button {
                        div().flex_none().opacity(0.35).child(button).into_any_element()
                    } else {
                        button
                    });
                }
            } else if part.ends_row() {
                buttons.extend(self.active_view().update(cx, |e, cx| {
                    e.render_header_item(item, OpButton::Title, window, cx)
                }));
            }
        }
        if items.is_empty() && part.ends_row() && header.editing {
            buttons.push(empty_slot(place));
        }
        buttons
    }
}

pub(crate) fn marked(item: Item, button: AnyElement, cx: &App) -> AnyElement {
    if !marks::on() {
        return button;
    }
    let hidden = SettingsStore::try_global(cx)
        .is_some_and(|s| layout::is_hidden(item, &s.read(cx).settings));
    marks::mark(div(), Mark::Item(item))
        .flex_none()
        .flex()
        .items_center()
        .when(hidden, |d| d.opacity(0.35))
        .child(button)
        .into_any_element()
}

impl Explorer {
    pub(crate) fn render_header_item(
        &self,
        item: Item,
        at: OpButton,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> Option<AnyElement> {
        let button = match item {
            Item::FileOperations => self.render_op_center(at, window, cx)?,
            Item::ArkeLogo => div()
                .flex()
                .items_center()
                .h(theme::h_ctl())
                .child(crate::brand::sidebar_mark())
                .into_any_element(),
            Item::TabsToSide | Item::NewTab => tab_button(item, cx),
            _ => return self.navigation_button(item, cx),
        };
        Some(marked(item, button, cx))
    }
}

/// The title bar and rail use the same tab controls and command hints.
pub(super) fn tab_button(item: Item, cx: &App) -> AnyElement {
    if item == Item::NewTab {
        let (name, command) = super::palette_overlay::new_tab_button_hint(cx);
        let tip = crate::commands::with_key(&name, command, cx);
        return crate::components::IconButton::new("strip-new-tab", Icon::Plus, name)
            .into_div()
            .when_some(crate::commands::key_now(command, cx), |d, key| {
                d.aria_keyshortcuts(key)
            })
            .tooltip_below(tip)
            .map(|d| {
                bind(
                    d,
                    Hit::Plus(None),
                    |_: &ClickEvent, window: &mut Window, cx: &mut App| {
                        window.dispatch_action(Box::new(OpenPalette), cx);
                    },
                    pass,
                    pass,
                )
            })
            .into_any_element();
    }
    let tip = t!("sidebar.tabs_to_side").into_owned();
    crate::components::IconButton::new("toggle-tab-layout", Icon::TabsSide, tip.clone())
        .into_div()
        .when_some(crate::commands::key_now("toggle_tab_layout", cx), |d, key| {
            d.aria_keyshortcuts(key)
        })
        .tooltip_below(crate::commands::with_key(tip, "toggle_tab_layout", cx))
        .on_click(|_: &ClickEvent, _: &mut Window, cx: &mut App| {
            sidebar::toggle_tab_layout(true, "the tab layout button", cx);
        })
        .into_any_element()
}
