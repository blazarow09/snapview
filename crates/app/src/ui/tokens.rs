//! Sizes and times that everything drawn is made of, in DIPs. Colours are in `theme`.

use std::time::Duration;

/// Buttons, fields and other controls.
pub const RADIUS: f32 = 4.0;
/// Menus, dialogs and floating cards.
pub const RADIUS_FLYOUT: f32 = 8.0;

pub const CAPTION: f32 = 12.0;
pub const BODY: f32 = 14.0;
pub const TITLE: f32 = 20.0;
pub const ICON: f32 = 16.0;
pub const SMALL_ICON: f32 = 10.0;
pub const LARGE_ICON: f32 = 40.0;

/// The grid. Spacing is a multiple of it.
pub const GRID: f32 = 4.0;
/// Between controls of a group.
pub const GAP: f32 = GRID;
/// Between groups, and from an edge to text.
pub const GROUP: f32 = 4.0 * GRID;
/// Inside dialogs.
pub const PADDING: f32 = 6.0 * GRID;

pub const BAR: f32 = 48.0;
/// Icon buttons.
pub const BUTTON: (f32, f32) = (40.0, 36.0);
/// Height of text buttons and fields.
pub const CONTROL: f32 = 32.0;
/// Space around a text button's label.
pub const LABEL_INSET: f32 = 12.0;
pub const SWATCH: f32 = 28.0;
pub const FOCUS_RING: f32 = 2.0;

pub const PRESS: Duration = Duration::from_millis(100);
pub const FLYOUT_IN: Duration = Duration::from_millis(130);
pub const FLYOUT_OUT: Duration = Duration::from_millis(80);
/// How much of its size a flyout starts at.
pub const FLYOUT_SCALE: f32 = 0.97;
/// Found text stepping out of the picture.
pub const REVEAL: Duration = Duration::from_millis(200);
pub const TOOLTIP_DELAY: Duration = Duration::from_millis(600);
/// Work that is done sooner shows no sign of it.
pub const BUSY_DELAY: Duration = Duration::from_millis(200);
pub const TOAST: Duration = Duration::from_millis(2500);
/// Errors take longer to read.
pub const TOAST_ERROR: Duration = Duration::from_millis(7000);
