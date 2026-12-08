//! Sidebar ordering, visibility, Quick Access and pinned folder settings.

use super::{AppSettings, SidebarSection};
use crate::entry::{KnownFolder, KnownFolderKind};
use std::path::{Path, PathBuf};

impl AppSettings {
    /// Pins a folder to the sidebar if not already present.
    /// Pins a folder to the sidebar and Favorites, assigning it a free jump key.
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

    /// Drops keys of folders that are not pinned and gives every pinned folder a key.
    pub fn normalize_favorite_keys(&mut self) {
        let pinned = &self.pinned_folders;
        self.favorite_keys.retain(|_, p| pinned.contains(p));
        for path in self.pinned_folders.clone() {
            self.assign_favorite_key(&path);
        }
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

    /// Moves a Quick Access folder up (`delta = -1`) or down (`delta = 1`) relative to `available`.
    pub fn move_quick_access(
        &mut self,
        kind: KnownFolderKind,
        delta: isize,
        available: &[KnownFolder],
    ) -> bool {
        let mut order: Vec<KnownFolderKind> = self
            .ordered_quick_access(available)
            .into_iter()
            .map(|f| f.kind)
            .collect();
        let Some(idx) = order.iter().position(|k| *k == kind) else {
            return false;
        };
        let target = idx as isize + delta;
        if target < 0 || target as usize >= order.len() {
            return false;
        }
        order.swap(idx, target as usize);
        self.quick_access_order = order;
        true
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

    /// Moves `section` up (`delta = -1`) or down (`delta = 1`) in `sidebar_section_order`.
    pub fn move_sidebar_section(&mut self, section: SidebarSection, delta: isize) -> bool {
        let mut order = self.normalized_sidebar_order();
        let Some(idx) = order.iter().position(|s| *s == section) else {
            return false;
        };
        let target = idx as isize + delta;
        if target < 0 || target as usize >= order.len() {
            return false;
        }
        order.swap(idx, target as usize);
        self.sidebar_section_order = order;
        true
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

    /// Returns `true` when sidebar section order or visibility differs from defaults.
    pub fn has_custom_sidebar_sections(&self) -> bool {
        self.normalized_sidebar_order().as_slice() != SidebarSection::DEFAULT_ORDER
            || !self.hidden_sidebar_sections.is_empty()
    }

    /// Restores default sidebar section ordering and visibility.
    pub fn reset_sidebar_sections(&mut self) {
        self.sidebar_section_order = SidebarSection::DEFAULT_ORDER.to_vec();
        self.hidden_sidebar_sections.clear();
        self.collapsed_sidebar_sections.clear();
    }

    /// Reorders pinned sidebar folders by dragging `from` onto `to`.
    pub fn reorder_pinned_folder(&mut self, from: &Path, to: &Path) -> bool {
        let same = |a: &Path, b: &Path| {
            #[cfg(target_os = "windows")]
            {
                a.to_string_lossy()
                    .eq_ignore_ascii_case(&b.to_string_lossy())
            }
            #[cfg(not(target_os = "windows"))]
            {
                a == b
            }
        };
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
                SidebarSection::LinuxWsl,
            ]
        );
        // Boundary checks & swapping.
        assert!(!s.move_sidebar_section(SidebarSection::Drives, -1));
        assert!(s.move_sidebar_section(SidebarSection::Drives, 1));
        assert_eq!(s.normalized_sidebar_order()[0], SidebarSection::QuickAccess);
        assert_eq!(s.normalized_sidebar_order()[1], SidebarSection::Drives);

        // Drag-and-drop reorder inserts `from` at `to`'s position.
        assert!(s.reorder_sidebar_section(SidebarSection::LinuxWsl, SidebarSection::QuickAccess));
        assert_eq!(s.normalized_sidebar_order()[0], SidebarSection::LinuxWsl);
        assert_eq!(s.normalized_sidebar_order()[1], SidebarSection::QuickAccess);

        // Visibility & collapse toggles.
        assert!(s.is_sidebar_section_visible(SidebarSection::LinuxWsl));
        s.toggle_sidebar_section_visible(SidebarSection::LinuxWsl);
        assert!(!s.is_sidebar_section_visible(SidebarSection::LinuxWsl));

        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
        s.toggle_sidebar_section_collapsed(SidebarSection::Drives);
        assert!(s.is_sidebar_section_collapsed(SidebarSection::Drives));

        assert!(s.has_custom_sidebar_sections());
        s.reset_sidebar_sections();
        assert!(!s.has_custom_sidebar_sections());
        assert!(s.is_sidebar_section_visible(SidebarSection::LinuxWsl));
        assert!(!s.is_sidebar_section_collapsed(SidebarSection::Drives));
    }

    #[test]
    fn quick_access_items_reorder_and_reset() {
        let available = vec![
            KnownFolder {
                kind: KnownFolderKind::Desktop,
                name: "Desktop".to_string(),
                path: PathBuf::from(r"C:\Users\Demo\Desktop"),
            },
            KnownFolder {
                kind: KnownFolderKind::Downloads,
                name: "Downloads".to_string(),
                path: PathBuf::from(r"C:\Users\Demo\Downloads"),
            },
            KnownFolder {
                kind: KnownFolderKind::Documents,
                name: "Documents".to_string(),
                path: PathBuf::from(r"C:\Users\Demo\Documents"),
            },
        ];

        let mut s = AppSettings::default();
        assert!(!s.has_custom_quick_access(&available));
        assert!(!s.move_quick_access(KnownFolderKind::Desktop, -1, &available));
        assert!(s.move_quick_access(KnownFolderKind::Documents, -1, &available));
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
        assert!(s.move_quick_access(KnownFolderKind::Documents, -1, &available));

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
    fn reorders_pinned_folders_and_checks_win_e_defaults() {
        let mut s = AppSettings::default();
        assert!(s.win_e_new_window);
        assert!(s.should_win_e_open_new_window());

        s.win_e_new_window = false;
        assert!(!s.should_win_e_open_new_window());
        s.show_tabs = false;
        assert!(s.should_win_e_open_new_window());

        let a = PathBuf::from(r"C:\Alpha");
        let b = PathBuf::from(r"C:\Beta");
        let c = PathBuf::from(r"C:\Gamma");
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
}
