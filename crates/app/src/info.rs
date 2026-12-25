//! What the info panel says about a file, formatted by Windows in the user's language settings.

use std::os::windows::ffi::OsStrExt;
use std::path::Path;
use windows::Win32::Foundation::PROPERTYKEY;
use windows::Win32::Storage::EnhancedStorage::*;
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoTaskMemFree};
use windows::Win32::UI::Shell::PropertiesSystem::*;
use windows::core::PCWSTR;

/// What a fact is about.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Part {
    File,
    Picture,
    Camera,
}

#[derive(Clone, Debug)]
pub struct Row {
    pub part: Part,
    /// Empty for what speaks for itself.
    pub label: &'static str,
    pub value: String,
}

const PROPERTIES: &[(Part, &str, &[PROPERTYKEY])] = &[
    (Part::File, "Modified", &[PKEY_DateModified]),
    (Part::Picture, "Bit depth", &[PKEY_Image_BitDepth]),
    (
        Part::Picture,
        "Resolution",
        &[PKEY_Image_HorizontalResolution],
    ),
    (Part::Picture, "Software", &[PKEY_ApplicationName]),
    (
        Part::Camera,
        "",
        &[PKEY_Photo_CameraManufacturer, PKEY_Photo_CameraModel],
    ),
    (Part::Camera, "", &[PKEY_Photo_LensModel]),
    (
        Part::Camera,
        "",
        &[
            PKEY_Photo_ExposureTime,
            PKEY_Photo_FNumber,
            PKEY_Photo_ISOSpeed,
            PKEY_Photo_FocalLength,
        ],
    ),
    (Part::Camera, "Taken", &[PKEY_Photo_DateTaken]),
    (Part::Camera, "Exposure bias", &[PKEY_Photo_ExposureBias]),
    (Part::Camera, "Metering", &[PKEY_Photo_MeteringMode]),
    (Part::Camera, "Flash", &[PKEY_Photo_Flash]),
];

/// Reads the file's properties. Blocking; meant for a thread of its own.
pub fn read(path: &Path) -> Vec<Row> {
    let wide: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
    unsafe {
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let store: windows::core::Result<IPropertyStore> =
            SHGetPropertyStoreFromParsingName(PCWSTR(wide.as_ptr()), None, GPS_BESTEFFORT);
        let Ok(store) = store else {
            return Vec::new();
        };
        PROPERTIES
            .iter()
            .filter_map(|&(part, label, keys)| {
                let values: Vec<String> =
                    keys.iter().filter_map(|key| display(&store, key)).collect();
                let value = if keys[0] == PKEY_Photo_CameraManufacturer {
                    camera(&values)
                } else {
                    values.join("   ")
                };
                (!values.is_empty()).then_some(Row { part, label, value })
            })
            .collect()
    }
}

/// Joins maker and model without repeating the maker, as in "Canon" + "Canon EOS R5".
fn camera(values: &[String]) -> String {
    match values {
        [maker, model] if model.starts_with(maker.as_str()) => model.clone(),
        _ => values.join(" "),
    }
}

unsafe fn display(store: &IPropertyStore, key: &PROPERTYKEY) -> Option<String> {
    unsafe {
        let value = store.GetValue(key).ok()?;
        if value.is_empty() {
            return None;
        }
        let text = PSFormatForDisplayAlloc(key, &value, PDFF_DEFAULT).ok()?;
        let string = text.to_string().ok();
        CoTaskMemFree(Some(text.0.cast()));
        // Dates come with invisible direction marks that have no glyph.
        string
            .map(|s| s.replace(['\u{200e}', '\u{200f}'], ""))
            .filter(|s| !s.trim().is_empty())
    }
}

/// File sizes the way Explorer's status bar rounds them.
pub fn file_size(bytes: u64) -> String {
    const UNITS: [&str; 4] = ["KB", "MB", "GB", "TB"];
    if bytes < 1024 {
        return format!("{bytes} bytes");
    }
    let mut value = bytes as f64 / 1024.0;
    let mut unit = 0;
    while value >= 1023.5 && unit < UNITS.len() - 1 {
        value /= 1024.0;
        unit += 1;
    }
    let decimals = if value < 9.95 {
        2
    } else {
        usize::from(value < 99.95)
    };
    format!("{value:.decimals$} {}", UNITS[unit])
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn sizes_keep_three_digits() {
        for (bytes, text) in [
            (12, "12 bytes"),
            (1536, "1.50 KB"),
            (15 * 1024 + 300, "15.3 KB"),
            (400 * 1024, "400 KB"),
            (1024 * 1024 - 1, "1.00 MB"),
            (3_872_750, "3.69 MB"),
        ] {
            assert_eq!(file_size(bytes), text);
        }
    }

    #[test]
    fn the_maker_is_not_repeated() {
        assert_eq!(
            camera(&["Canon".into(), "Canon EOS R5".into()]),
            "Canon EOS R5"
        );
        assert_eq!(camera(&["SONY".into(), "ILCE-7M4".into()]), "SONY ILCE-7M4");
    }
}
