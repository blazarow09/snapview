//! Printing one picture on one page through the system print dialog.

use pixels::Pixels;
use windows::Win32::Foundation::{ERROR_CANCELLED, GetLastError, GlobalFree, HGLOBAL, HWND};
use windows::Win32::Graphics::Gdi::{
    BITMAPINFO, DEVMODEW, DIB_RGB_COLORS, DM_ORIENTATION, DMORIENT_LANDSCAPE, DMORIENT_PORTRAIT,
    DeleteDC, GetDeviceCaps, HALFTONE, HDC, HORZRES, LOGPIXELSX, LOGPIXELSY, SRCCOPY,
    SetBrushOrgEx, SetStretchBltMode, StretchDIBits, VERTRES,
};
use windows::Win32::Storage::Xps::{AbortDoc, DOCINFOW, EndDoc, EndPage, StartDocW, StartPage};
use windows::Win32::System::Memory::{GlobalLock, GlobalUnlock};
use windows::Win32::UI::Controls::Dialogs::{
    PD_ALLPAGES, PD_NOCURRENTPAGE, PD_NOPAGENUMS, PD_NOSELECTION, PD_RESULT_PRINT, PD_RETURNDC,
    PD_RETURNDEFAULT, PD_USEDEVMODECOPIESANDCOLLATE, PRINTDLGEX_FLAGS, PRINTDLGEXW, PrintDlgExW,
    START_PAGE_GENERAL,
};
use windows::core::{Error, HSTRING, PCWSTR};

use crate::com::{Apartment, Explain};
use crate::raster::{FlatBitmap, check, scale};

const FAILURE: &str = "The picture could not be printed";

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum PrintOutcome {
    /// Handed to the printer's queue.
    Printed,
    Cancelled,
}

/// Shows the print dialog and prints the picture as large as the page allows. The dialog starts with
/// the orientation that suits the picture; the user can change it. `title` names the job in the
/// printer's queue.
pub fn print_image(owner: HWND, image: &Pixels, title: &str) -> Result<PrintOutcome, String> {
    check(image)?;
    let _apartment = Apartment::enter()?;
    let mut dialog = PrintDialog::new(owner);
    dialog.set_orientation(image.width > image.height);
    if !dialog.show()? {
        return Ok(PrintOutcome::Cancelled);
    }
    print(dialog.0.hDC, image, title)
}

/// Owns the handles that `PrintDlgExW` allocates.
struct PrintDialog(PRINTDLGEXW);

impl PrintDialog {
    /// Loads the default printer's settings. Without a default printer they stay empty and the
    /// dialog itself deals with that.
    fn new(owner: HWND) -> Self {
        let mut dialog = Self(PRINTDLGEXW {
            lStructSize: size_of::<PRINTDLGEXW>() as u32,
            hwndOwner: owner,
            nStartPage: START_PAGE_GENERAL,
            ..Default::default()
        });
        let _ = dialog.run(PD_RETURNDEFAULT);
        dialog
    }

    fn run(&mut self, flags: PRINTDLGEX_FLAGS) -> windows::core::Result<()> {
        self.0.Flags = flags | PD_ALLPAGES | PD_NOPAGENUMS | PD_NOSELECTION | PD_NOCURRENTPAGE;
        unsafe { PrintDlgExW(&mut self.0) }
    }

    fn set_orientation(&mut self, landscape: bool) {
        if self.0.hDevMode.is_invalid() {
            return;
        }
        unsafe {
            let settings: *mut DEVMODEW = GlobalLock(self.0.hDevMode).cast();
            if let Some(settings) = settings.as_mut()
                && settings.dmFields.contains(DM_ORIENTATION)
            {
                let orientation = if landscape {
                    DMORIENT_LANDSCAPE
                } else {
                    DMORIENT_PORTRAIT
                };
                settings.Anonymous1.Anonymous1.dmOrientation = orientation as i16;
            }
            let _ = GlobalUnlock(self.0.hDevMode);
        }
    }

    /// Returns false if the user closed the dialog without printing.
    fn show(&mut self) -> Result<bool, String> {
        self.run(PD_RETURNDC | PD_USEDEVMODECOPIESANDCOLLATE)
            .explain("The print window could not be shown")?;
        if self.0.dwResultAction != PD_RESULT_PRINT {
            return Ok(false);
        }
        if self.0.hDC.is_invalid() {
            return Err("The printer did not respond.".into());
        }
        Ok(true)
    }
}

impl Drop for PrintDialog {
    fn drop(&mut self) {
        let free = |memory: HGLOBAL| {
            if !memory.is_invalid() {
                let _ = unsafe { GlobalFree(Some(memory)) };
            }
        };
        free(self.0.hDevMode);
        free(self.0.hDevNames);
        if !self.0.hDC.is_invalid() {
            let _ = unsafe { DeleteDC(self.0.hDC) };
        }
    }
}

fn print(printer: HDC, image: &Pixels, title: &str) -> Result<PrintOutcome, String> {
    let title = HSTRING::from(title);
    let document = DOCINFOW {
        cbSize: size_of::<DOCINFOW>() as i32,
        lpszDocName: PCWSTR(title.as_ptr()),
        ..Default::default()
    };
    unsafe {
        if StartDocW(printer, &document) <= 0 {
            // "Print to PDF" asks for a file name here, which the user can cancel.
            if GetLastError() == ERROR_CANCELLED {
                return Ok(PrintOutcome::Cancelled);
            }
            return Err(Error::from_thread()).explain(FAILURE);
        }
        let printed = (|| {
            if StartPage(printer) <= 0 {
                return Err(Error::from_thread()).explain(FAILURE);
            }
            draw(printer, Page::of(printer), image)?;
            if EndPage(printer) <= 0 || EndDoc(printer) <= 0 {
                return Err(Error::from_thread()).explain(FAILURE);
            }
            Ok(PrintOutcome::Printed)
        })();
        if printed.is_err() {
            AbortDoc(printer);
        }
        printed
    }
}

/// Draws the picture centred in the printable area.
fn draw(target: HDC, page: Page, image: &Pixels) -> Result<(), String> {
    let place = fit(image.width, image.height, page).ok_or("The printer reported no page size.")?;

    // GDI drops pixels when it shrinks, and the job would carry the full picture to the printer.
    let (width, height) = (place.width as u32, place.height as u32);
    let shrunk = (width < image.width && height < image.height)
        .then(|| scale(image, width, height).explain(FAILURE))
        .transpose()?;
    let flat = FlatBitmap::new(shrunk.as_ref().unwrap_or(image));
    let info = BITMAPINFO {
        bmiHeader: flat.header,
        ..Default::default()
    };
    let drawn = unsafe {
        SetStretchBltMode(target, HALFTONE);
        let _ = SetBrushOrgEx(target, 0, 0, None);
        StretchDIBits(
            target,
            place.x,
            place.y,
            place.width,
            place.height,
            0,
            0,
            flat.header.biWidth,
            flat.header.biHeight,
            Some(flat.bits.as_ptr().cast()),
            &info,
            DIB_RGB_COLORS,
            SRCCOPY,
        )
    };
    if drawn <= 0 {
        Err(format!("{FAILURE}."))
    } else {
        Ok(())
    }
}

/// The printable area in dots.
#[derive(Clone, Copy, Debug)]
struct Page {
    width: i32,
    height: i32,
    dots_x: i32,
    dots_y: i32,
}

impl Page {
    fn of(printer: HDC) -> Self {
        let caps = |index| unsafe { GetDeviceCaps(Some(printer), index) };
        Self {
            width: caps(HORZRES),
            height: caps(VERTRES),
            dots_x: caps(LOGPIXELSX),
            dots_y: caps(LOGPIXELSY),
        }
    }
}

#[derive(Debug, PartialEq)]
struct Place {
    x: i32,
    y: i32,
    width: i32,
    height: i32,
}

/// The largest centred rectangle with the picture's shape. Works in inches, because printers can
/// have different resolutions across and down the page.
fn fit(width: u32, height: u32, page: Page) -> Option<Place> {
    if page.width <= 0 || page.height <= 0 || page.dots_x <= 0 || page.dots_y <= 0 {
        return None;
    }
    let (dots_x, dots_y) = (f64::from(page.dots_x), f64::from(page.dots_y));
    let (width, height) = (f64::from(width), f64::from(height));
    let scale =
        (f64::from(page.width) / dots_x / width).min(f64::from(page.height) / dots_y / height);
    let place_width = ((width * scale * dots_x).round() as i32).clamp(1, page.width);
    let place_height = ((height * scale * dots_y).round() as i32).clamp(1, page.height);
    Some(Place {
        x: (page.width - place_width) / 2,
        y: (page.height - place_height) / 2,
        width: place_width,
        height: place_height,
    })
}

#[cfg(test)]
mod tests {
    use windows::Win32::Graphics::Gdi::{
        CreateCompatibleDC, CreateDIBSection, CreateICW, DeleteObject, SelectObject,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, HWND_MESSAGE, WINDOW_EX_STYLE, WINDOW_STYLE,
    };
    use windows::core::w;

    use super::*;

    const A4_LANDSCAPE: Page = Page {
        width: 6814,
        height: 4760,
        dots_x: 600,
        dots_y: 600,
    };

    #[test]
    fn fits_the_limiting_side_and_centres_the_other() {
        assert_eq!(
            fit(3000, 2000, A4_LANDSCAPE),
            Some(Place {
                x: 0,
                y: 108,
                width: 6814,
                height: 4543
            })
        );
        assert_eq!(
            fit(100, 1000, A4_LANDSCAPE),
            Some(Place {
                x: 3169,
                y: 0,
                width: 476,
                height: 4760
            })
        );
    }

    #[test]
    fn keeps_the_shape_when_dots_are_not_square() {
        let page = Page {
            width: 1200,
            height: 600,
            dots_x: 200,
            dots_y: 100,
        };
        let place = fit(500, 500, page).unwrap();
        assert_eq!((place.width, place.height), (1200, 600));
    }

    #[test]
    fn rejects_a_page_without_size() {
        assert_eq!(
            fit(
                1,
                1,
                Page {
                    width: 0,
                    ..A4_LANDSCAPE
                }
            ),
            None
        );
    }

    /// Draws a picture whose left half is red and right half blue, larger than the 60x40 "page" so
    /// that it is shrunk, and compares the page's pixels.
    #[test]
    fn draws_upright_on_a_page() {
        let _apartment = Apartment::enter().unwrap();
        let (width, height) = (400, 400);
        let mut data = Vec::new();
        for y in 0..height {
            for x in 0..width {
                data.extend(match (x < width / 2, y < height / 2) {
                    (_, false) => [0, 0, 0, 0],
                    (true, true) => [0, 0, 255, 255],
                    (false, true) => [255, 0, 0, 255],
                });
            }
        }
        let image = Pixels {
            width,
            height,
            data,
        };
        let page = Page {
            width: 60,
            height: 40,
            dots_x: 100,
            dots_y: 100,
        };

        let mut paper = FlatBitmap::new(&Pixels {
            width: 60,
            height: 40,
            data: vec![0; 9600],
        });
        let info = BITMAPINFO {
            bmiHeader: paper.header,
            ..Default::default()
        };
        let mut bits = std::ptr::null_mut();
        unsafe {
            let target = CreateCompatibleDC(None);
            let bitmap =
                CreateDIBSection(Some(target), &info, DIB_RGB_COLORS, &mut bits, None, 0).unwrap();
            bits.cast::<u8>()
                .copy_from(paper.bits.as_ptr(), paper.bits.len());
            let previous = SelectObject(target, bitmap.into());
            draw(target, page, &image).unwrap();
            bits.cast::<u8>()
                .copy_to(paper.bits.as_mut_ptr(), paper.bits.len());
            SelectObject(target, previous);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(target);
        }
        let pixel = |x: usize, y: usize| {
            let start = (39 - y) * 180 + x * 3;
            <[u8; 3]>::try_from(&paper.bits[start..start + 3]).unwrap()
        };
        const WHITE: [u8; 3] = [255; 3];
        assert_eq!(pixel(5, 10), WHITE, "margin left of the centred picture");
        assert_eq!(pixel(15, 10), [0, 0, 255], "top left is red");
        assert_eq!(pixel(45, 10), [255, 0, 0], "top right is blue");
        assert_eq!(pixel(30, 30), WHITE, "transparent half prints as paper");
        assert_eq!(pixel(55, 10), WHITE, "margin right of the centred picture");
    }

    /// Asks the default printer's driver for the page size with the prepared settings. Nothing is
    /// shown or printed. Passes without a printer.
    #[test]
    fn orientation_reaches_the_printer() {
        let page = |landscape| unsafe {
            let window = CreateWindowExW(
                WINDOW_EX_STYLE(0),
                w!("Static"),
                None,
                WINDOW_STYLE(0),
                0,
                0,
                0,
                0,
                Some(HWND_MESSAGE),
                None,
                None,
                None,
            )
            .unwrap();
            let mut dialog = PrintDialog::new(window);
            let _ = DestroyWindow(window);
            if dialog.0.hDevMode.is_invalid() {
                return None;
            }
            dialog.set_orientation(landscape);
            let settings: *const DEVMODEW = GlobalLock(dialog.0.hDevMode).cast();
            let device = PCWSTR((&raw const (*settings).dmDeviceName).cast());
            let printer = CreateICW(w!("WINSPOOL"), device, None, Some(settings));
            let page = Page::of(printer);
            println!("{}: {page:?}", device.display());
            let _ = DeleteDC(printer);
            let _ = GlobalUnlock(dialog.0.hDevMode);
            Some(page)
        };
        if let (Some(portrait), Some(landscape)) = (page(false), page(true)) {
            assert!(portrait.width < portrait.height);
            assert!(landscape.width > landscape.height);
        }
    }
}
