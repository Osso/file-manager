//! Global search.

use super::*;

impl Workspace {
    pub fn open_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.active_modal = None;
        self.modal_subs.clear();
        self.drop_global_search();
        self.bulk_rename = None;
        self.bulk_rename_subs.clear();
        self.command_palette = None;
        self.command_palette_subs.clear();

        let active_folder = self
            .active_tab()
            .and_then(|t| t.model.pane.location.as_local_path())
            .map(|p| p.to_path_buf());
        let initial_scope = active_folder
            .clone()
            .map_or(SearchScope::Global, SearchScope::Folder);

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
            total_text: String::new(),
            elapsed_ms: 0,
            truncated: false,
            unreadable_note: None,
            searching: false,
            selected_idx: 0,
            generation: self.global_search_generation,
            cancel_flag: Arc::new(AtomicBool::new(false)),
        });
        cx.notify();
    }

    pub fn close_global_search(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.drop_global_search() {
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    /// Stops the running search and forgets the overlay. Returns whether one was open.
    pub(super) fn drop_global_search(&mut self) -> bool {
        let Some(gs) = self.global_search.take() else {
            return false;
        };
        gs.cancel_flag.store(true, Ordering::Relaxed);
        // The next overlay starts past it, so a result still on its way for this one is dropped.
        self.global_search_generation = gs.generation.wrapping_add(1);
        self.global_search_subs.clear();
        true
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

    /// Switches between Everywhere and the folder the search was opened from.
    pub fn toggle_global_search_scope(&mut self, cx: &mut Context<Self>) {
        let Some(gs) = self.global_search.as_ref() else {
            return;
        };
        let scope = match (&gs.scope, &gs.active_folder) {
            (SearchScope::Global, Some(dir)) => SearchScope::Folder(dir.clone()),
            _ => SearchScope::Global,
        };
        self.set_global_search_scope(scope, cx);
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
                gs.total_text.clear();
                gs.searching = false;
                cx.notify();
                return;
            }
            gs.searching = true;
            gs.generation
        };
        cx.notify();

        cx.spawn_in(window, async move |weak, cx| {
            smol_sleep(Duration::from_millis(140)).await;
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
                gs.total_text.clear();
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
        let tx = self.bg_tx.clone();
        tokio_runtime().spawn(async move {
            let outcome =
                tokio::task::spawn_blocking(move || execute_search(&query, &scope, 400, &cancel))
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

    /// The highlighted hit, or `None` while a search runs: the list still shows the results of
    /// the query before, which Enter must not open.
    fn global_search_selected_hit(&self) -> Option<&FileEntry> {
        let gs = self.global_search.as_ref()?;
        if gs.searching {
            return None;
        }
        gs.results.get(gs.selected_idx)
    }

    pub fn open_global_search_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let target = self
            .global_search_selected_hit()
            .map(|entry| (entry.location.clone(), entry.is_dir()));
        if let Some((loc, is_dir)) = target {
            self.close_global_search(window, cx);
            self.open_location_or_file(loc, is_dir, window, cx);
        }
    }

    /// A click highlights hit `idx`; a plain double-click opens it.
    pub fn click_global_search_row(
        &mut self,
        idx: usize,
        ev: &MouseDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if let Some(gs) = self.global_search.as_mut() {
            gs.selected_idx = idx;
        }
        // Through the highlight, so a row of the query before is not opened while
        // the new search runs (as with Enter).
        if ev.click_count >= 2 && !ev.modifiers.shift && !ev.modifiers.control {
            self.open_global_search_selected(window, cx);
        } else {
            cx.notify();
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
            self.show_location(loc, None, window, cx);
        }
    }

    /// Alt+Enter: shows the highlighted hit in its folder.
    pub fn reveal_global_search_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let path = self
            .global_search_selected_hit()
            .and_then(|entry| entry.location.as_local_path())
            .map(Path::to_path_buf);
        if let Some(path) = path {
            self.reveal_search_hit_in_pane(&path, window, cx);
        }
    }

    pub fn reveal_search_hit_in_pane(
        &mut self,
        path: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (parent, name) = parent_selecting(path);
        self.close_global_search(window, cx);
        self.navigate_pane_selecting(parent, name, window, cx);
    }

    pub fn toggle_calculate_folder_sizes(&mut self, cx: &mut Context<Self>) {
        self.settings.calculate_folder_sizes = !self.settings.calculate_folder_sizes;
        self.save_settings(cx);
        self.apply_calculate_folder_sizes(cx);
        cx.notify();
    }

    /// Starts folder sizes in the shown pane, or stops the running ones.
    pub(super) fn apply_calculate_folder_sizes(&mut self, cx: &mut Context<Self>) {
        if self.settings.calculate_folder_sizes {
            self.refresh_visible_panes(cx);
        } else {
            self.cancel_folder_size_jobs();
        }
    }
}
