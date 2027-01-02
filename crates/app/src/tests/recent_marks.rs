//! The directory clock follows the visible listing, including its normal change notifications.

use super::kit::{bounds, change, draw, open_tabs, refresh};
use super::version_marks::{draws_marks, repository};
use super::*;
use crate::explorer::{ClockAdjusted, IconSize, ViewMode};
use crate::settings::RecentUnit;

fn fresh(name: &str) -> Entry {
    Entry::new(name, EntryKind::File, 1, Some(SystemTime::UNIX_EPOCH), 0)
        .with_created(Some(SystemTime::now()))
}

fn scheduled(view: &Entity<Explorer>, cx: &mut VisualTestContext) -> bool {
    view.read_with(cx, |v, _| {
        v.recent_activity().is_some_and(|(_, at)| at.is_some())
    })
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn renaming_marks_the_new_row_and_forgets_deleted_names(cx: &mut TestAppContext) {
    let root = r"C:\renamed";
    let path = Path::new(root);
    let fs = FakeFs::new();
    fs.insert_dir(root, vec![file("before.txt", 1), dir("folder")]);
    let shell = Arc::new(FakeShell::default());
    apply_to_fake_fs(&fs, &shell);
    let (view, cx) = setup(cx, fs.clone(), shell, root);
    wait_until(cx, &view, "root", loaded(root));
    wait_watcher(&fs, path);
    change(cx, |s| s.recent_marks = true);
    draws_marks(cx, "recent: ", &[]);
    cx.simulate_keystrokes("end f2");
    cx.simulate_input("after");
    cx.simulate_keystrokes("enter");
    wait_until(cx, &view, "rename", |v| {
        names(v).contains(&"after.txt".to_owned())
    });
    draws_marks(cx, "recent: ", &[("after.txt", "Renamed")]);

    // A completed folder rename can be reported after the watcher has updated the row.
    cx.update(|_, cx| {
        crate::explorer::remember_renames(&[(path.join("old"), path.join("folder"))], cx);
    });
    let both = [("after.txt", "Renamed"), ("folder", "Renamed")];
    draws_marks(cx, "recent: ", &both);
    // A tie at the clock's resolution prefers the file. Either way the two share one limit.
    change(cx, |s| s.recent_limit = 1u32.try_into().unwrap());
    refresh(cx);
    let clocks = ["recent-badge-0", "recent-badge-1"]
        .into_iter()
        .filter(|&id| cx.debug_bounds(id).is_some())
        .count();
    assert_eq!(clocks, 1);
    change(cx, |s| s.recent_limit = 3u32.try_into().unwrap());
    draws_marks(cx, "recent: ", &both);
    fs.remove(path, "after.txt");
    fs.emit_changed(path, &["after.txt"]);
    wait_until(cx, &view, "deleted", |v| view_names(v) == ["folder"]);
    fs.add_file(path, "after.txt", 1);
    fs.emit_changed(path, &["after.txt"]);
    wait_until(cx, &view, "reused", |v| view_names(v).len() == 2);
    draws_marks(cx, "recent: ", &[("folder", "Renamed")]);
    change(cx, |s| s.recent_marks = false);
    change(cx, |s| s.recent_marks = true);
    draws_marks(cx, "recent: ", &[]);
}

#[gpui::test]
fn the_range_and_limit_only_accept_positive_values_while_enabled(cx: &mut TestAppContext) {
    let amount = |cx: &mut VisualTestContext| {
        let screen = screen::Screen::read(cx);
        let input = screen.focused().expect("amount has focus");
        assert_eq!(input.role(), "TextInput");
        input
            .children()
            .into_iter()
            .find(|node| node.role() == "TextRun")
            .map_or_default(|node| node.value().to_owned())
    };
    let fs = FakeFs::new();
    fs.insert_dir(r"C:\clock", vec![file("a.txt", 1)]);
    let (_ws, cx) = setup_workspace(cx, fs, r"C:\clock");
    cx.update(|window, _| window.activate_window());
    cx.simulate_resize(gpui::size(gpui::px(1400.), gpui::px(3000.)));
    cx.dispatch_action(crate::workspace::OpenSettings);
    cx.run_until_parked();
    screen::connect(cx);
    settings_category(cx, &t!("settings.page_browsing"));
    refresh(cx);
    assert!(cx.debug_bounds("recent-amount").is_none());
    assert!(cx.debug_bounds("recent-unit").is_none());
    assert!(cx.debug_bounds("recent-limit-input").is_none());
    change(cx, |s| s.recent_marks = true);
    refresh(cx);
    click_drawn(cx, "recent-amount");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("20");
    cx.run_until_parked();
    let period = settings(cx).recent_period;
    assert_eq!(period.amount.get(), 20);
    // Paste each draft as one edit. Typing "1.5" would first commit a valid "1".
    for invalid in ["0", "-1", "1.5", "4294967296"] {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(invalid.into()));
        cx.simulate_keystrokes("ctrl-a ctrl-v");
        assert_eq!(amount(cx), invalid);
        assert_eq!(settings(cx).recent_period, period);
    }
    cx.simulate_keystrokes("enter");
    click_drawn(cx, "recent-amount");
    assert_eq!(amount(cx), "20");
    click_drawn(cx, "recent-limit-input");
    assert_eq!(amount(cx), "3");
    cx.simulate_keystrokes("ctrl-a");
    cx.simulate_input("5");
    cx.run_until_parked();
    assert_eq!(settings(cx).recent_limit.get(), 5);
    for invalid in ["0", "-1", "1.5", "4294967296"] {
        cx.write_to_clipboard(gpui::ClipboardItem::new_string(invalid.into()));
        cx.simulate_keystrokes("ctrl-a ctrl-v");
        assert_eq!(amount(cx), invalid);
        assert_eq!(settings(cx).recent_limit.get(), 5);
    }
    cx.simulate_keystrokes("enter");
    click_drawn(cx, "recent-limit-input");
    assert_eq!(amount(cx), "5");
    // Another window switches it off with a draft still in the field.
    cx.simulate_keystrokes("ctrl-a backspace");
    change(cx, |s| s.recent_marks = false);
    refresh(cx);
    assert!(cx.debug_bounds("recent-amount").is_none());
    assert!(cx.debug_bounds("recent-unit").is_none());
    assert!(cx.debug_bounds("recent-limit-input").is_none());
    assert_eq!(settings(cx).recent_period, period);
    assert_eq!(settings(cx).recent_limit.get(), 5);
    change(cx, |s| s.recent_marks = true);
    refresh(cx);
    click_drawn(cx, "recent-amount");
    assert_eq!(amount(cx), "20");
    click_drawn(cx, "recent-limit-input");
    assert_eq!(amount(cx), "5");
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn newest_items_keep_their_clocks_across_sorts_and_yield_to_updates(cx: &mut TestAppContext) {
    let root = r"C:\latest";
    let fs = FakeFs::new();
    let now = SystemTime::now();
    let ago = |minutes: u64| now - Duration::from_secs(60 * minutes);
    let written = |name: &str, minutes| Entry::new(name, EntryKind::File, 1, Some(ago(minutes)), 0);
    fs.insert_dir(
        root,
        vec![
            written("a.txt", 30),
            written("b.txt", 10),
            written("c.txt", 10),
            written("d.txt", 40).with_created(Some(ago(5))),
            written("z.txt", 1),
        ],
    );
    let (view, cx) = setup(cx, fs.clone(), Arc::new(FakeShell::default()), root);
    wait_until(cx, &view, "listing", loaded(root));
    wait_watcher(&fs, Path::new(root));
    change(cx, |s| s.recent_marks = true);
    let top = [
        ("b.txt", "Modified"),
        ("d.txt", "Created"),
        ("z.txt", "Modified"),
    ];
    draws_marks(cx, "recent: ", &top);
    view.update(cx, |v, cx| {
        v.set_sort(SortSpec::by(SortColumn::Name, false, false), cx);
    });
    wait_until(cx, &view, "descending", |v| {
        view_names(v) == ["z.txt", "d.txt", "c.txt", "b.txt", "a.txt"]
    });
    draws_marks(cx, "recent: ", &top);
    change(cx, |s| s.recent_limit = 1u32.try_into().unwrap());
    draws_marks(cx, "recent: ", &[("z.txt", "Modified")]);
    fs.add_entry(Path::new(root), written("a.txt", 0));
    fs.emit_changed(Path::new(root), &["a.txt"]);
    draws_marks(cx, "recent: ", &[("a.txt", "Modified")]);
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("d.txt");
    wait_until(cx, &view, "filtered", |v| view_names(v) == ["d.txt"]);
    draws_marks(cx, "recent: ", &[("d.txt", "Created")]);
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_clock_alone_takes_the_git_slot_and_the_two_stay_together(cx: &mut TestAppContext) {
    let root = r"C:\repo";
    let fs = repository();
    fs.add_entry(Path::new(root), fresh("new.txt"));
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), root);
    wait_until(cx, &view, "repo", loaded(root));
    change(cx, |s| s.show_checkboxes = true);
    // A selection makes the checkboxes visible even when the mouse isn't over this row.
    cx.simulate_keystrokes("end");
    let git = [
        ("changed.txt", "Added"),
        ("new.txt", "Untracked"),
        ("src", "Added"),
    ];
    draws_marks(cx, "version: ", &git);
    assert!(view.read_with(cx, |v, _| v.recent_activity().is_none()));
    let ix = view.read_with(cx, |v, _| {
        view_names(v)
            .iter()
            .position(|name| name == "new.txt")
            .unwrap()
    });
    let clock = format!("recent-badge-{ix}");
    let version = format!("version-badge-{ix}");
    let check = format!("item-check-{ix}");
    let slot = bounds(cx, &version);
    change(cx, |s| {
        s.status_marks = false;
        s.recent_marks = true;
    });
    draws_marks(cx, "version: ", &[]);
    draws_marks(cx, "recent: ", &[("new.txt", "Created")]);
    assert_eq!(bounds(cx, &clock), slot);
    change(cx, |s| s.status_marks = true);
    draws_marks(cx, "version: ", &git);
    screen::connect(cx);
    let words = t!("recent_marks.created", time = "2026-01-01 00:00");
    for mode in [
        ViewMode::Details,
        ViewMode::List,
        ViewMode::Icons,
        ViewMode::Photos,
        ViewMode::Columns,
    ] {
        view.update(cx, |v, cx| {
            if mode == ViewMode::Icons {
                v.pick_icon_size(IconSize::SMALL, cx);
            } else {
                v.pick_view_mode(mode, cx);
            }
        });
        draws_marks(cx, "recent: ", &[("new.txt", "Created")]);
        let screen = screen::Screen::read(cx);
        assert!(
            screen.nodes().any(|node| {
                let label = node.label();
                label.contains("new")
                    && label.contains(&*words)
                    && label.contains(&*t!("version.untracked"))
            }),
            "{mode:?}"
        );
        let before = bounds(cx, &clock);
        let after = bounds(cx, &version);
        assert_eq!(before.center().y, after.center().y, "{mode:?}");
        assert!(before.right() <= after.left(), "{mode:?}");
        assert!(
            after.left() - before.right() <= crate::theme::s_6(),
            "{mode:?}"
        );
        let checkbox = bounds(cx, &check);
        assert!(
            checkbox.right() + crate::theme::s_6() <= before.left(),
            "{mode:?}"
        );
        assert!(scheduled(&view, cx));
    }
    change(cx, |s| s.recent_marks = false);
    draws_marks(cx, "recent: ", &[]);
    draws_marks(cx, "version: ", &git);
    assert!(view.read_with(cx, |v, _| v.recent_activity().is_none()));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn a_small_tile_wraps_cloud_below_the_clock_and_git_pair(cx: &mut TestAppContext) {
    const ONLINE_ONLY: u32 = 0x400 | 0x40_0000;
    let root = r"C:\repo";
    let fs = repository();
    let item = Entry::new("new.txt", EntryKind::File, 1, None, ONLINE_ONLY)
        .with_created(Some(SystemTime::now()));
    fs.add_entry(Path::new(root), item);
    let (view, cx) = setup(cx, fs, Arc::new(FakeShell::default()), root);
    wait_until(cx, &view, "repo", loaded(root));
    change(cx, |s| {
        s.show_checkboxes = true;
        s.recent_marks = true;
    });
    view.update(cx, |v, cx| v.pick_icon_size(IconSize::SMALL, cx));
    cx.simulate_keystrokes("end");
    let ix = view.read_with(cx, |v, _| {
        view_names(v)
            .iter()
            .position(|name| name == "new.txt")
            .unwrap()
    });
    draws_marks(
        cx,
        "version: ",
        &[
            ("changed.txt", "Added"),
            ("new.txt", "Untracked"),
            ("src", "Added"),
        ],
    );
    let check = bounds(cx, &format!("item-check-{ix}"));
    let clock = bounds(cx, &format!("recent-badge-{ix}"));
    let git = bounds(cx, &format!("version-badge-{ix}"));
    let cloud = bounds(cx, &format!("cloud-badge-{ix}"));
    assert!(clock.left() >= check.right() + crate::theme::s_6());
    assert_eq!(clock.top(), git.top());
    assert!(clock.right() <= git.left());
    assert!(cloud.top() >= git.bottom());
    assert_eq!(cloud.right(), git.right());
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn clocks_follow_the_listing_not_the_children_or_search_results(cx: &mut TestAppContext) {
    let root = r"C:\clocks";
    let fs = FakeFs::new();
    let old = SystemTime::now() - Duration::from_secs(3_600);
    let written = Entry::new("report.txt", EntryKind::File, 1, Some(old), 0);
    fs.insert_dir(root, vec![dir("folder"), written.clone()]);
    fs.insert_dir(r"C:\clocks\folder", vec![fresh("child.txt")]);
    let (view, cx) = setup(cx, fs.clone(), Arc::new(FakeShell::default()), root);
    wait_until(cx, &view, "root", loaded(root));
    wait_watcher(&fs, Path::new(root));
    change(cx, |s| {
        s.details_tree = true;
        s.recent_marks = true;
        s.status_marks = false;
    });
    draws_marks(cx, "recent: ", &[("report.txt", "Modified")]);
    cx.simulate_keystrokes("home right");
    wait_until(cx, &view, "expanded", |v| view_names(v).len() == 3);
    draws_marks(
        cx,
        "recent: ",
        &[("report.txt", "Modified"), ("child.txt", "Created")],
    );
    change(cx, |s| {
        s.recent_period.amount = 20u32.try_into().unwrap();
        s.recent_period.unit = RecentUnit::Minutes;
    });
    draws_marks(cx, "recent: ", &[("child.txt", "Created")]);
    // Same name, length and write time as the old file. Only its birth time changed.
    let reads = fs.listings_of(Path::new(root));
    fs.add_entry(
        Path::new(root),
        written.with_created(Some(SystemTime::now())),
    );
    fs.emit_changed(Path::new(root), &["report.txt"]);
    wait_until(cx, &view, "replacement", |v| {
        v.view().is_some_and(|rows| {
            rows.iter()
                .any(|e| &*e.name == "report.txt" && e.created.is_some())
        })
    });
    assert_eq!(fs.listings_of(Path::new(root)), reads);
    cx.dispatch_action(FocusFilter);
    cx.simulate_input("report");
    wait_until(cx, &view, "filtered", |v| view_names(v) == ["report.txt"]);
    draws_marks(cx, "recent: ", &[("report.txt", "Created")]);
    cx.dispatch_action(FocusSearch);
    wait_until(cx, &view, "hit", |v| final_hits(v).len() == 1);
    draws_marks(cx, "recent: ", &[]);
    assert!(view.read_with(cx, |v, _| v.recent_activity().is_none()));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn only_the_shown_panes_keep_a_deadline_in_each_window(cx: &mut TestAppContext) {
    let paths = [
        r"C:\a", r"C:\b", r"C:\c", r"C:\d", r"C:\e", r"C:\f", r"C:\g",
    ];
    let fs = FakeFs::new();
    for path in paths {
        fs.insert_dir(path, vec![fresh("new.txt")]);
    }
    let (ws, cx) = setup_workspace(cx, fs.clone(), paths[0]);
    cx.simulate_resize(gpui::size(gpui::px(1700.), gpui::px(900.)));
    let first = ws.update(cx, |ws, _| ws.active_view().clone());
    wait_until(cx, &first, "first", loaded(paths[0]));
    change(cx, |s| s.recent_marks = true);
    open_tabs(&ws, cx, &paths[1..5]);
    let tabs = ws.read_with(cx, |ws, _| ws.tab_views().cloned().collect::<Vec<_>>());
    assert_eq!(tabs.len(), 5);
    let (left, right) = super::tabs::split_to(&ws, cx, paths[5]);
    let services = Services {
        fs: fs.clone(),
        shell: Arc::new(FakeShell::default()),
        remotes: crate::remote_shell::test_remotes(),
    };
    let second = cx.add_window(move |window, cx| {
        Workspace::new(
            services,
            PathBuf::from(paths[6]),
            false,
            None,
            None,
            Instant::now(),
            window,
            cx,
        )
    });
    let other = second
        .update(cx, |ws, _, _| ws.active_view().clone())
        .unwrap();
    wait_until(cx, &other, "other window", loaded(paths[6]));
    cx.deactivate_window();
    cx.update(|_, cx| cx.set_global(ClockAdjusted));
    second.update(cx, |_, window, _| window.refresh()).unwrap();
    refresh(cx);
    for tab in &tabs[..4] {
        assert!(tab.read_with(cx, |v, _| v.recent_activity().is_none()));
    }
    for pane in [&left, &right, &other] {
        assert!(scheduled(pane, cx));
    }
    cx.simulate_visibility_change(gpui::WindowVisibility::Hidden);
    cx.run_until_parked();
    assert!(!scheduled(&left, cx) && !scheduled(&right, cx));
    assert!(scheduled(&other, cx));
    cx.simulate_visibility_change(gpui::WindowVisibility::Visible);
    cx.update(|window, _| window.activate_window());
    refresh(cx);
    assert!(scheduled(&left, cx) && scheduled(&right, cx));
    cx.simulate_keystrokes("ctrl-1");
    refresh(cx);
    assert!(scheduled(&first, cx));
    assert!(!scheduled(&left, cx) && !scheduled(&right, cx));
    // Keep the test's strong references while the tab and the other window close.
    ws.update_in(cx, |ws, window, cx| ws.close_tab(0, window, cx));
    refresh(cx);
    assert!(first.read_with(cx, |v, _| v.recent_activity().is_none()));
    let current = ws.update(cx, |ws, _| ws.active_view().clone());
    assert!(scheduled(&current, cx));
    open_home(cx, false);
    refresh(cx);
    assert!(!scheduled(&current, cx));
    assert!(scheduled(&other, cx));
    change(cx, |s| s.recent_marks = false);
    assert!(!scheduled(&other, cx));
    change(cx, |s| s.recent_marks = true);
    second.update(cx, |_, window, _| window.refresh()).unwrap();
    cx.run_until_parked();
    assert!(scheduled(&other, cx));
    second
        .update(cx, |_, window, _| window.remove_window())
        .unwrap();
    cx.run_until_parked();
    assert!(other.read_with(cx, |v, _| v.recent_activity().is_none()));
}

#[gpui::test]
#[cfg_attr(not(windows), ignore = "written with Windows paths")]
fn clocks_visit_a_screen_and_do_no_io_even_in_a_large_folder(cx: &mut TestAppContext) {
    let fs = FakeFs::new();
    let paths = [
        (r"C:\small", 1_000),
        (r"C:\medium", 10_000),
        (r"C:\large", 100_000),
    ];
    for (path, count) in paths {
        fs.insert_many(path, count);
        for name in ["file_000000.txt", "file_000001.txt", "file_000002.txt"] {
            fs.add_entry(Path::new(path), fresh(name));
        }
        // A fourth recent file, on the last screen, loses to the three on the first.
        let last = format!("file_{:06}.txt", count - 1);
        let older = SystemTime::now() - Duration::from_secs(300);
        fs.add_entry(
            Path::new(path),
            Entry::new(last, EntryKind::File, 1, Some(older), 0),
        );
    }
    let (view, cx) = setup(cx, fs.clone(), Arc::new(FakeShell::default()), paths[0].0);
    change(cx, |s| {
        s.status_marks = false;
        s.show_thumbnails = false;
    });
    for (path, count) in paths {
        let dir = Path::new(path);
        if path != paths[0].0 {
            view.update(cx, |v, cx| v.navigate(dir.to_path_buf(), NavKind::New, cx));
        }
        wait_until(cx, &view, "loaded", loaded(path));
        wait_watcher(&fs, dir);
        view.update(cx, |v, cx| v.pick_view_mode(ViewMode::Details, cx));
        refresh(cx);
        let io = || {
            let stats = fs
                .statted()
                .iter()
                .filter(|p| {
                    p.parent() == Some(dir) && p.extension().is_some_and(|ext| ext == "txt")
                })
                .count();
            (fs.listings_of(dir), stats, fs.watcher_count(dir))
        };
        let before = io();
        change(cx, |s| s.recent_marks = true);
        refresh(cx);
        let (visits, due) = view.read_with(cx, |v, _| v.recent_activity().unwrap());
        assert!(
            visits > 0 && visits < 150,
            "{visits} comparisons for {count} files"
        );
        assert!(due.is_some());
        cx.simulate_keystrokes("end");
        refresh(cx);
        assert!(!scheduled(&view, cx), "the first row is only measured");
        change(cx, |s| s.recent_limit = 4u32.try_into().unwrap());
        refresh(cx);
        assert!(
            scheduled(&view, cx),
            "the fourth most recent item is now marked"
        );
        change(cx, |s| s.recent_limit = 3u32.try_into().unwrap());
        refresh(cx);
        assert!(!scheduled(&view, cx));
        cx.simulate_keystrokes("home");
        refresh(cx);
        assert!(scheduled(&view, cx));
        change(cx, |s| s.recent_marks = false);
        draw(cx);
        assert_eq!(io(), before);
    }
}
