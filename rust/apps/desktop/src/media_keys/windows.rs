//! Volume keys on Windows: a low-level keyboard hook.

use super::{dispatch, held_key, Key, KeyEvent};
use std::sync::Mutex;
use windows_sys::Win32::Foundation::{LPARAM, LRESULT, WPARAM};
use windows_sys::Win32::System::LibraryLoader::GetModuleHandleW;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{GetAsyncKeyState, VK_MENU, VK_SHIFT};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    CallNextHookEx, GetMessageW, PostThreadMessageW, SetWindowsHookExW, UnhookWindowsHookEx,
    HC_ACTION, KBDLLHOOKSTRUCT, MSG, WH_KEYBOARD_LL, WM_KEYDOWN, WM_QUIT, WM_SYSKEYDOWN,
};

pub const NAME: &str = "windows";
pub const SUPPORTED: bool = true;

/// Id of the hook thread while it runs its loop. Set and cleared under this lock, so a
/// `Some` id always names a thread that has not yet exited.
static THREAD: Mutex<Option<u32>> = Mutex::new(None);

fn set_thread(id: Option<u32>) {
    *THREAD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner()) = id;
}

unsafe extern "system" fn hook(code: i32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if code == HC_ACTION as i32 {
        // SAFETY: this runs only for HC_ACTION under WH_KEYBOARD_LL, where Windows passes
        // lparam as a KBDLLHOOKSTRUCT that is valid for the duration of this call. The
        // reference does not outlive the call.
        let info = unsafe { &*(lparam as *const KBDLLHOOKSTRUCT) };
        let key = match info.vkCode {
            0xAF => Some(Key::Up),   // VK_VOLUME_UP
            0xAE => Some(Key::Down), // VK_VOLUME_DOWN
            0xAD => Some(Key::Mute), // VK_VOLUME_MUTE
            _ => None,
        };
        if let Some(key) = key {
            let down = wparam == WM_KEYDOWN as WPARAM || wparam == WM_SYSKEYDOWN as WPARAM;
            // Windows has no repeat flag here: a key-down while held is a repeat.
            let repeat = down && held_key() == Some(key);
            // SAFETY: GetAsyncKeyState takes only a virtual-key code and returns a state word;
            // it touches no memory of ours. Both calls below (VK_MENU, VK_SHIFT) are of this
            // kind.
            let fine =
                super::fine_from_state(unsafe { GetAsyncKeyState(VK_MENU as i32) }, unsafe {
                    GetAsyncKeyState(VK_SHIFT as i32)
                });
            if dispatch(KeyEvent { key, down, repeat }, fine) {
                return 1;
            }
        }
    }
    // SAFETY: called from within the hook procedure with the hook's own arguments, as
    // CallNextHookEx requires. Windows ignores the hook-handle argument, so passing null is
    // allowed.
    unsafe { CallNextHookEx(std::ptr::null_mut(), code, wparam, lparam) }
}

pub fn may_listen(_prompt: bool) -> bool {
    true
}

pub fn may_take_over(_prompt: bool) -> bool {
    true
}

pub fn clear(_service: &str, _identifier: &str) {}

pub fn active() -> bool {
    THREAD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner())
        .is_some()
}

pub fn start(_mode: super::Mode) -> Option<std::thread::JoinHandle<()>> {
    let (ready, started) = std::sync::mpsc::channel();
    // SAFETY: everything in this closure runs on the thread that owns the hook, because
    // SetWindowsHookExW and UnhookWindowsHookEx must match a message loop on one thread.
    // GetModuleHandleW(NULL) names the executable, which contains `hook`. A null handle from
    // SetWindowsHookExW is returned before anything else is done with it. The handle is
    // unhooked exactly once, after the loop ends and the thread id is cleared. `message` is
    // a zeroed MSG that GetMessageW fills.
    let handle = std::thread::Builder::new()
        .name("neutrafi-volume-key-hook".into())
        .spawn(move || unsafe {
            let module = GetModuleHandleW(std::ptr::null());
            let handle = SetWindowsHookExW(WH_KEYBOARD_LL, Some(hook), module, 0);
            if handle.is_null() {
                tracing::error!("volume key hook could not be installed");
                let _ = ready.send(());
                return;
            }
            set_thread(Some(GetCurrentThreadId()));
            let _ = ready.send(());
            let mut message: MSG = std::mem::zeroed();
            while GetMessageW(&mut message, std::ptr::null_mut(), 0, 0) > 0 {}
            set_thread(None);
            UnhookWindowsHookEx(handle);
        })
        .ok()?;
    // Wait until the id is published, so a stop() right after start() cannot miss the thread
    // and leave join() in refresh() waiting on a loop that never ends.
    let _ = started.recv();
    Some(handle)
}

pub fn stop() {
    let slot = THREAD
        .lock()
        .unwrap_or_else(|poisoned| poisoned.into_inner());
    if let Some(thread) = *slot {
        // SAFETY: PostThreadMessageW takes two integers and no pointers. A `Some` id was read
        // under the lock, and the hook thread clears it under the same lock before it returns
        // from its loop. So the thread has not exited, and its id cannot have been recycled.
        unsafe { PostThreadMessageW(thread, WM_QUIT, 0, 0) };
    }
}
