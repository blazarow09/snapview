//! The WinRT recogniser: one instance per installed language, called on grey bitmaps.

use crate::Rect;
use crate::gray::Gray;
use std::sync::OnceLock;
use windows::Globalization::Language;
use windows::Graphics::Imaging::{BitmapPixelFormat, SoftwareBitmap};
use windows::Media::Ocr::OcrEngine;
use windows::Storage::Streams::Buffer;
use windows::System::UserProfile::GlobalizationPreferences;
use windows::Win32::System::Com::CoIncrementMTAUsage;
use windows::Win32::System::WinRT::IBufferByteAccess;
use windows::core::{HSTRING, Interface, Result};

pub struct RawWord {
    pub text: String,
    pub rect: Rect,
}

pub struct RawPage {
    pub lines: Vec<Vec<RawWord>>,
    /// Degrees, clockwise. Rects are those of the text turned back around the image centre.
    pub angle: f32,
}

/// Keeps the process-wide MTA alive, so WinRT works on any thread whatever its own apartment is.
pub fn init() {
    static MTA: OnceLock<()> = OnceLock::new();
    MTA.get_or_init(|| {
        let _ = unsafe { CoIncrementMTAUsage() };
    });
}

pub fn max_dimension() -> Result<u32> {
    OcrEngine::MaxImageDimension()
}

pub fn installed_languages() -> Result<Vec<String>> {
    OcrEngine::AvailableRecognizerLanguages()?.into_iter().map(|l| Ok(l.LanguageTag()?.to_string_lossy())).collect()
}

/// The user's languages from the Windows settings, most wanted first.
pub fn preferred_languages() -> Result<Vec<String>> {
    Ok(GlobalizationPreferences::Languages()?.into_iter().map(|tag| tag.to_string_lossy()).collect())
}

pub fn create(tag: &str) -> Result<OcrEngine> {
    OcrEngine::TryCreateFromLanguage(&Language::CreateLanguage(&HSTRING::from(tag))?)
}

pub fn recognize(engine: &OcrEngine, image: &Gray) -> Result<RawPage> {
    let result = engine.RecognizeAsync(&software_bitmap(image)?)?.join()?;
    let angle = result.TextAngle().and_then(|a| a.Value()).unwrap_or(0.0) as f32;
    let mut lines = Vec::new();
    for line in result.Lines()? {
        let mut words = Vec::new();
        for word in line.Words()? {
            let r = word.BoundingRect()?;
            words.push(RawWord { text: word.Text()?.to_string_lossy(), rect: Rect { x: r.X, y: r.Y, w: r.Width, h: r.Height } });
        }
        lines.push(words);
    }
    Ok(RawPage { lines, angle })
}

fn software_bitmap(image: &Gray) -> Result<SoftwareBitmap> {
    let length = image.data.len() as u32;
    let buffer = Buffer::Create(length)?;
    buffer.SetLength(length)?;
    let access: IBufferByteAccess = buffer.cast()?;
    unsafe { std::ptr::copy_nonoverlapping(image.data.as_ptr(), access.Buffer()?, image.data.len()) };
    SoftwareBitmap::CreateCopyFromBuffer(&buffer, BitmapPixelFormat::Gray8, image.width as i32, image.height as i32)
}
