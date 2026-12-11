use super::*;
use file_manager_core::DriveKind;

fn volume(root: &str) -> VolumeInfo {
    VolumeInfo {
        root_path: PathBuf::from(root),
        short_name: root.to_string(),
        label: String::new(),
        file_system: "EXT4".to_string(),
        kind: DriveKind::Fixed,
        total_bytes: 0,
        free_bytes: 0,
        can_unmount: true,
    }
}

#[test]
fn containing_volume_picks_the_deepest_mount_by_path_component() {
    let volumes = [volume("/"), volume("/mnt/data"), volume("/mnt/data2")];
    let root_of =
        |p: &str| containing_volume(&volumes, Path::new(p)).map(|v| v.root_path.to_str().unwrap());
    assert_eq!(root_of("/home/u"), Some("/"));
    assert_eq!(root_of("/mnt/data/photos"), Some("/mnt/data"));
    assert_eq!(root_of("/mnt/data2/x"), Some("/mnt/data2"));
    assert_eq!(root_of("/mnt/data"), Some("/mnt/data"));
    assert_eq!(root_of("/MNT/data"), Some("/"));
}
