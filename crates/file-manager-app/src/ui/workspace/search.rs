//! Global search and search service controls.

use super::*;

impl Workspace {
    // --- Phase 3: Global Search (Ctrl+K), Background Folder Sizes & MFT Service Controls ---

    pub fn open_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.active_modal = None;
        self.modal_subs.clear();
        self.bulk_rename = None;
        self.bulk_rename_subs.clear();
        self.command_palette = None;
        self.command_palette_subs.clear();
        self.refresh_service_status(cx);

        let active_folder = self
            .active_tab()
            .and_then(|t| t.model.pane.location.as_local_path())
            .map(|p| p.to_path_buf());
        let initial_scope = if self.service_install_state == IndexServiceInstallState::Running
            && self.settings.use_mft_service
        {
            SearchScope::Global
        } else if let Some(ref dir) = active_folder {
            SearchScope::Folder(dir.clone())
        } else {
            SearchScope::Global
        };

        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Search files... (ext:rs;toml, size:>10mb, dir:, !target, /regex/)")
        });
        input.update(cx, |s, cx| s.focus(window, cx));

        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let query = state.read(cx).value().to_string();
                    this.schedule_global_search(query, window, cx);
                }
                InputEvent::PressEnter { secondary, shift } => {
                    if *shift || *secondary {
                        this.open_global_search_in_tab(window, cx);
                    } else {
                        this.open_global_search_selected(window, cx);
                    }
                }
                _ => {}
            },
        );

        self.global_search_subs = vec![sub];
        self.global_search = Some(GlobalSearchState {
            input,
            scroll_handle: UniformListScrollHandle::new(),
            scope: initial_scope,
            active_folder,
            query_text: String::new(),
            results: Vec::new(),
            total_matches: 0,
            elapsed_ms: 0,
            from_mft: false,
            truncated: false,
            searching: false,
            selected_idx: 0,
            generation: 0,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        });
        cx.notify();
    }

    pub fn close_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(gs) = self.global_search.take() {
            gs.cancel_flag.store(true, Ordering::Relaxed);
            self.global_search_subs.clear();
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub fn set_global_search_scope(&mut self, scope: SearchScope, cx: &mut Context<Self>) {
        let query = {
            let Some(gs) = self.global_search.as_mut() else {
                return;
            };
            if gs.scope == scope {
                return;
            }
            gs.scope = scope;
            gs.query_text.clone()
        };
        self.dispatch_global_search_now(query, cx);
    }

    fn schedule_global_search(
        &mut self,
        query: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let generation = {
            let Some(gs) = self.global_search.as_mut() else {
                return;
            };
            gs.cancel_flag.store(true, Ordering::Relaxed);
            gs.generation = gs.generation.wrapping_add(1);
            gs.query_text = query.clone();
            if query.trim().is_empty() {
                gs.results.clear();
                gs.total_matches = 0;
                gs.searching = false;
                cx.notify();
                return;
            }
            gs.searching = true;
            gs.generation
        };
        cx.notify();

        let delay_ms = if self.service_install_state == IndexServiceInstallState::Running
            && self.settings.use_mft_service
        {
            35
        } else {
            140
        };
        cx.spawn_in(window, async move |weak, cx| {
            smol_sleep(Duration::from_millis(delay_ms)).await;
            let _ = weak.update_in(cx, |this, _window, cx| {
                let matches_gen = this
                    .global_search
                    .as_ref()
                    .is_some_and(|gs| gs.generation == generation);
                if matches_gen {
                    this.dispatch_global_search_now(query, cx);
                }
            });
        })
        .detach();
    }

    fn dispatch_global_search_now(&mut self, query: String, cx: &mut Context<Self>) {
        let (scope, generation, cancel) = {
            let Some(gs) = self.global_search.as_mut() else {
                return;
            };
            gs.cancel_flag.store(true, Ordering::Relaxed);
            if query.trim().is_empty() {
                gs.results.clear();
                gs.total_matches = 0;
                gs.searching = false;
                cx.notify();
                return;
            }
            gs.generation = gs.generation.wrapping_add(1);
            let cancel = Arc::new(AtomicBool::new(false));
            gs.cancel_flag = Arc::clone(&cancel);
            gs.searching = true;
            (gs.scope.clone(), gs.generation, cancel)
        };
        let use_mft = self.settings.use_mft_service;
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let outcome = tokio::task::spawn_blocking(move || {
                execute_search(&query, &scope, use_mft, 400, &cancel)
            })
            .await
            .unwrap_or_else(|e| Err(format!("Search worker failed: {e}")));
            let _ = tx.unbounded_send(BgEvent::GlobalSearchReady {
                generation,
                outcome,
            });
        });
        cx.notify();
    }

    pub fn move_global_search_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(gs) = self.global_search.as_mut() else {
            return;
        };
        let total = gs.results.len();
        if total == 0 {
            return;
        }
        let next = gs
            .selected_idx
            .saturating_add_signed(delta)
            .min(total.saturating_sub(1));
        if next != gs.selected_idx {
            gs.selected_idx = next;
            gs.scroll_handle
                .scroll_to_item(next, ScrollStrategy::Nearest);
            cx.notify();
        }
    }

    pub fn open_global_search_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self.global_search.as_ref().and_then(|gs| {
            let entry = gs.results.get(gs.selected_idx)?;
            Some((entry.location.clone(), entry.is_dir()))
        });
        if let Some((loc, is_dir)) = target {
            self.close_global_search(window, cx);
            self.open_location_or_file(loc, is_dir, window, cx);
        }
    }

    pub fn open_global_search_in_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let req = self.global_search.as_ref().and_then(|gs| {
            let q = gs.query_text.trim();
            if q.is_empty() {
                None
            } else {
                Some(Location::Search {
                    query: q.to_string(),
                    scope: gs.scope.clone(),
                })
            }
        });
        if let Some(loc) = req {
            self.close_global_search(window, cx);
            if self.settings.show_tabs {
                self.open_new_tab(loc, window, cx);
            } else {
                self.navigate_pane(loc, window, cx);
            }
        }
    }

    pub fn reveal_search_hit_in_pane(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let parent = path
            .parent()
            .map(Location::local)
            .unwrap_or_else(Location::home);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
        self.close_global_search(window, cx);
        if let Some(tab) = self.active_tab_mut() {
            tab.model.pane.pending_select_name = name;
        }
        self.navigate_pane(parent, window, cx);
    }

    pub fn refresh_service_status(&mut self, _cx: &mut Context<Self>) {
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let (install_state, live_status) = tokio::task::spawn_blocking(|| {
                let install = query_service_install_state();
                let live = if install == IndexServiceInstallState::Running {
                    query_live_service_status()
                } else {
                    None
                };
                (install, live)
            })
            .await
            .unwrap_or((IndexServiceInstallState::Unavailable, None));
            let _ = tx.unbounded_send(BgEvent::ServiceStatusReady {
                install_state,
                live_status,
            });
        });
    }

    fn run_service_action<F>(&mut self, action: F, cx: &mut Context<Self>)
    where
        F: FnOnce() -> Result<String, String> + Send + 'static,
    {
        if self.service_busy {
            return;
        }
        self.service_busy = true;
        cx.notify();
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let (result, install_state, live_status) = tokio::task::spawn_blocking(move || {
                let res = action();
                let install = query_service_install_state();
                let live = if install == IndexServiceInstallState::Running {
                    query_live_service_status()
                } else {
                    None
                };
                (res, install, live)
            })
            .await
            .unwrap_or_else(|e| {
                (
                    Err(format!("Service worker failed: {e}")),
                    query_service_install_state(),
                    None,
                )
            });
            let _ = tx.unbounded_send(BgEvent::ServiceActionFinished {
                result,
                install_state,
                live_status,
            });
        });
    }

    pub fn install_mft_service(&mut self, cx: &mut Context<Self>) {
        self.run_service_action(
            || {
                install_service_elevated()?;
                Ok("Installed and started File Manager NTFS MFT Index Service".to_string())
            },
            cx,
        );
    }

    pub fn start_mft_service(&mut self, cx: &mut Context<Self>) {
        self.run_service_action(
            || {
                start_service_elevated()?;
                Ok("Started File Manager NTFS MFT Index Service".to_string())
            },
            cx,
        );
    }

    pub fn uninstall_mft_service(&mut self, cx: &mut Context<Self>) {
        self.run_service_action(
            || {
                uninstall_service_elevated()?;
                Ok("Uninstalled File Manager NTFS MFT Index Service".to_string())
            },
            cx,
        );
    }

    pub fn rebuild_mft_index(&mut self, cx: &mut Context<Self>) {
        self.folder_size_cache.clear();
        self.run_service_action(
            || {
                rebuild_index_via_service()?;
                Ok("Rebuilding NTFS $MFT index in background...".to_string())
            },
            cx,
        );
    }

    pub fn toggle_use_mft_service(&mut self, cx: &mut Context<Self>) {
        self.settings.use_mft_service = !self.settings.use_mft_service;
        let _ = self.settings.save();
        cx.notify();
    }

    pub fn toggle_calculate_folder_sizes(&mut self, cx: &mut Context<Self>) {
        self.settings.calculate_folder_sizes = !self.settings.calculate_folder_sizes;
        let _ = self.settings.save();
        if self.settings.calculate_folder_sizes {
            self.refresh_visible_panes(cx);
        }
        cx.notify();
    }
}
