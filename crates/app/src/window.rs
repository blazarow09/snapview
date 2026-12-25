//! The window: its frame, its messages, and everything that calls back into them.

use crate::app::{App, Cursor, Effect, FramePart};
use crate::command::Command;
use crate::events::WM_EVENTS;
use crate::placement::{self, Placement};
use crate::theme::Theme;
use crate::uia;
use std::cell::{Cell, RefCell};
use std::os::windows::ffi::OsStringExt;
use std::path::PathBuf;
use std::time::Instant;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::System::Ole::OleInitialize;
use windows::Win32::System::Power::{
    ES_CONTINUOUS, ES_DISPLAY_REQUIRED, ES_SYSTEM_REQUIRED, SetThreadExecutionState,
};
use windows::Win32::System::Shutdown::{ShutdownBlockReasonCreate, ShutdownBlockReasonDestroy};
use windows::Win32::System::Threading::{GetStartupInfoW, STARTF_USESHOWWINDOW, STARTUPINFOW};
use windows::Win32::UI::Accessibility::UiaRootObjectId;
use windows::Win32::UI::Controls::WM_MOUSELEAVE;
use windows::Win32::UI::HiDpi::{GetDpiForWindow, GetSystemMetricsForDpi};
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Input::Touch::*;
use windows::Win32::UI::Shell::{DragFinish, DragQueryFileW, HDROP};
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{BOOL, HSTRING, PCWSTR, Result, w};

pub const CLASS: PCWSTR = w!("SnapViewWindow");
const MIN_SIZE: (i32, i32) = (520, 380);

thread_local! {
    static APP: RefCell<Option<App>> = const { RefCell::new(None) };
    /// The normal window's place while it is fullscreen.
    static BEFORE_FULLSCREEN: Cell<Option<WINDOWPLACEMENT>> = const { Cell::new(None) };
    static PINCH_DISTANCE: Cell<f64> = const { Cell::new(0.0) };
    static TOUCH_AT: Cell<(i32, i32)> = const { Cell::new((0, 0)) };
}

/// Creates the window without showing it.
pub fn create(theme: &Theme, place: Placement) -> Result<HWND> {
    unsafe {
        let instance: HINSTANCE = GetModuleHandleW(None)?.into();
        let class = WNDCLASSEXW {
            cbSize: size_of::<WNDCLASSEXW>() as u32,
            style: CS_DBLCLKS,
            lpfnWndProc: Some(procedure),
            hInstance: instance,
            hCursor: LoadCursorW(None, IDC_ARROW)?,
            // The resource compiler step stores the icon under id 1.
            hIcon: LoadIconW(Some(instance), PCWSTR(1 as _)).unwrap_or_default(),
            lpszClassName: CLASS,
            ..Default::default()
        };
        RegisterClassExW(&class);
        let window = CreateWindowExW(
            WS_EX_ACCEPTFILES,
            CLASS,
            w!("SnapView"),
            WS_OVERLAPPEDWINDOW,
            place.x,
            place.y,
            place.width,
            place.height,
            None,
            None,
            Some(instance),
            None,
        )?;
        follow_theme(window, theme);
        Ok(window)
    }
}

/// Hands the window its state and opens it out of sight, which can happen while the image is
/// still being decoded. `reveal` puts it on screen.
pub fn open(window: HWND, app: App, maximized: bool) {
    APP.set(Some(app));
    with_app(window, |app| {
        app.set_dpi(unsafe { GetDpiForWindow(window) })
    });
    set_attribute(window, DWMWA_CLOAK, true);
    // Otherwise the image fades in over a fifth of a second.
    set_attribute(window, DWMWA_TRANSITIONS_FORCEDISABLED, true);
    let command = show_command(maximized);
    unsafe {
        let _ = ShowWindow(window, command);
        // The launcher's wish, already part of `show_command`, overrides the very first call.
        if command == SW_SHOWMAXIMIZED && !IsZoomed(window).as_bool() {
            let _ = ShowWindow(window, command);
        }
        if command != SW_SHOWNOACTIVATE && command != SW_SHOWMINNOACTIVE {
            let _ = SetForegroundWindow(window);
        }
    }
}

/// Gives the first frame until `deadline` to become complete, then paints and shows it.
pub fn reveal(window: HWND, deadline: Instant) {
    with_app(window, |app| app.wait_for_content(deadline));
    let _ = unsafe { UpdateWindow(window) };
    set_attribute(window, DWMWA_CLOAK, false);
    set_attribute(window, DWMWA_TRANSITIONS_FORCEDISABLED, false);
    // Whatever arrived before the message loop runs did not always wake it.
    with_app(window, App::handle_events);
}

fn show_command(maximized: bool) -> SHOW_WINDOW_CMD {
    let mut startup = STARTUPINFOW::default();
    unsafe { GetStartupInfoW(&mut startup) };
    if startup.dwFlags.contains(STARTF_USESHOWWINDOW) {
        let wanted = SHOW_WINDOW_CMD(startup.wShowWindow as i32);
        let special = [
            SW_SHOWMAXIMIZED,
            SW_SHOWMINIMIZED,
            SW_MINIMIZE,
            SW_SHOWMINNOACTIVE,
            SW_SHOWNOACTIVATE,
        ];
        if special.contains(&wanted) {
            return wanted;
        }
    }
    if maximized {
        SW_SHOWMAXIMIZED
    } else {
        SW_SHOWNORMAL
    }
}

pub fn is_loading(window: HWND) -> bool {
    with_app(window, |app| app.is_loading()) == Some(true)
}

/// Sharing, dragging and Windows' dialogs need this on the window's thread. It can wait until the
/// first image is on screen.
pub fn start_ole() {
    if unsafe { OleInitialize(None) }.is_ok() {
        uia::start();
    }
}

pub fn run_message_loop() {
    let mut message = MSG::default();
    unsafe {
        while GetMessageW(&mut message, None, 0, 0).0 > 0 {
            let _ = TranslateMessage(&message);
            DispatchMessageW(&message);
        }
    }
}

pub fn keep_display_on(on: bool) {
    let wanted = if on {
        ES_DISPLAY_REQUIRED | ES_SYSTEM_REQUIRED
    } else {
        Default::default()
    };
    unsafe { SetThreadExecutionState(ES_CONTINUOUS | wanted) };
}

pub fn hide_pointer() {
    unsafe { SetCursor(None) };
}

fn set_attribute(window: HWND, attribute: DWMWINDOWATTRIBUTE, on: bool) {
    let on = BOOL::from(on);
    // Cosmetic; older systems refuse some of them.
    let _ = unsafe {
        DwmSetWindowAttribute(
            window,
            attribute,
            (&raw const on).cast(),
            size_of::<BOOL>() as u32,
        )
    };
}

fn follow_theme(window: HWND, theme: &Theme) {
    set_attribute(window, DWMWA_USE_IMMERSIVE_DARK_MODE, theme.dark);
}

/// Runs `act` on the state, then carries out what it asked for. Returns none when the state is
/// already in use, which happens when Windows sends a message from within one of our own calls.
pub fn with_app<R>(window: HWND, act: impl FnOnce(&mut App) -> R) -> Option<R> {
    let (result, effects) = APP.with(|cell| {
        let mut guard = cell.try_borrow_mut().ok()?;
        let app = guard.as_mut()?;
        let result = act(app);
        Some((result, app.take_effects()))
    })?;
    for effect in effects {
        carry_out(window, effect);
    }
    Some(result)
}

fn carry_out(window: HWND, effect: Effect) {
    unsafe {
        match effect {
            Effect::Ask(work) => {
                with_app(window, |app| app.set_asking(true));
                let then = work(window);
                with_app(window, |app| {
                    app.set_asking(false);
                    then(app);
                });
            }
            Effect::SetFullscreen(on) => set_fullscreen(window, on),
            Effect::Minimize => {
                let _ = ShowWindow(window, SW_MINIMIZE);
            }
            Effect::ToggleMaximize => {
                let zoomed = IsZoomed(window).as_bool();
                let _ = ShowWindow(window, if zoomed { SW_RESTORE } else { SW_MAXIMIZE });
            }
            Effect::Close => {
                let _ = PostMessageW(Some(window), WM_CLOSE, WPARAM(0), LPARAM(0));
            }
        }
    }
}

fn set_fullscreen(window: HWND, on: bool) {
    unsafe {
        if on {
            BEFORE_FULLSCREEN.set(Some(window_placement(window)));
            let screen = monitor_info(window).rcMonitor;
            SetWindowLongPtrW(window, GWL_STYLE, (WS_POPUP | WS_VISIBLE).0 as isize);
            let _ = SetWindowPos(
                window,
                Some(HWND_TOP),
                screen.left,
                screen.top,
                screen.right - screen.left,
                screen.bottom - screen.top,
                SWP_FRAMECHANGED | SWP_NOOWNERZORDER,
            );
        } else if let Some(before) = BEFORE_FULLSCREEN.take() {
            SetWindowLongPtrW(
                window,
                GWL_STYLE,
                (WS_OVERLAPPEDWINDOW | WS_VISIBLE).0 as isize,
            );
            let _ = SetWindowPlacement(window, &before);
            let flags =
                SWP_FRAMECHANGED | SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_NOOWNERZORDER;
            let _ = SetWindowPos(window, None, 0, 0, 0, 0, flags);
        }
    }
}

fn is_fullscreen() -> bool {
    BEFORE_FULLSCREEN.get().is_some()
}

fn window_placement(window: HWND) -> WINDOWPLACEMENT {
    let mut place = WINDOWPLACEMENT {
        length: size_of::<WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    let _ = unsafe { GetWindowPlacement(window, &mut place) };
    place
}

fn monitor_info(window: HWND) -> MONITORINFO {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    unsafe {
        let _ = GetMonitorInfoW(
            MonitorFromWindow(window, MONITOR_DEFAULTTONEAREST),
            &mut info,
        );
    }
    info
}

fn save_placement(window: HWND) {
    let place = BEFORE_FULLSCREEN
        .get()
        .unwrap_or_else(|| window_placement(window));
    let r = place.rcNormalPosition;
    // Those coordinates are relative to the work area, which a taskbar on the left or top moves.
    let monitor = monitor_info(window);
    let to_maximized = place.flags.contains(WPF_RESTORETOMAXIMIZED);
    placement::save(Placement {
        x: r.left + monitor.rcWork.left - monitor.rcMonitor.left,
        y: r.top + monitor.rcWork.top - monitor.rcMonitor.top,
        width: r.right - r.left,
        height: r.bottom - r.top,
        maximized: match SHOW_WINDOW_CMD(place.showCmd as i32) {
            SW_SHOWMAXIMIZED => true,
            SW_SHOWMINIMIZED => to_maximized,
            _ => false,
        },
    });
}

extern "system" fn procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    handle(window, message, wparam, lparam)
        .unwrap_or_else(|| unsafe { DefWindowProcW(window, message, wparam, lparam) })
}

/// None leaves the message to Windows.
fn handle(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    const DONE: Option<LRESULT> = Some(LRESULT(0));
    let at = point(lparam);
    match message {
        WM_EVENTS => {
            let unfinished = with_app(window, |app| {
                app.handle_events();
                app.unfinished()
            })?;
            if unfinished.is_none() {
                // Windows may be waiting for this in order to shut down.
                let _ = unsafe { ShutdownBlockReasonDestroy(window) };
            }
            DONE
        }
        WM_TIMER => {
            with_app(window, |app| app.timer(wparam.0))?;
            DONE
        }
        WM_PAINT => {
            let mut paint = PAINTSTRUCT::default();
            unsafe {
                let dc = BeginPaint(window, &mut paint);
                with_app(window, |app| app.paint(dc));
                let _ = EndPaint(window, &paint);
            }
            DONE
        }
        // Everything is painted in one go, so clearing first would only flash.
        WM_ERASEBKGND => Some(LRESULT(1)),

        WM_NCCALCSIZE => Some(calculate_client_area(window, message, wparam, lparam)),
        WM_NCHITTEST => hit_test(window, message, wparam, lparam),
        WM_NCMOUSEMOVE => {
            let (x, y) = to_client(window, at);
            track_leaving(window, TME_LEAVE | TME_NONCLIENT);
            with_app(window, |app| app.pointer_moved(x, y));
            None
        }
        WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
            with_app(window, App::pointer_left);
            None
        }
        WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wparam.0 == HTMAXBUTTON as usize => {
            let (x, y) = to_client(window, at);
            with_app(window, |app| app.pointer_down(x, y));
            DONE
        }
        WM_NCLBUTTONUP if wparam.0 == HTMAXBUTTON as usize => {
            let (x, y) = to_client(window, at);
            with_app(window, |app| app.pointer_up(x, y));
            DONE
        }
        WM_NCLBUTTONDOWN | WM_NCRBUTTONDOWN => {
            with_app(window, App::close_popups);
            None
        }

        WM_MOUSEMOVE => {
            track_leaving(window, TME_LEAVE);
            with_app(window, |app| app.pointer_moved(at.0, at.1));
            DONE
        }
        WM_LBUTTONDOWN => {
            press(window, at);
            DONE
        }
        WM_LBUTTONDBLCLK => {
            if with_app(window, |app| app.double_clicked(at.0, at.1)) == Some(true) {
                unsafe { SetCapture(window) };
            }
            DONE
        }
        WM_LBUTTONUP => {
            with_app(window, |app| app.pointer_up(at.0, at.1));
            let _ = unsafe { ReleaseCapture() };
            DONE
        }
        WM_CAPTURECHANGED => {
            with_app(window, App::capture_lost);
            DONE
        }
        WM_RBUTTONUP => {
            with_app(window, |app| app.open_context_menu(at.0, at.1));
            DONE
        }
        WM_XBUTTONUP => {
            let back = high_word(wparam.0) == XBUTTON1 as i32;
            with_app(window, |app| {
                app.run(if back {
                    Command::Previous
                } else {
                    Command::Next
                })
            });
            Some(LRESULT(1))
        }
        WM_MOUSEWHEEL => {
            let (x, y) = to_client(window, at);
            with_app(window, |app| app.wheel(high_word(wparam.0), x, y));
            DONE
        }
        WM_MOUSEHWHEEL => {
            with_app(window, |app| app.horizontal_wheel(high_word(wparam.0)));
            DONE
        }
        WM_GESTURE => gesture(window, lparam),
        WM_SETCURSOR if lparam.0 as u32 & 0xffff == HTCLIENT => {
            let cursor = match with_app(window, |app| app.cursor())?? {
                Cursor::Hidden => {
                    hide_pointer();
                    return Some(LRESULT(1));
                }
                Cursor::Text => IDC_IBEAM,
                Cursor::Draw => IDC_CROSS,
                Cursor::Move => IDC_SIZEALL,
                Cursor::ResizeH => IDC_SIZEWE,
                Cursor::ResizeV => IDC_SIZENS,
                Cursor::ResizeDown => IDC_SIZENWSE,
                Cursor::ResizeUp => IDC_SIZENESW,
            };
            unsafe { SetCursor(LoadCursorW(None, cursor).ok()) };
            Some(LRESULT(1))
        }

        WM_KEYDOWN | WM_SYSKEYDOWN => {
            let held = |key: VIRTUAL_KEY| unsafe { GetKeyState(key.0 as i32) } < 0;
            let key = VIRTUAL_KEY(wparam.0 as u16);
            let alt = message == WM_SYSKEYDOWN;
            let repeated = lparam.0 & (1 << 30) != 0;
            let used = with_app(window, |app| {
                app.key(key, held(VK_CONTROL), held(VK_SHIFT), alt, repeated)
            });
            uia::follow_focus(window);
            (used == Some(true)).then_some(LRESULT(0))
        }
        // Alt+Enter would beep for the missing menu.
        WM_SYSCHAR if wparam.0 == VK_RETURN.0 as usize => DONE,
        WM_GETOBJECT if lparam.0 as i32 == UiaRootObjectId => uia::answer(window, wparam, lparam),
        uia::WM_INVOKE => {
            let key = uia::take_invoked()?;
            with_app(window, |app| app.invoke(key));
            DONE
        }
        WM_COMMAND => {
            let command = Command::from_id(wparam.0 & 0xffff)?;
            with_app(window, |app| app.run(command));
            DONE
        }

        WM_SIZE if wparam.0 != SIZE_MINIMIZED as usize => {
            let maximized = wparam.0 == SIZE_MAXIMIZED as usize;
            with_app(window, |app| app.resized(at.0, at.1, maximized));
            DONE
        }
        WM_GETMINMAXINFO => {
            let dpi = unsafe { GetDpiForWindow(window) }.max(96) as i32;
            let info = unsafe { &mut *(lparam.0 as *mut MINMAXINFO) };
            info.ptMinTrackSize = POINT {
                x: MIN_SIZE.0 * dpi / 96,
                y: MIN_SIZE.1 * dpi / 96,
            };
            DONE
        }
        WM_DPICHANGED => {
            with_app(window, |app| app.set_dpi((wparam.0 & 0xffff) as u32));
            let r = unsafe { *(lparam.0 as *const RECT) };
            let flags = SWP_NOZORDER | SWP_NOACTIVATE;
            let _ = unsafe {
                SetWindowPos(
                    window,
                    None,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    flags,
                )
            };
            DONE
        }
        WM_ACTIVATE => {
            let active = wparam.0 & 0xffff != WA_INACTIVE as usize;
            with_app(window, |app| {
                if active {
                    app.activated()
                } else {
                    app.deactivated()
                }
            });
            None
        }
        WM_SETTINGCHANGE => {
            let theme = Theme::system();
            follow_theme(window, &theme);
            with_app(window, |app| app.set_theme(theme));
            None
        }
        WM_DROPFILES => {
            if let Some(path) = dropped_file(HDROP(wparam.0 as *mut _)) {
                with_app(window, |app| app.open(path));
                let _ = unsafe { SetForegroundWindow(window) };
            }
            DONE
        }

        WM_QUERYENDSESSION => {
            // Before the user has decided, Windows shows the reason next to "Shut down anyway".
            let Some(reason) = with_app(window, |app| app.unfinished())? else {
                return Some(LRESULT(1));
            };
            let _ = unsafe { ShutdownBlockReasonCreate(window, &HSTRING::from(reason)) };
            DONE
        }
        WM_ENDSESSION => {
            let _ = unsafe { ShutdownBlockReasonDestroy(window) };
            if wparam.0 != 0 {
                save_placement(window);
            }
            DONE
        }
        WM_CLOSE if with_app(window, App::may_close) == Some(false) => DONE,
        WM_CLOSE => {
            save_placement(window);
            let _ = unsafe { DestroyWindow(window) };
            DONE
        }
        WM_DESTROY => {
            // Dropped after the borrow ends, since releasing a swap chain can send messages.
            let app = APP.with(|cell| cell.try_borrow_mut().ok().and_then(|mut app| app.take()));
            drop(app);
            unsafe { PostQuitMessage(0) };
            DONE
        }
        _ => None,
    }
}

fn press(window: HWND, at: (i32, i32)) {
    if with_app(window, |app| app.pointer_down(at.0, at.1)) == Some(true) {
        unsafe { SetCapture(window) };
    }
}

fn point(lparam: LPARAM) -> (i32, i32) {
    (lparam.0 as i16 as i32, (lparam.0 >> 16) as i16 as i32)
}

fn high_word(value: usize) -> i32 {
    (value >> 16) as i16 as i32
}

fn to_client(window: HWND, (x, y): (i32, i32)) -> (i32, i32) {
    let mut at = POINT { x, y };
    let _ = unsafe { ScreenToClient(window, &mut at) };
    (at.x, at.y)
}

fn track_leaving(window: HWND, flags: TRACKMOUSEEVENT_FLAGS) {
    let mut request = TRACKMOUSEEVENT {
        cbSize: size_of::<TRACKMOUSEEVENT>() as u32,
        dwFlags: flags,
        hwndTrack: window,
        dwHoverTime: 0,
    };
    let _ = unsafe { TrackMouseEvent(&mut request) };
}

// --- Frame --------------------------------------------------------------------------------------

/// Thickness of the resize border at the window's scale.
fn frame_height(window: HWND) -> i32 {
    unsafe {
        let dpi = GetDpiForWindow(window);
        GetSystemMetricsForDpi(SM_CYSIZEFRAME, dpi) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, dpi)
    }
}

/// Keeps the standard frame, with its shadow and invisible resize borders, but gives the title
/// bar's space to us.
fn calculate_client_area(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> LRESULT {
    if is_fullscreen() {
        return LRESULT(0);
    }
    unsafe {
        let area = lparam.0 as *mut RECT;
        let top = (*area).top;
        let result = DefWindowProcW(window, message, wparam, lparam);
        // A maximized window sticks out of the screen by its frame.
        (*area).top = if IsZoomed(window).as_bool() {
            top + frame_height(window)
        } else {
            top
        };
        result
    }
}

fn hit_test(window: HWND, message: u32, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    let hit = |code: u32| Some(LRESULT(code as isize));
    if is_fullscreen() {
        return hit(HTCLIENT);
    }
    let usual = unsafe { DefWindowProcW(window, message, wparam, lparam) };
    if usual.0 != HTCLIENT as isize {
        return Some(usual);
    }
    let (x, y) = to_client(window, point(lparam));
    let maximized = unsafe { IsZoomed(window) }.as_bool();
    // The top border lies inside our client area. The buttons there stay reachable below it.
    if !maximized && y < frame_height(window) / 2 {
        return hit(HTTOP);
    }
    match with_app(window, |app| app.frame_part(x, y)) {
        Some(FramePart::Caption) => hit(HTCAPTION),
        Some(FramePart::MaximizeButton) => hit(HTMAXBUTTON),
        Some(FramePart::Client) | None => hit(HTCLIENT),
    }
}

// --- Input from elsewhere -----------------------------------------------------------------------

fn gesture(window: HWND, lparam: LPARAM) -> Option<LRESULT> {
    let handle = HGESTUREINFO(lparam.0 as *mut _);
    let mut info = GESTUREINFO {
        cbSize: size_of::<GESTUREINFO>() as u32,
        ..Default::default()
    };
    unsafe { GetGestureInfo(handle, &mut info).ok()? };
    let began = info.dwFlags & GF_BEGIN != 0;
    let (x, y) = to_client(
        window,
        (info.ptsLocation.x as i32, info.ptsLocation.y as i32),
    );
    let (last_x, last_y) = TOUCH_AT.replace((x, y));
    let distance = (info.ullArguments & 0xffff_ffff) as f64;
    let last_distance = PINCH_DISTANCE.get();
    if info.dwID == GID_ZOOM.0 {
        PINCH_DISTANCE.set(distance);
        if !began && last_distance > 0.0 {
            with_app(window, |app| app.pinch(distance / last_distance, x, y));
        }
    } else if info.dwID == GID_PAN.0 {
        if !began {
            with_app(window, |app| {
                app.pan_by((x - last_x) as f64, (y - last_y) as f64)
            });
        }
    } else {
        return None;
    }
    let _ = unsafe { CloseGestureInfoHandle(handle) };
    Some(LRESULT(0))
}

fn dropped_file(drop: HDROP) -> Option<PathBuf> {
    unsafe {
        let length = DragQueryFileW(drop, 0, None) as usize;
        let mut name = vec![0u16; length + 1];
        let copied = DragQueryFileW(drop, 0, Some(&mut name)) as usize;
        DragFinish(drop);
        (copied > 0).then(|| PathBuf::from(std::ffi::OsString::from_wide(&name[..copied])))
    }
}
