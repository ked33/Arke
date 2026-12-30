// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! The dock always lists the controls, including hidden ones, when there are no jobs,
//! and when tabs are vertical. Choosing a position never changes visibility.

use gpui::{ClickEvent, Context, Div, SharedString, div, prelude::*};

use super::{Paint, Stop, change, chip, dock_group, placed_text};
use crate::a11y::A11yExt as _;
use crate::explorer::checks::{Check, check_box};
use crate::layout::{self, Item};
use crate::settings::{EditLayoutSwap, LogoPlace, Settings, SettingsStore};
use crate::theme;
use crate::workspace::Workspace;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Choice {
    NewTab,
    CloseTab,
    ToSide,
    Operations,
    Edit,
    Logo,
    Swap(EditLayoutSwap),
    Place(LogoPlace),
}

use Choice::*;

const SHOW: [Choice; 6] = [NewTab, CloseTab, ToSide, Operations, Edit, Logo];
const SWAP: [Choice; 3] = [
    Swap(EditLayoutSwap::None),
    Swap(EditLayoutSwap::FileOperations),
    Swap(EditLayoutSwap::TabsToSide),
];
const PLACE: [Choice; 3] = [
    Place(LogoPlace::BeforeNavigation),
    Place(LogoPlace::AfterNavigation),
    Place(LogoPlace::TitleBarRight),
];

pub(super) fn stops() -> impl Iterator<Item = Stop> {
    SHOW.into_iter().chain(SWAP).chain(PLACE).map(Stop::Button)
}

impl Choice {
    fn id(self) -> &'static str {
        match self {
            NewTab => "layout-show-new-tab",
            CloseTab => "layout-show-close-tab",
            ToSide => "layout-show-tabs-to-side",
            Operations => "layout-show-operations",
            Edit => "layout-show-edit",
            Logo => "layout-show-logo",
            Swap(EditLayoutSwap::None) => "layout-swap-none",
            Swap(EditLayoutSwap::FileOperations) => "layout-swap-operations",
            Swap(EditLayoutSwap::TabsToSide) => "layout-swap-tabs-to-side",
            Place(LogoPlace::BeforeNavigation) => "layout-logo-before",
            Place(LogoPlace::AfterNavigation) => "layout-logo-after",
            Place(LogoPlace::TitleBarRight) => "layout-logo-right",
        }
    }

    fn name(self) -> &'static str {
        match self {
            NewTab => "sidebar.new_tab",
            CloseTab => "sidebar.close_tab",
            ToSide | Swap(EditLayoutSwap::TabsToSide) => "sidebar.tabs_to_side",
            Operations | Swap(EditLayoutSwap::FileOperations) => "ops.center_title",
            Edit => "layout.edit",
            Logo => "layout.arke_logo",
            Swap(EditLayoutSwap::None) => "layout.no_swap",
            Place(LogoPlace::BeforeNavigation) => "layout.logo_before",
            Place(LogoPlace::AfterNavigation) => "layout.logo_after",
            Place(LogoPlace::TitleBarRight) => "layout.logo_right",
        }
    }

    fn selected(self, s: &Settings) -> bool {
        match self {
            NewTab => !s.hide_new_tab_button,
            CloseTab => !s.hide_tab_close_button,
            ToSide => !s.hide_tabs_to_side_button,
            Operations => !s.hide_file_operations_button,
            Edit => !layout::is_hidden(Item::EditLayout, s),
            Logo => !s.hide_arke_logo,
            Swap(swap) => s.edit_layout_swap == swap,
            Place(place) => s.arke_logo_place == place,
        }
    }

    fn apply(self, s: &mut Settings, delete: bool) -> Option<String> {
        let selected = self.selected(s);
        let name = t!(self.name());
        match self {
            Swap(_) | Place(_) if selected || delete => return None,
            Swap(swap) => {
                s.edit_layout_swap = swap;
                return Some(placed_text(&t!("layout.swap_edit"), name));
            }
            Place(place) => {
                s.arke_logo_place = place;
                return Some(placed_text(&t!("layout.arke_logo"), name));
            }
            _ if delete && !selected => return None,
            NewTab => s.hide_new_tab_button = selected,
            CloseTab => s.hide_tab_close_button = selected,
            ToSide => s.hide_tabs_to_side_button = selected,
            Operations => s.hide_file_operations_button = selected,
            Edit => layout::set_hidden(s, Item::EditLayout, selected),
            Logo => s.hide_arke_logo = selected,
        }
        Some(if selected {
            t!("layout.hidden_done", name = name).into_owned()
        } else {
            t!("layout.shown_done", name = name).into_owned()
        })
    }
}

impl Workspace {
    pub(super) fn choose_layout_button(
        &mut self,
        choice: Choice,
        delete: bool,
        cx: &mut Context<Self>,
    ) {
        self.point_layout_cursor(Stop::Button(choice), cx);
        let said = change(cx, |s| choice.apply(s, delete)).flatten();
        self.layout_said(said, cx);
    }
}

pub(super) fn groups(paint: &Paint, cx: &Context<Workspace>) -> Vec<Div> {
    let Some(store) = SettingsStore::try_global(cx) else {
        return Vec::new();
    };
    let settings = &store.read(cx).settings;
    let group = |title: &'static str, choices: &[Choice]| {
        let label: SharedString = t!(title).into();
        let body = div()
            .flex()
            .flex_wrap()
            .gap(theme::s_6())
            .children(choices.iter().copied().map(|choice| {
                let id = choice.id();
                let name: SharedString = t!(choice.name()).into();
                let on = choice.selected(settings);
                let el = match choice {
                    Swap(_) | Place(_) => chip(id.into(), name.clone(), on)
                        .aria_label(crate::a11y::item_label(&label, &[&*name])),
                    _ => div()
                        .id(id)
                        .debug_selector(move || id.to_owned())
                        .a11y(gpui::Role::CheckBox, name.clone())
                        .aria_toggled(crate::a11y::toggled(on))
                        .flex()
                        .items_center()
                        .gap(theme::s_6())
                        .px(theme::s_6())
                        .min_h(theme::h_ctl_sm())
                        .rounded(theme::r_4())
                        .cursor_pointer()
                        .hover(|s| s.bg(theme::wash_strong()))
                        .text_size(theme::fs_12())
                        .child(check_box(if on { Check::On } else { Check::Off }, true))
                        .child(name),
                };
                let el = el.on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                    this.choose_layout_button(choice, false, cx);
                }));
                paint.mark(el, Stop::Button(choice))
            }));
        // Limit the contents on wide screens. The group itself stays within its parent.
        dock_group(label, body.max_w(theme::scaled_px(440.)))
    };
    vec![
        group("layout.show_buttons", &SHOW),
        group("layout.swap_edit", &SWAP),
        group("layout.logo_place", &PLACE),
    ]
}
