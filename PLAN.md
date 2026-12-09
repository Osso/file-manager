# PLAN

Continuous improvement goal: fix bugs, readability, refactors; behaviour changes need user approval.

## Approved changes (user decisions, 2026-12-09)

- [x] Copy Path copies plain paths, one per line (d486c3e)
- [x] Drag onto a folder: copy when the target is on another filesystem (st_dev), move otherwise
- [ ] Remove "Reveal in File Manager" (file and disk-analyzer context menus)
- [ ] Enter confirms the permanent-delete dialog and the disk-analyzer trash/delete confirmation
- [ ] Config reload toast only for external edits, not the app's own saves
- [ ] config.toml: drop flat top-level keys; unknown keys are an error
- [ ] Delete the legacy settings.json migration
- [ ] Keyboard: Trash view (select, restore, delete, Empty Trash, Restore All)
- [ ] Keyboard: transfer drawer (pause, cancel, dismiss)
- [ ] Keyboard: disk analyzer (tree expand, treemap zoom, sort, filters, rescan)
- [ ] QuickLook video: audio playback (mute button, volume slider, M key)

Declined: Menu / Shift+F10 context-menu key (stays mouse-only).

## Waiting on user

- Archive drag: name clash handling when dragging out of an open archive
- PDF zoom keys in QuickLook
- Terminal resolution for Open Terminal, terminal scripts, Open With
- Settings category keys (Ctrl+Tab)
- Group By palette entries
- Open With keyboard path

## Blocked

- aso unreachable (DNS); deploy there when it resolves
