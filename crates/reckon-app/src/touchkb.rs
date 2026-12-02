//! The touch keyboard on Windows. Windows opens it by itself only for text
//! fields it knows about, through UI Automation, and GPUI draws its own
//! text without reporting any. So a finger or pen tap on a text area opens
//! it here instead. Mouse clicks leave it alone.
//!
//! Windows 11 (and late Windows 10) has an API for this, `InputPane` through
//! `IInputPaneInterop`. Older Windows 10 has only the touch keyboard's own
//! `ITipInvocation::Toggle`, which is undocumented but long used for this.

use gpui::Window;
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows::core::{interface, IUnknown, IUnknown_Vtbl, GUID, HRESULT, PCWSTR};
use windows::Win32::Foundation::HWND;
use windows::Win32::System::Com::{CoCreateInstance, CLSCTX_INPROC_SERVER, CLSCTX_LOCAL_SERVER};
use windows::Win32::System::WinRT::IInputPaneInterop;
use windows::Win32::UI::Input::{
    GetCurrentInputMessageSource, IMDT_PEN, IMDT_TOUCH, INPUT_MESSAGE_SOURCE,
};
use windows::Win32::UI::Shell::ShellExecuteW;
use windows::Win32::UI::WindowsAndMessaging::{
    FindWindowW, GetMessageExtraInfo, GetWindowLongW, GWL_STYLE, SW_SHOWNORMAL, WS_DISABLED,
    WS_VISIBLE,
};
use windows::UI::ViewManagement::InputPane;

/// The window under a tap, when the event being handled came from a finger
/// or pen rather than a mouse. Call it while handling the mouse-down: the
/// answer is about the message Windows is delivering right now.
pub fn touched(window: &Window) -> Option<isize> {
    if !from_touch() {
        return None;
    }
    let handle = HasWindowHandle::window_handle(window).ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(h) => Some(h.hwnd.get()),
        _ => None,
    }
}

fn from_touch() -> bool {
    let mut source = INPUT_MESSAGE_SOURCE::default();
    if unsafe { GetCurrentInputMessageSource(&mut source) }.is_ok()
        && (source.deviceType == IMDT_TOUCH || source.deviceType == IMDT_PEN)
    {
        return true;
    }
    // Mouse messages Windows makes from touch or pen carry this signature.
    const MI_WP_SIGNATURE: u32 = 0xFF51_5700;
    let extra = unsafe { GetMessageExtraInfo() }.0 as u32;
    extra & 0xFFFF_FF00 == MI_WP_SIGNATURE
}

/// From a mouse-down handler: when the tap was a finger or pen, opens the
/// touch keyboard once the event is handled.
pub fn show_after_touch<T: 'static>(window: &Window, cx: &mut gpui::Context<T>) {
    if let Some(hwnd) = touched(window) {
        cx.spawn(async move |_, _| show(hwnd)).detach();
    }
}

/// Opens the touch keyboard for this window. Call it after the event is
/// handled (from a spawned task), not inside it: showing the keyboard can
/// send messages back to the window.
pub fn show(hwnd: isize) {
    let hwnd = HWND(hwnd as *mut _);
    if !show_input_pane(hwnd) {
        toggle_tip(hwnd);
    }
}

fn show_input_pane(hwnd: HWND) -> bool {
    let shown = || -> windows::core::Result<bool> {
        let interop = windows::core::factory::<InputPane, IInputPaneInterop>()?;
        let pane: InputPane = unsafe { interop.GetForWindow(hwnd) }?;
        pane.TryShow()
    };
    shown().unwrap_or(false)
}

#[interface("37c994e7-432b-4834-a2f7-dce1f13b834b")]
unsafe trait ITipInvocation: IUnknown {
    fn toggle(&self, wnd: HWND) -> HRESULT;
}

const CLSID_UIHOSTNOLAUNCH: GUID = GUID::from_u128(0x4ce576fa_83dc_4f88_951c_9d0782b4e376);

/// Windows 10 before the InputPane API: ask the running touch keyboard to
/// toggle, unless it is already up; start it if it is not running.
fn toggle_tip(hwnd: HWND) {
    if tip_visible() {
        return;
    }
    let tip: windows::core::Result<ITipInvocation> = unsafe {
        CoCreateInstance(
            &CLSID_UIHOSTNOLAUNCH,
            None,
            CLSCTX_INPROC_SERVER | CLSCTX_LOCAL_SERVER,
        )
    };
    match tip {
        Ok(tip) => {
            let _ = unsafe { tip.toggle(hwnd) };
        }
        // Not running: starting it shows the keyboard.
        Err(_) => start_tip(),
    }
}

fn tip_visible() -> bool {
    let Ok(w) = (unsafe { FindWindowW(windows::core::w!("IPTip_Main_Window"), PCWSTR::null()) })
    else {
        return false;
    };
    let style = unsafe { GetWindowLongW(w, GWL_STYLE) } as u32;
    style & WS_VISIBLE.0 != 0 && style & WS_DISABLED.0 == 0
}

fn start_tip() {
    let common = std::env::var("CommonProgramW6432")
        .or_else(|_| std::env::var("CommonProgramFiles"))
        .unwrap_or_else(|_| r"C:\Program Files\Common Files".into());
    let path = format!(r"{common}\microsoft shared\ink\TabTip.exe");
    let wide: Vec<u16> = path.encode_utf16().chain(Some(0)).collect();
    unsafe {
        ShellExecuteW(
            None,
            windows::core::w!("open"),
            PCWSTR(wide.as_ptr()),
            PCWSTR::null(),
            PCWSTR::null(),
            SW_SHOWNORMAL,
        );
    }
}
