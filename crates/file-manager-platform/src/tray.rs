//! Native Windows System Tray icon for File Manager Instant Launch (zero external crates).
//!
//! Runs on a dedicated 0% idle CPU Win32 message-loop thread, automatically survives
//! `explorer.exe` restarts (`TaskbarCreated`), and cleans up its notification icon on `Drop`.

/// User command triggered from the Windows System Tray icon or context menu.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TrayCommand {
    /// Left-click / double-click / "Open File Manager": reveal hidden warm window or focus visible window.
    ShowOrFocus,
    /// "New Window": open an additional window inside the already-warm GPUI process.
    NewWindow,
    /// "Exit File Manager" or Windows session shutdown (`WM_ENDSESSION`): exit cleanly.
    Quit,
}

/// RAII handle keeping the Windows System Tray icon alive; removes the icon when dropped.
pub struct TrayIconGuard {
    #[cfg(target_os = "windows")]
    hwnd: isize,
    #[cfg(target_os = "windows")]
    thread: Option<std::thread::JoinHandle<()>>,
}

impl Drop for TrayIconGuard {
    fn drop(&mut self) {
        #[cfg(target_os = "windows")]
        {
            use windows_sys::Win32::Foundation::HWND;
            use windows_sys::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_CLOSE};

            if self.hwnd != 0 {
                unsafe {
                    let _ = PostMessageW(self.hwnd as HWND, WM_CLOSE, 0, 0);
                }
                self.hwnd = 0;
            }
            if let Some(handle) = self.thread.take() {
                let _ = handle.join();
            }
        }
    }
}

/// Starts the Windows System Tray icon on a dedicated Win32 message thread.
/// Returns `None` on non-Windows platforms or if tray registration fails.
#[cfg(target_os = "windows")]
pub fn start_system_tray(
    on_command: impl Fn(TrayCommand) + Send + 'static,
) -> Option<TrayIconGuard> {
    use std::sync::atomic::{AtomicU32, Ordering};
    use std::sync::mpsc;
    use std::thread;

    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        ExtractIconExW, NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW,
        Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreatePopupMenu, CreateWindowExW, DefWindowProcW, DestroyIcon, DestroyMenu,
        DestroyWindow, DispatchMessageW, GWLP_USERDATA, GetCursorPos, GetMessageW,
        GetWindowLongPtrW, HICON, HWND_MESSAGE, IDI_APPLICATION, LoadIconW, MF_SEPARATOR,
        MF_STRING, MSG, PostMessageW, PostQuitMessage, RegisterClassW, RegisterWindowMessageW,
        SetForegroundWindow, SetMenuDefaultItem, SetWindowLongPtrW, TPM_BOTTOMALIGN, TPM_LEFTALIGN,
        TPM_NONOTIFY, TPM_RETURNCMD, TPM_RIGHTBUTTON, TrackPopupMenu, TranslateMessage, WM_APP,
        WM_CLOSE, WM_DESTROY, WM_ENDSESSION, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_NULL, WM_RBUTTONUP,
        WNDCLASSW,
    };

    const TRAY_CLASS: &str = "FileManagerTrayWindowClassV1";
    const WM_TRAY_CALLBACK: u32 = WM_APP + 42;
    const TRAY_ICON_UID: u32 = 1;
    const MENU_OPEN: u32 = 1001;
    const MENU_NEW_WINDOW: u32 = 1002;
    const MENU_EXIT: u32 = 1003;

    static TASKBAR_CREATED_MSG: AtomicU32 = AtomicU32::new(0);

    struct TrayState {
        on_command: Box<dyn Fn(TrayCommand) + Send>,
        hicon: HICON,
        owns_icon: bool,
    }

    fn to_wide(s: &str) -> Vec<u16> {
        s.encode_utf16().chain(std::iter::once(0)).collect()
    }

    fn load_app_tray_icon() -> (HICON, bool) {
        if let Ok(exe) = std::env::current_exe() {
            let wide: Vec<u16> = exe
                .as_os_str()
                .to_string_lossy()
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect();
            let mut small_icon: HICON = std::ptr::null_mut();
            let extracted = unsafe {
                ExtractIconExW(wide.as_ptr(), 0, std::ptr::null_mut(), &mut small_icon, 1)
            };
            if extracted > 0 && !small_icon.is_null() {
                return (small_icon, true);
            }
        }
        let fallback = unsafe { LoadIconW(std::ptr::null_mut(), IDI_APPLICATION) };
        (fallback, false)
    }

    fn make_nid(hwnd: HWND, hicon: HICON) -> NOTIFYICONDATAW {
        let mut nid: NOTIFYICONDATAW = unsafe { std::mem::zeroed() };
        nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
        nid.hWnd = hwnd;
        nid.uID = TRAY_ICON_UID;
        nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
        nid.uCallbackMessage = WM_TRAY_CALLBACK;
        nid.hIcon = hicon;
        let tip: Vec<u16> = "File Manager — Instant Launch Ready"
            .encode_utf16()
            .collect();
        let copy_len = tip.len().min(nid.szTip.len().saturating_sub(1));
        nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);
        nid
    }

    fn show_tray_context_menu(hwnd: HWND, state: &TrayState) {
        unsafe {
            let hmenu = CreatePopupMenu();
            if hmenu.is_null() {
                return;
            }
            let open_lbl = to_wide("Open File Manager");
            let new_win_lbl = to_wide("New Window");
            let exit_lbl = to_wide("Exit File Manager");

            let _ = AppendMenuW(hmenu, MF_STRING, MENU_OPEN as usize, open_lbl.as_ptr());
            let _ = AppendMenuW(
                hmenu,
                MF_STRING,
                MENU_NEW_WINDOW as usize,
                new_win_lbl.as_ptr(),
            );
            let _ = AppendMenuW(hmenu, MF_SEPARATOR, 0, std::ptr::null());
            let _ = AppendMenuW(hmenu, MF_STRING, MENU_EXIT as usize, exit_lbl.as_ptr());
            let _ = SetMenuDefaultItem(hmenu, MENU_OPEN, 0);

            let mut pt = POINT { x: 0, y: 0 };
            let _ = GetCursorPos(&mut pt);
            let _ = SetForegroundWindow(hwnd);

            let selected = TrackPopupMenu(
                hmenu,
                TPM_LEFTALIGN | TPM_BOTTOMALIGN | TPM_RIGHTBUTTON | TPM_NONOTIFY | TPM_RETURNCMD,
                pt.x,
                pt.y,
                0,
                hwnd,
                std::ptr::null(),
            ) as u32;

            let _ = PostMessageW(hwnd, WM_NULL, 0, 0);
            let _ = DestroyMenu(hmenu);

            match selected {
                MENU_OPEN => (state.on_command)(TrayCommand::ShowOrFocus),
                MENU_NEW_WINDOW => (state.on_command)(TrayCommand::NewWindow),
                MENU_EXIT => (state.on_command)(TrayCommand::Quit),
                _ => {}
            }
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        let state_ptr = unsafe { GetWindowLongPtrW(hwnd, GWLP_USERDATA) as *mut TrayState };
        let taskbar_msg = TASKBAR_CREATED_MSG.load(Ordering::Relaxed);
        if taskbar_msg != 0 && msg == taskbar_msg && !state_ptr.is_null() {
            let state = unsafe { &*state_ptr };
            let nid = make_nid(hwnd, state.hicon);
            unsafe {
                let _ = Shell_NotifyIconW(NIM_ADD, &nid);
            }
            return 0;
        }

        match msg {
            WM_TRAY_CALLBACK => {
                if !state_ptr.is_null() {
                    let state = unsafe { &*state_ptr };
                    let mouse_msg = (lparam as u32) & 0xFFFF;
                    match mouse_msg {
                        WM_LBUTTONUP | WM_LBUTTONDBLCLK => {
                            (state.on_command)(TrayCommand::ShowOrFocus);
                        }
                        WM_RBUTTONUP => {
                            show_tray_context_menu(hwnd, state);
                        }
                        _ => {}
                    }
                }
                0
            }
            WM_ENDSESSION => {
                if wparam != 0 && !state_ptr.is_null() {
                    let state = unsafe { &*state_ptr };
                    (state.on_command)(TrayCommand::Quit);
                }
                0
            }
            WM_CLOSE => {
                unsafe {
                    let _ = DestroyWindow(hwnd);
                }
                0
            }
            WM_DESTROY => {
                if !state_ptr.is_null() {
                    let state = unsafe { Box::from_raw(state_ptr) };
                    unsafe {
                        SetWindowLongPtrW(hwnd, GWLP_USERDATA, 0);
                        let nid = make_nid(hwnd, state.hicon);
                        let _ = Shell_NotifyIconW(NIM_DELETE, &nid);
                        if state.owns_icon && !state.hicon.is_null() {
                            let _ = DestroyIcon(state.hicon);
                        }
                    }
                }
                unsafe { PostQuitMessage(0) };
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    let (ready_tx, ready_rx) = mpsc::channel::<Option<isize>>();
    let thread = thread::Builder::new()
        .name("file-manager-tray".to_string())
        .spawn(move || unsafe {
            let hinstance = GetModuleHandleW(std::ptr::null());
            let class_w = to_wide(TRAY_CLASS);
            let wc = WNDCLASSW {
                lpfnWndProc: Some(tray_wnd_proc),
                hInstance: hinstance,
                lpszClassName: class_w.as_ptr(),
                ..std::mem::zeroed()
            };
            let _ = RegisterClassW(&wc);

            let taskbar_w = to_wide("TaskbarCreated");
            let tb_msg = RegisterWindowMessageW(taskbar_w.as_ptr());
            TASKBAR_CREATED_MSG.store(tb_msg, Ordering::Relaxed);

            let hwnd = CreateWindowExW(
                0,
                class_w.as_ptr(),
                class_w.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                hinstance,
                std::ptr::null(),
            );
            if hwnd.is_null() {
                let _ = ready_tx.send(None);
                return;
            }

            let (hicon, owns_icon) = load_app_tray_icon();
            let state = Box::new(TrayState {
                on_command: Box::new(on_command),
                hicon,
                owns_icon,
            });
            let state_ptr = Box::into_raw(state);
            SetWindowLongPtrW(hwnd, GWLP_USERDATA, state_ptr as isize);

            let nid = make_nid(hwnd, hicon);
            let added = Shell_NotifyIconW(NIM_ADD, &nid);
            if added == 0 {
                let _ = DestroyWindow(hwnd);
                let _ = ready_tx.send(None);
                return;
            }

            let _ = ready_tx.send(Some(hwnd as isize));

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, std::ptr::null_mut(), 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }
        })
        .ok()?;

    match ready_rx.recv().ok().flatten() {
        Some(hwnd) => Some(TrayIconGuard {
            hwnd,
            thread: Some(thread),
        }),
        None => {
            let _ = thread.join();
            None
        }
    }
}

#[cfg(not(target_os = "windows"))]
pub fn start_system_tray(
    _on_command: impl Fn(TrayCommand) + Send + 'static,
) -> Option<TrayIconGuard> {
    None
}
