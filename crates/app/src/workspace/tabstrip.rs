// Copyright (C) 2026 Koimsurai
// SPDX-License-Identifier: AGPL-3.0-only
// Additional terms under section 7 of the license: see NOTICE.

//! Tabs on top use their measured widths on either strip. GPUI places equal-height slots
//! in rows or scrolls them horizontally. The scroll handle supplies the last layout for
//! the shared height, overflow controls, hover and hit testing.

use std::ops::Range;
use std::rc::Rc;

use gpui::{
    AnyElement, App, ClickEvent, Context, Pixels, Point, ScrollHandle, Window, canvas, div, point,
    prelude::*, px, svg,
};

use super::Workspace;
use crate::a11y::A11yExt as _;
use crate::assets::Icon;
use crate::settings::{SettingsStore, TAB_MIN_WIDTH};
use crate::theme;

/// Minimum width of a top tab, before clipping to a very narrow viewport.
pub(super) fn tab_min_width() -> Pixels {
    theme::scaled_px(f32::from(TAB_MIN_WIDTH))
}

/// In a full row only a small gap before Minimize is needed. The bands above
/// and below the tabs and all spare width still drag the window.
pub(super) fn drag_min() -> Pixels {
    theme::s_8()
}

/// The title row's room besides its controls, with the tabs in it: the drag spaces at its start
/// and between its groups.
pub(super) fn title_chrome() -> Pixels {
    theme::s_8() + theme::s_4()
}

/// What rounding may leave of an offset at either end.
const EDGE: Pixels = px(0.5);

/// Where the title row with the tabs in it was laid out last (`workspace/title_bar.rs`): the
/// row, the navigation group and what follows the drag area (the operations and window
/// buttons). None of them depends on the tabs, so the row settles at once.
#[derive(Clone, Default)]
pub(super) struct TitleCells {
    /// The whole row.
    pub(super) row: Rc<std::cell::Cell<Pixels>>,
    /// Mark, Settings and Workspaces when the sidebar is hidden.
    pub(super) lead: Rc<std::cell::Cell<Pixels>>,
    /// The operations button, the window buttons and the space after them.
    pub(super) tail: Rc<std::cell::Cell<Pixels>>,
}

/// Which of the title row's buttons stay on it, with the tabs in the title bar: the rest goes
/// into the "All tabs" list.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct TitleFold {
    /// "+", right after the tabs.
    pub(super) new_tab: bool,
}

impl TitleFold {
    /// It keeps its place: the "All tabs" list has the tabs alone (the strip on a row of its own,
    /// the stack in the sidebar).
    pub(super) const KEPT: Self = Self { new_tab: true };
}

/// When the controls, drag area and one minimum-width tab no longer fit, replace "+"
/// with the list. Its menu still offers a new tab. Keep "+" until the first measurement.
pub(super) fn title_fold(
    row: Pixels,
    fixed: Pixels,
    new_tab: Pixels,
    minimum: Pixels,
    drag: Pixels,
) -> TitleFold {
    TitleFold {
        new_tab: row <= Pixels::ZERO || fixed + minimum + drag + new_tab <= row,
    }
}

/// Records the width of the element it's drawn in (which must be `relative`); draws once more
/// when it changes.
pub(super) fn measure_width(cell: &Rc<std::cell::Cell<Pixels>>) -> AnyElement {
    let cell = Rc::clone(cell);
    canvas(
        move |b, window, _| {
            if cell.replace(b.size.width) != b.size.width {
                crate::redraw::after_this_frame(window);
            }
        },
        |_, (), _, _| {},
    )
    .absolute()
    .top_0()
    .left_0()
    .size_full()
    .into_any_element()
}

/// The room the close button takes at the end of a tab when it shows: the button and the gap
/// before it.
pub(super) fn close_room() -> Pixels {
    theme::s_20() + theme::s_4()
}

/// One of the strips drawn: with two sides (`sides.rs`) each has its own over it, else the one
/// there is has every tab.
#[derive(Clone, Debug)]
pub(super) struct StripPart {
    /// 0 the left one, or the only one; 1 the right one.
    pub(super) side: usize,
    /// Its tabs.
    pub(super) tabs: Range<usize>,
    /// The other side has a strip too.
    pub(super) two: bool,
    /// Where on it the right side's tabs start, when a narrow window has both sides' here: a
    /// line sets them apart.
    pub(super) line_at: Option<usize>,
}

impl StripPart {
    /// Of the right side.
    pub(super) const fn is_right(&self) -> bool {
        self.side == 1
    }

    /// The last thing on its row: the window's own buttons are at its end.
    pub(super) const fn ends_row(&self) -> bool {
        !self.two || self.side == 1
    }

    /// `name` for the only strip and the left one, with "-right" for the right one's parts.
    pub(super) fn selector(&self, name: &str) -> String {
        if self.is_right() {
            format!("{name}-right")
        } else {
            name.to_owned()
        }
    }
}

/// A strip's own state, apart from the sidebar's: tabs on top don't draw the sidebar's tab list.
/// Places on it are counted from its first tab.
#[derive(Default)]
pub(super) struct Strip {
    /// The strip scrolls sideways on a single row and vertically when wrapped.
    pub(super) scroll: ScrollHandle,
    /// Identity and position of the last tab revealed on this strip.
    pub(super) revealed: std::cell::Cell<Option<(u64, usize)>>,
    /// The tab on top the pointer rests on (its place), as the strip was last laid out: its
    /// close button shows and takes its room from the title.
    pub(super) hovered: Rc<std::cell::Cell<Option<usize>>>,
    /// Only the slot under the pointer stays the same width across mouse closes (#488).
    pub(super) hold: Option<(usize, Pixels)>,
}

/// Whether the tabs overflow the strip and which ways it can scroll, as last laid out.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(super) struct StripEdges {
    /// The tabs are wider than the strip: the scroll buttons show.
    pub(super) overflow: bool,
    /// Tabs are cut off at the start (the back button works).
    pub(super) back: bool,
    /// Tabs are cut off at the end (the forward button works).
    pub(super) forward: bool,
}

impl StripEdges {
    /// From the strip's scroll handle.
    pub(super) fn of(scroll: &ScrollHandle) -> Self {
        let max = scroll.max_offset().x;
        let x = scroll.offset().x;
        let overflow = max > EDGE;
        Self {
            overflow,
            back: overflow && x < -EDGE,
            forward: overflow && x > -max + EDGE,
        }
    }
}

/// Where a press on a scroll button moves the strip's offset: the next tab cut off at that end
/// comes fully into view, about one tab's width. `view` is the strip's visible left and right
/// edge, `items` each tab's left and right edge unscrolled, `x` the offset now (0 or less) and
/// `max` the largest scroll.
fn step_to(
    view: (Pixels, Pixels),
    items: &[(Pixels, Pixels)],
    x: Pixels,
    max: Pixels,
    forward: bool,
) -> Pixels {
    let target = if forward {
        items
            .iter()
            .find(|(_, right)| *right + x > view.1 + EDGE)
            .map_or(-max, |(_, right)| view.1 - *right)
    } else {
        items
            .iter()
            .rev()
            .find(|(left, _)| *left + x < view.0 - EDGE)
            .map_or(px(0.), |(left, _)| view.0 - *left)
    };
    target.clamp(-max, px(0.))
}

/// The tab under `mouse` in the strip, if any: only where the strip shows it, not where it is
/// scrolled out of view.
fn tab_at(scroll: &ScrollHandle, mouse: Point<Pixels>) -> Option<usize> {
    if !scroll.bounds().contains(&mouse) {
        return None;
    }
    let at = mouse - scroll.offset();
    (0..scroll.children_count()).find(|&ix| {
        scroll
            .bounds_for_item(ix)
            .is_some_and(|bounds| bounds.contains(&at))
    })
}

/// The tab the pointer rests on, as hover styles count it: not while something is dragged or
/// after a key press.
fn hovered_tab(scroll: &ScrollHandle, window: &Window, cx: &App) -> Option<usize> {
    if cx.has_active_drag()
        || window.last_input_was_keyboard()
        || SettingsStore::try_global(cx).is_none_or(|s| s.read(cx).settings.hide_tab_close_button)
    {
        return None;
    }
    tab_at(scroll, window.mouse_position())
}

/// The extra height of all lines after the first. The direct children of the scroll area
/// are equal-height slots, including those of pinned tabs. GPUI has already wrapped them
/// within the space left by the controls, including the gaps and device pixel rounding.
fn wrapped_extra(scroll: &ScrollHandle) -> Pixels {
    let last = scroll.children_count().saturating_sub(1);
    match (scroll.bounds_for_item(0), scroll.bounds_for_item(last)) {
        (Some(first), Some(last)) => (last.top() - first.top()).max(Pixels::ZERO),
        _ => Pixels::ZERO,
    }
}

/// Leave space for the folder even when there are hundreds of tabs. Scroll in whole
/// rows' worth of space, with up to four rows taking at most a third of the window.
fn extra_limit(window: &Window) -> Pixels {
    // Taffy snaps each row and gap separately. Rounding their sum can clip the last row.
    let pitch = window.pixel_snap(theme::h_row()) + window.pixel_snap(theme::s_4());
    let room = window.viewport_size().height / 3. - window.pixel_snap(theme::h_bar());
    let extra = (room / pitch).floor().clamp(0., 3.);
    pitch * extra
}

/// Use the final height limit, even during the frame before the strip has grown.
pub(super) fn wrapped_overflow(scroll: &ScrollHandle, window: &Window) -> bool {
    wrapped_extra(scroll) > extra_limit(window) + EDGE
}

impl Workspace {
    pub(super) fn wrap_tabs(cx: &App) -> bool {
        Self::horizontal_tabs(cx)
            && SettingsStore::try_global(cx).is_some_and(|s| s.read(cx).settings.wrap_tabs)
    }

    /// Both strips end at the same height. The shorter one leaves its spare room below
    /// its tabs. The settings page and the drop overlays reserve this same height.
    pub(super) fn strip_height(&self, window: &Window, cx: &App) -> Pixels {
        let bar = window.pixel_snap(theme::h_bar());
        if !Self::wrap_tabs(cx) {
            return bar;
        }
        let mut extra = wrapped_extra(&self.strips[0].scroll);
        if self.two_strips() {
            extra = extra.max(wrapped_extra(&self.strips[1].scroll));
        }
        bar + extra.min(extra_limit(window))
    }

    /// The strips there are: one, or with two sides one over each.
    pub(super) fn strip_parts(&self) -> (StripPart, Option<StripPart>) {
        let left = self.side_range(false);
        if self.two_strips() {
            let part = |side, tabs| StripPart {
                side,
                tabs,
                two: true,
                line_at: None,
            };
            return (part(0, left), Some(part(1, self.side_range(true))));
        }
        let only = StripPart {
            side: 0,
            tabs: 0..self.tabs.len(),
            two: false,
            line_at: self.sides.as_ref().map(|_| left.end),
        };
        (only, None)
    }

    /// The strip tab `ix` is on, and its place there.
    fn strip_of(&self, ix: usize) -> (&Strip, usize) {
        if self.two_strips() && self.is_right(ix) {
            (&self.strips[1], ix - self.side_range(true).start)
        } else {
            (&self.strips[0], ix)
        }
    }

    /// Whether tab `ix` is the one its strip shows: the active one, or with a strip over each
    /// side the one the other side shows.
    pub(super) fn shown_on_strip(&self, ix: usize) -> bool {
        ix == self.active || (self.two_strips() && self.beside_tab() == Some(ix))
    }

    /// A press on the scroll button at one end of the strip `side`.
    fn scroll_strip(&mut self, side: usize, forward: bool, cx: &mut Context<Self>) {
        let scroll = &self.strips[side].scroll;
        let view = scroll.bounds();
        let items: Vec<(Pixels, Pixels)> = (0..scroll.children_count())
            .filter_map(|ix| scroll.bounds_for_item(ix))
            .map(|b| (b.left(), b.right()))
            .collect();
        let offset = scroll.offset();
        let x = step_to(
            (view.left(), view.right()),
            &items,
            offset.x,
            scroll.max_offset().x,
            forward,
        );
        if x != offset.x {
            scroll.set_offset(point(x, offset.y));
            cx.notify();
        }
    }

    /// The scroll button at the start (`forward` false) or the end of the strip, drawn while the
    /// tabs overflow; dimmed once the strip is scrolled all the way that way (#541).
    pub(super) fn strip_scroll_button(
        part: &StripPart,
        forward: bool,
        enabled: bool,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let side = part.side;
        let (id, label) = if forward {
            ("strip-scroll-right", t!("sidebar.scroll_tabs_right"))
        } else {
            ("strip-scroll-left", t!("sidebar.scroll_tabs_left"))
        };
        div()
            .id(id)
            .debug_selector(|| part.selector(id))
            .a11y_button(label)
            .a11y_disabled(!enabled)
            .w(theme::s_24())
            .h(theme::h_ctl())
            .flex()
            .flex_none()
            .items_center()
            .justify_center()
            .rounded(theme::r_8())
            .when(enabled, |d| {
                d.cursor_pointer()
                    .hover(|s| s.bg(theme::wash_strong()))
                    .on_click(cx.listener(move |this, _: &ClickEvent, _, cx| {
                        this.scroll_strip(side, forward, cx);
                    }))
            })
            .child(
                svg()
                    .path(Icon::ChevronRight.path())
                    .size(theme::icon_sm())
                    .when(!forward, |s| {
                        s.with_transformation(gpui::Transformation::rotate(gpui::radians(
                            std::f32::consts::PI,
                        )))
                    })
                    .text_color(if enabled {
                        theme::text_muted()
                    } else {
                        theme::text_disabled()
                    }),
            )
            .into_any_element()
    }

    /// Draws the strip once more when this frame's layout changed what it was drawn from: the
    /// tabs started or stopped overflowing, reached an end (the active tab was scrolled into
    /// view), or another tab is under the pointer. `drawn` is what this frame's buttons were
    /// drawn from. It settles at once: neither depends on what it changes (a hovered tab's title
    /// gives way inside the tab, which keeps its width).
    pub(super) fn strip_watch(
        &self,
        side: usize,
        drawn: StripEdges,
        place: usize,
        wrap: bool,
    ) -> AnyElement {
        let strip = &self.strips[side];
        let scroll = strip.scroll.clone();
        let hovered = Rc::clone(&strip.hovered);
        let drawn_hover = hovered.get();
        let size = scroll.bounds().size;
        let shown = scroll.bounds_for_item(place);
        let extra = wrapped_extra(&scroll);
        let vertical = scroll.max_offset().y > EDGE;
        canvas(
            move |_, window, cx| {
                let hover = hovered_tab(&scroll, window, cx);
                // Compare unscrolled bounds, so a wheel movement never undoes itself.
                let moved = size != scroll.bounds().size || shown != scroll.bounds_for_item(place);
                if moved && !cx.has_active_drag() {
                    scroll.scroll_to_item(place);
                }
                let rows_changed = wrap
                    && (extra != wrapped_extra(&scroll)
                        || vertical != (scroll.max_offset().y > EDGE));
                if moved || rows_changed || StripEdges::of(&scroll) != drawn || hover != drawn_hover
                {
                    hovered.set(hover);
                    crate::redraw::after_this_frame(window);
                }
            },
            |_, (), _, _| {},
        )
        .absolute()
        .top_0()
        .left_0()
        .size_full()
        .into_any_element()
    }

    /// Measure the same labels and fixed parts drawn by Sidebar::render_tab. The width
    /// stays stable across hover and selection, even when the close button is enabled.
    pub(super) fn tab_width(
        &self,
        part: &StripPart,
        ix: usize,
        window: &Window,
        cx: &mut App,
    ) -> Pixels {
        let store = SettingsStore::global(cx);
        let settings = &store.read(cx).settings;
        let snap = |width| window.pixel_snap(width);
        let minimum = snap(tab_min_width());
        let limit = match settings.tab_max_width {
            0 => Pixels::MAX,
            max => snap(theme::scaled_px(f32::from(max))),
        };
        let sidebar = self.sidebar.read(cx);
        let Some(row) = sidebar.props.tabs.rows.get(ix) else {
            return minimum;
        };
        if !row.pinned
            && let Some((slot, width)) = self.strips[part.side].hold
            && slot == ix - part.tabs.start
        {
            // The first right-hand slot on a combined strip includes the divider.
            // The renderer adds this padding outside the tab's own width.
            let divider = if part.line_at == Some(ix) {
                snap(theme::s_8())
            } else {
                Pixels::ZERO
            };
            return (width - divider).clamp(minimum, limit);
        }

        // A split tab gives both panes equal space. Each needs room for the wider
        // label, its own icon, padding and gap. The separator in full_title isn't drawn.
        let mut label = row
            .titles
            .iter()
            .map(|title| tab_label_width(title.clone(), window))
            .max()
            .unwrap_or_default();
        if let Some(input) = sidebar.tab_rename_input(row.id) {
            let value = input.read(cx).text().to_owned();
            label = label
                .max(tab_label_width(value.into(), window) + theme::s_16())
                .max(theme::scaled_px(96.));
        }
        // Taffy snaps the individual lengths to device pixels before laying out a row.
        let label = (label * window.scale_factor()).ceil() / window.scale_factor();
        let icon = snap(theme::icon());
        let gap = if row.is_split() {
            snap(theme::s_4())
        } else {
            snap(theme::s_8())
        };
        let content = if row.is_split() {
            let half = snap(theme::s_4()) + icon + snap(theme::s_6()) * 2. + label;
            gap + half * 2. + gap
        } else {
            gap + icon + gap + label
        };
        let preview_close = crate::layout::marks::on_in(window) && ix == sidebar.props.tabs.active;
        let end = if row.pinned {
            let pin = gap + snap(theme::s_20()) + snap(theme::s_6());
            if preview_close { pin + snap(close_room()) } else { pin }
        } else if settings.hide_tab_close_button && !preview_close {
            snap(theme::s_6())
        } else {
            snap(theme::s_6() + close_room())
        };
        snap(content + end).clamp(minimum, limit)
    }

    /// A mouse close holds only the vacated slot, and only on a single line.
    pub(super) fn hold_tab_widths(&mut self, ix: usize) {
        let (strip, at) = self.strip_of(ix);
        let scroll = &strip.scroll;
        let hold = if ix + 1 < self.side_range(self.is_right(ix)).end
            && wrapped_extra(scroll) == Pixels::ZERO
        {
            scroll.bounds_for_item(at).map(|b| (at, b.size.width))
        } else {
            None
        };
        let side = usize::from(self.two_strips() && self.is_right(ix));
        self.release_tab_widths();
        self.strips[side].hold = hold;
    }

    /// A resize can wrap a strip while the pointer is still on it.
    pub(super) fn release_wrapped_widths(&mut self) {
        for strip in &mut self.strips {
            if strip.hold.is_some() && wrapped_extra(&strip.scroll) > Pixels::ZERO {
                strip.hold = None;
            }
        }
    }

    /// The tabs take their normal widths again. Whether they were held.
    pub(super) fn release_tab_widths(&mut self) -> bool {
        let held = self.strips.each_mut().map(|strip| strip.hold.take());
        held.iter().any(Option::is_some)
    }

    /// The pointer left the strip: the held widths go.
    pub(super) fn strip_left(&mut self, cx: &mut Context<Self>) {
        if self.release_tab_widths() {
            cx.notify();
        }
    }

    /// Whether tab `ix` on top shows its close button: it is the tab shown, or the pointer rests
    /// on it.
    pub(super) fn strip_close_shown(&self, ix: usize) -> bool {
        let (strip, at) = self.strip_of(ix);
        self.shown_on_strip(ix) || strip.hovered.get() == Some(at)
    }

    /// A click on the strip's top edge (maximized, tabs in the title bar): the tab under the
    /// pointer's column is opened, as a click on the tab itself (#1095).
    pub(super) fn click_tab_column(
        &mut self,
        x: Pixels,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (left, right) = self.strip_parts();
        for part in [Some(left), right].into_iter().flatten() {
            let scroll = &self.strips[part.side].scroll;
            let view = scroll.bounds();
            if x < view.left() || x >= view.right() {
                continue;
            }
            let slots = part.tabs.enumerate().filter_map(|(at, ix)| {
                scroll.bounds_for_item(at).map(|bounds| (ix, bounds))
            });
            let at = point(x, view.top()) - scroll.offset();
            if let Some(ix) = tab_in_column(slots, at) {
                self.activate(ix, window, cx);
            }
            return;
        }
    }
}

/// How far the strip's tabs are stretched up to the screen's top edge when the window is
/// maximized: the room above the tabs in the title row, which is the window's drag area otherwise
/// (`title_bar.rs`). A tab on top is `h_row` tall, centered in the row.
pub(super) fn top_edge_reach() -> Pixels {
    ((theme::h_bar() - theme::h_row()) / 2.).max(Pixels::ZERO)
}

/// Project only the first visible row onto the screen edge, even when the viewport
/// starts inside a gap. Both the point and the slots are in unscrolled coordinates.
fn tab_in_column(
    slots: impl Iterator<Item = (usize, gpui::Bounds<Pixels>)>,
    at: Point<Pixels>,
) -> Option<usize> {
    let mut visible = slots
        .skip_while(|(_, bounds)| bounds.bottom() <= at.y)
        .peekable();
    let top = visible.peek()?.1.top();
    visible
        .take_while(|(_, bounds)| bounds.top() == top)
        .find(|(_, bounds)| bounds.left() <= at.x && at.x < bounds.right())
        .map(|(ix, _)| ix)
}

/// Top tabs inherit the workspace's regular 14 px UI font, including pinned tabs.
fn tab_label_width(title: gpui::SharedString, window: &Window) -> Pixels {
    if title.is_empty() {
        return Pixels::ZERO;
    }
    let run = gpui::TextRun {
        len: title.len(),
        font: theme::ui_font_at(gpui::FontWeight::NORMAL),
        color: gpui::Hsla::default(),
        background_color: None,
        underline: None,
        strikethrough: None,
    };
    window
        .text_system()
        .shape_line(title, theme::fs_14(), &[run], None)
        .width
}

#[cfg(test)]
impl Workspace {
    /// The strip's scroll offset (0 or less).
    pub(crate) fn strip_offset_for_test(&self) -> Pixels {
        self.strips[0].scroll.offset().x
    }

    /// The strip's largest scroll offset.
    pub(crate) fn strip_max_offset_for_test(&self) -> Pixels {
        self.strips[0].scroll.max_offset().x
    }

    /// Whether the strip's back and forward buttons work.
    pub(crate) fn strip_edges_for_test(&self) -> (bool, bool) {
        let edges = StripEdges::of(&self.strips[0].scroll);
        (edges.back, edges.forward)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn tabs(count: usize, width: f32) -> Vec<(Pixels, Pixels)> {
        let mut left = 0.;
        (0..count)
            .map(|_| {
                let tab = (px(left), px(left + width));
                left += width;
                tab
            })
            .collect()
    }

    #[test]
    fn the_edge_click_uses_only_the_first_visible_row() {
        let slot = |x, y| gpui::Bounds::new(point(px(x), px(y)), gpui::size(px(100.), px(30.)));
        let slots = [slot(0., 0.), slot(100., 0.), slot(0., 34.)];
        let hit = |x, y| tab_in_column(slots.iter().copied().enumerate(), point(px(x), px(y)));
        assert_eq!(hit(0., 0.), Some(0));
        assert_eq!(hit(99., 0.), Some(0));
        assert_eq!(hit(100., 0.), Some(1));
        assert_eq!(hit(200., 0.), None);
        assert_eq!(hit(-1., 0.), None);
        assert_eq!(hit(50., 29.), Some(0));
        assert_eq!(hit(50., 31.), Some(2));
        assert_eq!(hit(50., 34.), Some(2));
        assert_eq!(hit(150., 34.), None);
        assert_eq!(hit(50., 64.), None);
    }

    #[test]
    fn the_tabs_reach_up_through_the_room_above_them() {
        let reach = top_edge_reach();
        assert!(reach > Pixels::ZERO, "the row is taller than a tab");
        assert!(reach * 2. + theme::h_row() <= theme::h_bar() + px(0.5));
    }

    #[test]
    fn forward_brings_the_next_cut_off_tab_into_view() {
        // Ten 100 px tabs in a 350 px strip: 650 px of scroll.
        let items = tabs(10, 100.);
        let view = (px(0.), px(350.));
        let x = step_to(view, &items, px(0.), px(650.), true);
        assert_eq!(
            x,
            px(-50.),
            "the fourth tab, half shown, comes fully into view"
        );
        let x = step_to(view, &items, x, px(650.), true);
        assert_eq!(x, px(-150.), "then one tab further");
    }

    #[test]
    fn back_brings_the_previous_cut_off_tab_into_view() {
        let items = tabs(10, 100.);
        let view = (px(0.), px(350.));
        let x = step_to(view, &items, px(-150.), px(650.), false);
        assert_eq!(
            x,
            px(-100.),
            "the second tab, half shown, comes fully into view"
        );
        let x = step_to(view, &items, x, px(650.), false);
        assert_eq!(x, px(0.), "then the first");
    }

    #[test]
    fn the_title_row_keeps_its_drag_area() {
        let fold = |row| title_fold(px(row), px(152.), px(32.), px(80.), px(48.));
        assert_eq!(fold(312.), TitleFold::KEPT);
        assert_eq!(fold(311.), TitleFold { new_tab: false });
        assert_eq!(fold(0.), TitleFold::KEPT);
    }

    #[test]
    fn steps_stop_at_the_ends() {
        let items = tabs(10, 100.);
        let view = (px(0.), px(350.));
        assert_eq!(step_to(view, &items, px(0.), px(650.), false), px(0.));
        assert_eq!(step_to(view, &items, px(-650.), px(650.), true), px(-650.));
        // A strip that doesn't start at the window's edge.
        let view = (px(200.), px(550.));
        let items: Vec<_> = items
            .into_iter()
            .map(|(l, r)| (l + px(200.), r + px(200.)))
            .collect();
        assert_eq!(step_to(view, &items, px(0.), px(650.), true), px(-50.));
    }
}
