//! Startup CLI argument helpers.

pub(crate) fn take_standalone_arg(args: &mut Vec<std::ffi::OsString>) -> bool {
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
