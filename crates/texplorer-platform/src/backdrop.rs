//! Native Windows DWM / Acrylic / Mica window backdrop controller.
//!
//! Works alongside GPUI's premultiplied-alpha DirectComposition swapchain:
//! - Windows 11 22H2+ (build 22621+): uses native `DWMWA_SYSTEMBACKDROP_TYPE` for
//!   Mica (`DWMSBT_MAINWINDOW`), Acrylic (`DWMSBT_TRANSIENTWINDOW` — zero drag lag),
//!   and Mica Alt (`DWMSBT_TABBEDWINDOW`) with full-client glass frame extension.
//! - Windows 11 21H2 (build 22000..22621): uses `DWMWA_MICA_EFFECT` for Mica and
//!   `SetWindowCompositionAttribute` for Acrylic.
//! - Windows 10 1809+ (build 17763+): falls back cleanly to `SetWindowCompositionAttribute`
//!   Acrylic blur so translucent modes remain functional across Windows versions.
//! - Always syncs `DWMWA_USE_IMMERSIVE_DARK_MODE` to TExplorer's active theme polarity
//!   and resets both DWM and SWCA state cleanly when switching modes or disabling (`None`).

use texplorer_core::WindowBackdrop;

/// Applies (or cleanly clears) the requested Windows backdrop material on `hwnd`.
///
/// Safe to call repeatedly when switching backdrop modes, themes, or waking a pre-warmed
/// tray window. A `hwnd` of `0` is ignored.
pub fn apply_window_backdrop(hwnd: isize, backdrop: WindowBackdrop, is_dark: bool) {
    #[cfg(windows)]
    win_impl::apply_window_backdrop(hwnd, backdrop, is_dark);

    #[cfg(not(windows))]
    {
        let _ = (hwnd, backdrop, is_dark);
    }
}

/// Returns `true` when the running OS natively supports Windows 11 Mica backdrops.
pub fn supports_native_mica() -> bool {
    #[cfg(windows)]
    {
        win_impl::windows_build_number() >= 22000
    }

    #[cfg(not(windows))]
    {
        false
    }
}

#[cfg(windows)]
mod win_impl {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::sync::OnceLock;

    use texplorer_core::WindowBackdrop;
    use windows_sys::Win32::Foundation::{BOOL, HWND};
    use windows_sys::Win32::System::LibraryLoader::{GetModuleHandleA, GetProcAddress};

    const DWMWA_USE_IMMERSIVE_DARK_MODE_PRE_20H1: u32 = 19;
    const DWMWA_USE_IMMERSIVE_DARK_MODE: u32 = 20;
    const DWMWA_SYSTEMBACKDROP_TYPE: u32 = 38;
    const DWMWA_MICA_EFFECT: u32 = 1029;

    const DWMSBT_NONE: u32 = 1;
    const DWMSBT_MAINWINDOW: u32 = 2;
    const DWMSBT_TRANSIENTWINDOW: u32 = 3;
    const DWMSBT_TABBEDWINDOW: u32 = 4;

    const WCA_ACCENT_POLICY: u32 = 19;
    const ACCENT_DISABLED: u32 = 0;
    const ACCENT_ENABLE_TRANSPARENTGRADIENT: u32 = 2;
    const ACCENT_ENABLE_ACRYLICBLURBEHIND: u32 = 4;

    #[repr(C)]
    struct Margins {
        cx_left_width: i32,
        cx_right_width: i32,
        cy_top_height: i32,
        cy_bottom_height: i32,
    }

    #[repr(C)]
    struct AccentPolicy {
        accent_state: u32,
        accent_flags: u32,
        gradient_color: u32,
        animation_id: u32,
    }

    #[repr(C)]
    struct WindowCompositionAttribData {
        attrib: u32,
        pv_data: *mut c_void,
        cb_data: usize,
    }

    #[repr(C)]
    struct RtlOsVersionInfoW {
        dw_os_version_info_size: u32,
        dw_major_version: u32,
        dw_minor_version: u32,
        dw_build_number: u32,
        dw_platform_id: u32,
        sz_csd_version: [u16; 128],
    }

    #[link(name = "dwmapi")]
    unsafe extern "system" {
        fn DwmSetWindowAttribute(
            hwnd: HWND,
            dwattribute: u32,
            pvattribute: *const c_void,
            cbattribute: u32,
        ) -> i32;

        fn DwmExtendFrameIntoClientArea(hwnd: HWND, pmarinset: *const Margins) -> i32;
    }

    pub fn windows_build_number() -> u32 {
        static BUILD: OnceLock<u32> = OnceLock::new();
        *BUILD.get_or_init(|| unsafe {
            let ntdll = GetModuleHandleA(c"ntdll.dll".as_ptr().cast());
            if ntdll.is_null() {
                return 0;
            }
            let Some(proc) = GetProcAddress(ntdll, c"RtlGetVersion".as_ptr().cast()) else {
                return 0;
            };
            type RtlGetVersionFn = unsafe extern "system" fn(*mut RtlOsVersionInfoW) -> i32;
            let rtl_get_version: RtlGetVersionFn = std::mem::transmute(proc);
            let mut info: RtlOsVersionInfoW = std::mem::zeroed();
            info.dw_os_version_info_size = size_of::<RtlOsVersionInfoW>() as u32;
            if rtl_get_version(&mut info) == 0 {
                info.dw_build_number
            } else {
                0
            }
        })
    }

    fn set_dwm_u32(hwnd: HWND, attr: u32, value: u32) -> bool {
        unsafe {
            DwmSetWindowAttribute(
                hwnd,
                attr,
                (&value as *const u32).cast(),
                size_of::<u32>() as u32,
            ) == 0
        }
    }

    fn set_dwm_dark_mode(hwnd: HWND, is_dark: bool, build: u32) {
        let val: BOOL = i32::from(is_dark);
        let attr = if build >= 19041 {
            DWMWA_USE_IMMERSIVE_DARK_MODE
        } else {
            DWMWA_USE_IMMERSIVE_DARK_MODE_PRE_20H1
        };
        unsafe {
            let _ = DwmSetWindowAttribute(
                hwnd,
                attr,
                (&val as *const BOOL).cast(),
                size_of::<BOOL>() as u32,
            );
        }
    }

    fn extend_frame(hwnd: HWND, extend_full_client: bool) {
        let m = if extend_full_client {
            Margins {
                cx_left_width: -1,
                cx_right_width: -1,
                cy_top_height: -1,
                cy_bottom_height: -1,
            }
        } else {
            Margins {
                cx_left_width: 0,
                cx_right_width: 0,
                cy_top_height: 0,
                cy_bottom_height: 0,
            }
        };
        unsafe {
            let _ = DwmExtendFrameIntoClientArea(hwnd, &m);
        }
    }

    fn set_window_composition_attribute(
        hwnd: HWND,
        state: u32,
        flags: u32,
        gradient_color: u32,
    ) {
        unsafe {
            let user32 = GetModuleHandleA(c"user32.dll".as_ptr().cast());
            if user32.is_null() {
                return;
            }
            let Some(proc) = GetProcAddress(
                user32,
                c"SetWindowCompositionAttribute".as_ptr().cast(),
            ) else {
                return;
            };
            type SwcaFn =
                unsafe extern "system" fn(HWND, *mut WindowCompositionAttribData) -> BOOL;
            let swca: SwcaFn = std::mem::transmute(proc);
            let mut policy = AccentPolicy {
                accent_state: state,
                accent_flags: flags,
                gradient_color,
                animation_id: 0,
            };
            let mut data = WindowCompositionAttribData {
                attrib: WCA_ACCENT_POLICY,
                pv_data: (&mut policy as *mut AccentPolicy).cast(),
                cb_data: size_of::<AccentPolicy>(),
            };
            let _ = swca(hwnd, &mut data);
        }
    }

    fn clear_dwm_system_backdrop(hwnd: HWND, build: u32) {
        if build >= 22621 {
            let _ = set_dwm_u32(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_NONE);
        } else if build >= 22000 {
            let _ = set_dwm_u32(hwnd, DWMWA_MICA_EFFECT, 0);
        }
    }

    fn apply_swca_acrylic_fallback(hwnd: HWND, build: u32) {
        if build < 17763 {
            return;
        }
        extend_frame(hwnd, false);
        // Alpha = 1 triggers the OS Acrylic blur layer while letting GPUI's calibrated
        // theme surfaces control the exact dark/light tint color and opacity.
        set_window_composition_attribute(hwnd, ACCENT_ENABLE_ACRYLICBLURBEHIND, 0, 0x01_00_00_00);
    }

    pub fn apply_window_backdrop(hwnd_raw: isize, backdrop: WindowBackdrop, is_dark: bool) {
        if hwnd_raw == 0 {
            return;
        }
        let hwnd = hwnd_raw as HWND;
        let build = windows_build_number();
        set_dwm_dark_mode(hwnd, is_dark, build);

        match backdrop {
            WindowBackdrop::None => {
                set_window_composition_attribute(hwnd, ACCENT_DISABLED, 0, 0);
                clear_dwm_system_backdrop(hwnd, build);
                extend_frame(hwnd, false);
            }
            WindowBackdrop::Acrylic => {
                if build >= 22621 {
                    set_window_composition_attribute(hwnd, ACCENT_DISABLED, 0, 0);
                    extend_frame(hwnd, true);
                    if !set_dwm_u32(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TRANSIENTWINDOW) {
                        apply_swca_acrylic_fallback(hwnd, build);
                    }
                } else {
                    apply_swca_acrylic_fallback(hwnd, build);
                }
            }
            WindowBackdrop::Mica => {
                if build >= 22621 {
                    set_window_composition_attribute(hwnd, ACCENT_DISABLED, 0, 0);
                    extend_frame(hwnd, true);
                    let _ = set_dwm_u32(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_MAINWINDOW);
                } else if build >= 22000 {
                    set_window_composition_attribute(hwnd, ACCENT_DISABLED, 0, 0);
                    extend_frame(hwnd, true);
                    let _ = set_dwm_u32(hwnd, DWMWA_MICA_EFFECT, 1);
                } else {
                    apply_swca_acrylic_fallback(hwnd, build);
                }
            }
            WindowBackdrop::MicaAlt => {
                if build >= 22621 {
                    set_window_composition_attribute(hwnd, ACCENT_DISABLED, 0, 0);
                    extend_frame(hwnd, true);
                    let _ = set_dwm_u32(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, DWMSBT_TABBEDWINDOW);
                } else if build >= 22000 {
                    set_window_composition_attribute(hwnd, ACCENT_DISABLED, 0, 0);
                    extend_frame(hwnd, true);
                    let _ = set_dwm_u32(hwnd, DWMWA_MICA_EFFECT, 1);
                } else {
                    apply_swca_acrylic_fallback(hwnd, build);
                }
            }
            WindowBackdrop::Transparent => {
                clear_dwm_system_backdrop(hwnd, build);
                extend_frame(hwnd, false);
                if build >= 17763 {
                    set_window_composition_attribute(
                        hwnd,
                        ACCENT_ENABLE_TRANSPARENTGRADIENT,
                        2,
                        0,
                    );
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn null_hwnd_is_ignored_safely() {
        apply_window_backdrop(0, WindowBackdrop::None, true);
        apply_window_backdrop(0, WindowBackdrop::Acrylic, true);
        apply_window_backdrop(0, WindowBackdrop::Mica, false);
        apply_window_backdrop(0, WindowBackdrop::MicaAlt, true);
        apply_window_backdrop(0, WindowBackdrop::Transparent, false);
    }

    #[cfg(windows)]
    #[test]
    fn reads_non_zero_windows_build_number() {
        assert!(win_impl::windows_build_number() > 0);
    }
}
