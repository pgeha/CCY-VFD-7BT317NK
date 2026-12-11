use crate::transport::WorkerCmd;
use std::sync::mpsc::Sender;
use std::sync::atomic::{AtomicBool, AtomicIsize, Ordering};
use std::sync::OnceLock;
use vfd_proto::VfdCommand;

#[cfg(windows)]
mod win {
    use super::*;
    use std::ffi::OsStr;
    use std::os::windows::ffi::OsStrExt;
    use std::ptr::{null, null_mut};
    use std::thread;
    use windows_sys::Win32::Foundation::{HWND, LPARAM, LRESULT, POINT, WPARAM};
    use windows_sys::Win32::Graphics::Gdi::{
        BI_RGB, BITMAPINFO, BITMAPINFOHEADER, CreateBitmap, CreateDIBSection, DIB_RGB_COLORS,
        DeleteObject, GetDC, ReleaseDC,
    };
    use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
    use windows_sys::Win32::UI::Shell::{
        NIF_ICON, NIF_MESSAGE, NIF_TIP, NIM_ADD, NIM_DELETE, NOTIFYICONDATAW, Shell_NotifyIconW,
    };
    use windows_sys::Win32::UI::WindowsAndMessaging::{
        AppendMenuW, CreateIconIndirect, CreatePopupMenu, CreateWindowExW, DefWindowProcW,
        DestroyIcon, DestroyMenu, DispatchMessageW, GetCursorPos, GetMessageW, HICON, ICONINFO,
        MF_SEPARATOR, MF_STRING, MSG, RegisterClassW, SW_HIDE, SW_RESTORE, SW_SHOW,
        SetForegroundWindow, ShowWindow, TPM_BOTTOMALIGN, TPM_LEFTALIGN, TrackPopupMenu,
        TranslateMessage, WM_APP, WM_COMMAND, WM_LBUTTONDBLCLK, WM_LBUTTONUP, WM_RBUTTONUP,
        WNDCLASSW,
    };

    const WM_TRAY_ICON: u32 = WM_APP + 101;
    const TRAY_UID: u32 = 1;
    const CMD_SHOW: usize = 1001;
    const CMD_HIDE: usize = 1002;
    const CMD_CLEAR_CLOCK: usize = 1003;
    const CMD_QUIT: usize = 1004;

    static MAIN_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_HWND: AtomicIsize = AtomicIsize::new(0);
    static TRAY_INITIALIZED: AtomicBool = AtomicBool::new(false);
    static WORKER_TX: OnceLock<Sender<WorkerCmd>> = OnceLock::new();

    fn to_wide(s: &str) -> Vec<u16> {
        OsStr::new(s)
            .encode_wide()
            .chain(std::iter::once(0))
            .collect()
    }

    /// 在内存中生成一个 16x16 荧光青绿色 VFD 图标（无需外部 .ico 文件）
    unsafe fn create_vfd_icon() -> HICON {
        let size: i32 = 16;
        let mut pixels = [0u32; 256];
        for y in 0..16usize {
            for x in 0..16usize {
                let border = x == 0 || x == 15 || y == 1 || y == 14;
                let bg = y >= 1 && y <= 14;
                // 在黑底玻璃管中间画 3 条荧光青色段码横杠
                let seg = ((y == 5 || y == 8 || y == 11) && ((x >= 3 && x <= 6) || (x >= 9 && x <= 12)))
                    || ((y >= 5 && y <= 11) && (x == 3 || x == 6 || x == 9 || x == 12));
                pixels[y * 16 + x] = if !bg {
                    0x0000_0000
                } else if seg {
                    0xFF1E_F7E8 // 荧光青绿 (ARGB)
                } else if border {
                    0xFF1F_5F63
                } else {
                    0xFF06_1216
                };
            }
        }

        let mut bmi: BITMAPINFO = unsafe { std::mem::zeroed() };
        bmi.bmiHeader.biSize = std::mem::size_of::<BITMAPINFOHEADER>() as u32;
        bmi.bmiHeader.biWidth = size;
        bmi.bmiHeader.biHeight = -size; // top-down
        bmi.bmiHeader.biPlanes = 1;
        bmi.bmiHeader.biBitCount = 32;
        bmi.bmiHeader.biCompression = BI_RGB;

        let mut bits: *mut std::ffi::c_void = null_mut();
        let hdc = unsafe { GetDC(0) };
        let hbm_color = unsafe { CreateDIBSection(hdc, &bmi, DIB_RGB_COLORS, &mut bits, 0, 0) };
        unsafe { ReleaseDC(0, hdc) };
        if !bits.is_null() {
            unsafe {
                std::ptr::copy_nonoverlapping(pixels.as_ptr(), bits as *mut u32, pixels.len());
            }
        }
        let mask_bits = [0u8; 64];
        let hbm_mask = unsafe { CreateBitmap(size, size, 1, 1, mask_bits.as_ptr() as *const _) };

        let icon_info = ICONINFO {
            fIcon: 1,
            xHotspot: 0,
            yHotspot: 0,
            hbmMask: hbm_mask,
            hbmColor: hbm_color,
        };
        let hicon = unsafe { CreateIconIndirect(&icon_info) };
        unsafe {
            DeleteObject(hbm_color);
            DeleteObject(hbm_mask);
        }
        hicon
    }

    pub fn show_main_window() {
        let hwnd = MAIN_HWND.load(Ordering::SeqCst) as HWND;
        if hwnd != 0 {
            unsafe {
                ShowWindow(hwnd, SW_SHOW);
                ShowWindow(hwnd, SW_RESTORE);
                SetForegroundWindow(hwnd);
            }
        }
    }

    pub fn hide_main_window() {
        let hwnd = MAIN_HWND.load(Ordering::SeqCst) as HWND;
        if hwnd != 0 {
            unsafe {
                ShowWindow(hwnd, SW_HIDE);
            }
        }
    }

    pub fn remove_tray() {
        let tray_hwnd = TRAY_HWND.load(Ordering::SeqCst) as HWND;
        if tray_hwnd != 0 {
            unsafe {
                let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
                nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
                nid.hWnd = tray_hwnd;
                nid.uID = TRAY_UID;
                Shell_NotifyIconW(NIM_DELETE, &nid);
            }
        }
    }

    unsafe extern "system" fn tray_wnd_proc(
        hwnd: HWND,
        msg: u32,
        wparam: WPARAM,
        lparam: LPARAM,
    ) -> LRESULT {
        match msg {
            WM_TRAY_ICON => {
                let ev = (lparam & 0xFFFF) as u32;
                if ev == WM_LBUTTONUP || ev == WM_LBUTTONDBLCLK {
                    show_main_window();
                } else if ev == WM_RBUTTONUP {
                    unsafe {
                        let menu = CreatePopupMenu();
                        let s_show = to_wide("显示 VFD Studio");
                        let s_hide = to_wide("隐藏到后台托盘");
                        let s_clock = to_wide("恢复 VFD 时钟");
                        let s_quit = to_wide("退出程序");

                        AppendMenuW(menu, MF_STRING, CMD_SHOW, s_show.as_ptr());
                        AppendMenuW(menu, MF_STRING, CMD_HIDE, s_hide.as_ptr());
                        AppendMenuW(menu, MF_STRING, CMD_CLEAR_CLOCK, s_clock.as_ptr());
                        AppendMenuW(menu, MF_SEPARATOR, 0, null());
                        AppendMenuW(menu, MF_STRING, CMD_QUIT, s_quit.as_ptr());

                        let mut pt = POINT { x: 0, y: 0 };
                        GetCursorPos(&mut pt);
                        SetForegroundWindow(hwnd);
                        TrackPopupMenu(
                            menu,
                            TPM_LEFTALIGN | TPM_BOTTOMALIGN,
                            pt.x,
                            pt.y,
                            0,
                            hwnd,
                            null(),
                        );
                        DestroyMenu(menu);
                    }
                }
                0
            }
            WM_COMMAND => {
                let cmd = wparam & 0xFFFF;
                match cmd {
                    CMD_SHOW => show_main_window(),
                    CMD_HIDE => hide_main_window(),
                    CMD_CLEAR_CLOCK => {
                        if let Some(tx) = WORKER_TX.get() {
                            let _ = tx.send(WorkerCmd::SendCmd(VfdCommand::Clear));
                        }
                    }
                    CMD_QUIT => {
                        remove_tray();
                        std::process::exit(0);
                    }
                    _ => {}
                }
                0
            }
            _ => unsafe { DefWindowProcW(hwnd, msg, wparam, lparam) },
        }
    }

    pub fn init_tray(main_hwnd: isize, tx: Sender<WorkerCmd>) {
        MAIN_HWND.store(main_hwnd, Ordering::SeqCst);
        let _ = WORKER_TX.set(tx);
        if TRAY_INITIALIZED.swap(true, Ordering::SeqCst) {
            return;
        }

        thread::spawn(move || unsafe {
            let hinst = GetModuleHandleW(null());
            let class_name = to_wide("VfdStudioTrayClass");

            let wc = WNDCLASSW {
                style: 0,
                lpfnWndProc: Some(tray_wnd_proc),
                cbClsExtra: 0,
                cbWndExtra: 0,
                hInstance: hinst,
                hIcon: 0,
                hCursor: 0,
                hbrBackground: 0,
                lpszMenuName: null(),
                lpszClassName: class_name.as_ptr(),
            };
            RegisterClassW(&wc);

            let tray_hwnd = CreateWindowExW(
                0,
                class_name.as_ptr(),
                class_name.as_ptr(),
                0,
                0,
                0,
                0,
                0,
                0,
                0,
                hinst,
                null(),
            );
            if tray_hwnd == 0 {
                return;
            }
            TRAY_HWND.store(tray_hwnd as isize, Ordering::SeqCst);

            let hicon = create_vfd_icon();
            let mut nid: NOTIFYICONDATAW = std::mem::zeroed();
            nid.cbSize = std::mem::size_of::<NOTIFYICONDATAW>() as u32;
            nid.hWnd = tray_hwnd;
            nid.uID = TRAY_UID;
            nid.uFlags = NIF_MESSAGE | NIF_ICON | NIF_TIP;
            nid.uCallbackMessage = WM_TRAY_ICON;
            nid.hIcon = hicon;

            let tip = to_wide("VFD Studio · 后台运行中（点击显示窗口）");
            let copy_len = tip.len().min(nid.szTip.len());
            nid.szTip[..copy_len].copy_from_slice(&tip[..copy_len]);

            Shell_NotifyIconW(NIM_ADD, &nid);

            let mut msg: MSG = std::mem::zeroed();
            while GetMessageW(&mut msg, 0, 0, 0) > 0 {
                TranslateMessage(&msg);
                DispatchMessageW(&msg);
            }

            Shell_NotifyIconW(NIM_DELETE, &nid);
            if hicon != 0 {
                DestroyIcon(hicon);
            }
        });
    }
}

#[cfg(windows)]
pub use win::{hide_main_window, init_tray, remove_tray, show_main_window};

#[cfg(not(windows))]
pub fn init_tray(_main_hwnd: isize, _tx: Sender<WorkerCmd>) {}
#[cfg(not(windows))]
pub fn hide_main_window() {}
#[cfg(not(windows))]
pub fn show_main_window() {}
#[cfg(not(windows))]
pub fn remove_tray() {}
