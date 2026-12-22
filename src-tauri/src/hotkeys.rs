//! The message queue and the registrations belong to this one worker thread.
//! Only the three explicit combinations generate messages. No keyboard hook.
use std::sync::{mpsc, Mutex};
use std::thread::{self, JoinHandle};
use tauri::AppHandle;
use windows_sys::Win32::System::Threading::GetCurrentThreadId;
use windows_sys::Win32::UI::Input::KeyboardAndMouse::{
    RegisterHotKey, UnregisterHotKey, MOD_ALT, MOD_CONTROL, MOD_NOREPEAT,
};
use windows_sys::Win32::UI::WindowsAndMessaging::{
    GetMessageW, PeekMessageW, PostThreadMessageW, MSG, PM_NOREMOVE, WM_HOTKEY, WM_QUIT,
};

struct Worker {
    id: u32,
    handle: JoinHandle<()>,
    unavailable: Vec<String>,
}

static WORKER: Mutex<Option<Worker>> = Mutex::new(None);
const KEYS: [(u8, &str); 3] = [(b'L', "lista"), (b'N', "nova"), (b'B', "bloquear")];

pub fn unavailable() -> Vec<String> {
    let slot = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    slot.as_ref().map(|w| w.unavailable.clone()).unwrap_or_default()
}

pub fn configure(app: &AppHandle, enabled: bool) -> Result<(), String> {
    let mut slot = WORKER.lock().unwrap_or_else(|e| e.into_inner());
    if let Some(w) = slot.as_ref() {
        if enabled && !w.handle.is_finished() {
            return Ok(());
        }
        // The worker signals readiness only after creating its message queue.
        if !w.handle.is_finished() && unsafe { PostThreadMessageW(w.id, WM_QUIT, 0, 0) } == 0 {
            return Err("Não foi possível desativar os atalhos".into());
        }
        if let Some(w) = slot.take() {
            let _ = w.handle.join();
        }
    }
    if !enabled {
        return Ok(());
    }
    let app = app.clone();
    let (tx, rx) = mpsc::sync_channel(1);
    let handle = thread::Builder::new().name("sec-notes-shortcuts".into()).spawn(move || {
        let mut msg = MSG::default();
        let hwnd = std::ptr::null_mut();
        // SAFETY: all calls use this thread's own queue and a live MSG on its stack.
        unsafe { PeekMessageW(&mut msg, hwnd, 0, 0, PM_NOREMOVE); }
        let mut registered = Vec::new();
        let mut unavailable = Vec::new();
        for (i, (key, _)) in KEYS.iter().enumerate() {
            let id = (i + 1) as i32;
            let flags = MOD_CONTROL | MOD_ALT | MOD_NOREPEAT;
            if unsafe { RegisterHotKey(hwnd, id, flags, u32::from(*key)) } != 0 {
                registered.push(id);
            } else {
                unavailable.push(format!("Ctrl+Alt+{}", char::from(*key)));
            }
        }
        if tx.send((unsafe { GetCurrentThreadId() }, unavailable)).is_ok() {
            while unsafe { GetMessageW(&mut msg, hwnd, 0, 0) } > 0 {
                if msg.message == WM_HOTKEY && registered.contains(&(msg.wParam as i32)) {
                    if let Some((_, action)) = KEYS.get(msg.wParam.wrapping_sub(1)) {
                        crate::app::shortcut(&app, action);
                    }
                }
            }
        }
        for id in registered {
            unsafe { UnregisterHotKey(hwnd, id); }
        }
    }).map_err(|_| "Falha ao iniciar os atalhos".to_string())?;
    let (id, unavailable) = rx.recv().map_err(|_| "Falha ao registrar os atalhos".to_string())?;
    *slot = Some(Worker { id, handle, unavailable });
    Ok(())
}
