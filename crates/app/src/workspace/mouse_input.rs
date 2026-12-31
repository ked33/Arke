//! Routing for controls which already have their own click semantics. The listeners passed
//! to bind remain responsible for the default path, including accessibility activation.
use std::{
    path::{Path, PathBuf},
    rc::Rc,
    time::Instant,
};

use gpui::{
    App, ClickEvent, Context, InteractiveElement, MouseButton, MouseDownEvent, Pixels, Point,
    StatefulInteractiveElement, Task, WeakEntity, Window,
};

use super::{Workspace, pages::PageKind};
use crate::mouse::{self, MouseAction as A, MouseGesture as G, MouseRegion as R};
use crate::press_guard::{is_cancel, is_double_click};

#[derive(Clone, PartialEq)]
pub(crate) enum Hit {
    Tab(u64, Option<usize>, bool),
    Plus(Option<bool>),
    Path(R, Rc<Path>),
    Tree(Rc<Path>, bool, usize, bool),
    Crumb(WeakEntity<crate::explorer::Explorer>, Rc<Path>),
    Card(WeakEntity<crate::home::HomePage>, R, Rc<Path>),
    BinCard(WeakEntity<crate::home::HomePage>),
    Home,
    Settings,
    Recycle,
    Shelf,
}

impl Hit {
    fn region(&self) -> R {
        match self {
            Self::Tab(..) => R::Tab,
            Self::Plus(_) => R::Plus,
            Self::Path(r, _) | Self::Card(_, r, _) => *r,
            Self::Tree(_, true, 0, _) => R::Favorite,
            Self::Tree(..) => R::Tree,
            Self::Crumb(..) => R::Crumb,
            Self::BinCard(_) => R::Page,
            Self::Home | Self::Settings | Self::Recycle => R::Page,
            Self::Shelf => R::Shelf,
        }
    }

    /// Resolve a delayed click again in case panes moved or navigated during the wait.
    fn target<'a>(&self, ws: &'a Workspace) -> Option<&'a gpui::Entity<crate::explorer::Explorer>> {
        match self {
            Self::Tab(id, pane, _) => {
                let ix = ws.tabs.iter().position(|t| t.id == *id)?;
                ws.tab_view_at(ix, *pane)
            }
            Self::Crumb(view, _) => ws
                .tabs
                .iter()
                .flat_map(|t| &t.panes)
                .find(|p| p.view == *view)
                .map(|p| &p.view),
            Self::Card(home, ..) | Self::BinCard(home) => {
                ws.shows_home(home).then(|| ws.active_view())
            }
            _ => Some(ws.active_view()),
        }
    }

    // These controls already distinguish the second click from an ordinary press.
    fn native_double(&self, control: bool) -> bool {
        match self {
            Self::Tree(_, _, _, leaf) => !control && !leaf,
            Self::Card(_, R::Location, _) | Self::BinCard(_) => {
                !control && !crate::prefs::single_click()
            }
            Self::Card(_, R::Recent, _) => !crate::prefs::single_click(),
            _ => false,
        }
    }
}

struct Key {
    hit: Hit,
    bits: u8,
    generation: u64,
    classic: bool,
}

impl Key {
    fn matches(&self, hit: &Hit, bits: u8, table: &mouse::Table) -> bool {
        if self.generation != table.generation {
            return false;
        }
        // The old close switch keyed both halves by tab id and ignored modifiers.
        if self.classic
            && let (Hit::Tab(a, _, false), Hit::Tab(b, _, false)) = (&self.hit, hit)
            && table.get(R::Tab, G::Double, bits) == Some(A::ClassicClose)
        {
            return a == b;
        }
        self.bits == bits && self.hit == *hit
    }
}

struct Pending {
    control: Rc<Control>,
    action: Option<A>,
    event: ClickEvent,
    owner: gpui::EntityId,
    target: gpui::EntityId,
    folder: Option<PathBuf>,
    generation: u64,
}

impl Pending {
    fn finish(self, window: &mut Window, cx: &mut App) {
        let Some(root) = window.root::<Workspace>().flatten() else {
            return;
        };
        let ws = root.read(cx);
        let Some(target) = self.control.hit.target(ws) else {
            return;
        };
        if !window.is_window_active()
            || cx.has_active_drag()
            || cx.has_global::<crate::touch_hold::TouchPress>()
            || mouse::table(cx).is_none_or(|t| t.generation != self.generation)
            || ws.active_view().entity_id() != self.owner
            || target.entity_id() != self.target
            || target.read(cx).display_path() != self.folder.as_deref()
        {
            return;
        }
        self.control.single(self.action, &self.event, window, cx);
    }
}

#[derive(Default)]
pub(super) struct State {
    caption: Option<Point<Pixels>>,
    down: Option<(Instant, u64)>,
    over_control: std::cell::Cell<bool>,
    first: Option<Key>,
    pressed: Option<Hit>,
    pending: Option<Pending>,
    wait: Option<Task<()>>,
}

impl State {
    pub(super) fn cancel(&mut self) {
        *self = Self::default();
    }

    fn take_pending(&mut self) -> Option<Pending> {
        self.wait = None;
        self.first = None;
        self.pending.take()
    }
}

/// Suspend the timer on the second down, even if the button stays down beyond the
/// double-click interval. After capture the innermost control owns the press.
pub(super) fn press(
    ws: &mut Workspace,
    e: &MouseDownEvent,
    window: &mut Window,
    cx: &mut Context<Workspace>,
) {
    let state = &mut ws.mouse;
    if cx.has_active_drag() || cx.has_global::<crate::touch_hold::TouchPress>() {
        state.cancel();
        return;
    }
    state.caption = None;
    state.over_control.set(false);
    state.pressed = None;
    state.down = (e.button == MouseButton::Left)
        .then(|| (Instant::now(), mouse::table(cx).map_or(0, |t| t.generation)));
    if state.first.is_none() {
        return;
    }
    state.wait = None;
    let second = e.button == MouseButton::Left && is_double_click(e.click_count);
    let bits = mouse::mask(e.modifiers);
    let weak = cx.entity().downgrade();
    window.defer(cx, move |window, cx| {
        let Some(root) = weak.upgrade() else { return };
        let pending = root.update(cx, |ws, cx| {
            let state = &mut ws.mouse;
            let matches = second
                && matches!(
                    (&state.first, &state.pressed, mouse::table(cx)),
                    (Some(first), Some(hit), Some(table)) if first.matches(hit, bits, table)
                );
            if matches { None } else { state.take_pending() }
        });
        if let Some(pending) = pending {
            pending.finish(window, cx);
        }
    });
}

pub(super) fn release(ws: &mut Workspace, window: &mut Window, cx: &mut Context<Workspace>) {
    ws.mouse.caption = None;
    if ws.mouse.first.is_none() {
        return;
    }
    let weak = cx.entity().downgrade();
    window.defer(cx, move |_, cx| {
        let _ = weak.update(cx, |ws, _| {
            // A release outside the pressed control never generated a click.
            if ws.mouse.down.is_some() {
                ws.mouse.cancel();
            }
        });
    });
}

/// A toolbar or sidebar control can leave an event for its original parent menu.
/// Only the user-defined blank-space action must ignore that event.
pub(crate) fn shield<E: InteractiveElement>(el: E) -> E {
    el.capture_any_mouse_down(|_, w, cx| {
        if let Some(root) = w.root::<Workspace>().flatten() {
            root.read(cx).mouse.over_control.set(true);
        }
    })
}

pub(crate) fn over_control(window: &Window, cx: &App) -> bool {
    window
        .root::<Workspace>()
        .flatten()
        .is_some_and(|root| root.read(cx).mouse.over_control.get())
}

fn pressed(hit: &Hit, window: &Window, cx: &mut App) {
    if let Some(root) = window.root::<Workspace>().flatten() {
        root.update(cx, |ws, _| {
            ws.mouse.over_control.set(true);
            if ws.mouse.first.is_some() {
                ws.mouse.pressed = Some(hit.clone());
            }
        });
    }
}

type Click = dyn Fn(&ClickEvent, &mut Window, &mut App);
type Down = dyn Fn(&MouseDownEvent, &mut Window, &mut App);

pub(crate) fn pass(_: &MouseDownEvent, _: &mut Window, _: &mut App) {}

struct Control {
    hit: Hit,
    click: Box<Click>,
    middle: Box<Down>,
    right: Box<Down>,
}

/// One listener per button. In particular, stopping propagation doesn't suppress a second
/// listener registered on the very same element.
pub(crate) fn bind<E: InteractiveElement + StatefulInteractiveElement>(
    el: E,
    hit: Hit,
    click: impl Fn(&ClickEvent, &mut Window, &mut App) + 'static,
    middle: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    right: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
) -> E {
    let control = Rc::new(Control {
        hit,
        click: Box::new(click),
        middle: Box::new(middle),
        right: Box::new(right),
    });
    let left = control.clone();
    let middle = control.clone();
    let target = control.clone();
    el.capture_any_mouse_down(move |_, w, cx| pressed(&target.hit, w, cx))
        .on_click(move |e, w, cx| left.left(e, w, cx))
        .on_mouse_down(MouseButton::Middle, move |e, w, cx| {
            middle.down(G::Middle, e, w, cx)
        })
        .on_mouse_down(MouseButton::Right, move |e, w, cx| {
            control.down(G::Right, e, w, cx)
        })
}

impl Control {
    fn down(&self, gesture: G, event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        if !cx.has_global::<crate::touch_hold::TouchPress>()
            && !cx.has_active_drag()
            && let Some(action) = mouse::action(self.hit.region(), gesture, event.modifiers, cx)
        {
            cx.stop_propagation();
            self.run(action, event, window, cx);
        } else if gesture == G::Middle {
            (self.middle)(event, window, cx);
        } else {
            (self.right)(event, window, cx);
        }
    }

    fn left(self: &Rc<Self>, e: &ClickEvent, window: &mut Window, cx: &mut App) {
        let ClickEvent::Mouse(m) = e else {
            return (self.click)(e, window, cx);
        };
        if is_cancel(&m.up) || m.up.button != MouseButton::Left || cx.has_active_drag() {
            return;
        }
        if cx.has_global::<crate::touch_hold::TouchPress>() {
            return (self.click)(e, window, cx);
        }
        let r = self.hit.region();
        let bits = mouse::mask(e.modifiers());
        let single = mouse::action(r, G::Click, e.modifiers(), cx);
        let double = mouse::action(r, G::Double, e.modifiers(), cx).filter(|a| {
            *a != A::ClassicClose
                || (matches!(self.hit, Hit::Tab(_, _, false)) && e.click_count() <= 2)
        });
        let Some(root) = window.root::<Workspace>().flatten() else {
            return self.single(single, e, window, cx);
        };
        let generation = mouse::table(cx).map_or(0, |t| t.generation);
        let state = &root.read(cx).mouse;
        if state.down.is_some_and(|(_, started)| started != generation) {
            cx.stop_propagation();
            return;
        }
        if single.is_none() && double.is_none() && state.first.is_none() {
            return (self.click)(e, window, cx);
        }
        let native_double = self.hit.native_double(e.modifiers().control);
        let (matched, down, previous) = root.update(cx, |ws, cx| {
            let state = &mut ws.mouse;
            let matched = is_double_click(e.click_count())
                && matches!(
                    (&state.first, mouse::table(cx)),
                    (Some(first), Some(table)) if first.matches(&self.hit, bits, table)
                );
            let previous = state.take_pending();
            if !matched && (double.is_some() || (single.is_some() && native_double)) {
                state.first = Some(Key {
                    hit: self.hit.clone(),
                    bits,
                    generation,
                    classic: double == Some(A::ClassicClose),
                });
            }
            (matched, state.down.take(), previous)
        });
        if matched {
            if let Some(action) = double {
                cx.stop_propagation();
                return self.run(action, &m.down, window, cx);
            }
            if native_double {
                let mut event = e.clone();
                if let ClickEvent::Mouse(m) = &mut event {
                    m.down.click_count = 2;
                    m.up.click_count = 2;
                }
                return (self.click)(&event, window, cx);
            }
        } else if let Some(previous) = previous {
            previous.finish(window, cx);
        }
        // A switch to a different target or chord can still carry a system count of 2.
        let mut event = e.clone();
        if let ClickEvent::Mouse(m) = &mut event {
            m.down.click_count = 1;
            m.up.click_count = 1;
        }
        let defer = (double.is_some() || (single.is_some() && native_double))
            && match single {
                Some(A::None | A::Activate) => false,
                Some(_) => true,
                None => {
                    r != R::Tab
                        && !(native_double && matches!(self.hit, Hit::Card(..) | Hit::BinCard(_)))
                }
            };
        if !defer {
            return self.single(single, &event, window, cx);
        }
        cx.stop_propagation();
        let delay = crate::platform::sys::double_click_time()
            .saturating_sub(down.map_or(std::time::Duration::ZERO, |(t, _)| t.elapsed()));
        let ws = root.read(cx);
        let Some(target) = self.hit.target(ws) else {
            return;
        };
        let pending = Pending {
            control: self.clone(),
            action: single,
            event,
            owner: ws.active_view().entity_id(),
            target: target.entity_id(),
            folder: target.read(cx).display_path().map(Path::to_owned),
            generation,
        };
        let weak = root.downgrade();
        let task = window.spawn(cx, async move |cx| {
            cx.background_executor().timer(delay).await;
            let _ = cx.update(|window, cx| {
                let Some(root) = weak.upgrade() else { return };
                let pending = root.update(cx, |ws, _| ws.mouse.take_pending());
                if let Some(pending) = pending {
                    pending.finish(window, cx);
                }
            });
        });
        root.update(cx, |ws, _| {
            ws.mouse.pending = Some(pending);
            ws.mouse.wait = Some(task);
        });
    }

    fn single(&self, action: Option<A>, event: &ClickEvent, window: &mut Window, cx: &mut App) {
        if let (Some(action), ClickEvent::Mouse(m)) = (action, event) {
            cx.stop_propagation();
            self.run(action, &m.down, window, cx);
        } else {
            (self.click)(event, window, cx);
        }
    }

    fn run(&self, action: A, event: &MouseDownEvent, window: &mut Window, cx: &mut App) {
        if action == A::None {
            return;
        }
        // Dispatch to the owner without redispatching a synthetic click. Home and
        // breadcrumbs can belong to either visible pane, independently of keyboard focus.
        match (&self.hit, action) {
            (Hit::Crumb(view, path), A::Open) => {
                let _ = view.update(cx, |v, cx| {
                    v.navigate(path.to_path_buf(), arke_core::NavKind::New, cx)
                });
                return;
            }
            (Hit::Card(home, region, path), A::Open | A::Locate) => {
                use crate::home::HomeEvent;
                let _ = home.update(cx, |view, cx| {
                    if action == A::Locate {
                        cx.emit(HomeEvent::Reveal(path.to_path_buf()));
                    } else if *region == R::Recent {
                        view.open_recent(path.to_path_buf(), cx);
                    } else {
                        cx.emit(HomeEvent::OpenFolder(path.to_path_buf()));
                    }
                });
                return;
            }
            (Hit::BinCard(home), A::Open) => {
                let _ = home.update(cx, |_, cx| cx.emit(crate::home::HomeEvent::OpenRecycle));
                return;
            }
            (Hit::Crumb(..) | Hit::Card(..), A::Foreground | A::Background) => {
                let mut down = event.clone();
                down.modifiers = gpui::Modifiers {
                    control: action == A::Foreground,
                    ..Default::default()
                };
                return (self.middle)(&down, window, cx);
            }
            (
                Hit::Path(R::Favorite, _)
                | Hit::Tree(..)
                | Hit::Crumb(..)
                | Hit::Card(..)
                | Hit::Shelf,
                A::Menu,
            ) => {
                return (self.right)(event, window, cx);
            }
            _ => {}
        }
        if let Some(ws) = window.root::<Workspace>().flatten() {
            ws.update(cx, |ws, cx| {
                ws.mouse_control(&self.hit, action, event.position, window, cx)
            });
        }
    }
}

impl Workspace {
    fn mouse_control(
        &mut self,
        hit: &Hit,
        action: A,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match hit {
            Hit::Tab(id, pane, _) => {
                let Some(ix) = self.tabs.iter().position(|t| t.id == *id) else {
                    return;
                };
                let tab = &self.tabs[ix];
                let Some(view) = self.tab_view_at(ix, *pane) else {
                    return;
                };
                match action {
                    A::Activate | A::ClassicClose if action == A::Activate || tab.pinned => {
                        match pane {
                            Some(p) => self.activate_pane(ix, *p, window, cx),
                            None => self.activate(ix, window, cx),
                        }
                    }
                    A::Close | A::ClassicClose if !tab.pinned => {
                        self.close_tab_with_mouse(ix, window, cx)
                    }
                    A::CloseOthers => self.close_other_tabs(ix, window, cx),
                    A::CloseBefore | A::CloseAfter => {
                        self.close_tabs_relative(ix, action == A::CloseBefore, window, cx)
                    }
                    A::Pin => self.toggle_pin(ix, cx),
                    A::Duplicate => self.duplicate_tab_pane(ix, *pane, window, cx),
                    A::CopyPath => {
                        if let Some(path) = self.tab_pane_folder(ix, *pane, cx) {
                            view.read(cx).copy_paths(&[(path, true)], cx);
                        }
                    }
                    A::Menu => {
                        let items = self.tab_pane_menu(ix, *pane, cx);
                        self.open_sidebar_menu(pos, items, cx);
                    }
                    A::Detach => self.move_tab_at_to_new_window(ix, window, cx),
                    A::Restore => self.reopen_closed_tab(&super::ReopenClosedTab, window, cx),
                    _ => {}
                }
            }
            Hit::Path(_, path)
            | Hit::Tree(path, ..)
            | Hit::Crumb(_, path)
            | Hit::Card(_, _, path) => {
                let path = path.to_path_buf();
                let folder = hit.region() != R::Recent
                    && !(hit.region() == R::Favorite
                        && crate::settings::SettingsStore::global(cx)
                            .read(cx)
                            .settings
                            .is_favorite_file(&path));
                match action {
                    A::Open => self.open_clicked(path, gpui::Modifiers::none(), window, cx),
                    A::Expand if !matches!(hit, Hit::Tree(_, _, _, true)) => {
                        self.toggle_expand(path, matches!(hit, Hit::Tree(_, true, ..)), cx);
                    }
                    A::Foreground | A::Background => {
                        // A pinned file has no folder tab of its own. Explicit tab actions
                        // open its containing folder. Unbound clicks retain the shell action.
                        let Some(target) = (if folder {
                            Some(path)
                        } else {
                            path.parent().map(Path::to_owned)
                        }) else {
                            return;
                        };
                        self.open_folder_tab(
                            target,
                            self.end_of_tabs(),
                            action == A::Foreground,
                            window,
                            cx,
                        );
                    }
                    A::Menu => {
                        let items = self.tree_menu(&path, 0, cx);
                        self.open_folder_menu(pos, items, false, window, cx);
                    }
                    A::CopyPath => self
                        .active_view()
                        .read(cx)
                        .copy_paths(&[(path, folder)], cx),
                    A::Properties => self
                        .active_view()
                        .update(cx, |e, cx| e.open_properties(vec![(path, folder)], cx)),
                    A::NewWindow => crate::instance::open_new_window(if folder {
                        Some(path)
                    } else {
                        path.parent().map(Path::to_owned)
                    }),
                    _ => {}
                }
            }
            Hit::Plus(side) => self.mouse_window(action, *side, pos, window, cx),
            Hit::Shelf => match action {
                A::ToggleShelf if self.sidebar_is_rail() && !self.sidebar.read(cx).shelf_open => {
                    self.show_shelf_over(cx);
                }
                A::ToggleShelf => self.toggle_shelf(cx),
                A::ShelfTab => self.open_shelf_tab(window, cx),
                _ => {}
            },
            Hit::Settings | Hit::Home | Hit::Recycle | Hit::BinCard(_) => {
                let page = match hit {
                    Hit::Home => PageKind::Home,
                    Hit::Recycle | Hit::BinCard(_) => PageKind::Recycle,
                    _ => PageKind::Settings,
                };
                match action {
                    A::Menu => {
                        let items = match page {
                            PageKind::Home => super::sidebar::section_menu(
                                crate::settings::SidebarSection::Home,
                                cx,
                            ),
                            PageKind::Recycle => super::sidebar::recycle_menu(cx),
                            PageKind::Settings => vec![
                                (
                                    t!("settings.menu").into_owned().into(),
                                    super::sidebar::SidebarAction::OpenSettings,
                                ),
                                super::arrange::edit_row(),
                            ],
                            _ => return,
                        };
                        self.open_sidebar_menu(pos, items, cx);
                    }
                    A::Open => match page {
                        PageKind::Home => self.open_home(false, window, cx),
                        PageKind::Recycle => self.open_recycle(false, window, cx),
                        _ => self.open_settings(&super::OpenSettings, window, cx),
                    },
                    A::Foreground | A::Background => {
                        self.open_page_in_background(page, action == A::Foreground, window, cx)
                    }
                    _ => {}
                }
            }
        }
    }

    pub(super) fn mouse_sidebar(
        &mut self,
        event: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        if self.mouse.over_control.get()
            || cx.has_active_drag()
            || cx.has_global::<crate::touch_hold::TouchPress>()
        {
            return false;
        }
        let Some(g) = mouse::blank_gesture(event) else {
            return false;
        };
        let Some(a) = mouse::action(R::Sidebar, g, event.modifiers, cx) else {
            return false;
        };
        cx.stop_propagation();
        if a == A::Menu {
            let mut items = Self::sidebar_space_menu(cx);
            items.push(super::arrange::edit_row());
            self.open_sidebar_menu(event.position, items, cx);
        } else {
            self.mouse_window(a, None, event.position, window, cx);
        }
        true
    }

    pub(super) fn mouse_window(
        &mut self,
        action: A,
        side: Option<bool>,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action == A::None {
            return;
        }
        if let Some(right) = side {
            self.activate_side(right, window, cx);
        }
        match action {
            A::Back | A::Forward => self.go_in_history(action == A::Back, window, cx),
            A::Refresh => self
                .active_view()
                .update(cx, |e, cx| e.refresh(&crate::explorer::Refresh, window, cx)),
            A::Up => self
                .active_view()
                .update(cx, |e, cx| e.go_up(&crate::explorer::GoUp, window, cx)),
            A::PrevTab => self.prev_tab(&super::PrevTab, window, cx),
            A::NextTab => self.next_tab(&super::NextTab, window, cx),
            A::RecentTab => self.switch_to_recent_tab(&super::SwitchToRecentTab, window, cx),
            A::Restore => self.reopen_closed_tab(&super::ReopenClosedTab, window, cx),
            A::NewTab => self.new_tab_on(None, window, cx),
            A::Here => self.open_tab(self.current_dir(cx), self.end_of_tabs(), true, window, cx),
            A::Home => self.open_home_tab(window, cx),
            A::AllTabs => {
                let items = self.all_tabs_menu(self.lane(), super::tabstrip::TitleFold::KEPT, cx);
                self.open_sidebar_menu(pos, items, cx);
            }
            A::NewWindow => self.new_window(&super::NewWindow, window, cx),
            A::Settings => self.open_settings(&super::OpenSettings, window, cx),
            A::Zoom => window.zoom_window(),
            A::Minimize => window.minimize_window(),
            A::Menu => self.open_strip_menu(pos, window, cx),
            A::EditLayout => self.edit_layout(&crate::layout::EditLayout, window, cx),
            A::ToggleSidebar => self.toggle_sidebar(&super::ToggleSidebar, window, cx),
            _ => {}
        }
    }
}

/// Windows handles caption double-clicks before client events. Keep native caption hit
/// testing unless this particular area has a double-click override.
pub(crate) fn caption(
    el: gpui::Stateful<gpui::Div>,
    region: R,
    side: Option<bool>,
    cx: &App,
) -> gpui::Stateful<gpui::Div> {
    use crate::chrome::ChromeExt as _;
    let client = mouse::table(cx).is_some_and(|t| t.configured(region, G::Double));
    let el = shield(el);
    let el = if client {
        el.on_mouse_down(MouseButton::Left, move |e, window, cx| {
            let Some(root) = window.root::<Workspace>().flatten() else {
                return;
            };
            root.update(cx, |ws, cx| {
                if cx.has_active_drag() || cx.has_global::<crate::touch_hold::TouchPress>() {
                    return;
                }
                if is_double_click(e.click_count) {
                    let action =
                        mouse::action(region, G::Double, e.modifiers, cx).unwrap_or(A::Zoom);
                    ws.caption_action(region, side, action, e.position, window, cx);
                } else {
                    ws.mouse.caption = Some(e.position);
                }
            });
        })
        .on_mouse_move(|e, window, cx| {
            let Some(root) = window.root::<Workspace>().flatten() else {
                return;
            };
            let Some(start) = root.read(cx).mouse.caption else {
                return;
            };
            if e.pressed_button != Some(MouseButton::Left) {
                return;
            }
            let moved = e.position - start;
            let threshold = cx.drag_threshold();
            if moved.x.abs() > threshold.width || moved.y.abs() > threshold.height {
                root.update(cx, |ws, _| ws.mouse.caption = None);
                window.start_window_move();
            }
        })
    } else {
        el.caption_area(gpui::WindowControlArea::Drag)
    };
    el.on_mouse_down(MouseButton::Middle, move |e, window, cx| {
        if !cx.has_active_drag()
            && !cx.has_global::<crate::touch_hold::TouchPress>()
            && let Some(a) = mouse::action(region, G::Middle, e.modifiers, cx)
            && let Some(root) = window.root::<Workspace>().flatten()
        {
            cx.stop_propagation();
            root.update(cx, |ws, cx| {
                ws.caption_action(region, side, a, e.position, window, cx)
            });
        }
    })
}

impl Workspace {
    pub(super) fn caption_action(
        &mut self,
        region: R,
        side: Option<bool>,
        action: A,
        pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if action == A::Menu && region != R::Strip {
            self.open_window_menu(pos, window, cx);
        } else {
            self.mouse_window(action, side, pos, window, cx);
        }
    }
}

pub(crate) fn caption_right(
    region: R,
    side: Option<bool>,
    event: &gpui::MouseUpEvent,
    window: &mut Window,
    cx: &mut App,
) -> bool {
    if is_cancel(event) {
        return true;
    }
    if cx.has_active_drag() || cx.has_global::<crate::touch_hold::TouchPress>() {
        return false;
    }
    let Some(a) = mouse::action(region, G::Right, event.modifiers, cx) else {
        return false;
    };
    if let Some(root) = window.root::<Workspace>().flatten() {
        root.update(cx, |ws, cx| {
            ws.caption_action(region, side, a, event.position, window, cx)
        });
    }
    cx.stop_propagation();
    true
}

pub(super) fn edge(el: gpui::Stateful<gpui::Div>) -> gpui::Stateful<gpui::Div> {
    fn at(x: Pixels, window: &Window, cx: &App) -> Option<Rc<Control>> {
        let root = window.root::<Workspace>().flatten()?;
        let ix = root.read(cx).tab_column(x)?;
        let id = root.read(cx).tabs.get(ix)?.id;
        let root = root.downgrade();
        Some(Rc::new(Control {
            hit: Hit::Tab(id, None, true),
            click: Box::new(move |_, window, cx| {
                let _ = root.update(cx, |ws, cx| {
                    if let Some(ix) = ws.tabs.iter().position(|tab| tab.id == id) {
                        ws.activate(ix, window, cx);
                    }
                });
            }),
            middle: Box::new(pass),
            right: Box::new(pass),
        }))
    }
    el.capture_any_mouse_down(|e, w, cx| {
        if let Some(hit) = at(e.position.x, w, cx) {
            pressed(&hit.hit, w, cx);
        }
    })
    .on_click(|e, w, cx| {
        if let Some(hit) = at(e.position().x, w, cx) {
            hit.left(e, w, cx);
        }
    })
    .on_mouse_down(MouseButton::Middle, |e, w, cx| {
        if let Some(hit) = at(e.position.x, w, cx) {
            hit.down(G::Middle, e, w, cx);
        }
    })
    .on_mouse_down(MouseButton::Right, |e, w, cx| {
        if let Some(hit) = at(e.position.x, w, cx) {
            hit.down(G::Right, e, w, cx);
        }
    })
}
