//! Only the exclusive rename or mkdir claims a Keep Both name.

use std::io;
use std::path::{Path, PathBuf};

use crate::conflict::unique_keep_both_path;

pub(super) fn claim_sibling(
    base: &Path,
    mut claim: impl FnMut(&Path) -> io::Result<()>,
) -> io::Result<PathBuf> {
    let mut candidate = unique_keep_both_path(base);
    while let Err(err) = claim(&candidate) {
        if err.kind() != io::ErrorKind::AlreadyExists {
            return Err(err);
        }
        let next = unique_keep_both_path(base);
        // Failed metadata lookups can make the same occupied name look free.
        if next == candidate {
            return Err(err);
        }
        candidate = next;
    }
    Ok(candidate)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn a_competing_creator_keeps_the_candidate_it_claimed() {
        let root = std::env::temp_dir().join(format!("fm-claim-{}", uuid::Uuid::new_v4()));
        fs::create_dir(&root).unwrap();
        let base = root.join("report.pdf");
        let staged = root.join(".staged");
        let competitor = root.join("report (2).pdf");
        fs::write(&base, b"existing").unwrap();
        fs::write(&staged, b"ours").unwrap();
        let claimed = claim_sibling(&base, |candidate| {
            if candidate == competitor {
                fs::write(&competitor, b"competitor")?;
            }
            file_manager_core::rename_no_replace(&staged, candidate)
        })
        .unwrap();
        assert_eq!(claimed, root.join("report (3).pdf"));
        assert_eq!(fs::read(&base).unwrap(), b"existing");
        assert_eq!(fs::read(&competitor).unwrap(), b"competitor");
        assert_eq!(fs::read(&claimed).unwrap(), b"ours");
        fs::remove_dir_all(root).unwrap();
    }

    #[test]
    fn a_refused_claim_without_a_new_candidate_reports_the_error() {
        let base = std::env::temp_dir().join(uuid::Uuid::new_v4().to_string());
        for kind in [
            io::ErrorKind::PermissionDenied,
            io::ErrorKind::AlreadyExists,
        ] {
            let err = claim_sibling(&base, |_| Err(kind.into())).unwrap_err();
            assert_eq!(err.kind(), kind);
            assert!(!base.exists());
        }
    }
}
