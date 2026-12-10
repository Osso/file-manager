//! Command palette state and execution.

use super::*;

impl Workspace {
    pub fn open_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.context_menu = None;
        self.quicklook_open = false;
        self.stop_video_playback();
        self.active_modal = None;
        self.modal_subs.clear();
        self.drop_global_search();
        self.bulk_rename = None;
        self.bulk_rename_subs.clear();

        let input = cx.new(|cx| {
            InputState::new(window, cx)
                .placeholder("Type a command... (search, rename, zip, theme)")
        });
        input.update(cx, |s, cx| s.focus(window, cx));

        let sub = cx.subscribe_in(
            &input,
            window,
            |this, state, ev: &InputEvent, window, cx| match ev {
                InputEvent::Change => {
                    let q = state.read(cx).value().to_string();
                    if let Some(cp) = this.command_palette.as_mut() {
                        cp.query = q;
                        cp.selected_idx = 0;
                        cp.scroll.set_offset(gpui_kit::Point::default());
                        cx.notify();
                    }
                }
                InputEvent::PressEnter { .. } => {
                    this.execute_selected_palette_command(window, cx);
                }
                _ => {}
            },
        );

        self.command_palette_subs = vec![sub];
        self.command_palette = Some(CommandPaletteState {
            input,
            query: String::new(),
            selected_idx: 0,
            scroll: ScrollHandle::new(),
        });
        cx.notify();
    }

    pub fn close_command_palette(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.command_palette.take().is_some() {
            self.command_palette_subs.clear();
            self.focus_handle.focus(window, cx);
            cx.notify();
        }
    }

    pub fn move_command_palette_selection(&mut self, delta: isize, cx: &mut Context<Self>) {
        let Some(cp) = self.command_palette.as_mut() else {
            return;
        };
        let total =
            filtered_palette_items(&cp.query, &self.volumes, &self.locked_luks_volumes).len();
        if total == 0 {
            return;
        }
        let next = cp
            .selected_idx
            .saturating_add_signed(delta)
            .min(total.saturating_sub(1));
        if next != cp.selected_idx {
            cp.selected_idx = next;
            cp.scroll.scroll_to_item(next);
            cx.notify();
        }
    }

    fn execute_selected_palette_command(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cmd_opt = self.command_palette.as_ref().and_then(|cp| {
            let items = filtered_palette_items(&cp.query, &self.volumes, &self.locked_luks_volumes);
            let idx = cp.selected_idx.min(items.len().saturating_sub(1));
            items.get(idx).map(|i| i.cmd.clone())
        });
        self.close_command_palette(window, cx);
        if let Some(cmd) = cmd_opt {
            execute_palette_command(self, cmd, window, cx);
        }
    }
}
