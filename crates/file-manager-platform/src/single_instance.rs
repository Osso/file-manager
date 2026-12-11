use std::ffi::OsString;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::thread::{self, JoinHandle};
use std::time::Duration;

use file_manager_core::{PickerFilter, parse_filters, resolve_filters};
use serde::{Deserialize, Serialize};

/// Options when launching File Manager as an external Open/Save File Picker dialog
/// (e.g. wired to `xdg-desktop-portal-termfilechooser` on Linux / Hyprland / Sway).
#[derive(Debug, Clone, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct FilePickerOptions {
    pub save: bool,
    pub multiple: bool,
    pub directory: bool,
    pub initial_dir: Option<PathBuf>,
    pub initial_name: Option<String>,
    pub output_file: Option<PathBuf>,
    pub title: Option<String>,
    /// The picker's file-type filters, as given (`--filters`); empty when none was given.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub filters: Vec<PickerFilter>,
    /// The active filter (`--current-filter`), given but not in `filters` or not yet resolved:
    /// `resolve_picker_filters` appends it and makes it active.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub current_filter: Option<PickerFilter>,
}

/// Resolved command-line startup or IPC handoff action.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum LaunchIntent {
    OpenDefault,
    OpenLocation(PathBuf),
    SelectFile(PathBuf),
    OpenNewWindow {
        location: Option<PathBuf>,
        select_file: Option<PathBuf>,
    },
    FilePicker(FilePickerOptions),
}

impl LaunchIntent {
    /// Converts a navigation/default intent into an in-process `OpenNewWindow` IPC request.
    pub fn into_new_window(self) -> Self {
        match self {
            Self::OpenDefault => Self::OpenNewWindow {
                location: None,
                select_file: None,
            },
            Self::OpenLocation(path) => Self::OpenNewWindow {
                location: Some(path),
                select_file: None,
            },
            Self::SelectFile(path) => Self::OpenNewWindow {
                location: None,
                select_file: Some(path),
            },
            other => other,
        }
    }
}

/// Parses process arguments (excluding `argv[0]`) into a `LaunchIntent` and `force_new_window`.
/// Paths are taken byte for byte, so names that are not UTF-8, or that start or end with a
/// space or a quote, open as given. An unknown option is an error; after `--` every argument is
/// a path. Only the first path opens.
pub fn parse_cli_args(args: &[OsString]) -> Result<(LaunchIntent, bool), String> {
    let cli = CliArgs::read(args)?;
    // A running instance opens it too, from its own folder.
    let path = cli.path.map(|path| absolute_path(&path)).transpose()?;
    if cli.picker_mode {
        let mut picker = cli.picker;
        if let Some(path) = path {
            set_picker_start(&mut picker, path);
        }
        return Ok((LaunchIntent::FilePicker(picker), true));
    }
    let intent = match path {
        None => LaunchIntent::OpenDefault,
        Some(path) if cli.select_mode || path.is_file() => LaunchIntent::SelectFile(path),
        Some(path) => LaunchIntent::OpenLocation(path),
    };
    Ok((intent, cli.force_new_window))
}

/// The command line as given: its flags and its first path.
#[derive(Default)]
struct CliArgs {
    force_new_window: bool,
    select_mode: bool,
    picker_mode: bool,
    picker: FilePickerOptions,
    path: Option<PathBuf>,
}

impl CliArgs {
    fn read(args: &[OsString]) -> Result<Self, String> {
        let mut cli = Self::default();
        let mut rest = args.iter();
        while let Some(arg) = rest.next() {
            let flag = arg
                .to_str()
                .map(str::to_ascii_lowercase)
                .unwrap_or_default();
            if flag == "--" {
                rest.by_ref().for_each(|arg| add_path(&mut cli.path, arg));
            } else if !cli.apply_flag(&flag, arg, &mut rest)? {
                if arg.as_encoded_bytes().starts_with(b"-") {
                    return Err(format!("Unknown option: {}", arg.to_string_lossy()));
                }
                add_path(&mut cli.path, arg);
            }
        }
        Ok(cli)
    }

    /// Applies the option `flag` (lowercased `arg`), taking its value from `rest`; `false` when
    /// it is no known option.
    fn apply_flag<'a>(
        &mut self,
        flag: &str,
        arg: &OsString,
        rest: &mut impl Iterator<Item = &'a OsString>,
    ) -> Result<bool, String> {
        let text = |value: &OsString| value.to_string_lossy().into_owned();
        let picker = &mut self.picker;
        match flag {
            "--file-picker" => self.picker_mode = true,
            "--save-picker" => (self.picker_mode, picker.save) = (true, true),
            "--multiple" => picker.multiple = true,
            "--directory" | "--dir-picker" => (self.picker_mode, picker.directory) = (true, true),
            "--output-file" => picker.output_file = Some(value_of(arg, rest)?.into()),
            "--initial-name" => picker.initial_name = Some(text(value_of(arg, rest)?)),
            "--title" => picker.title = Some(text(value_of(arg, rest)?)),
            "--filters" => picker.filters = parse_filter_value(value_of(arg, rest)?, "--filters")?,
            "--current-filter" => {
                picker.current_filter =
                    Some(parse_filter_value(value_of(arg, rest)?, "--current-filter")?[0].clone())
            }
            "--new-window" | "-n" => self.force_new_window = true,
            "--select" => self.select_mode = true,
            _ => return Ok(false),
        }
        Ok(true)
    }
}

/// The filter(s) the value flag `flag` carries, one per line; a malformed line is an error
/// naming the flag, like the other value errors.
fn parse_filter_value(value: &OsString, flag: &str) -> Result<Vec<PickerFilter>, String> {
    parse_filters(&value.to_string_lossy()).map_err(|err| format!("{flag}: {err}"))
}

/// `options` with its filters resolved: the current filter (when given) appended to the list
/// unless it is already listed, and returned as the active index.
pub fn resolve_picker_filters(options: &FilePickerOptions) -> (Vec<PickerFilter>, Option<usize>) {
    resolve_filters(options.filters.clone(), options.current_filter.clone())
}

/// `path` from the current folder, with `.` and `..` resolved by name (as `cd` does).
fn absolute_path(path: &Path) -> Result<PathBuf, String> {
    use std::path::Component;
    let joined = std::path::absolute(path)
        .map_err(|e| format!("Cannot resolve \"{}\": {e}", path.display()))?;
    let mut out = PathBuf::new();
    for part in joined.components() {
        match part {
            Component::ParentDir => {
                out.pop();
            }
            Component::CurDir => {}
            other => out.push(other),
        }
    }
    Ok(out)
}

/// The argument after the value flag `flag`; it is taken as is, even when it starts with `-`.
fn value_of<'a>(
    flag: &OsString,
    rest: &mut impl Iterator<Item = &'a OsString>,
) -> Result<&'a OsString, String> {
    rest.next()
        .ok_or_else(|| format!("{} needs a value", flag.to_string_lossy()))
}

/// Keeps the first non-empty path argument; later ones are reported and ignored.
fn add_path(positional: &mut Option<PathBuf>, arg: &OsString) {
    if arg.is_empty() {
        return;
    }
    match positional {
        None => *positional = Some(PathBuf::from(arg)),
        Some(_) => eprintln!(
            "file-manager: only the first path opens; ignoring {}",
            Path::new(arg).display()
        ),
    }
}

/// Starts the picker in `path`, or in its folder with its name prefilled when it is a file.
fn set_picker_start(opts: &mut FilePickerOptions, path: PathBuf) {
    if !path.is_file() {
        opts.initial_dir = Some(path);
        return;
    }
    if opts.initial_name.is_none() {
        opts.initial_name = path.file_name().map(|n| n.to_string_lossy().into_owned());
    }
    opts.initial_dir = path.parent().map(Path::to_path_buf);
}

fn socket_path() -> PathBuf {
    let sock_name = if cfg!(debug_assertions) {
        "file-manager-dev-v1.sock"
    } else {
        "file-manager-v1.sock"
    };
    if let Some(dir) = std::env::var_os("XDG_RUNTIME_DIR").filter(|v| !v.is_empty()) {
        PathBuf::from(dir).join(sock_name)
    } else {
        let uid = unsafe { libc::geteuid() };
        if cfg!(debug_assertions) {
            PathBuf::from(format!("/tmp/file-manager-{uid}-dev-v1.sock"))
        } else {
            PathBuf::from(format!("/tmp/file-manager-{uid}-v1.sock"))
        }
    }
}

/// Attempts to forward `intent` to an already running File Manager instance over its Unix socket.
/// Returns `true` if a running instance accepted the request and this process can exit.
pub fn try_forward_to_running_instance(intent: &LaunchIntent) -> bool {
    use std::io::Write;
    use std::os::unix::net::UnixStream;

    let path = socket_path();
    let mut stream = match UnixStream::connect(&path) {
        Ok(stream) => stream,
        // No socket, or a stale one: no instance is running.
        Err(err)
            if matches!(
                err.kind(),
                std::io::ErrorKind::NotFound | std::io::ErrorKind::ConnectionRefused
            ) =>
        {
            return false;
        }
        Err(err) => {
            eprintln!(
                "file-manager: cannot reach the running File Manager at {}: {err}",
                path.display()
            );
            return false;
        }
    };
    // JSON holds UTF-8 only: a path that is not opens in a window of its own.
    let mut payload = match serde_json::to_vec(intent) {
        Ok(payload) => payload,
        Err(err) => {
            eprintln!("file-manager: cannot pass this request to the running File Manager: {err}");
            return false;
        }
    };
    payload.push(b'\n');
    match stream.write_all(&payload).and_then(|()| stream.flush()) {
        Ok(()) => true,
        Err(err) => {
            eprintln!("file-manager: cannot pass this request to the running File Manager: {err}");
            false
        }
    }
}

/// Returns `true` if another File Manager instance is listening on the single-instance socket.
pub fn is_app_instance_running() -> bool {
    std::os::unix::net::UnixStream::connect(socket_path()).is_ok()
}

/// Keeps the single-instance IPC server alive for the lifetime of the application.
pub struct SingleInstanceGuard {
    stop_flag: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    socket_path: PathBuf,
}

/// What [`start_single_instance_server`] found.
pub enum ServerStart {
    /// This process serves the socket until the guard drops.
    Serving(SingleInstanceGuard),
    /// Another File Manager listens on the socket (it may have bound it after this launch tried
    /// to forward): hand the launch to it.
    OtherInstance,
    /// The socket cannot be used (reported); later launches open their own windows.
    Unavailable,
}

impl Drop for SingleInstanceGuard {
    fn drop(&mut self) {
        // Under the setup lock: a launch starting now waits, so it cannot bind a new socket at
        // this path just before this removes it (and then serve where no launch can reach it).
        let lock = lock_socket_setup(&self.socket_path);
        if let Err(err) = &lock {
            eprintln!("file-manager: cannot lock the single-instance socket setup: {err}");
        }
        self.stop_flag.store(true, Ordering::Release);
        // Wakes the listener so it sees the stop flag.
        let _wake = std::os::unix::net::UnixStream::connect(&self.socket_path);
        if let Some(handle) = self.thread.take()
            && handle.join().is_err()
        {
            eprintln!("file-manager: the single-instance listener thread panicked");
        }
        if let Err(err) = std::fs::remove_file(&self.socket_path)
            && err.kind() != std::io::ErrorKind::NotFound
        {
            eprintln!(
                "file-manager: cannot remove {}: {err}",
                self.socket_path.display()
            );
        }
    }
}

/// Locks `<socket name>.lock` beside `sock_path` until the returned file closes. Setting the
/// socket up and removing it run under this lock, so no launch sees a socket half made or
/// half gone.
fn lock_socket_setup(sock_path: &Path) -> std::io::Result<std::fs::File> {
    let file = std::fs::File::create(sock_path.with_extension("lock"))?;
    file.lock()?;
    Ok(file)
}

/// Starts listening on the single-instance Unix socket so external folder launches open tabs
/// inside the active File Manager window.
pub fn start_single_instance_server(
    on_intent: impl Fn(LaunchIntent) + Send + 'static,
) -> ServerStart {
    start_server_at(socket_path(), on_intent)
}

/// [`start_single_instance_server`] on the socket `sock_path`.
fn start_server_at(
    sock_path: PathBuf,
    on_intent: impl Fn(LaunchIntent) + Send + 'static,
) -> ServerStart {
    // Held until the socket listens: a launch starting at the same moment otherwise sees a
    // socket bound but not yet listening, and takes it for a stale one or for none.
    let _setup_lock = match lock_socket_setup(&sock_path) {
        Ok(file) => file,
        Err(err) => {
            eprintln!(
                "file-manager: cannot lock the single-instance socket setup, later launches open new \
                 windows: {err}"
            );
            return ServerStart::Unavailable;
        }
    };
    let listener = match bind_socket(&sock_path) {
        Ok(listener) => listener,
        Err(found) => return found,
    };
    let stop_flag = Arc::new(AtomicBool::new(false));
    let thread = spawn_listener(listener, stop_flag.clone(), on_intent);
    ServerStart::Serving(SingleInstanceGuard {
        stop_flag,
        thread: Some(thread),
        socket_path: sock_path,
    })
}

/// Binds the socket at `sock_path` for the owner only. A socket someone listens on is
/// `OtherInstance`; a stale one (its process gone) is replaced.
fn bind_socket(sock_path: &Path) -> Result<std::os::unix::net::UnixListener, ServerStart> {
    use std::os::unix::fs::PermissionsExt;
    use std::os::unix::net::{UnixListener, UnixStream};
    if sock_path.exists() {
        if UnixStream::connect(sock_path).is_ok() {
            return Err(ServerStart::OtherInstance);
        }
        if let Err(err) = std::fs::remove_file(sock_path) {
            eprintln!(
                "file-manager: cannot remove the stale single-instance socket {}: {err}",
                sock_path.display()
            );
        }
    }
    let listener = UnixListener::bind(sock_path).map_err(|err| {
        eprintln!(
            "file-manager: single-instance socket {} unavailable, later launches open new windows: {err}",
            sock_path.display()
        );
        ServerStart::Unavailable
    })?;
    if let Err(err) = std::fs::set_permissions(sock_path, std::fs::Permissions::from_mode(0o600)) {
        eprintln!(
            "file-manager: failed to restrict {} to the owner: {err}",
            sock_path.display()
        );
    }
    Ok(listener)
}

/// Serves `listener` on its own thread, passing each request to `on_intent`, until a
/// connection arrives with `stop` set.
fn spawn_listener(
    listener: std::os::unix::net::UnixListener,
    stop: Arc<AtomicBool>,
    on_intent: impl Fn(LaunchIntent) + Send + 'static,
) -> JoinHandle<()> {
    thread::Builder::new()
        .name("file-manager-single-instance".to_string())
        .spawn(move || serve_requests(&listener, &stop, &on_intent))
        .expect("failed to spawn single-instance listener thread")
}

/// Hands each forwarded launch to `on_intent` until `stop` is set (checked as each
/// connection arrives).
fn serve_requests(
    listener: &std::os::unix::net::UnixListener,
    stop: &AtomicBool,
    on_intent: &impl Fn(LaunchIntent),
) {
    for conn in listener.incoming() {
        if stop.load(Ordering::Acquire) {
            break;
        }
        let stream = match conn {
            Ok(stream) => stream,
            Err(err) => {
                eprintln!("file-manager: single-instance socket: cannot accept a request: {err}");
                continue;
            }
        };
        if let Some(intent) = read_request(stream) {
            on_intent(intent);
        }
    }
}

/// The intent one connection sends: one JSON line. `None` for an empty probe (from
/// `is_app_instance_running`) and for a request that cannot be read or parsed (reported).
fn read_request(stream: std::os::unix::net::UnixStream) -> Option<LaunchIntent> {
    use std::io::{BufRead, BufReader};
    // A client that connects and sends nothing must not hold up later requests.
    if let Err(err) = stream.set_read_timeout(Some(Duration::from_secs(2))) {
        eprintln!("file-manager: single-instance socket: cannot set a read timeout: {err}");
    }
    let mut line = String::new();
    if let Err(err) = BufReader::new(stream).read_line(&mut line) {
        eprintln!("file-manager: single-instance socket: cannot read a request: {err}");
        return None;
    }
    let request = line.trim();
    if request.is_empty() {
        return None;
    }
    serde_json::from_str::<LaunchIntent>(request)
        .inspect_err(|err| {
            eprintln!("file-manager: single-instance socket: ignoring a bad request: {err}")
        })
        .ok()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn args(list: &[&str]) -> Vec<OsString> {
        list.iter().map(OsString::from).collect()
    }

    fn parse(args: &[OsString]) -> (LaunchIntent, bool) {
        parse_cli_args(args).expect("valid arguments")
    }

    #[test]
    fn an_unknown_option_is_an_error_but_after_double_dash_it_is_a_path() {
        assert_eq!(
            parse_cli_args(&args(&["--file-pikcer", "/tmp"])),
            Err("Unknown option: --file-pikcer".to_string())
        );
        assert_eq!(
            parse(&args(&["--new-window", "--", "/srv/-photos"])),
            (
                LaunchIntent::OpenLocation(PathBuf::from("/srv/-photos")),
                true
            )
        );
        assert_eq!(
            parse(&args(&["--select", "--", "/srv/-weird.pdf"])),
            (
                LaunchIntent::SelectFile(PathBuf::from("/srv/-weird.pdf")),
                false
            )
        );
    }

    /// The report: `file-manager .` from a terminal opened the running instance's own folder.
    #[test]
    fn a_relative_path_is_made_absolute_from_the_current_folder() {
        let cwd = std::env::current_dir().unwrap();
        let parent = cwd.parent().unwrap().to_path_buf();
        assert_eq!(
            parse(&args(&["."])).0,
            LaunchIntent::OpenLocation(cwd.clone())
        );
        assert_eq!(
            parse(&args(&["../x/./y", "--new-window"])),
            (LaunchIntent::OpenLocation(parent.join("x/y")), true)
        );
        assert_eq!(
            parse(&args(&["--select", "notes.txt"])).0,
            LaunchIntent::SelectFile(cwd.join("notes.txt"))
        );
    }

    /// The report: `--select` took the next argument as its file, even a flag.
    #[test]
    fn select_does_not_take_the_next_flag_as_its_file() {
        assert_eq!(
            parse(&args(&["--select", "--new-window", "/srv/data/a.pdf"])),
            (
                LaunchIntent::SelectFile(PathBuf::from("/srv/data/a.pdf")),
                true
            )
        );
        assert_eq!(
            parse(&args(&["/srv/data/a.pdf", "--select", "/srv/b.pdf"])).0,
            LaunchIntent::SelectFile(PathBuf::from("/srv/data/a.pdf"))
        );
    }

    #[test]
    fn a_path_argument_is_taken_byte_for_byte() {
        use std::os::unix::ffi::OsStringExt as _;
        let odd = OsString::from_vec(b"/srv/caf\xe9 ".to_vec());
        assert_eq!(
            parse(std::slice::from_ref(&odd)),
            (LaunchIntent::OpenLocation(PathBuf::from(odd)), false)
        );
    }

    #[test]
    fn parses_open_select_new_window_and_picker_args() {
        assert_eq!(parse(&[]), (LaunchIntent::OpenDefault, false));
        assert_eq!(
            parse_cli_args(&args(&["--file-picker", "--title", "First", "--title"])),
            Err("--title needs a value".to_string())
        );
        assert_eq!(
            LaunchIntent::OpenLocation(PathBuf::from("/srv/data")).into_new_window(),
            LaunchIntent::OpenNewWindow {
                location: Some(PathBuf::from("/srv/data")),
                select_file: None,
            }
        );
        assert_eq!(
            parse(&args(&["--new-window", "/srv/data"])),
            (LaunchIntent::OpenLocation(PathBuf::from("/srv/data")), true)
        );
        assert_eq!(
            parse(&args(&["--select", "/srv/data/Cargo.toml"])),
            (
                LaunchIntent::SelectFile(PathBuf::from("/srv/data/Cargo.toml")),
                false
            )
        );
        assert_eq!(
            parse(&args(&[
                "--save-picker",
                "--initial-name",
                "report.pdf",
                "--output-file",
                "/tmp/out.txt",
                "/tmp",
            ])),
            (
                LaunchIntent::FilePicker(FilePickerOptions {
                    save: true,
                    multiple: false,
                    directory: false,
                    initial_dir: Some(PathBuf::from("/tmp")),
                    initial_name: Some("report.pdf".to_string()),
                    output_file: Some(PathBuf::from("/tmp/out.txt")),
                    title: None,
                    filters: Vec::new(),
                    current_filter: None,
                }),
                true
            )
        );
    }

    #[test]
    fn parses_picker_filters_and_the_current_one() {
        let filters = "Images\tmime:image/png\tglob:*.gif\nTexts\tglob:*.txt";
        let current = "Texts\tglob:*.txt";
        let (intent, _) = parse(&args(&[
            "--file-picker",
            "--filters",
            filters,
            "--current-filter",
            current,
            "/tmp",
        ]));
        let LaunchIntent::FilePicker(opts) = intent else {
            panic!("a picker launch");
        };
        let texts = PickerFilter {
            name: "Texts".to_string(),
            rules: vec![file_manager_core::FilterRule::Glob("*.txt".to_string())],
        };
        assert_eq!(opts.current_filter, Some(texts.clone()));
        assert_eq!(opts.filters.len(), 2);
        assert_eq!(opts.filters[1], texts);
        let (resolved, active) = resolve_picker_filters(&opts);
        assert_eq!(resolved.len(), 2);
        assert_eq!(active, Some(1));
    }

    /// A current filter that is not listed is appended by the resolution and made active.
    #[test]
    fn an_unlisted_current_filter_is_appended_and_active() {
        let (intent, _) = parse(&args(&[
            "--file-picker",
            "--current-filter",
            "Docs\tglob:*.pdf",
            "/tmp",
        ]));
        let LaunchIntent::FilePicker(opts) = intent else {
            panic!("a picker launch");
        };
        let docs = PickerFilter {
            name: "Docs".to_string(),
            rules: vec![file_manager_core::FilterRule::Glob("*.pdf".to_string())],
        };
        assert_eq!(opts.current_filter, Some(docs.clone()));
        assert!(opts.filters.is_empty());
        let (resolved, active) = resolve_picker_filters(&opts);
        assert_eq!(resolved, vec![docs]);
        assert_eq!(active, Some(0));
    }

    #[test]
    fn malformed_filter_text_is_a_cli_error() {
        assert_eq!(
            parse_cli_args(&args(&["--file-picker", "--filters", "Images\t*.png"])),
            Err("--filters: invalid filter rule \"*.png\": expected glob: or mime:".to_string())
        );
        assert_eq!(
            parse_cli_args(&args(&["--file-picker", "--current-filter", "\tglob:*.md"])),
            Err("--current-filter: invalid filter \"\\tglob:*.md\": empty name".to_string())
        );
        assert_eq!(
            parse_cli_args(&args(&["--file-picker", "--filters"])),
            Err("--filters needs a value".to_string())
        );
    }

    /// Launches that start their servers at once (one binds the socket first): exactly one
    /// serves, and every other one learns that an instance listens, so it hands its launch
    /// over instead of running as a second app with the saved windows open again.
    #[test]
    fn of_simultaneous_launches_one_serves_and_the_others_hand_over() {
        let dir = std::env::temp_dir().join(format!("fm-sock-race-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("fm.sock");
        for _ in 0..20 {
            let barrier = Arc::new(std::sync::Barrier::new(4));
            let starts: Vec<ServerStart> = (0..4)
                .map(|_| {
                    let (barrier, sock) = (barrier.clone(), sock.clone());
                    thread::spawn(move || {
                        barrier.wait();
                        start_server_at(sock, |_| {})
                    })
                })
                .collect::<Vec<_>>()
                .into_iter()
                .map(|handle| handle.join().unwrap())
                .collect();
            let serving = starts
                .iter()
                .filter(|s| matches!(s, ServerStart::Serving(_)))
                .count();
            let handed_over = starts
                .iter()
                .filter(|s| matches!(s, ServerStart::OtherInstance))
                .count();
            assert_eq!((serving, handed_over), (1, 3));
            // The guard removes the socket when it drops.
            drop(starts);
            assert!(!sock.exists());
        }
        std::fs::remove_dir_all(&dir).unwrap();
    }

    /// A server that shuts down while a new launch starts never removes the new launch's
    /// socket: the new server stays reachable.
    #[test]
    fn a_server_shutting_down_leaves_the_next_servers_socket() {
        let dir = std::env::temp_dir().join(format!("fm-sock-handover-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        let sock = dir.join("fm.sock");
        let ServerStart::Serving(mut old) = start_server_at(sock.clone(), |_| {}) else {
            panic!("the first server must serve");
        };
        for _ in 0..30 {
            let barrier = Arc::new(std::sync::Barrier::new(2));
            let closing = {
                let barrier = barrier.clone();
                thread::spawn(move || {
                    barrier.wait();
                    drop(old);
                })
            };
            barrier.wait();
            let next = loop {
                match start_server_at(sock.clone(), |_| {}) {
                    ServerStart::Serving(guard) => break guard,
                    ServerStart::OtherInstance => thread::yield_now(),
                    ServerStart::Unavailable => panic!("the socket must stay usable"),
                }
            };
            closing.join().unwrap();
            assert!(
                std::os::unix::net::UnixStream::connect(&sock).is_ok(),
                "the new server must be reachable"
            );
            old = next;
        }
        drop(old);
        std::fs::remove_dir_all(&dir).unwrap();
    }
}
