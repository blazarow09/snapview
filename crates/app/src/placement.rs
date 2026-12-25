//! Where the window opens, and remembering where it was.

use windows::Win32::Foundation::{POINT, RECT};
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Registry::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::w;

/// How far a window is moved when it would cover another one of ours exactly.
const CASCADE: i32 = 28;

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Placement {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub height: i32,
    pub maximized: bool,
}

#[derive(Clone, Copy, Debug, PartialEq)]
struct WorkArea {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// The remembered size on the monitor the mouse pointer is on, which is where the file was opened.
pub fn choose() -> Placement {
    let mut pointer = POINT::default();
    let _ = unsafe { GetCursorPos(&mut pointer) };
    let here = work_area(pointer);
    let mut chosen = match read() {
        Some(last) => {
            let middle = POINT {
                x: last.x + last.width / 2,
                y: last.y + last.height / 2,
            };
            carry_over(last, work_area(middle), here)
        }
        None => initial(here),
    };
    if !chosen.maximized {
        while is_taken(&chosen) && chosen.y + chosen.height + CASCADE <= here.y + here.height {
            chosen.x += CASCADE;
            chosen.y += CASCADE;
        }
    }
    chosen
}

fn initial(area: WorkArea) -> Placement {
    let height = area.height * 4 / 5;
    let width = (area.width * 4 / 5).min(height * 8 / 5);
    Placement {
        x: area.x + (area.width - width) / 2,
        y: area.y + (area.height - height) / 2,
        width,
        height,
        maximized: false,
    }
}

/// Keeps the position relative to the work area and makes sure the window fits.
fn carry_over(last: Placement, from: WorkArea, to: WorkArea) -> Placement {
    let width = last.width.min(to.width);
    let height = last.height.min(to.height);
    Placement {
        x: (last.x - from.x + to.x).clamp(to.x, to.x + to.width - width),
        y: (last.y - from.y + to.y).clamp(to.y, to.y + to.height - height),
        width,
        height,
        maximized: last.maximized,
    }
}

fn work_area(point: POINT) -> WorkArea {
    let mut info = MONITORINFO {
        cbSize: size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    let _ =
        unsafe { GetMonitorInfoW(MonitorFromPoint(point, MONITOR_DEFAULTTONEAREST), &mut info) };
    let RECT {
        left,
        top,
        right,
        bottom,
    } = info.rcWork;
    WorkArea {
        x: left,
        y: top,
        width: right - left,
        height: bottom - top,
    }
}

fn is_taken(wanted: &Placement) -> bool {
    let mut previous = None;
    unsafe {
        while let Ok(window) = FindWindowExW(None, previous, crate::window::CLASS, None) {
            let mut rect = RECT::default();
            if IsWindowVisible(window).as_bool()
                && GetWindowRect(window, &mut rect).is_ok()
                && (rect.left, rect.top) == (wanted.x, wanted.y)
            {
                return true;
            }
            previous = Some(window);
        }
    }
    false
}

pub fn read() -> Option<Placement> {
    let mut data = [0i32; 5];
    let mut size = size_of_val(&data) as u32;
    let result = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\SnapView"),
            w!("Placement"),
            RRF_RT_REG_BINARY,
            None,
            Some(data.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    let [x, y, width, height, maximized] = data;
    let valid =
        result.is_ok() && size as usize == size_of_val(&data) && width > 100 && height > 100;
    valid.then_some(Placement {
        x,
        y,
        width,
        height,
        maximized: maximized != 0,
    })
}

pub fn save(p: Placement) {
    let data = [p.x, p.y, p.width, p.height, p.maximized as i32];
    unsafe {
        let _ = RegSetKeyValueW(
            HKEY_CURRENT_USER,
            w!("Software\\SnapView"),
            w!("Placement"),
            REG_BINARY.0,
            Some(data.as_ptr().cast()),
            size_of_val(&data) as u32,
        );
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const LOWER: WorkArea = WorkArea {
        x: 0,
        y: 0,
        width: 5120,
        height: 1392,
    };
    const UPPER: WorkArea = WorkArea {
        x: 0,
        y: -1440,
        width: 5120,
        height: 1392,
    };
    const SMALL: WorkArea = WorkArea {
        x: 5120,
        y: 0,
        width: 1920,
        height: 1040,
    };

    #[test]
    fn a_first_window_is_centred_and_not_absurdly_wide() {
        let p = initial(LOWER);
        assert_eq!((p.width, p.height), (1780, 1113));
        assert_eq!(p.x + p.width / 2, 2560);
    }

    #[test]
    fn placement_follows_the_pointer_to_another_monitor() {
        let last = Placement {
            x: 1000,
            y: 100,
            width: 1600,
            height: 1000,
            maximized: true,
        };
        assert_eq!(carry_over(last, LOWER, LOWER), last);
        assert_eq!(
            carry_over(last, LOWER, UPPER),
            Placement { y: -1340, ..last }
        );
        let small = carry_over(
            Placement {
                height: 1300,
                ..last
            },
            LOWER,
            SMALL,
        );
        assert_eq!(
            (small.x, small.y, small.width, small.height),
            (5440, 0, 1600, 1040)
        );
    }
}
