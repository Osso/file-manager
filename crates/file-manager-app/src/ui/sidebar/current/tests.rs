use super::*;

#[test]
fn only_the_nearest_row_is_marked() {
    let rows = [
        (FolderRow::Pinned(0), PathBuf::from("/mnt/data")),
        (FolderRow::Pinned(1), PathBuf::from("/home/u/src")),
        (FolderRow::QuickAccess(0), PathBuf::from("/home/u/src")),
        (FolderRow::Home, PathBuf::from("/home/u")),
        (FolderRow::Drive(0), PathBuf::from("/")),
        (FolderRow::Drive(1), PathBuf::from("/mnt/data")),
        (FolderRow::Drive(2), PathBuf::from("/mnt/data2")),
    ];
    let marked = |path: &str| nearest_row(&rows, Path::new(path));
    assert_eq!(marked("/home/u/src/app"), Some(FolderRow::Pinned(1)));
    assert_eq!(marked("/home/u/music"), Some(FolderRow::Home));
    assert_eq!(marked("/etc"), Some(FolderRow::Drive(0)));
    // A folder row wins over the drive mounted there; a shared name prefix is no match.
    assert_eq!(marked("/mnt/data"), Some(FolderRow::Pinned(0)));
    assert_eq!(marked("/mnt/data2/x"), Some(FolderRow::Drive(2)));
    assert_eq!(nearest_row(&rows[..4], Path::new("/etc")), None);
}

#[test]
fn steps_follow_the_rows_and_never_loop_on_a_folder_listed_twice() {
    // In the order that decides the mark; "/home/u/docs" is pinned and in Quick Access.
    let rows = [
        (FolderRow::Pinned(0), PathBuf::from("/home/u/docs")),
        (FolderRow::Bookmark(0), PathBuf::from("/srv")),
        (FolderRow::QuickAccess(0), PathBuf::from("/home/u/desktop")),
        (FolderRow::QuickAccess(1), PathBuf::from("/home/u/docs")),
        (FolderRow::QuickAccess(2), PathBuf::from("/home/u/music")),
        (FolderRow::Home, PathBuf::from("/home/u")),
        (FolderRow::Drive(0), PathBuf::from("/")),
    ];
    let stops = row_stops(
        &rows,
        &[
            SidebarSection::Drives,
            SidebarSection::QuickAccess,
            SidebarSection::Pinned,
        ],
    );
    let expected = [
        Location::local("/home/u"),
        Location::Trash,
        Location::local("/"),
        Location::local("/home/u/desktop"),
        Location::local("/home/u/music"),
        Location::local("/home/u/docs"),
        Location::local("/srv"),
    ];
    assert_eq!(
        stops.iter().map(|(_, at)| at.clone()).collect::<Vec<_>>(),
        expected
    );
    assert_eq!(*stepped_stop(&stops, None, 1), expected[0]);
    assert_eq!(*stepped_stop(&stops, None, -1), expected[6]);
    assert_eq!(
        *stepped_stop(&stops, Some(FolderRow::Home), -1),
        expected[6]
    );
    assert_eq!(
        *stepped_stop(&stops, Some(FolderRow::Bookmark(0)), 1),
        expected[0]
    );
}
