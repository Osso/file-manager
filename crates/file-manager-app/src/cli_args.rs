//! Startup CLI argument helpers.

pub(crate) fn take_standalone_arg(args: &mut Vec<String>) -> bool {
    let mut found = false;
    args.retain(|arg| {
        if arg.eq_ignore_ascii_case("--standalone")
            || arg.eq_ignore_ascii_case("--no-single-instance")
        {
            found = true;
            false
        } else {
            true
        }
    });
    found
}

/// Returns the single positional path or shell namespace argument when Windows Shell invokes
/// `"file-manager.exe" "%1"` from a folder/drive verb without explicit File Manager CLI flags.
pub(crate) fn extract_shell_folder_open_arg(args: &[String]) -> Option<&str> {
    if args.len() != 1 {
        return None;
    }
    let arg = args[0].trim();
    if arg.is_empty() || arg.starts_with('-') || arg.starts_with('/') {
        return None;
    }
    Some(arg)
}

#[cfg(test)]
mod tests {
    use super::extract_shell_folder_open_arg;

    #[test]
    fn extracts_only_plain_single_shell_folder_open_arg() {
        assert_eq!(
            extract_shell_folder_open_arg(&[r"C:\Users\Demo\Downloads\Work".to_string()]),
            Some(r"C:\Users\Demo\Downloads\Work")
        );
        assert_eq!(extract_shell_folder_open_arg(&[]), None);
        assert_eq!(
            extract_shell_folder_open_arg(&["--new-window".to_string()]),
            None
        );
        assert_eq!(
            extract_shell_folder_open_arg(&[
                "--new-window".to_string(),
                r"C:\Users\Demo\Downloads".to_string(),
            ]),
            None
        );
        assert_eq!(
            extract_shell_folder_open_arg(&[r"/select,C:\Users\Demo\file.txt".to_string()]),
            None
        );
    }
}
