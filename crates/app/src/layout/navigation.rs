// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Keep visibility independent of position. Each item owns exactly one slot, even
//! when a strip is temporarily absent or the operations queue is empty.

use super::{EditLayoutSwap, Item, LogoPlace, NavPlace, Region, Settings, TabLayout, TabStripPlace};
use NavPlace::{AfterTabs, PaneBar, SidebarEnd, SidebarTop, StripEnd, TitleEnd};

const ORIGINAL: [Item; 4] = [Item::Back, Item::Forward, Item::Refresh, Item::EditLayout];
const PLACES: [NavPlace; 6] = [SidebarTop, SidebarEnd, AfterTabs, StripEnd, TitleEnd, PaneBar];

#[derive(Default, PartialEq, Eq)]
pub(crate) struct Navigation {
    groups: [Vec<Item>; PLACES.len()],
}

impl Navigation {
    fn group(&mut self, place: NavPlace) -> &mut Vec<Item> {
        &mut self.groups[place as usize]
    }

    pub(crate) fn at(&self, place: NavPlace) -> &[Item] {
        &self.groups[place as usize]
    }

    pub(crate) fn active(&self, place: NavPlace, s: &Settings) -> Vec<Item> {
        self.at(place)
            .iter()
            .copied()
            .filter(|item| {
                s.tab_layout == TabLayout::Horizontal
                    || !matches!(item, Item::NewTab | Item::TabsToSide)
            })
            .collect()
    }

    fn locate(&self, item: Item) -> Option<(NavPlace, usize)> {
        PLACES.into_iter().find_map(|place| {
            self.at(place).iter().position(|i| *i == item).map(|ix| (place, ix))
        })
    }

    /// Read the two original navigation lists and the older logo and pen preferences.
    /// A pen in the pane used to trade its position at the end of the sidebar row.
    fn legacy(s: &Settings) -> Self {
        let mut nav = Self::default();
        for key in &s.nav_pane_bar {
            if let Some(item) = ORIGINAL.into_iter().find(|i| i.key() == key.as_str())
                && !nav.at(PaneBar).contains(&item)
            {
                nav.group(PaneBar).push(item);
            }
        }
        let rest: Vec<_> = ORIGINAL.into_iter().filter(|i| !nav.at(PaneBar).contains(i)).collect();
        *nav.group(SidebarTop) = super::resolve(&rest, &s.nav_sidebar_top);
        nav.group(AfterTabs).push(Item::NewTab);
        nav.group(StripEnd).push(Item::TabsToSide);
        let ops = if s.tab_layout == TabLayout::Horizontal
            && s.tab_strip_place == TabStripPlace::TitleBar
            && !super::is_hidden(Item::SidebarToggle, s)
            && s.edit_layout_swap != EditLayoutSwap::FileOperations
        {
            SidebarEnd
        } else {
            TitleEnd
        };
        nav.group(ops).push(Item::FileOperations);
        let replace = match s.edit_layout_swap {
            EditLayoutSwap::TabsToSide if s.tab_layout == TabLayout::Horizontal => Some(StripEnd),
            EditLayoutSwap::FileOperations => Some(TitleEnd),
            _ => None,
        };
        if let Some(place) = replace
            && let Some((at, ix)) = nav.locate(Item::EditLayout)
        {
            let other = std::mem::replace(&mut nav.group(place)[0], Item::EditLayout);
            if at == PaneBar {
                nav.group(at).remove(ix);
                nav.group(SidebarTop).push(other);
            } else {
                nav.group(at)[ix] = other;
            }
        }
        match s.arke_logo_place {
            LogoPlace::BeforeNavigation => nav.group(SidebarTop).insert(0, Item::ArkeLogo),
            LogoPlace::AfterNavigation => nav.group(SidebarTop).push(Item::ArkeLogo),
            LogoPlace::TitleBarRight => nav.group(TitleEnd).push(Item::ArkeLogo),
        }
        nav
    }

    pub(crate) fn of(s: &Settings) -> Self {
        if s.nav_header.is_empty() {
            return Self::legacy(s);
        }
        let mut nav = Self::default();
        for (place, key) in &s.nav_header {
            if let Some(&item) = Region::Nav.items().iter().find(|i| i.key() == key.as_str())
                && nav.locate(item).is_none()
            {
                nav.group(*place).push(item);
            }
        }
        // Ignore unknown and duplicate keys. Restore slots missing from a partial file.
        if nav.groups.iter().map(Vec::len).sum::<usize>() < Region::Nav.items().len() {
            let defaults = Self::legacy(s);
            for place in PLACES {
                for &item in defaults.at(place) {
                    if nav.locate(item).is_none() {
                        nav.group(place).push(item);
                    }
                }
            }
        }
        nav
    }

    fn save(&self, s: &mut Settings) {
        let original = |place| -> Vec<_> {
            self.at(place).iter().filter(|i| ORIGINAL.contains(i)).copied().collect()
        };
        let top = original(SidebarTop);
        let pane = original(PaneBar);
        let keys = |items: &[Item]| items.iter().map(|i| i.key().to_owned()).collect();
        s.nav_sidebar_top = if top == ORIGINAL { Vec::new() } else { keys(&top) };
        s.nav_pane_bar = keys(&pane);
        s.edit_layout_swap = EditLayoutSwap::None;
        s.arke_logo_place = LogoPlace::BeforeNavigation;
        s.nav_header.clear();
        if *self != Self::legacy(s) {
            for place in PLACES {
                s.nav_header.extend(self.at(place).iter().map(|i| (place, i.key().to_owned())));
            }
        }
    }
}

pub(crate) fn nav_order(place: NavPlace, s: &Settings) -> Vec<Item> {
    Navigation::of(s).at(place).to_vec()
}

pub(crate) fn nav_item_place(item: Item, s: &Settings) -> NavPlace {
    Navigation::of(s).locate(item).map_or(SidebarTop, |(place, _)| place)
}

pub(crate) fn nav_at(place: NavPlace, s: &Settings) -> Vec<Item> {
    Navigation::of(s).active(place, s).into_iter()
        .filter(|i| !super::is_hidden(*i, s))
        .collect()
}

/// Exchange the two slots without sliding any intervening buttons, including hidden ones.
pub(crate) fn swap_nav(s: &mut Settings, item: Item, other: Item) -> bool {
    let mut nav = Navigation::of(s);
    let (Some((a, i)), Some((b, j))) = (nav.locate(item), nav.locate(other)) else {
        return false;
    };
    if item == other {
        return false;
    }
    nav.group(a)[i] = other;
    nav.group(b)[j] = item;
    nav.save(s);
    true
}

pub(crate) fn move_nav(
    s: &mut Settings,
    item: Item,
    place: NavPlace,
    before: Option<Item>,
) -> bool {
    let mut nav = Navigation::of(s);
    let Some((was, ix)) = nav.locate(item) else {
        return false;
    };
    if before == Some(item) {
        return false;
    }
    nav.group(was).remove(ix);
    let list = nav.group(place);
    let at = before.and_then(|b| list.iter().position(|i| *i == b)).unwrap_or(list.len());
    if place == was && at == ix {
        return false;
    }
    list.insert(at, item);
    nav.save(s);
    true
}

#[cfg(test)]
pub(crate) fn put_nav_at(s: &mut Settings, place: NavPlace) {
    let nav = Navigation::of(s);
    for &item in nav.at(SidebarTop).iter().chain(nav.at(PaneBar)) {
        if ORIGINAL.contains(&item) {
            move_nav(s, item, place, None);
        }
    }
}
