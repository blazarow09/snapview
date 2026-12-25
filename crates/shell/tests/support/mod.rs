//! Keeps the tests' windows and clipboard away from the user.
#![allow(dead_code)]

use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{GENERIC_ALL, HWND, LPARAM, RECT, WPARAM};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, BITMAPINFOHEADER, CreateCompatibleDC, CreateDIBSection, DIB_RGB_COLORS, DeleteDC,
    DeleteObject, SelectObject,
};
use windows::Win32::Storage::Xps::{PRINT_WINDOW_FLAGS, PrintWindow};
use windows::Win32::System::Com::{
    CLSCTX_INPROC_SERVER, CoRegisterClassObject, REGCLS_MULTIPLEUSE,
};
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::Win32::System::StationsAndDesktops::{
    CloseDesktop, CreateDesktopW, CreateWindowStationW, DESKTOP_CONTROL_FLAGS, EnumDesktopWindows,
    GetThreadDesktop, HDESK, SetProcessWindowStation, SetThreadDesktop,
};
use windows::Win32::System::Threading::{GetCurrentProcessId, GetCurrentThreadId};
use windows::Win32::UI::Shell::{FileOpenDialog, FileSaveDialog};
use windows::Win32::UI::WindowsAndMessaging::{
    BM_CLICK, CreateWindowExW, DestroyWindow, DispatchMessageW, EnumChildWindows, GW_OWNER,
    GetClassNameW, GetWindow, GetWindowRect, GetWindowTextW, GetWindowThreadProcessId, IDCANCEL,
    IsWindowVisible, MSG, PM_REMOVE, PeekMessageW, PostMessageW, SendMessageW, TranslateMessage,
    WINDOW_EX_STYLE, WM_CLOSE, WM_COMMAND, WM_SETTEXT, WS_OVERLAPPEDWINDOW,
};
use windows::core::{BOOL, GUID, HRESULT, HSTRING, IUnknown, Interface, s, w};

/// An empty folder for one test, below the folder named by `SNAPVIEW_TEST_DIR` or the temporary one.
pub fn scratch(name: &str) -> PathBuf {
    let base = std::env::var_os("SNAPVIEW_TEST_DIR").map_or_else(std::env::temp_dir, PathBuf::from);
    let folder = base.join(format!("snapview-shell-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&folder);
    std::fs::create_dir_all(&folder).unwrap();
    folder
}

/// Gives the whole process its own window station, and with it its own clipboard.
pub fn use_private_window_station() {
    unsafe {
        let station = CreateWindowStationW(None, 0, GENERIC_ALL.0, None).unwrap();
        SetProcessWindowStation(station).unwrap();
        let desktop = private_desktop("clipboard");
        SetThreadDesktop(desktop).unwrap();
    }
}

fn private_desktop(name: &str) -> HDESK {
    let name = HSTRING::from(format!("snapview-{}-{name}", std::process::id()));
    unsafe {
        CreateDesktopW(
            &name,
            None,
            None,
            DESKTOP_CONTROL_FLAGS(0),
            GENERIC_ALL.0,
            None,
        )
        .unwrap()
    }
}

pub struct Window(pub HWND);

impl Window {
    pub fn new() -> Self {
        Self(
            unsafe {
                CreateWindowExW(
                    WINDOW_EX_STYLE(0),
                    w!("Static"),
                    w!("SnapView test"),
                    WS_OVERLAPPEDWINDOW,
                    0,
                    0,
                    900,
                    700,
                    None,
                    None,
                    None,
                    None,
                )
            }
            .unwrap(),
        )
    }
}

impl Drop for Window {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.0) };
    }
}

/// A dialog that appeared on the hidden desktop.
pub struct Dialog {
    pub window: HWND,
    pub title: String,
    /// The text of every control.
    pub texts: Vec<String>,
}

impl Dialog {
    pub fn cancel(&self) {
        unsafe {
            let _ = PostMessageW(
                Some(self.window),
                WM_COMMAND,
                WPARAM(IDCANCEL.0 as usize),
                LPARAM(0),
            );
        }
    }

    /// Presses the button with this label, `&` included.
    pub fn click(&self, label: &str) {
        let button = children(self.window)
            .into_iter()
            .find(|child| text_of(*child) == label)
            .unwrap_or_else(|| panic!("no button “{label}” in {:?}", self.texts));
        let _ = unsafe { PostMessageW(Some(button), BM_CLICK, WPARAM(0), LPARAM(0)) };
    }

    /// Replaces the text of the edit field that now shows `current`.
    pub fn type_over(&self, current: &str, text: &str) {
        let field = children(self.window)
            .into_iter()
            .find(|child| class_of(*child) == "Edit" && text_of(*child) == current)
            .expect("the field");
        let text = HSTRING::from(text);
        unsafe {
            SendMessageW(
                field,
                WM_SETTEXT,
                None,
                Some(LPARAM(text.as_ptr() as isize)),
            );
        }
    }

    pub fn close(&self) {
        let _ = unsafe { PostMessageW(Some(self.window), WM_CLOSE, WPARAM(0), LPARAM(0)) };
    }
}

/// Runs `action` with a window on an invisible desktop, where its dialogs cannot disturb the user.
/// `respond` sees each new dialog once and has to close it.
pub fn on_hidden_desktop<T: Send>(
    name: &str,
    action: impl FnOnce(HWND) -> T + Send,
    mut respond: impl FnMut(&Dialog) + Send,
) -> T {
    let desktop = private_desktop(name).0 as usize;
    let done = AtomicBool::new(false);
    std::thread::scope(|scope| {
        let worker = scope.spawn(|| {
            unsafe { SetThreadDesktop(HDESK(desktop as _)) }.unwrap();
            let window = Window::new();
            let result = action(window.0);
            drop(window);
            result
        });
        scope.spawn(|| {
            unsafe { SetThreadDesktop(HDESK(desktop as _)) }.unwrap();
            let mut seen = Vec::new();
            let start = Instant::now();
            while !done.load(Ordering::Relaxed) {
                std::thread::sleep(Duration::from_millis(100));
                for window in dialogs(HDESK(desktop as _)) {
                    if seen.contains(&window.0) {
                        continue;
                    }
                    seen.push(window.0);
                    // Gives the dialog time to fill itself.
                    std::thread::sleep(Duration::from_millis(1200));
                    let dialog = describe(window);
                    println!("dialog “{}” {:?}", dialog.title, dialog.texts);
                    save_picture(window, &format!("{name}-{}", seen.len()));
                    respond(&dialog);
                }
                if start.elapsed() > Duration::from_secs(20) {
                    println!("closing dialogs after a timeout");
                    seen.iter().for_each(|window| {
                        let _ = unsafe {
                            PostMessageW(Some(HWND(*window)), WM_CLOSE, WPARAM(0), LPARAM(0))
                        };
                    });
                    std::thread::sleep(Duration::from_secs(1));
                }
            }
        });
        let result = worker.join();
        done.store(true, Ordering::Relaxed);
        result
    })
    .inspect(|_| {
        let _ = unsafe { CloseDesktop(HDESK(desktop as _)) };
    })
    .unwrap()
}

/// Makes this process use Windows' own Open and Save dialogs even if the user has replaced them with
/// those of another file manager, which cannot show on the hidden desktop. Lasts until the thread
/// leaves COM, which must be initialised.
pub fn use_windows_file_dialogs() {
    type GetClassObject =
        unsafe extern "system" fn(*const GUID, *const GUID, *mut *mut c_void) -> HRESULT;
    unsafe {
        let library = LoadLibraryW(w!("comdlg32.dll")).unwrap();
        let get_class_object: GetClassObject =
            std::mem::transmute(GetProcAddress(library, s!("DllGetClassObject")).unwrap());
        for class in [FileOpenDialog, FileSaveDialog] {
            let mut factory = std::ptr::null_mut();
            get_class_object(&class, &IUnknown::IID, &mut factory)
                .ok()
                .unwrap();
            let factory = IUnknown::from_raw(factory);
            CoRegisterClassObject(&class, &factory, CLSCTX_INPROC_SERVER, REGCLS_MULTIPLEUSE)
                .unwrap();
        }
    }
}

/// Visible top-level windows of this process, or of another one if they belong to our window (the
/// file dialogs run in PickerHost.exe on recent Windows versions).
fn dialogs(desktop: HDESK) -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        let list = unsafe { &mut *(list.0 as *mut Vec<HWND>) };
        let mut process = 0;
        unsafe { GetWindowThreadProcessId(window, Some(&mut process)) };
        if (process == unsafe { GetCurrentProcessId() } || belongs_to_this_process(window))
            && unsafe { IsWindowVisible(window) }.as_bool()
            // Windows adds its own indicator windows to every new desktop.
            && !class_of(window).starts_with("UAC")
        {
            list.push(window);
        }
        true.into()
    }
    let mut list = Vec::new();
    unsafe {
        let _ = EnumDesktopWindows(Some(desktop), Some(add), LPARAM(&raw mut list as isize));
    }
    list
}

fn belongs_to_this_process(window: HWND) -> bool {
    let mut process = 0;
    let owner = unsafe { GetWindow(window, GW_OWNER) }.unwrap_or_default();
    unsafe { GetWindowThreadProcessId(owner, Some(&mut process)) };
    process == unsafe { GetCurrentProcessId() }
}

fn children(window: HWND) -> Vec<HWND> {
    unsafe extern "system" fn add(window: HWND, list: LPARAM) -> BOOL {
        unsafe { &mut *(list.0 as *mut Vec<HWND>) }.push(window);
        true.into()
    }
    let mut list = Vec::new();
    unsafe {
        let _ = EnumChildWindows(Some(window), Some(add), LPARAM(&raw mut list as isize));
    }
    list
}

/// Describes, photographs and cancels every window that belongs to this process or to its window
/// `owner`, except `owner` itself.
pub fn cancel_popups(owner: usize) {
    let owner = HWND(owner as _);
    let desktop = unsafe { GetThreadDesktop(GetCurrentThreadId()) }.unwrap();
    for (index, window) in dialogs(desktop).into_iter().enumerate() {
        if window != owner {
            let dialog = describe(window);
            println!("window “{}” {:?}", dialog.title, dialog.texts);
            save_picture(window, &format!("example-{index}"));
            dialog.cancel();
            // Windows drawn by other programs do not know the Cancel command.
            std::thread::sleep(Duration::from_millis(500));
            dialog.close();
        }
    }
}

pub fn pump(time: Duration) {
    let end = Instant::now() + time;
    while Instant::now() < end {
        let mut message = MSG::default();
        while unsafe { PeekMessageW(&mut message, None, 0, 0, PM_REMOVE) }.as_bool() {
            unsafe {
                let _ = TranslateMessage(&message);
                DispatchMessageW(&message);
            }
        }
        std::thread::sleep(Duration::from_millis(10));
    }
}

fn describe(window: HWND) -> Dialog {
    let texts = std::iter::once(class_of(window))
        .chain(children(window).into_iter().map(text_of))
        .filter(|text| !text.is_empty())
        .collect();
    Dialog {
        window,
        title: text_of(window),
        texts,
    }
}

fn text_of(window: HWND) -> String {
    let mut buffer = [0; 512];
    let length = unsafe { GetWindowTextW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

fn class_of(window: HWND) -> String {
    let mut buffer = [0; 256];
    let length = unsafe { GetClassNameW(window, &mut buffer) };
    String::from_utf16_lossy(&buffer[..length as usize])
}

/// Saves what the window shows to `SNAPVIEW_TEST_DIR`, to look at later.
fn save_picture(window: HWND, name: &str) {
    let Some(folder) = std::env::var_os("SNAPVIEW_TEST_DIR") else {
        return;
    };
    let mut rect = RECT::default();
    unsafe {
        let _ = GetWindowRect(window, &mut rect);
        let (width, height) = (rect.right - rect.left, rect.bottom - rect.top);
        if width <= 0 || height <= 0 {
            return;
        }
        let info = BITMAPINFO {
            bmiHeader: BITMAPINFOHEADER {
                biSize: size_of::<BITMAPINFOHEADER>() as u32,
                biWidth: width,
                biHeight: height,
                biPlanes: 1,
                biBitCount: 32,
                ..Default::default()
            },
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        let target = CreateCompatibleDC(None);
        let bitmap =
            CreateDIBSection(Some(target), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
        let previous = SelectObject(target, bitmap.into());
        const RENDER_FULL_CONTENT: PRINT_WINDOW_FLAGS = PRINT_WINDOW_FLAGS(2);
        let _ = PrintWindow(window, target, RENDER_FULL_CONTENT);
        let bits = std::slice::from_raw_parts(bits.cast::<u8>(), (width * height * 4) as usize);
        write_bmp(
            &Path::new(&folder).join(format!("{name}.bmp")),
            &info.bmiHeader,
            bits,
        );
        SelectObject(target, previous);
        let _ = DeleteObject(bitmap.into());
        let _ = DeleteDC(target);
    }
}

fn write_bmp(path: &Path, header: &BITMAPINFOHEADER, bits: &[u8]) {
    let mut file = b"BM".to_vec();
    file.extend((54 + bits.len() as u32).to_le_bytes());
    file.extend([0; 4]);
    file.extend(54u32.to_le_bytes());
    file.extend(unsafe { std::slice::from_raw_parts((&raw const *header).cast::<u8>(), 40) });
    file.extend(bits);
    std::fs::write(path, file).unwrap();
}

/// Writes a small valid picture.
pub fn write_test_picture(path: &Path) {
    let header = BITMAPINFOHEADER {
        biSize: 40,
        biWidth: 8,
        biHeight: 8,
        biPlanes: 1,
        biBitCount: 32,
        ..Default::default()
    };
    write_bmp(path, &header, &[40, 120, 200, 255].repeat(64));
}
