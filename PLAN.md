# PLAN

Continuous improvement goal: fix bugs, readability, refactors; behaviour changes need user approval.

## Approved changes (user decisions, 2026-12-09)

- [x] Copy Path copies plain paths, one per line (d486c3e)
- [x] Drag onto a folder: copy when the target is on another filesystem (st_dev), move otherwise
- [x] Remove "Reveal in File Manager" (file and disk-analyzer context menus)
- [ ] Enter confirms the permanent-delete dialog and the disk-analyzer trash/delete confirmation
- [ ] Config reload toast only for external edits, not the app's own saves
- [ ] config.toml: drop flat top-level keys; unknown keys are an error
- [ ] Delete the legacy settings.json migration
- [ ] Keyboard: Trash view (select, restore, delete, Empty Trash, Restore All)
- [ ] Keyboard: transfer drawer (pause, cancel, dismiss)
- [ ] Keyboard: disk analyzer (tree expand, treemap zoom, sort, filters, rescan)
- [ ] QuickLook video: audio playback (mute button, volume slider, M key)

- [ ] Ctrl+1–9 jumps to window tab N
- [ ] Settings categories: Ctrl+PageUp / Ctrl+PageDown
- [ ] Command palette: Group By: None / Type / Date Modified
- [ ] Archive drag into a folder: show the copy conflict prompt on a name clash

Declined: Menu / Shift+F10 context-menu key (stays mouse-only).

## Waiting on user

- PDF zoom keys in QuickLook
- Terminal resolution for Open Terminal, terminal scripts, Open With
- Open With keyboard path

## Blocked

- aso unreachable (DNS); deploy there when it resolves
