#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

use rusta_browser::model::PersistedState;
use rusta_browser::store;
use rusta_browser::window;
use windows::core::{w, PCWSTR};
use windows::Win32::Foundation::{GetLastError, ERROR_ALREADY_EXISTS, HANDLE};
use windows::Win32::System::Com::{CoInitializeEx, COINIT_APARTMENTTHREADED};
use windows::Win32::System::Threading::CreateMutexW;
use windows::Win32::UI::HiDpi::{SetProcessDpiAwarenessContext, DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2};
use windows::Win32::UI::WindowsAndMessaging::{
    DispatchMessageW, FindWindowW, GetMessageW, MessageBoxW, TranslateMessage, MB_ICONERROR, MB_OK, MSG,
};

fn fatal(title: &str, text: &str) {
    let t: Vec<u16> = title.encode_utf16().chain(std::iter::once(0)).collect();
    let c: Vec<u16> = text.encode_utf16().chain(std::iter::once(0)).collect();
    unsafe {
        MessageBoxW(None, PCWSTR(c.as_ptr()), PCWSTR(t.as_ptr()), MB_OK | MB_ICONERROR);
    }
}

fn main() {
    // Elevated whole-device VPN helper mode. Runs before single-instance/UI setup.
    let args: Vec<String> = std::env::args().collect();
    if args.get(1).map(|a| a.as_str()) == Some("--vpn-helper") {
        if let Some(cfg) = args.get(2) {
            std::process::exit(rusta_browser::vpn::run_helper(cfg));
        }
        std::process::exit(2);
    }
    rusta_browser::socks::ensure_started();
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let _ = windows::Win32::UI::Shell::SetCurrentProcessExplicitAppUserModelID(w!("mr-r0ot.RustaBrowser"));
    }

    // Single instance: a second launch forwards its URL (or just activates Rusta).
    let mutex_name = w!("Local\\RustaBrowser.SingleInstance");
    let _mutex: Option<HANDLE> = unsafe { CreateMutexW(None, true, mutex_name).ok() };
    let already_running = unsafe { GetLastError() } == ERROR_ALREADY_EXISTS;
    let raw_arg: Option<String> = std::env::args()
        .skip(1)
        .find(|a| !a.trim().is_empty() && !a.starts_with('-') && !a.starts_with('/'));
    let startup_url = raw_arg
        .as_deref()
        .and_then(|a| rusta_browser::model::resolve_input(a, &rusta_browser::model::Settings::default()));
    if already_running {
        unsafe {
            if let Ok(existing) = FindWindowW(w!("RustaBrowserMain"), None) {
                window::send_to_running_instance(existing, startup_url.as_deref().unwrap_or(""));
                if !existing.0.is_null() {
                    let _ = windows::Win32::UI::WindowsAndMessaging::SetForegroundWindow(existing);
                }
            }
        }
        return;
    }

    window::register_window_class();
    let _ = window::init_store();
    let state: PersistedState = store::load_state_from(&store::data_dir());

    if let Err(e) = window::BrowserWindow::create_normal(state, startup_url) {
        fatal("Rusta could not start", &e);
        return;
    }

    let mut msg = MSG::default();
    unsafe {
        loop {
            let r = GetMessageW(&mut msg, None, 0, 0);
            if r.0 <= 0 {
                break;
            }
            let _ = TranslateMessage(&msg);
            DispatchMessageW(&msg);
        }
    }
}
