//! Sidebar ordering, visibility, Quick Access and pinned folder settings.

use super::{AppSettings, SidebarSection};
use crate::entry::{KnownFolder, KnownFolderKind};
use std::path::{Path, PathBuf};

/// Where `path` is after `moves`, by the deepest `old` at or above it; `None` when it stayed.
fn path_after_moves(path: &Path, moves: &[(PathBuf, PathBuf)]) -> Option<PathBuf> {
    let (old, new) = moves
        .iter()
        .filter(|(old, _)| path.starts_with(old))
        .max_by_key(|(old, _)| old.components().count())?;
    let rest = path.strip_prefix(old).ok()?;
    // `join("")` would add a trailing `/` to the moved folder itself.
    Some(if rest.as_os_str().is_empty() {
        new.clone()
    } else {
        new.join(rest)
    })
}

impl AppSettings {
    /// Pins a folder to the sidebar and Favorites, assigning it a free jump key. Returns
    /// `false` when it is already pinned.
    pub fn pin_folder(&mut self, path: PathBuf) -> bool {
        if self.pinned_folders.iter().any(|p| p == &path) {
            return false;
        }
        self.pinned_folders.push(path.clone());
        self.assign_favorite_key(&path);
        true
    }

    /// Removes a pinned folder from the sidebar and Favorites.
    pub fn unpin_folder(&mut self, path: &std::path::Path) -> bool {
        let before = self.pinned_folders.len();
        self.pinned_folders.retain(|p| p != path);
        self.favorite_keys.retain(|_, p| p != path);
        self.pinned_folders.len() != before
    }

    /// Rewrites each pin at or under an `old` of `moves` to the matching path under its
    /// `new`, after the app itself renamed or moved those `(old, new)` pairs; the pin's
    /// Favorites key follows it. Each pin is rewritten once against all pairs (the deepest
    /// `old` above it wins), so chained renames (`x`→`xx`, `xx`→`xxxx`) or a swap move each
    /// pin with its own folder. Returns `true` when any pin changed. A sibling sharing a
    /// name prefix (`/a/pin` vs `/a/pin2`) is not under `old` and stays. Metadata only:
    /// callers save settings.
    pub fn rewrite_pinned_after_moves(&mut self, moves: &[(PathBuf, PathBuf)]) -> bool {
        let moved = |path: &Path| path_after_moves(path, moves);
        // A folder merged into one that is pinned itself: that pin and its key stay the only ones.
        let staying: Vec<PathBuf> = self
            .pinned_folders
            .iter()
            .filter(|pin| moved(pin).is_none())
            .cloned()
            .collect();
        let joins_a_pin = |path: &Path| moved(path).is_some_and(|new| staying.contains(&new));
        self.favorite_keys.retain(|_, path| !joins_a_pin(path));
        let before = self.pinned_folders.len();
        self.pinned_folders.retain(|path| !joins_a_pin(path));
        let mut changed = self.pinned_folders.len() != before;
        for pinned in &mut self.pinned_folders {
            if let Some(path) = moved(pinned) {
                *pinned = path;
                changed = true;
            }
        }
        if !changed {
            return false;
        }
        for path in self.favorite_keys.values_mut() {
            if let Some(moved_path) = moved(path) {
                *path = moved_path;
            }
        }
        true
    }

    /// Unpins the folders whose path is not UTF-8 (config.toml, UTF-8 text, would save them
    /// with the bad bytes replaced, a path that does not exist) and returns them.
    pub fn unpin_non_utf8_folders(&mut self) -> Vec<PathBuf> {
        let unstorable: Vec<PathBuf> = self
            .pinned_folders
            .iter()
            .filter(|p| p.to_str().is_none())
            .cloned()
            .collect();
        for path in &unstorable {
            self.unpin_folder(path);
        }
        unstorable
    }

    /// Removes every pin at or under `gone` (the app trashed or deleted that folder),
    /// and its Favorites key. Returns `true` when any pin was removed. Metadata only:
    /// callers save settings.
    pub fn remove_pinned_at_or_under(&mut self, gone: &Path) -> bool {
        let before = self.pinned_folders.len();
        self.pinned_folders.retain(|p| !p.starts_with(gone));
        if self.pinned_folders.len() == before {
            return false;
        }
        self.favorite_keys.retain(|_, p| !p.starts_with(gone));
        true
    }

    /// Jump key of a pinned folder in the Favorites modal.
    pub fn favorite_key(&self, path: &Path) -> Option<char> {
        self.favorite_keys
            .iter()
            .find(|(_, p)| p.as_path() == path)
            .map(|(key, _)| *key)
    }

    /// Pinned folder bound to `key` in the Favorites modal.
    pub fn favorite_for_key(&self, key: char) -> Option<&Path> {
        self.favorite_keys.get(&key).map(PathBuf::as_path)
    }

    /// Drops keys of folders that are not pinned and gives every pinned folder a key. Returns
    /// the dropped keys.
    pub fn normalize_favorite_keys(&mut self) -> Vec<char> {
        let pinned = &self.pinned_folders;
        let mut dropped = Vec::new();
        self.favorite_keys.retain(|key, p| {
            let keep = pinned.contains(p);
            if !keep {
                dropped.push(*key);
            }
            keep
        });
        for path in self.pinned_folders.clone() {
            self.assign_favorite_key(&path);
        }
        dropped
    }

    /// Binds the first free character of the folder name, then the first free letter or digit.
    fn assign_favorite_key(&mut self, path: &Path) {
        if self.favorite_key(path).is_some() {
            return;
        }
        let name = path
            .file_name()
            .map(|n| n.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let fallback = ('a'..='z').chain('0'..='9');
        let free = name
            .chars()
            .filter(char::is_ascii_alphanumeric)
            .chain(fallback)
            .find(|key| !self.favorite_keys.contains_key(key));
        if let Some(key) = free {
            self.favorite_keys.insert(key, path.to_path_buf());
        }
    }

    /// Returns `true` when `kind` is visible in Quick Access.
    pub fn is_quick_access_visible(&self, kind: KnownFolderKind) -> bool {
        !self.hidden_quick_access.contains(&kind)
    }

    /// Hides a standard Quick Access folder (e.g. Pictures, Music, Videos).
    pub fn hide_quick_access(&mut self, kind: KnownFolderKind) -> bool {
        if self.hidden_quick_access.contains(&kind) {
            return false;
        }
        self.hidden_quick_access.push(kind);
        true
    }

    /// Toggles visibility of a standard Quick Access folder.
    pub fn toggle_quick_access(&mut self, kind: KnownFolderKind) {
        if let Some(pos) = self.hidden_quick_access.iter().position(|k| *k == kind) {
            self.hidden_quick_access.remove(pos);
        } else {
            self.hidden_quick_access.push(kind);
        }
    }

    /// Returns `available` Quick Access folders ordered according to `quick_access_order`,
    /// appending any remaining folders in their natural discovery order.
    pub fn ordered_quick_access(&self, available: &[KnownFolder]) -> Vec<KnownFolder> {
        let mut out = Vec::with_capacity(available.len());
        for &kind in &self.quick_access_order {
            if let Some(folder) = available.iter().find(|f| f.kind == kind)
                && !out
                    .iter()
                    .any(|existing: &KnownFolder| existing.kind == kind)
            {
                out.push(folder.clone());
            }
        }
        for folder in available {
            if !out.iter().any(|existing| existing.kind == folder.kind) {
                out.push(folder.clone());
            }
        }
        out
    }

    /// Reorders Quick Access by dragging `from` onto `to`.
    pub fn reorder_quick_access(
        &mut self,
        from: KnownFolderKind,
        to: KnownFolderKind,
        available: &[KnownFolder],
    ) -> bool {
        if from == to {
            return false;
        }
        let mut order: Vec<KnownFolderKind> = self
            .ordered_quick_access(available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        let (Some(from_idx), Some(to_idx)) = (
            order.iter().position(|k| *k == from),
            order.iter().position(|k| *k == to),
        ) else {
            return false;
        };
        let item = order.remove(from_idx);
        order.insert(to_idx, item);
        // Reinsert absent folders in saved order so each keeps its slot.
        for (slot, &kind) in self.quick_access_order.iter().enumerate() {
            if !order.contains(&kind) {
                order.insert(slot, kind);
            }
        }
        self.quick_access_order = order;
        true
    }

    /// Returns `true` when Quick Access folder order or visibility differs from defaults.
    pub fn has_custom_quick_access(&self, available: &[KnownFolder]) -> bool {
        if !self.hidden_quick_access.is_empty() {
            return true;
        }
        let default_kinds: Vec<KnownFolderKind> = available.iter().map(|f| f.kind).collect();
        let current_kinds: Vec<KnownFolderKind> = self
            .ordered_quick_access(available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        current_kinds != default_kinds
    }

    /// Restores default Quick Access folder ordering and visibility.
    pub fn reset_quick_access(&mut self) {
        self.quick_access_order.clear();
        self.hidden_quick_access.clear();
    }

    /// Returns all sidebar sections deduplicated in the user's configured order,
    /// appending any newly introduced sections in their default relative order.
    pub fn normalized_sidebar_order(&self) -> Vec<SidebarSection> {
        let mut out = Vec::with_capacity(SidebarSection::DEFAULT_ORDER.len());
        for &sec in &self.sidebar_section_order {
            if !out.contains(&sec) {
                out.push(sec);
            }
        }
        for sec in SidebarSection::DEFAULT_ORDER {
            if !out.contains(&sec) {
                out.push(sec);
            }
        }
        out
    }

    /// Returns `true` when `section` is enabled to appear in the left sidebar.
    pub fn is_sidebar_section_visible(&self, section: SidebarSection) -> bool {
        !self.hidden_sidebar_sections.contains(&section)
    }

    /// Toggles whether `section` is shown in the left sidebar.
    pub fn toggle_sidebar_section_visible(&mut self, section: SidebarSection) {
        if let Some(pos) = self
            .hidden_sidebar_sections
            .iter()
            .position(|s| *s == section)
        {
            self.hidden_sidebar_sections.remove(pos);
        } else {
            self.hidden_sidebar_sections.push(section);
        }
    }

    /// Returns `true` when `section` is currently collapsed in the left sidebar.
    pub fn is_sidebar_section_collapsed(&self, section: SidebarSection) -> bool {
        self.collapsed_sidebar_sections.contains(&section)
    }

    /// Toggles collapsed/expanded state of `section` in the left sidebar.
    pub fn toggle_sidebar_section_collapsed(&mut self, section: SidebarSection) {
        if let Some(pos) = self
            .collapsed_sidebar_sections
            .iter()
            .position(|s| *s == section)
        {
            self.collapsed_sidebar_sections.remove(pos);
        } else {
            self.collapsed_sidebar_sections.push(section);
        }
    }

    /// Reorders sidebar sections by dragging `from` onto `to`.
    pub fn reorder_sidebar_section(&mut self, from: SidebarSection, to: SidebarSection) -> bool {
        if from == to {
            return false;
        }
        let mut order = self.normalized_sidebar_order();
        let (Some(from_idx), Some(to_idx)) = (
            order.iter().position(|s| *s == from),
            order.iter().position(|s| *s == to),
        ) else {
            return false;
        };
        let item = order.remove(from_idx);
        order.insert(to_idx, item);
        self.sidebar_section_order = order;
        true
    }

    /// Whether Reset would change the order, visibility or expansion of a section.
    pub fn has_custom_sidebar_sections(&self) -> bool {
        self.normalized_sidebar_order().as_slice() != SidebarSection::DEFAULT_ORDER
            || !self.hidden_sidebar_sections.is_empty()
            || !self.collapsed_sidebar_sections.is_empty()
    }

    /// Restores the default order and shows and expands each section.
    pub fn reset_sidebar_sections(&mut self) {
        self.sidebar_section_order = SidebarSection::DEFAULT_ORDER.to_vec();
        self.hidden_sidebar_sections.clear();
        self.collapsed_sidebar_sections.clear();
    }

    /// Reorders pinned sidebar folders by dragging `from` onto `to`.
    pub fn reorder_pinned_folder(&mut self, from: &Path, to: &Path) -> bool {
        let same = |a: &Path, b: &Path| a == b;
        if same(from, to) {
            return false;
        }
        let (Some(from_idx), Some(to_idx)) = (
            self.pinned_folders.iter().position(|p| same(p, from)),
            self.pinned_folders.iter().position(|p| same(p, to)),
        ) else {
            return false;
        };
        let item = self.pinned_folders.remove(from_idx);
        self.pinned_folders.insert(to_idx, item);
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sidebar_sections_reorder_hide_collapse_and_normalize() {
        let mut s = AppSettings {
            sidebar_section_order: vec![SidebarSection::Drives, SidebarSection::Drives],
            ..Default::default()
        };
        // Normalizing deduplicates and appends missing sections in default order.
        assert_eq!(
            s.normalized_sidebar_order(),
            vec![
                SidebarSection::Drives,
                SidebarSection::QuickAccess,
                SidebarSection::Pinned,
            ]
        );
        // Drag-and-drop reorder inserts `from` at `to`'s position.
        assert!(s.reorder_sidebar_section(SidebarSection::Pinned, SidebarSection::Drives));
        assert_eq!(
            s.normalized_sidebar_order(),
            vec![
                SidebarSection::Pinned,
                SidebarSection::Drives,
                SidebarSection::QuickAccess,
            ]
        );

        // Visibility & collapse toggles.
        assert!(s.is_sidebar_section_visible(SidebarSection::Pinned));
        s.toggle_sidebar_section_visible(SidebarSection::Pinned);
        assert!(!s.is_sidebar_section_visible(SidebarSection::Pinned));

        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
        s.toggle_sidebar_section_collapsed(SidebarSection::Drives);
        assert!(s.is_sidebar_section_collapsed(SidebarSection::Drives));

        assert!(s.has_custom_sidebar_sections());
        s.reset_sidebar_sections();
        assert!(!s.has_custom_sidebar_sections());
        assert!(s.is_sidebar_section_visible(SidebarSection::Pinned));
        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
    }

    #[test]
    fn collapsing_one_section_makes_reset_available() {
        let mut s = AppSettings::default();
        s.toggle_sidebar_section_collapsed(SidebarSection::Drives);
        assert!(s.has_custom_sidebar_sections());
        s.reset_sidebar_sections();
        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
        assert!(!s.has_custom_sidebar_sections());
    }

    #[test]
    fn quick_access_reorder_keeps_missing_folder_in_its_slot() {
        let folder = |kind: KnownFolderKind, name: &str| KnownFolder {
            kind,
            name: name.to_string(),
            path: PathBuf::from("/home/demo").join(name),
        };
        use KnownFolderKind::{Desktop, Downloads, Music, Videos};
        let mut s = AppSettings {
            quick_access_order: vec![Desktop, Music, Downloads],
            ..AppSettings::default()
        };
        let mut available = vec![folder(Desktop, "Desktop"), folder(Downloads, "Downloads")];
        assert!(s.reorder_quick_access(Downloads, Desktop, &available));
        assert_eq!(s.quick_access_order, vec![Downloads, Music, Desktop]);
        available.insert(0, folder(Videos, "Videos"));
        available.push(folder(Music, "Music"));
        let kinds: Vec<_> = s
            .ordered_quick_access(&available)
            .iter()
            .map(|f| f.kind)
            .collect();
        assert_eq!(kinds, vec![Downloads, Music, Desktop, Videos]);
    }

    #[test]
    fn quick_access_items_reorder_and_reset() {
        let available = vec![
            KnownFolder {
                kind: KnownFolderKind::Desktop,
                name: "Desktop".to_string(),
                path: PathBuf::from("/home/demo/Desktop"),
            },
            KnownFolder {
                kind: KnownFolderKind::Downloads,
                name: "Downloads".to_string(),
                path: PathBuf::from("/home/demo/Downloads"),
            },
            KnownFolder {
                kind: KnownFolderKind::Documents,
                name: "Documents".to_string(),
                path: PathBuf::from("/home/demo/Documents"),
            },
        ];

        let mut s = AppSettings::default();
        assert!(!s.has_custom_quick_access(&available));
        assert!(!s.reorder_quick_access(
            KnownFolderKind::Desktop,
            KnownFolderKind::Desktop,
            &available
        ));
        assert!(s.reorder_quick_access(
            KnownFolderKind::Documents,
            KnownFolderKind::Downloads,
            &available
        ));
        assert!(s.has_custom_quick_access(&available));
        assert!(s.reorder_quick_access(
            KnownFolderKind::Downloads,
            KnownFolderKind::Desktop,
            &available
        ));
        assert_eq!(
            s.ordered_quick_access(&available)[0].kind,
            KnownFolderKind::Downloads
        );
        s.reset_quick_access();
        assert!(s.reorder_quick_access(
            KnownFolderKind::Documents,
            KnownFolderKind::Downloads,
            &available
        ));

        let ordered: Vec<KnownFolderKind> = s
            .ordered_quick_access(&available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        assert_eq!(
            ordered,
            vec![
                KnownFolderKind::Desktop,
                KnownFolderKind::Documents,
                KnownFolderKind::Downloads,
            ]
        );

        s.reset_quick_access();
        assert!(!s.has_custom_quick_access(&available));
    }

    #[test]
    fn reorders_pinned_folders() {
        let mut s = AppSettings::default();
        let a = PathBuf::from("/data/Alpha");
        let b = PathBuf::from("/data/Beta");
        let c = PathBuf::from("/data/Gamma");
        s.pin_folder(a.clone());
        s.pin_folder(b.clone());
        s.pin_folder(c.clone());

        assert!(s.reorder_pinned_folder(&c, &a));
        assert_eq!(s.pinned_folders, vec![c.clone(), a.clone(), b.clone()]);
        assert!(!s.reorder_pinned_folder(&a, &a));
    }

    #[test]
    fn pinning_assigns_first_free_name_character_and_unpin_releases_it() {
        let mut s = AppSettings::default();
        let sync = PathBuf::from("/syncthing/Sync");
        let shared = PathBuf::from("/syncthing/Shared");
        let screenshots = PathBuf::from("/home/u/Screenshots");
        s.pin_folder(sync.clone());
        s.pin_folder(shared.clone());
        s.pin_folder(screenshots.clone());

        assert_eq!(s.favorite_key(&sync), Some('s'));
        assert_eq!(s.favorite_key(&shared), Some('h'));
        assert_eq!(s.favorite_key(&screenshots), Some('c'));
        assert_eq!(s.favorite_for_key('h'), Some(shared.as_path()));

        assert!(s.unpin_folder(&sync));
        assert_eq!(s.favorite_for_key('s'), None);
        s.pin_folder(PathBuf::from("/srv"));
        assert_eq!(s.favorite_key(Path::new("/srv")), Some('s'));
    }

    #[test]
    fn normalizing_keeps_custom_keys_and_keys_unkeyed_pins() {
        let mut s = AppSettings::default();
        let mnt = PathBuf::from("/mnt");
        let repos = PathBuf::from("/home/u/Repos");
        s.pinned_folders = vec![mnt.clone(), repos.clone()];
        s.favorite_keys.insert('M', mnt.clone());
        s.favorite_keys.insert('x', PathBuf::from("/not/pinned"));

        s.normalize_favorite_keys();

        assert_eq!(s.favorite_for_key('M'), Some(mnt.as_path()));
        assert_eq!(s.favorite_key(&repos), Some('r'));
        assert_eq!(s.favorite_for_key('x'), None);
        assert_eq!(s.favorite_keys.len(), 2);
    }

    #[test]
    fn pin_follows_exact_rename_and_descendant_of_renamed_ancestor() {
        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/a/pin"));
        s.pin_folder(PathBuf::from("/a/pin/sub"));
        let key = s.favorite_key(Path::new("/a/pin")).unwrap();

        // Renaming the ancestor rewrites the pin itself and its descendant, key included.
        assert!(s.rewrite_pinned_after_moves(&[("/a/pin".into(), "/b/renamed".into())]));
        assert_eq!(
            s.pinned_folders,
            vec![PathBuf::from("/b/renamed"), PathBuf::from("/b/renamed/sub")]
        );
        assert_eq!(s.favorite_for_key(key), Some(Path::new("/b/renamed")));
        // Written to config.toml as it is: no trailing `/` (Path equality would ignore one).
        assert_eq!(s.pinned_folders[0].as_os_str(), "/b/renamed");

        // Nothing pinned at the old path any more.
        assert!(!s.rewrite_pinned_after_moves(&[("/a/pin".into(), "/b/renamed".into())]));
    }

    #[test]
    fn pin_rewrite_ignores_sibling_with_common_prefix() {
        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/a/pin"));
        s.pin_folder(PathBuf::from("/a/pin2"));
        s.pin_folder(PathBuf::from("/a/pin2/sub"));

        assert!(s.rewrite_pinned_after_moves(&[("/a/pin".into(), "/a/moved".into())]));
        assert_eq!(
            s.pinned_folders,
            vec![
                PathBuf::from("/a/moved"),
                PathBuf::from("/a/pin2"),
                PathBuf::from("/a/pin2/sub"),
            ]
        );
    }

    #[test]
    fn deleting_ancestor_removes_pin_and_key_but_not_prefix_sibling() {
        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/a/pin"));
        s.pin_folder(PathBuf::from("/a/pin/sub"));
        s.pin_folder(PathBuf::from("/a/pin2"));
        let key = s.favorite_key(Path::new("/a/pin")).unwrap();

        assert!(s.remove_pinned_at_or_under(Path::new("/a/pin")));
        assert_eq!(s.pinned_folders, vec![PathBuf::from("/a/pin2")]);
        assert_eq!(s.favorite_for_key(key), None);
        assert!(!s.remove_pinned_at_or_under(Path::new("/a/pin")));
    }

    /// Chained renames (Bulk Rename `x` → `xx` over folders `x` and `xx`) and a swap move
    /// each pin with its own folder, once, not along the chain.
    #[test]
    fn pins_follow_chained_and_swapped_renames_once() {
        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/d/x"));
        s.pin_folder(PathBuf::from("/d/xx"));
        let (key_x, key_xx) = (
            s.favorite_key(Path::new("/d/x")).unwrap(),
            s.favorite_key(Path::new("/d/xx")).unwrap(),
        );
        assert!(s.rewrite_pinned_after_moves(&[
            ("/d/x".into(), "/d/xx".into()),
            ("/d/xx".into(), "/d/xxxx".into()),
        ]));
        assert_eq!(
            s.pinned_folders,
            [PathBuf::from("/d/xx"), PathBuf::from("/d/xxxx")]
        );
        assert_eq!(s.favorite_for_key(key_x), Some(Path::new("/d/xx")));
        assert_eq!(s.favorite_for_key(key_xx), Some(Path::new("/d/xxxx")));

        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/d/a"));
        assert!(s.rewrite_pinned_after_moves(&[
            ("/d/a".into(), "/d/b".into()),
            ("/d/b".into(), "/d/a".into()),
        ]));
        assert_eq!(s.pinned_folders, [PathBuf::from("/d/b")]);
    }

    #[test]
    fn a_pinned_folder_merged_into_a_pinned_folder_leaves_one_pin() {
        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/old/Photos"));
        s.pin_folder(PathBuf::from("/new/Photos"));
        let keys = ["/old/Photos", "/new/Photos"].map(|p| s.favorite_key(Path::new(p)).unwrap());

        assert!(s.rewrite_pinned_after_moves(&[("/old/Photos".into(), "/new/Photos".into())]));
        assert_eq!(s.pinned_folders, [PathBuf::from("/new/Photos")]);
        assert_eq!(s.favorite_for_key(keys[0]), None);
        assert_eq!(s.favorite_for_key(keys[1]), Some(Path::new("/new/Photos")));
    }

    /// A pin moved to a name that is not UTF-8 is unpinned with its key; the others stay.
    #[test]
    fn a_pin_moved_to_a_non_utf8_name_is_unpinned() {
        use std::os::unix::ffi::OsStrExt as _;
        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/srv/work"));
        s.pin_folder(PathBuf::from("/srv/keep"));
        let bad = PathBuf::from(std::ffi::OsStr::from_bytes(b"/srv/bad\xffdir"));
        assert!(s.rewrite_pinned_after_moves(&[("/srv/work".into(), bad.clone())]));

        assert_eq!(s.unpin_non_utf8_folders(), std::slice::from_ref(&bad));
        assert_eq!(s.pinned_folders, [PathBuf::from("/srv/keep")]);
        assert_eq!(s.favorite_key(&bad), None);
    }

    #[test]
    fn rewriting_unpinned_path_changes_nothing() {
        let mut s = AppSettings::default();
        s.pin_folder(PathBuf::from("/a/pin"));
        let before = s.clone();

        assert!(!s.rewrite_pinned_after_moves(&[("/elsewhere".into(), "/moved".into())]));
        assert!(!s.remove_pinned_at_or_under(Path::new("/elsewhere")));
        assert_eq!(s, before);
    }
}
