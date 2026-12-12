//! Ctrl+C+C through the clipboard listener API: no system-wide keyboard hook.
use super::DoubleClipboard;
use std::{
    sync::{Mutex, OnceLock, mpsc},
    time::Instant,
};
use windows_sys::Win32::{
    Foundation::{HWND, LPARAM, LRESULT, WPARAM},
    System::{
        DataExchange::{AddClipboardFormatListener, GetClipboardOwner},
        LibraryLoader::GetModuleHandleW,
    },
    UI::{
        Input::KeyboardAndMouse::{
            GetAsyncKeyState, VK_CONTROL, VK_LWIN, VK_MENU, VK_RWIN, VK_SHIFT,
        },
        WindowsAndMessaging::*,
    },
};

static STATE: OnceLock<Mutex<(DoubleClipboard, mpsc::SyncSender<()>)>> = OnceLock::new();

/// Ctrl alone is held and the new clipboard content does not come from this app.
fn ctrl_copy_by_other_app() -> bool {
    let down = |key: u16| unsafe { GetAsyncKeyState(key as i32) } < 0;
    if !down(VK_CONTROL) || [VK_SHIFT, VK_MENU, VK_LWIN, VK_RWIN].into_iter().any(down) {
        return false;
    }
    let owner = unsafe { GetClipboardOwner() };
    let mut process = 0;
    if !owner.is_null() {
        unsafe { GetWindowThreadProcessId(owner, &mut process) };
    }
    process != std::process::id()
}

unsafe extern "system" fn window_proc(
    hwnd: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_CLIPBOARDUPDATE {
        if let Some(state) = STATE.get()
            && let Ok(mut state) = state.lock()
            && state.0.update(ctrl_copy_by_other_app(), Instant::now())
        {
            let _ = state.1.try_send(());
        }
        return 0;
    }
    unsafe { DefWindowProcW(hwnd, message, wparam, lparam) }
}

pub fn start(app: tauri::AppHandle, ms: u64) {
    let (tx, rx) = mpsc::sync_channel(1);
    let _ = STATE.set(Mutex::new((DoubleClipboard::new(ms), tx)));
    let status_app = app.clone();
    std::thread::spawn(move || {
        let instance = unsafe { GetModuleHandleW(std::ptr::null()) };
        let class = windows_sys::w!("DeepLClientClipboardListener");
        let mut description: WNDCLASSW = unsafe { std::mem::zeroed() };
        description.lpfnWndProc = Some(window_proc);
        description.hInstance = instance;
        description.lpszClassName = class;
        // A message-only window: invisible, never in the taskbar or Alt+Tab.
        let hwnd = unsafe {
            RegisterClassW(&description);
            CreateWindowExW(
                0,
                class,
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                std::ptr::null_mut(),
                instance,
                std::ptr::null(),
            )
        };
        if hwnd.is_null() || unsafe { AddClipboardFormatListener(hwnd) } == 0 {
            crate::ui::set_hotkey_status(
                &status_app,
                "The Windows clipboard listener could not be registered.",
            );
            return;
        }
        crate::ui::set_hotkey_status(&status_app, &format!("Ctrl+C+C · {ms} ms (Windows)"));
        let mut message = unsafe { std::mem::zeroed() };
        while unsafe { GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) } > 0 {
            unsafe {
                TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
    });
    std::thread::spawn(move || {
        while rx.recv().is_ok() {
            // Leave the original copy shortcut untouched and allow its clipboard write.
            crate::ui::quick_from_clipboard(app.clone());
        }
    });
}
