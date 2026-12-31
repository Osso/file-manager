//! Exercise the real window without opening a desktop window or writing user settings.
use crate::{
    app_assets::FileManagerAssets,
    theme,
    ui::{
        context_menu::ContextMenuTarget,
        modals::{ActiveModal, SettingsCategory},
        workspace::{Workspace, mark_secondary_process},
    },
};
use file_manager_core::{
    AccentPreset, AppSettings, ConfigLoadResult, DriveKind, GroupBy, IconStyle, InterfaceSize,
    KnownFolder, KnownFolderKind, Location, SavedPaneState, SavedWindow, ThemePreset, ViewMode,
    VolumeInfo,
};
use file_manager_platform::{LaunchIntent, UnmountedVolume};
use gpui_kit::{
    AnyWindowHandle, App, AppContext as _, Entity, ExternalPaths, FileDropEvent, Focusable,
    HeadlessAppContext, Pixels, PlatformInput, Role, Size, Window,
    base::Root,
    point, px, size,
    test::{TestQueryExt as _, TestWindowExt as _},
};
use std::{
    path::PathBuf,
    sync::Arc,
    time::{Duration, Instant},
};

struct Scene {
    app: HeadlessAppContext,
    window: AnyWindowHandle,
    workspace: Entity<Workspace>,
    directory: PathBuf,
}

impl Scene {
    fn open() -> Self {
        Self::open_sized(size(px(1180.), px(760.)))
    }

    fn open_sized(window_size: Size<Pixels>) -> Self {
        let directory = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("src");
        let mut config = fixture_config(&directory);
        let mut app = HeadlessAppContext::with_platform(
            Arc::new(gpui_renderer_wgpu::CosmicTextSystem::new("DM Sans")),
            Arc::new(FileManagerAssets),
            gpui_kit::platform::current_headless_renderer,
        );
        app.update(|cx| {
            gpui_kit::init(cx);
            gpui_widgets::input::bind_keys(cx);
            crate::shortcuts::install(&mut config, Default::default(), cx);
            mark_secondary_process(cx);
            theme::register_bundled_fonts(cx);
            theme::apply_theme(
                theme::resolve_palette(config.settings.theme, config.settings.accent, false),
                &config.settings,
                cx,
            );
        });
        let mut workspace = None;
        let intent = LaunchIntent::OpenLocation(directory.clone());
        let window = app
            .open_window(window_size, |window, cx| {
                window.set_rem_size(px(theme::effective_rem_size(&config.settings)));
                let view = cx.new(|cx| Workspace::new(config, false, intent, None, window, cx));
                workspace = Some(view.clone());
                cx.new(|cx| Root::new(view, window, cx))
            })
            .unwrap();
        let mut scene = Self {
            app,
            window: window.into(),
            workspace: workspace.unwrap(),
            directory,
        };
        scene.wait_for_listing();
        scene
    }

    fn update<T>(&mut self, f: impl FnOnce(&Entity<Workspace>, &mut Window, &mut App) -> T) -> T {
        self.app
            .update_window(self.window, |_, window, cx| f(&self.workspace, window, cx))
            .unwrap()
    }

    fn wait_for_listing(&mut self) {
        let start = Instant::now();
        loop {
            self.app.run_until_parked();
            if self
                .update(|ws, _, cx| ws.read(cx).active_tab().unwrap().model.pane.entries.len() >= 2)
            {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(5),
                "fixture listing did not load"
            );
            std::thread::sleep(Duration::from_millis(10));
        }
    }

    fn capture(&mut self, name: &str) -> image::RgbaImage {
        self.app.run_until_parked();
        self.update(|_, window, cx| window.render_frame(cx));
        let frame = self.app.capture_screenshot(self.window).unwrap();
        let out =
            PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("../../target/file-manager-renders");
        std::fs::create_dir_all(&out).unwrap();
        frame.save(out.join(format!("{name}.png"))).unwrap();
        frame
    }

    /// Files of another app, dragged over this window.
    fn drag_files(&mut self, event: FileDropEvent) {
        self.update(|_, window, cx| window.dispatch_event(PlatformInput::FileDrop(event), cx));
    }

    fn appearance(&mut self, preset: ThemePreset, scale: InterfaceSize) {
        self.change_settings(|settings| {
            settings.theme = preset;
            settings.interface_size = scale;
        });
    }

    /// In this window only: the actions that change settings also save them.
    fn change_settings(&mut self, change: impl FnOnce(&mut AppSettings)) {
        self.update(|ws, window, cx| {
            ws.update(cx, |ws, cx| {
                let mut settings = ws.settings.clone();
                change(&mut settings);
                ws.adopt_settings(Arc::new(settings), window, cx);
            })
        });
    }
}

fn fixture_config(path: &std::path::Path) -> ConfigLoadResult {
    ConfigLoadResult {
        settings: AppSettings {
            theme: ThemePreset::FilesDark,
            reduce_motion: true,
            accent: AccentPreset::FilesBlue,
            pinned_folders: vec![path.to_owned()],
            restore_tabs_on_startup: false,
            calculate_folder_sizes: false,
            default_view_mode: ViewMode::Details,
            ..Default::default()
        },
        effective_colors: Default::default(),
        theme_mode_override: None,
        theme_name: None,
        resolved_theme_path: None,
        notice: None,
        error: None,
        stamp: None,
    }
}

#[test]
fn toolbar_click_keeps_file_keys_and_renders_each_palette() {
    let mut scene = Scene::open();
    scene.update(|_, window, cx| window.press("home", cx));
    let rest = scene.capture("files_dark");
    scene.update(|_, window, cx| window.hover("toolbar-106", cx));
    let hover = scene.capture("hover");
    assert!(rest != hover);
    scene.update(|ws, window, cx| {
        window.click("toolbar-106", cx);
        assert!(ws.read(cx).context_menu.is_some());
    });
    scene.capture("group-menu");
    scene.update(|ws, window, cx| {
        // The first choice is highlighted; Type is under it.
        window.press("down", cx);
        window.press("enter", cx);
        let pane = &ws.read(cx).active_tab().unwrap().model.pane;
        assert_eq!(pane.group_by, GroupBy::Type);
        assert_eq!(pane.selection.cursor, Some(0));
        window.press("down", cx);
        let pane = &ws.read(cx).active_tab().unwrap().model.pane;
        assert_eq!(pane.selection.cursor, Some(1));
        assert!(pane.primary_selected_entry().is_some());
    });
    for preset in [
        ThemePreset::FilesLight,
        ThemePreset::ObsidianDark,
        ThemePreset::PiDark,
    ] {
        scene.appearance(preset, InterfaceSize::Normal);
        let frame = scene.capture(preset.as_toml_str());
        assert_ne!(frame.get_pixel(2, 2), rest.get_pixel(2, 2));
    }
    scene.update(|_, window, cx| window.click("grid", cx));
    scene.capture("grid");
}

#[test]
fn settings_open_from_the_sidebar_and_by_key_and_close_by_done_key_and_escape() {
    let mut scene = Scene::open();
    let settings_open = |ws: &Entity<Workspace>, cx: &App| {
        matches!(ws.read(cx).active_modal, Some(ActiveModal::Settings))
    };
    for (open_by_key, close) in [(false, "done"), (true, "ctrl-,"), (false, "escape")] {
        scene.update(|ws, window, cx| {
            if open_by_key {
                window.press("ctrl-,", cx);
            } else {
                window.click("sidebar-settings", cx);
            }
            assert!(settings_open(ws, cx));
        });
        scene.update(|ws, window, cx| {
            match close {
                "done" => window.click("settings-done", cx),
                key => window.press(key, cx),
            }
            assert!(!settings_open(ws, cx), "{close}");
        });
        // The list has the keys again.
        scene.update(|ws, window, cx| {
            window.press("home", cx);
            let pane = &ws.read(cx).active_tab().unwrap().model.pane;
            assert_eq!(pane.selection.cursor, Some(0), "{close}");
        });
    }
    scene.change_settings(|settings| settings.show_sidebar = false);
    scene.update(|ws, window, cx| {
        window.press("ctrl-,", cx);
        assert!(settings_open(ws, cx));
        ws.read(cx).settings_scroll().scroll_to_bottom();
    });
    scene.capture("settings-end");
}

#[test]
fn settings_cover_the_whole_window_wide_and_narrow() {
    for (name, width) in [("wide", 1180.), ("narrow", 500.)] {
        let mut scene = Scene::open_sized(size(px(width), px(760.)));
        scene.capture(&format!("sidebar-{name}"));
        scene.update(|_, window, cx| window.click("sidebar-settings", cx));
        scene.capture(&format!("settings-{name}"));
        scene.update(|ws, window, cx| {
            // The content reaches the window's edges: its top beside the pages, its left under them.
            let content = ws.read(cx).settings_scroll().bounds();
            let end = window.viewport_size();
            assert_eq!(
                content.bottom_right(),
                point(end.width, end.height),
                "{name}"
            );
            let (beside, under) = (content.top() == px(0.), content.left() == px(0.));
            assert_eq!((beside, under), (name == "wide", name == "narrow"));
        });
    }
}

#[test]
fn every_settings_page_renders_dark_and_light() {
    let mut scene = Scene::open();
    scene.change_settings(|settings| settings.pinned_folders = vec!["/tmp".into(), "/usr".into()]);
    scene.update(|ws, _, cx| ws.update(cx, |ws, cx| ws.open_settings_modal(cx)));
    let folders = [
        (KnownFolderKind::Desktop, "Desktop"),
        (KnownFolderKind::Downloads, "Downloads"),
    ]
    .map(|(kind, name)| KnownFolder {
        kind,
        name: name.into(),
        path: scene.directory.join(name),
    });
    let mut previous = None;
    for (theme, preset) in [
        ("dark", ThemePreset::FilesDark),
        ("light", ThemePreset::FilesLight),
    ] {
        scene.appearance(preset, InterfaceSize::Normal);
        for &page in SettingsCategory::ALL {
            scene.update(|ws, _, cx| {
                ws.update(cx, |ws, cx| {
                    ws.known_folders = folders.to_vec();
                    ws.set_settings_category(page, cx);
                })
            });
            let frame = scene.capture(&format!("page-{page:?}-{theme}"));
            assert!(previous.as_ref() != Some(&frame), "{page:?} {theme}");
            previous = Some(frame);
        }
    }
}

#[test]
fn sidebar_rows_render_dark_and_light_and_show_a_drop_target() {
    let mut scene = Scene::open();
    let here = scene.directory.clone();
    let folder = here.join("ui");
    // The desktop's file icons load in the background and would change a frame.
    scene.change_settings(|settings| {
        settings.icon_style = IconStyle::Minimal;
        settings.pinned_folders = vec![here.clone(), folder.clone(), "/missing".into()];
    });
    let drive = VolumeInfo {
        root_path: folder.clone(),
        short_name: "sda1".into(),
        label: "Backup".into(),
        file_system: "ext4".into(),
        kind: DriveKind::Removable,
        total_bytes: 476 << 30,
        free_bytes: 112 << 30,
        can_unmount: true,
    };
    let unmounted = |label: &str, locked| UnmountedVolume {
        device: "/dev/sdb1".into(),
        name: "sdb1".into(),
        label: label.into(),
        size_bytes: 100,
        locked,
    };
    for (theme, preset) in [
        ("dark", ThemePreset::FilesDark),
        ("light", ThemePreset::FilesLight),
    ] {
        scene.appearance(preset, InterfaceSize::Normal);
        scene.update(|ws, _, cx| {
            ws.update(cx, |ws, cx| {
                ws.known_folders = vec![KnownFolder {
                    kind: KnownFolderKind::Downloads,
                    name: "Downloads".into(),
                    path: folder.clone(),
                }];
                ws.gtk_bookmarks = vec![("A bookmark with a long name".into(), here.join("theme"))];
                ws.volumes = vec![drive.clone()];
                ws.unmounted_volumes = vec![
                    unmounted("Stick", false),
                    unmounted("Vault with a long name", true),
                ];
                cx.notify();
            })
        });
        let rest = scene.capture(&format!("sidebar-rows-{theme}"));
        let target = scene.update(|_, window, _| window.find(("sb-unpin", 1_usize)).bounds());
        scene.drag_files(FileDropEvent::Entered {
            position: target.center(),
            paths: ExternalPaths([PathBuf::from("/usr/lib/os-release")].into_iter().collect()),
        });
        let over = scene.capture(&format!("sidebar-drop-{theme}"));
        assert!(rest != over, "{theme}: the drop target is not marked");
        scene.drag_files(FileDropEvent::Exited);

        // Twice the size with the same used fraction: only the numbers differ.
        scene.update(|ws, _, cx| {
            ws.update(cx, |ws, cx| {
                ws.volumes[0].total_bytes *= 2;
                ws.volumes[0].free_bytes *= 2;
                cx.notify();
            })
        });
        let larger = scene.capture(&format!("sidebar-larger-drive-{theme}"));
        assert!(rest != larger, "{theme}: the drive size is not shown");
    }
    scene.appearance(ThemePreset::FilesLight, InterfaceSize::Biggest);
    scene.capture("sidebar-rows-biggest");
}

#[test]
fn open_window_changes_with_the_system_mode() {
    let mut scene = Scene::open();
    let directory = scene.directory.clone();
    let system_mode = |scene: &mut Scene, is_dark| {
        scene.update(|ws, _, cx| ws.update(cx, |ws, cx| ws.set_system_mode(is_dark, cx)))
    };
    // The desktop's file icons load in the background and would change a frame.
    scene.change_settings(|settings| {
        settings.icon_style = IconStyle::Minimal;
        settings.theme = ThemePreset::PiDark;
    });
    let pi_dark = scene.capture("pi-forced-dark");
    system_mode(&mut scene, true);
    system_mode(&mut scene, false);
    assert!(pi_dark == scene.capture("pi-forced-dark"));

    scene.appearance(ThemePreset::PiSystem, InterfaceSize::Normal);
    let light = scene.capture("pi-window-light");
    system_mode(&mut scene, true);
    assert!(pi_dark == scene.capture("pi-window-dark"));
    system_mode(&mut scene, false);
    assert!(light == scene.capture("pi-window-light"));

    scene.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            ws.open_new_folder_prompt(directory, window, cx)
        })
    });
    let dialog = scene.capture("pi-dialog-light");
    system_mode(&mut scene, true);
    assert!(dialog != scene.capture("pi-dialog-dark"));

    scene.update(|ws, _, cx| ws.update(cx, |ws, cx| ws.open_settings_modal(cx)));
    let settings = scene.capture("pi-settings-dark");
    system_mode(&mut scene, false);
    assert!(settings != scene.capture("pi-settings-light"));
}

#[test]
fn dialog_focus_menu_and_interface_size() {
    let mut scene = Scene::open();
    scene.update(|ws, window, cx| ws.update(cx, |ws, cx| ws.open_global_search(window, cx)));
    let focused = scene.capture("focus");
    scene.update(|ws, window, cx| {
        let input = ws
            .read(cx)
            .global_search
            .as_ref()
            .unwrap()
            .input
            .focus_handle(cx);
        assert!(input.is_focused(window));
        window.press("shift-tab", cx);
        assert!(!input.is_focused(window));
    });
    assert!(focused != scene.capture("blur"));
    let directory = scene.directory.clone();
    scene.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            ws.close_global_search(window, cx);
            ws.open_context_menu(
                point(px(380.), px(180.)),
                ContextMenuTarget::PaneBackground { directory },
                cx,
            );
        })
    });
    let menu = scene.capture("menu");
    scene.update(|ws, _, cx| ws.update(cx, Workspace::dismiss_context_menu));
    let bare = scene.capture("list");
    assert!(menu != bare);
    scene.update(|ws, _, cx| {
        ws.update(cx, |ws, cx| {
            ws.open_settings_modal(cx);
        });
    });
    assert!(bare != scene.capture("settings"));
    let mut previous = px(0.);
    for scale in InterfaceSize::ALL {
        scene.appearance(ThemePreset::FilesDark, scale);
        scene.capture(&format!("settings-{}", scale.as_toml_str()));
        let height = scene.update(|_, window, _| window.find("settings-done").bounds().size.height);
        assert!(height > previous);
        previous = height;
    }
    scene.appearance(ThemePreset::FilesLight, InterfaceSize::Normal);
    scene.update(|ws, _, cx| {
        ws.update(cx, |ws, cx| {
            ws.set_settings_category(SettingsCategory::Keybindings, cx)
        })
    });
    scene.capture("keybindings");
    scene.update(|ws, window, cx| {
        // The four pages, Done, then the search.
        for _ in 0..6 {
            window.press("tab", cx);
        }
        assert!(ws.read(cx).shortcuts_page.is_some());
    });
    scene.capture("keybindings-focus");
}

/// Agents and screen readers find rows by accessible name and role.
#[test]
fn rows_are_named_for_accessibility_in_each_view() {
    let mut scene = Scene::open();
    for mode in [ViewMode::Details, ViewMode::Compact, ViewMode::Grid] {
        scene.update(|ws, _, cx| {
            ws.update(cx, |ws, cx| {
                ws.active_tab_mut().unwrap().model.pane.view_mode = mode;
                cx.notify();
            })
        });
        scene.capture(&format!("accessible-{mode:?}"));
        scene.update(|_, window, _| {
            let row = window.find_by_label("main.rs");
            assert_eq!(row.role(), Some(Role::ListBoxOption), "{mode:?}");
        });
    }
}

/// A page zoomed wider than the card was cut at both sides, with no way to reach them.
#[test]
fn a_zoomed_pdf_page_pans_to_both_edges() {
    let mut scene = Scene::open();
    let mut page = image::RgbaImage::from_pixel(600, 800, image::Rgba([255, 255, 255, 255]));
    for y in 0..800 {
        for x in 0..12 {
            // BGRA, as the preview loader makes it.
            page.put_pixel(x, y, image::Rgba([0, 0, 255, 255]));
            page.put_pixel(599 - x, y, image::Rgba([255, 0, 0, 255]));
        }
    }
    scene.update(|ws, _, cx| {
        ws.update(cx, |ws, cx| {
            let pane = &mut ws.active_tab_mut().unwrap().model.pane;
            pane.selection.select_only(0);
            ws.quicklook_open = true;
            ws.preview_payload = crate::preview::PreviewPayload::Pdf {
                image: Arc::new(gpui_kit::RenderImage::new([image::Frame::new(page)])),
                page_index: 0,
                page_count: 1,
                page_width: 600,
                page_height: 800,
                loading_page: None,
            };
            ws.pdf_set_zoom(1.25, cx);
        })
    });
    let has = |frame: &image::RgbaImage, wanted: fn(&image::Rgba<u8>) -> bool| {
        let middle = frame.height() / 2;
        (0..frame.width()).any(|x| wanted(frame.get_pixel(x, middle)))
    };
    let red = |p: &image::Rgba<u8>| p[0] > 200 && p[1] < 60 && p[2] < 60;
    let blue = |p: &image::Rgba<u8>| p[2] > 200 && p[1] < 60 && p[0] < 60;
    let left = scene.capture("pdf-left");
    assert!(has(&left, red) && !has(&left, blue));
    for _ in 0..5 {
        scene.update(|_, window, cx| window.press("shift-right", cx));
    }
    let right = scene.capture("pdf-right");
    assert!(has(&right, blue) && !has(&right, red));
    for _ in 0..5 {
        scene.update(|_, window, cx| window.press("shift-left", cx));
    }
    assert!(has(&scene.capture("pdf-left-again"), red));
}

/// The pane filter hid the hit, and the item selected before stayed selected.
#[test]
fn revealing_a_hit_in_the_filtered_folder_selects_it() {
    let mut scene = Scene::open();
    let hit = scene.directory.join("theme.rs");
    let selected = scene.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            let pane = &mut ws.active_tab_mut().unwrap().model.pane;
            pane.set_quick_filter("render_tests".into());
            pane.selection.select_only(0);
            ws.reveal_search_hit_in_pane(&hit, window, cx);
            let pane = &ws.active_tab().unwrap().model.pane;
            pane.primary_selected_entry().map(|e| e.name.clone())
        })
    });
    assert_eq!(selected.as_deref(), Some("theme.rs"));
}

/// The folder watch starts on a worker: a change made outside still shows.
#[test]
fn a_file_made_outside_shows_in_the_open_folder() {
    let root = std::env::temp_dir().join(format!("fm-watch-{}", std::process::id()));
    std::fs::create_dir_all(&root).unwrap();
    let mut scene = Scene::open();
    let shown = root.clone();
    scene.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            ws.navigate_pane(Location::local(shown), window, cx)
        })
    });
    let start = Instant::now();
    let mut made = 0;
    let listed = loop {
        scene.app.run_until_parked();
        // Made again and again: the watch starts at a time the test does not see.
        std::fs::write(root.join(format!("{made}.txt")), b"x").unwrap();
        made += 1;
        std::thread::sleep(Duration::from_millis(100));
        let listed = scene.update(|ws, _, cx| {
            let pane = &ws.read(cx).active_tab().unwrap().model.pane;
            pane.location == Location::local(&root) && pane.entries.len() >= 5
        });
        if listed || start.elapsed() > Duration::from_secs(10) {
            break listed;
        }
    };
    std::fs::remove_dir_all(&root).unwrap();
    assert!(listed);
}

/// A start without the drive replaced the saved folder by its parent for good.
#[test]
fn a_restored_tab_keeps_its_missing_folder_until_it_goes_elsewhere() {
    let mut scene = Scene::open();
    let parent = Location::local(&scene.directory);
    let missing = Location::local(scene.directory.join("not-mounted/photos"));
    let saved = SavedWindow {
        active_tab_index: 0,
        tabs: vec![SavedPaneState {
            location: missing.clone(),
            view_mode: ViewMode::Details,
            sort: Default::default(),
            show_hidden: false,
            group_by: GroupBy::None,
        }],
        window: None,
    };
    let (shown, kept, after) = scene.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            ws.tabs.clear();
            ws.restore_tabs_from_session(saved, window, cx);
            let shown = ws.active_tab().unwrap().model.pane.location.clone();
            let kept = ws.saved_tabs()[0].location.clone();
            ws.navigate_pane(Location::home(), window, cx);
            (shown, kept, ws.saved_tabs()[0].location.clone())
        })
    });
    assert_eq!((shown, kept), (parent, missing));
    assert_eq!(after, Location::home());
}

#[test]
fn ctrl_page_keys_step_through_the_sidebar_and_leave_the_analyzer() {
    let mut scene = Scene::open_sized(size(px(900.), px(240.)));
    let here = scene.directory.clone();
    let places = [here.join("ui"), here.join("theme"), here.join("shortcuts")];
    scene.change_settings(|settings| settings.pinned_folders = places.to_vec());
    scene.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            ws.known_folders = Vec::new();
            ws.gtk_bookmarks = Vec::new();
            ws.volumes = Vec::new();
            ws.unmounted_volumes = vec![UnmountedVolume {
                device: "/dev/sdb1".into(),
                name: "sdb1".into(),
                label: "Stick".into(),
                size_bytes: 100,
                locked: false,
            }];
            ws.navigate_pane(Location::home(), window, cx);
        })
    });
    let mut press = |key: &str| {
        scene.app.run_until_parked();
        scene.update(|_, window, cx| window.press(key, cx));
        scene.app.run_until_parked();
        scene.update(|ws, window, cx| {
            window.render_frame(cx);
            let ws = ws.read(cx);
            let location = ws.active_tab().unwrap().model.pane.location.clone();
            (location, ws.tabs.len(), ws.sidebar_scroll.offset().y)
        })
    };
    let pin = |i: usize| Location::local(&places[i]);

    let (at, tabs, top) = press("ctrl-pagedown");
    assert_eq!((at, tabs, top), (Location::Trash, 1, px(0.)));
    assert_eq!(press("ctrl-pagedown").0, pin(0));
    assert_eq!(press("ctrl-pagedown").0, pin(1));
    let (at, _, scrolled) = press("ctrl-pagedown");
    assert_eq!(at, pin(2));
    assert!(scrolled < px(0.), "the marked row is out of view");
    // The drive that is not mounted is passed over, and the end leads back to the top.
    let (at, _, top) = press("ctrl-pagedown");
    assert_eq!(at, Location::home());
    assert!(top > scrolled, "the marked row is out of view");
    assert_eq!(press("ctrl-pageup").0, pin(2));

    // In a text field too.
    press("/");
    assert_eq!(press("ctrl-pageup").0, pin(1));

    // Settings keep the keys for their pages.
    press("ctrl-,");
    assert_eq!(press("ctrl-pagedown").0, pin(1));
    press("escape");

    scene.update(|ws, window, cx| {
        ws.update(cx, |ws, cx| {
            ws.open_new_tab(Location::DiskAnalyzer, window, cx)
        })
    });
    scene.update(|_, window, cx| window.press("ctrl-pagedown", cx));
    let at = scene.update(|ws, _, cx| {
        let tab = ws.read(cx).active_tab().unwrap();
        tab.model.pane.location.clone()
    });
    assert_eq!(at, Location::home());
}
