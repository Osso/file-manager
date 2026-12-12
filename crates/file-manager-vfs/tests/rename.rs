use file_manager_vfs::rename_item;
use std::fs;
use std::path::Path;
use std::sync::Barrier;

const ROUNDS: usize = 32;

/// Contending for a name must preserve both files, regardless of who wins.
#[test]
fn competing_renames_never_replace_each_other() {
    let dir = std::env::temp_dir().join(format!("fm-rename-race-{}", std::process::id()));
    fs::create_dir(&dir).unwrap();
    for i in 0..ROUNDS {
        fs::write(dir.join(format!("a-{i}")), "A").unwrap();
        fs::write(dir.join(format!("b-{i}")), "B").unwrap();
    }
    let start = Barrier::new(2);
    let (a, b) = std::thread::scope(|scope| {
        let other = scope.spawn(|| rename_files(&dir, "b", &start));
        (rename_files(&dir, "a", &start), other.join().unwrap())
    });
    let entries = fs::read_dir(&dir)
        .unwrap()
        .map(|entry| fs::read(entry.unwrap().path()).unwrap());
    let mut contents: Vec<_> = entries.collect();
    fs::remove_dir_all(dir).unwrap();
    contents.sort();
    assert_eq!(
        contents,
        [vec![b"A".to_vec(); ROUNDS], vec![b"B".to_vec(); ROUNDS]].concat()
    );
    for (left, right) in a.into_iter().zip(b) {
        assert_ne!(left, right, "each destination must have exactly one winner");
    }
}

fn rename_files(dir: &Path, writer: &str, start: &Barrier) -> Vec<bool> {
    let mut won = Vec::new();
    for i in 0..ROUNDS {
        let source = dir.join(format!("{writer}-{i}"));
        let name = format!("target-{i}");
        start.wait();
        won.push(rename_item(&source, &name).is_ok());
    }
    won
}
