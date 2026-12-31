//! Mouse bindings are sparse on disk. A missing slot delegates to the original listener,
//! including its timing, hit testing and platform behaviour.
use crate::settings::{GlobalSettings, Settings};
use gpui::{App, Modifiers};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MouseRegion {
    Window,
    Tab,
    Strip,
    Plus,
    Title,
    Brand,
    Toolbar,
    List,
    Crumb,
    Favorite,
    Tree,
    Location,
    Item,
    Page,
    Shelf,
    Sidebar,
    Recent,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MouseGesture {
    Click,
    Double,
    Middle,
    Right,
    Back,
    Forward,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub(crate) enum MouseAction {
    None,
    Back,
    Forward,
    Up,
    Refresh,
    PrevTab,
    NextTab,
    RecentTab,
    Restore,
    Activate,
    Close,
    CloseOthers,
    CloseBefore,
    CloseAfter,
    Pin,
    Duplicate,
    CopyPath,
    Menu,
    Detach,
    NewTab,
    Here,
    Home,
    NewWindow,
    AllTabs,
    Settings,
    Zoom,
    Minimize,
    NewFolder,
    Paste,
    Open,
    Foreground,
    Background,
    Properties,
    Expand,
    OtherPane,
    CopyName,
    ToggleShelf,
    ShelfTab,
    ToggleSidebar,
    EditLayout,
    Locate,
    // The old switch did not apply to the compact rail or the top screen edge.
    ClassicClose,
}

impl MouseRegion {
    pub(crate) const ALL: [Self; 17] = [
        Self::Window,
        Self::Tab,
        Self::Strip,
        Self::Plus,
        Self::Title,
        Self::Brand,
        Self::Toolbar,
        Self::List,
        Self::Crumb,
        Self::Favorite,
        Self::Tree,
        Self::Location,
        Self::Item,
        Self::Page,
        Self::Shelf,
        Self::Sidebar,
        Self::Recent,
    ];

    pub(crate) fn gestures(self) -> &'static [MouseGesture] {
        use MouseGesture::*;
        match self {
            Self::Window => &[Back, Forward],
            Self::Item => &[Middle],
            Self::Strip
            | Self::Title
            | Self::Brand
            | Self::Toolbar
            | Self::List
            | Self::Sidebar => &[Double, Middle, Right],
            _ => &[Click, Double, Middle, Right],
        }
    }

    pub(crate) fn actions(self) -> &'static [MouseAction] {
        use MouseAction::*;
        match self {
            Self::Window => &[
                Back, Forward, Up, Refresh, PrevTab, NextTab, RecentTab, Restore,
            ],
            Self::Tab => &[
                Activate,
                Close,
                CloseOthers,
                CloseBefore,
                CloseAfter,
                Pin,
                Duplicate,
                Restore,
                CopyPath,
                Menu,
                Detach,
            ],
            Self::Strip | Self::Plus => &[
                NewTab, Here, Home, NewWindow, Restore, PrevTab, NextTab, AllTabs, Settings, Menu,
            ],
            Self::Title | Self::Brand => {
                &[Zoom, Minimize, NewTab, NewWindow, Restore, Menu, Settings]
            }
            Self::Toolbar | Self::List => &[
                Up, Back, Forward, Refresh, NewFolder, Paste, NewTab, NewWindow, Menu,
            ],
            Self::Crumb | Self::Favorite | Self::Location => &[
                Open, Foreground, Background, NewWindow, CopyPath, Properties, Menu,
            ],
            Self::Tree => &[
                Open, Foreground, Background, NewWindow, CopyPath, Properties, Menu, Expand,
            ],
            Self::Item => &[
                Foreground, Background, OtherPane, CopyPath, CopyName, Properties,
            ],
            Self::Page => &[Open, Foreground, Background, Menu],
            Self::Shelf => &[ToggleShelf, ShelfTab, Menu],
            Self::Sidebar => &[NewTab, Restore, ToggleSidebar, Menu, EditLayout],
            Self::Recent => &[
                Open, Locate, Foreground, Background, CopyPath, Properties, Menu,
            ],
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
pub(crate) struct MouseBinding {
    pub(crate) region: MouseRegion,
    pub(crate) gesture: MouseGesture,
    pub(crate) modifiers: u8,
    pub(crate) action: MouseAction,
}

impl<'de> Deserialize<'de> for MouseBinding {
    fn deserialize<D: serde::Deserializer<'de>>(de: D) -> Result<Self, D::Error> {
        #[derive(Deserialize)]
        #[serde(deny_unknown_fields)]
        struct Entry {
            region: MouseRegion,
            gesture: MouseGesture,
            modifiers: u8,
            action: MouseAction,
        }
        let Entry {
            region,
            gesture,
            modifiers,
            action,
        } = Entry::deserialize(de)?;
        if modifiers < 8
            && region.gestures().contains(&gesture)
            && (action == MouseAction::None
                || region.actions().contains(&action)
                || (region == MouseRegion::Tab
                    && gesture == MouseGesture::Double
                    && action == MouseAction::ClassicClose))
        {
            Ok(Self {
                region,
                gesture,
                modifiers,
                action,
            })
        } else {
            Err(serde::de::Error::custom("unsupported mouse binding"))
        }
    }
}

pub(crate) fn blank_gesture(e: &gpui::MouseDownEvent) -> Option<MouseGesture> {
    match e.button {
        gpui::MouseButton::Left if crate::press_guard::is_double_click(e.click_count) => {
            Some(MouseGesture::Double)
        }
        gpui::MouseButton::Middle => Some(MouseGesture::Middle),
        gpui::MouseButton::Right => Some(MouseGesture::Right),
        _ => None,
    }
}

/// Side buttons are handled on release. The pane under the pointer gets first
/// choice of pane-local actions, except when history spans all tabs.
pub(crate) fn navigation(event: &gpui::MouseUpEvent, cx: &App) -> Option<MouseAction> {
    let gpui::MouseButton::Navigate(direction) = event.button else {
        return None;
    };
    if crate::press_guard::is_cancel(event)
        || cx.has_active_drag()
        || cx.has_global::<crate::touch_hold::TouchPress>()
    {
        return None;
    }
    let gesture = if direction == gpui::NavigationDirection::Back {
        MouseGesture::Back
    } else {
        MouseGesture::Forward
    };
    action(MouseRegion::Window, gesture, event.modifiers, cx)
}

pub(crate) fn mask(m: Modifiers) -> u8 {
    u8::from(m.control) | (u8::from(m.shift) << 1) | (u8::from(m.alt) << 2)
}

pub(crate) struct Table {
    slots: [[[Option<MouseAction>; 8]; 6]; MouseRegion::ALL.len()],
    pub(crate) generation: u64,
}

impl Table {
    pub(crate) fn new(bindings: &[MouseBinding], generation: u64) -> Self {
        let mut slots = [[[None; 8]; 6]; MouseRegion::ALL.len()];
        for b in bindings {
            slots[b.region as usize][b.gesture as usize][usize::from(b.modifiers)] = Some(b.action);
        }
        Self { slots, generation }
    }

    pub(crate) fn get(&self, r: MouseRegion, g: MouseGesture, bits: u8) -> Option<MouseAction> {
        self.slots[r as usize][g as usize][usize::from(bits)]
    }

    pub(crate) fn configured(&self, r: MouseRegion, g: MouseGesture) -> bool {
        self.slots[r as usize][g as usize]
            .iter()
            .any(Option::is_some)
    }
}

pub(crate) fn table(cx: &App) -> Option<&Table> {
    cx.try_global::<GlobalSettings>()
        .map(|g| &g.0.read(cx).mouse)
}

pub(crate) fn action(
    r: MouseRegion,
    g: MouseGesture,
    m: Modifiers,
    cx: &App,
) -> Option<MouseAction> {
    table(cx)?.get(r, g, mask(m))
}

impl Settings {
    pub(crate) fn bind_mouse(
        &mut self,
        region: MouseRegion,
        gesture: MouseGesture,
        modifiers: u8,
        action: Option<MouseAction>,
    ) {
        self.mouse_shortcuts
            .retain(|b| (b.region, b.gesture, b.modifiers) != (region, gesture, modifiers));
        if let Some(action) = action {
            self.mouse_shortcuts.push(MouseBinding {
                region,
                gesture,
                modifiers,
                action,
            });
        }
    }

    pub(crate) fn enable_mouse_double(&mut self, region: MouseRegion) {
        let action = if region == MouseRegion::Tab {
            MouseAction::ClassicClose
        } else {
            MouseAction::Up
        };
        for modifiers in 0..8 {
            if !self.mouse_shortcuts.iter().any(|b| {
                b.region == region && b.gesture == MouseGesture::Double && b.modifiers == modifiers
            }) {
                self.bind_mouse(region, MouseGesture::Double, modifiers, Some(action));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn default_slots_delegate_and_chords_are_exact() {
        let mut s = Settings::default();
        let defaults = Table::new(&s.mouse_shortcuts, 0);
        for region in MouseRegion::ALL {
            for &gesture in region.gestures() {
                for bits in 0..8 {
                    assert_eq!(defaults.get(region, gesture, bits), None);
                    let m = Modifiers {
                        control: bits & 1 != 0,
                        shift: bits & 2 != 0,
                        alt: bits & 4 != 0,
                        ..Modifiers::none()
                    };
                    assert_eq!(mask(m), bits);
                    s.bind_mouse(region, gesture, bits, Some(MouseAction::None));
                    s.bind_mouse(region, gesture, bits, Some(region.actions()[0]));
                    assert_eq!(s.mouse_shortcuts.len(), 1);
                    let table = Table::new(&s.mouse_shortcuts, 1);
                    assert_eq!(table.get(region, gesture, bits), Some(region.actions()[0]));
                    assert_eq!(table.get(region, gesture, bits ^ 1), None);
                    s.bind_mouse(region, gesture, bits, None);
                }
            }
        }
    }
}
