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
