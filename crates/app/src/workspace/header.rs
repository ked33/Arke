// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Resolve each window-wide control once by role. The sidebar, tab strip and title row
//! use the same rules, including when a narrow window temporarily loses the full sidebar.

use gpui::{AnyElement, App, ClickEvent, Pixels, Window, prelude::*};

use super::{TooltipBelowExt as _, sidebar};
use crate::assets::Icon;
use crate::layout::{self, Item, marks};
use crate::settings::{
    EditLayoutSwap, LogoPlace, NavPlace, Settings, SettingsStore, TabLayout, TabStripPlace,
};
use crate::theme;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum At {
    Navigation,
    Collapse,
    Strip,
    Title,
}

#[derive(Clone, Copy)]
pub(crate) struct Header {
    pub(crate) logo: Option<LogoPlace>,
    pub(crate) ops: Option<At>,
    pub(crate) edit: Option<At>,
    pub(super) to_side: Option<At>,
    pub(super) swapped: bool,
    pub(super) room: Pixels,
}

impl Header {
    pub(crate) fn get(cx: &App) -> Self {
        let store = SettingsStore::try_global(cx);
        let defaults;
        let s = match &store {
            Some(store) => &store.read(cx).settings,
            None => {
                defaults = Settings::default();
                &defaults
            }
        };
        let full = !theme::sidebar_gone() && !theme::sidebar_collapsed();
        Self::resolve(s, full, marks::on())
    }

    fn resolve(s: &Settings, full: bool, editing: bool) -> Self {
        let logo = (!s.hide_arke_logo).then_some(s.arke_logo_place);
        let mark = if matches!(
            logo,
            Some(LogoPlace::BeforeNavigation | LogoPlace::AfterNavigation)
        ) {
            theme::s_4() + theme::icon() + theme::s_8() + theme::s_2()
        } else {
            Pixels::ZERO
        };
        let collapse = !layout::is_hidden(Item::SidebarToggle, s);
        let toggle = if collapse || editing {
            theme::s_2() + theme::h_ctl() + theme::s_8()
        } else {
            Pixels::ZERO
        };
        let room = theme::sidebar_full_width() - theme::s_12() - mark - toggle;
        // Keep Back and the swapped control. While editing, keep every navigation handle.
        let reserve = if editing {
            layout::active_nav_order(NavPlace::SidebarTop, s).len()
        } else {
            1
        };
        let slot = theme::h_ctl() + theme::s_2();
        let fits = |extra: usize| full && room >= slot * (reserve + extra) as f32;
        // Keep the user's swap in the preview too. A very narrow editor can wrap the
        // extra handles that are hidden outside it.
        let can_swap = full && room >= slot * 2.;
        let swap = layout::edit_swap(s);
        let horizontal = s.tab_layout == TabLayout::Horizontal;
        let edit = (!layout::is_hidden(Item::EditLayout, s)).then_some(match swap {
            EditLayoutSwap::None => At::Navigation,
            EditLayoutSwap::FileOperations => At::Title,
            EditLayoutSwap::TabsToSide => At::Strip,
        });
        let to_side = (horizontal && !s.hide_tabs_to_side_button).then_some(
            if swap == EditLayoutSwap::TabsToSide && can_swap {
                At::Navigation
            } else {
                At::Strip
            },
        );
        let fits_ops = fits(1 + usize::from(to_side == Some(At::Navigation)));
        let in_title = horizontal && s.tab_strip_place == TabStripPlace::TitleBar;
        let ops = (!s.hide_file_operations_button).then_some(
            if swap == EditLayoutSwap::FileOperations && can_swap {
                At::Navigation
            } else if in_title && collapse && fits_ops {
                At::Collapse
            } else {
                At::Title
            },
        );
        Self {
            logo,
            ops,
            edit,
            to_side,
            swapped: swap != EditLayoutSwap::None,
            room,
        }
    }

    /// Only the last strip of a split window owns these controls.
    pub(super) fn strip_buttons(self, cx: &App) -> impl Iterator<Item = AnyElement> {
        let side = (self.to_side == Some(At::Strip)).then(|| tabs_to_side(cx));
        let pen = (self.edit == Some(At::Strip))
            .then(|| crate::explorer::edit_layout_button().into_any_element());
        side.into_iter().chain(pen)
    }
}

pub(super) fn tabs_to_side(cx: &App) -> AnyElement {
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
