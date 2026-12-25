//! Colours for the dark, light and high contrast system themes.

use crate::gfx::Color;
use windows::Win32::Graphics::Gdi::{
    COLOR_GRAYTEXT, COLOR_HIGHLIGHT, COLOR_HIGHLIGHTTEXT, COLOR_WINDOW, COLOR_WINDOWTEXT,
    GetSysColor, SYS_COLOR_INDEX,
};
use windows::Win32::System::Registry::{
    HKEY_CURRENT_USER, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RegGetValueW,
};
use windows::Win32::UI::Accessibility::{HCF_HIGHCONTRASTON, HIGHCONTRASTW};
use windows::Win32::UI::WindowsAndMessaging::{
    SPI_GETHIGHCONTRAST, SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS, SystemParametersInfoW,
};
use windows::core::w;

#[derive(Clone, Copy, PartialEq)]
pub struct Theme {
    pub dark: bool,
    /// One of Windows' high contrast themes: few colours, all solid, and edges on everything.
    pub contrast: bool,
    /// Bars and panels.
    pub background: Color,
    /// Around the picture, a step away from the bars.
    pub canvas: Color,
    /// Bars that float over the image in fullscreen.
    pub overlay: Color,
    pub flyout: Color,
    pub outline: Color,
    pub divider: Color,
    pub text: Color,
    pub text_dim: Color,
    pub text_disabled: Color,
    /// Buttons and fields at rest.
    pub control: Color,
    pub hover: Color,
    pub pressed: Color,
    /// Text on something hovered.
    pub on_hover: Color,
    pub accent: Color,
    pub on_accent: Color,
    pub track: Color,
    pub knob: Color,
    pub checker: [Color; 2],
    /// Edge of fields and unticked boxes.
    pub edge: Color,
    /// A close button under the pointer.
    pub danger: Color,
    pub on_danger: Color,
    /// Over everything a dialog keeps out of reach.
    pub scrim: Color,
    /// Over the picture while its text can be selected.
    pub dim: Color,
    /// Over what a crop cuts off.
    pub crop_dim: Color,
    /// Selected text.
    pub selection: Color,
    /// Lines and handles drawn on top of a picture, and the shade that keeps them visible on white.
    pub on_picture: Color,
    pub on_picture_shade: Color,
}

const DARK: Theme = Theme {
    dark: true,
    contrast: false,
    background: Color::rgb(0x202020),
    canvas: Color::rgb(0x171717),
    overlay: Color(0x202020, 0.92),
    flyout: Color::rgb(0x2c2c2c),
    outline: Color::rgb(0x434343),
    divider: Color(0xffffff, 0.09),
    text: Color::rgb(0xffffff),
    text_dim: Color(0xffffff, 0.78),
    text_disabled: Color(0xffffff, 0.36),
    control: Color(0xffffff, 0.08),
    hover: Color(0xffffff, 0.08),
    pressed: Color(0xffffff, 0.04),
    on_hover: Color::rgb(0xffffff),
    accent: Color::rgb(0x60cdff),
    on_accent: Color::rgb(0x000000),
    track: Color(0xffffff, 0.54),
    knob: Color::rgb(0x454545),
    checker: [Color::rgb(0x2a2a2a), Color::rgb(0x363636)],
    edge: Color(0xffffff, 0.54),
    danger: Color::rgb(0xc42b1c),
    on_danger: Color::rgb(0xffffff),
    scrim: Color(0x000000, 0.4),
    dim: Color(0x000000, 0.32),
    crop_dim: Color(0x000000, 0.5),
    selection: Color(0x005fb8, 0.35),
    on_picture: Color::rgb(0xffffff),
    on_picture_shade: Color(0x000000, 0.35),
};

const LIGHT: Theme = Theme {
    dark: false,
    contrast: false,
    background: Color::rgb(0xf3f3f3),
    canvas: Color::rgb(0xe6e6e6),
    overlay: Color(0xf3f3f3, 0.92),
    flyout: Color::rgb(0xfbfbfb),
    outline: Color::rgb(0xd6d6d6),
    divider: Color(0x000000, 0.08),
    text: Color(0x000000, 0.9),
    text_dim: Color(0x000000, 0.62),
    text_disabled: Color(0x000000, 0.36),
    control: Color(0x000000, 0.05),
    hover: Color(0x000000, 0.05),
    pressed: Color(0x000000, 0.03),
    on_hover: Color(0x000000, 0.9),
    accent: Color::rgb(0x005fb8),
    on_accent: Color::rgb(0xffffff),
    track: Color(0x000000, 0.45),
    knob: Color::rgb(0xffffff),
    checker: [Color::rgb(0xffffff), Color::rgb(0xe9e9e9)],
    edge: Color(0x000000, 0.45),
    danger: Color::rgb(0xc42b1c),
    on_danger: Color::rgb(0xffffff),
    scrim: Color(0x000000, 0.4),
    dim: Color(0x000000, 0.32),
    crop_dim: Color(0x000000, 0.5),
    selection: Color(0x005fb8, 0.35),
    on_picture: Color::rgb(0xffffff),
    on_picture_shade: Color(0x000000, 0.35),
};

impl Theme {
    pub fn system() -> Self {
        if let Some(colors) = contrast_colors() {
            return Self::high_contrast(colors);
        }
        let theme = if system_is_dark() { DARK } else { LIGHT };
        match accents() {
            Some(shades) => theme.with_accent(shades),
            None => theme,
        }
    }
}

impl Theme {
    /// Takes the shade for the dark and the one for the light theme.
    fn with_accent(self, [light, deep]: [Color; 2]) -> Self {
        let accent = if self.dark { light } else { deep };
        // A shade too close to the bars would hide what is selected.
        if contrast(accent, self.background) < 3.0 {
            return self;
        }
        let on_accent = Color::rgb(if luminance(accent) > 0.18 {
            0x000000
        } else {
            0xffffff
        });
        Self {
            accent,
            on_accent,
            // The deep shade in both: a pale one washes out dark text on paper.
            selection: Color(deep.0, self.selection.1),
            ..self
        }
    }

    /// Made of the five colours of a high contrast theme and nothing else.
    fn high_contrast([window, text, highlight, on_highlight, disabled]: [Color; 5]) -> Self {
        let dark = luminance(window) < 0.18;
        let base = if dark { DARK } else { LIGHT };
        Self {
            contrast: true,
            background: window,
            canvas: window,
            overlay: window,
            flyout: window,
            outline: text,
            divider: text,
            text,
            text_dim: text,
            text_disabled: disabled,
            control: window,
            hover: highlight,
            pressed: highlight,
            on_hover: on_highlight,
            accent: highlight,
            on_accent: on_highlight,
            track: text,
            knob: window,
            edge: text,
            danger: highlight,
            on_danger: on_highlight,
            scrim: Color(0x000000, 0.6),
            selection: Color(
                highlight.darker(if dark { 0.6 } else { 1.0 }).0,
                LIGHT.selection.1,
            ),
            ..base
        }
    }

    /// The mark of something active that is also filled.
    pub fn mark(&self) -> Color {
        if self.contrast {
            self.on_hover
        } else {
            self.accent
        }
    }
}

/// Window, text, highlight, highlighted text and disabled text of the high contrast theme, if one
/// is on.
fn contrast_colors() -> Option<[Color; 5]> {
    // Two of the themes that come with Windows, to look at without switching the whole system.
    match crate::debug::theme().as_deref() {
        Some("contrast") => {
            return Some([0x202020, 0xffffff, 0x8ee3f0, 0x263b50, 0xa6a6a6].map(Color::rgb));
        }
        Some("contrast-light") => {
            return Some([0xfffaef, 0x3d3d3d, 0x903909, 0xfff5e3, 0x676767].map(Color::rgb));
        }
        Some(_) => return None,
        None => {}
    }
    let mut state = HIGHCONTRASTW {
        cbSize: size_of::<HIGHCONTRASTW>() as u32,
        ..Default::default()
    };
    unsafe {
        SystemParametersInfoW(
            SPI_GETHIGHCONTRAST,
            state.cbSize,
            Some((&raw mut state).cast()),
            SYSTEM_PARAMETERS_INFO_UPDATE_FLAGS(0),
        )
        .ok()?;
    }
    let color = |index: SYS_COLOR_INDEX| {
        let [r, g, b, _] = unsafe { GetSysColor(index) }.to_le_bytes();
        Color::rgb(u32::from_be_bytes([0, r, g, b]))
    };
    state.dwFlags.contains(HCF_HIGHCONTRASTON).then(|| {
        [
            COLOR_WINDOW,
            COLOR_WINDOWTEXT,
            COLOR_HIGHLIGHT,
            COLOR_HIGHLIGHTTEXT,
            COLOR_GRAYTEXT,
        ]
        .map(color)
    })
}

/// The user's accent colour in the shades Windows itself uses in dark and light themes.
fn accents() -> Option<[Color; 2]> {
    // Eight colours as R, G, B, unused: three lighter shades, the accent, three darker ones.
    let mut palette = [[0u8; 4]; 8];
    let mut size = size_of_val(&palette) as u32;
    let read = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Explorer\\Accent"),
            w!("AccentPalette"),
            RRF_RT_REG_BINARY,
            None,
            Some(palette.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    if read.is_err() || size as usize != size_of_val(&palette) {
        return None;
    }
    let shade = |[r, g, b, _]: [u8; 4]| Color::rgb(u32::from_be_bytes([0, r, g, b]));
    Some([shade(palette[1]), shade(palette[4])])
}

/// Contrast ratio as in WCAG, 1 to 21.
fn contrast(a: Color, b: Color) -> f32 {
    let (a, b) = (luminance(a) + 0.05, luminance(b) + 0.05);
    (a / b).max(b / a)
}

/// Relative luminance as in WCAG.
fn luminance(color: Color) -> f32 {
    let [b, g, r] = color.bgr().map(|c| {
        let c = c as f32 / 255.0;
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    });
    0.2126 * r + 0.7152 * g + 0.0722 * b
}

fn system_is_dark() -> bool {
    if let Some(theme) = crate::debug::theme() {
        return theme == "dark";
    }
    let mut light = 1u32;
    let mut size = size_of::<u32>() as u32;
    unsafe {
        let _ = RegGetValueW(
            HKEY_CURRENT_USER,
            w!("Software\\Microsoft\\Windows\\CurrentVersion\\Themes\\Personalize"),
            w!("AppsUseLightTheme"),
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut light).cast()),
            Some(&mut size),
        );
    }
    light == 0
}

#[cfg(test)]
mod tests {
    use super::*;

    /// What `top` looks like on the solid `below`.
    fn over(top: Color, below: Color) -> Color {
        let (t, b) = (top.bgr(), below.bgr());
        let mix = |i: usize| (t[i] as f32 * top.1 + b[i] as f32 * (1.0 - top.1)).round() as u8;
        Color::rgb(u32::from_be_bytes([0, mix(2), mix(1), mix(0)]))
    }

    /// Everything that is drawn on something else, with the least contrast it needs.
    fn pairs(t: &Theme) -> Vec<(&'static str, Color, Color, f32)> {
        const TEXT: f32 = 4.5;
        const SHAPE: f32 = 3.0;
        let mut pairs = Vec::new();
        for surface in [t.background, t.flyout] {
            let mut on = |what: &'static str, color, below, least| {
                pairs.push((what, over(color, below), below, least));
            };
            on("text", t.text, surface, TEXT);
            on("secondary text", t.text_dim, surface, TEXT);
            on("text on a button", t.text, over(t.control, surface), TEXT);
            on("text on hover", t.on_hover, over(t.hover, surface), TEXT);
            let pressed = over(t.pressed, surface);
            let on_pressed = if t.contrast { t.on_hover } else { t.text_dim };
            on("text while pressed", on_pressed, pressed, TEXT);
            on("active mark", t.accent, surface, SHAPE);
            on("mark on hover", t.mark(), over(t.hover, surface), SHAPE);
            on("field and tick box edge", t.edge, surface, SHAPE);
            on("slider track", t.track, surface, SHAPE);
            on("slider knob", t.accent, t.knob, SHAPE);
        }
        pairs.push(("message", over(t.text, t.canvas), t.canvas, TEXT));
        pairs.push(("message detail", over(t.text_dim, t.canvas), t.canvas, TEXT));
        pairs.push(("primary button", t.on_accent, t.accent, TEXT));
        let pressed = t.accent.darker(0.8);
        pairs.push(("primary button pressed", t.on_accent, pressed, TEXT));
        pairs.push(("close button", t.on_danger, t.danger, TEXT));
        // Black on white is what screenshots of text mostly are.
        for (what, ink, paper) in [
            ("selected dark text", 0x000000, 0xffffff),
            ("selected light text", 0xffffff, 0x000000),
        ] {
            let [ink, paper] = [ink, paper].map(|c| over(t.selection, Color::rgb(c)));
            pairs.push((what, ink, paper, TEXT));
        }
        pairs
    }

    #[test]
    fn everything_stands_out_from_what_is_below() {
        // Windows' own accent colours, lighter and darker shade: blue, gold, red, purple, green.
        let accents = [
            [0x4cc2ff, 0x0067c0],
            [0xffd52a, 0x9a6900],
            [0xf46762, 0xa80f1e],
            [0xb4a0ff, 0x6b4fbb],
            [0x6ccb5f, 0x0f7b0f],
        ];
        let mut themes = vec![
            ("dark", DARK),
            ("light", LIGHT),
            (
                "aquatic",
                Theme::high_contrast(
                    [0x202020, 0xffffff, 0x8ee3f0, 0x263b50, 0xa6a6a6].map(Color::rgb),
                ),
            ),
            (
                "desert",
                Theme::high_contrast(
                    [0xfffaef, 0x3d3d3d, 0x903909, 0xfff5e3, 0x676767].map(Color::rgb),
                ),
            ),
        ];
        for shades in accents {
            let shades = shades.map(Color::rgb);
            themes.push(("dark with accent", DARK.with_accent(shades)));
            themes.push(("light with accent", LIGHT.with_accent(shades)));
        }
        let mut weak = Vec::new();
        for (name, theme) in themes {
            for (what, color, below, least) in pairs(&theme) {
                let ratio = contrast(color, below);
                println!("{name:18} {what:24} {ratio:5.2} of {least}");
                if ratio < least {
                    weak.push(format!("{name}: {what} {ratio:.2}, needs {least}"));
                }
            }
        }
        assert!(weak.is_empty(), "{weak:#?}");
    }

    #[test]
    fn chrome_has_no_hue_and_the_canvas_is_a_step_away() {
        for theme in [DARK, LIGHT] {
            for color in [
                theme.background,
                theme.canvas,
                theme.flyout,
                theme.outline,
                theme.text,
            ] {
                let [b, g, r] = color.bgr();
                assert!(r == g && g == b, "{color:?}");
            }
            let step = contrast(theme.background, theme.canvas);
            assert!((1.05..1.3).contains(&step), "{step}");
        }
    }
}
