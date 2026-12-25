//! Everything the user can ask for, whichever button, key or menu it comes from.

use windows::Win32::UI::Input::KeyboardAndMouse::*;

macro_rules! commands {
    ($($(#[$doc:meta])* $name:ident),* $(,)?) => {
        #[derive(Clone, Copy, Debug, PartialEq, Eq)]
        pub enum Command { $($(#[$doc])* $name),* }

        impl Command {
            const ALL: &[Command] = &[$(Command::$name),*];
        }
    };
}

commands! {
    Edit, Delete, Print, Share, OpenWith, ChooseApp, SaveAs, Copy, CopyPath, ShowInExplorer, Properties,
    SetBackground, SetLockScreen, Resize, ScanText, SetDefault,
    /// Writes a turn made in the viewer to the file.
    SaveTurn,
    ResetTurn,

    Open, RotateRight, RotateLeft, More, ZoomMenu,
    Filmstrip, Slideshow, Info, Fullscreen,
    Previous, Next, First, Last,
    ZoomIn, ZoomOut, ToggleFit, ZoomToFit,
    Zoom25, Zoom50, Zoom100, Zoom200, Zoom400, Zoom800,
    Minimize, Maximize, Close,
    /// Escape: leaves whatever is on top, and finally the window.
    Back,

    // While text is shown.
    CopyText, CopyAllText, SelectAll, DoneText,

    // In edit mode.
    Undo, Redo, Compare, ResetEdits, Cancel, SaveMenu, SaveEdits, SaveCopy,
    TabCrop, TabAdjust, TabFilter, TabMarkup,
    FlipH, FlipV, AspectMenu, SwapAspect,
    ResetAdjustments,
    Pen, Highlighter, Eraser,
}

/// When a command can be used.
#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Scope {
    Always,
    /// Not in edit mode.
    Viewing,
    /// While found text is on screen.
    Text,
    Editing,
}

impl Command {
    #[cfg(test)]
    pub fn id(self) -> usize {
        self as usize + 1
    }

    /// The id a command has in a WM_COMMAND message: its position in the list above, from 1.
    pub fn from_id(id: usize) -> Option<Self> {
        Self::ALL.get(id.checked_sub(1)?).copied()
    }

    pub fn scope(self) -> Scope {
        use Command::*;
        match self {
            SaveAs | Copy | Open | RotateRight | RotateLeft | Minimize | Maximize | Close
            | Back => Scope::Always,
            CopyText | CopyAllText | SelectAll | DoneText => Scope::Text,
            Undo | Redo | Compare | ResetEdits | Cancel | SaveMenu | SaveEdits | SaveCopy
            | TabCrop | TabAdjust | TabFilter | TabMarkup | FlipH | FlipV | AspectMenu
            | SwapAspect | ResetAdjustments | Pen | Highlighter | Eraser => Scope::Editing,
            _ => Scope::Viewing,
        }
    }

    pub fn needs_image(self) -> bool {
        use Command::*;
        !matches!(
            self,
            Open | More | Filmstrip | Info | Fullscreen | Minimize | Maximize | Close | Back
                | Previous | Next | First | Last | SetDefault
                // Also for files that cannot be shown.
                | Delete | OpenWith | ChooseApp | CopyPath | ShowInExplorer | Properties
        )
    }

    /// Name and shortcut, for tooltips and menus.
    pub fn label(self) -> (&'static str, &'static str) {
        use Command::*;
        match self {
            Edit => ("Edit", "Ctrl+E"),
            Delete => ("Delete", "Del"),
            Print => ("Print", "Ctrl+P"),
            Share => ("Share", ""),
            OpenWith => ("Open with", ""),
            ChooseApp => ("Choose another app", ""),
            SaveAs => ("Save as", "Ctrl+S"),
            Copy => ("Copy", "Ctrl+C"),
            CopyPath => ("Copy as path", "Ctrl+Shift+C"),
            ShowInExplorer => ("Open file location", ""),
            Properties => ("Properties", ""),
            SetBackground => ("Set as background", ""),
            SetLockScreen => ("Set as lock screen", ""),
            Resize => ("Resize image", ""),
            ScanText => ("Scan text", "Ctrl+T"),
            SetDefault => ("Set as default viewer", ""),
            SaveTurn => ("Save", ""),
            ResetTurn => ("Undo", ""),
            Open => ("Open file", "Ctrl+O"),
            RotateRight => ("Rotate", "Ctrl+R"),
            RotateLeft => ("Rotate left", "Ctrl+Shift+R"),
            More => ("See more", ""),
            ZoomMenu => ("Zoom options", ""),
            Filmstrip => ("Filmstrip", "F"),
            Slideshow => ("Slideshow", "F5"),
            Info => ("File info", "Alt+Enter"),
            Fullscreen => ("Full screen", "F11"),
            Previous => ("Previous", "Left"),
            Next => ("Next", "Right"),
            First => ("First", "Home"),
            Last => ("Last", "End"),
            ZoomIn => ("Zoom in", "Ctrl++"),
            ZoomOut => ("Zoom out", "Ctrl+-"),
            ToggleFit => ("Actual size", "Ctrl+1"),
            ZoomToFit => ("Zoom to fit", "Ctrl+0"),
            Zoom25 => ("25%", ""),
            Zoom50 => ("50%", ""),
            Zoom100 => ("100%", ""),
            Zoom200 => ("200%", ""),
            Zoom400 => ("400%", ""),
            Zoom800 => ("800%", ""),
            Minimize => ("Minimize", ""),
            Maximize => ("Maximize", ""),
            Close => ("Close", ""),
            Back => ("Back", "Esc"),
            CopyText => ("Copy text", "Ctrl+C"),
            CopyAllText => ("Copy all text", ""),
            SelectAll => ("Select all", "Ctrl+A"),
            DoneText => ("Done", "Esc"),
            Undo => ("Undo", "Ctrl+Z"),
            Redo => ("Redo", "Ctrl+Y"),
            Compare => ("Hold to see the original", ""),
            ResetEdits => ("Undo all changes", ""),
            Cancel => ("Cancel", "Esc"),
            SaveMenu => ("Save", ""),
            SaveEdits => ("Save and replace the original", ""),
            SaveCopy => ("Save as copy", "Ctrl+S"),
            TabCrop => ("Crop", ""),
            TabAdjust => ("Adjust", ""),
            TabFilter => ("Filter", ""),
            TabMarkup => ("Markup", ""),
            FlipH => ("Flip left to right", ""),
            FlipV => ("Flip top to bottom", ""),
            AspectMenu => ("Shape of the crop", ""),
            SwapAspect => ("Swap width and height", ""),
            ResetAdjustments => ("Reset adjustments", ""),
            Pen => ("Pen", ""),
            Highlighter => ("Highlighter", ""),
            Eraser => ("Eraser", ""),
        }
    }

    pub fn from_key(key: VIRTUAL_KEY, ctrl: bool, shift: bool, alt: bool) -> Option<Self> {
        use Command::*;
        if alt {
            return (key == VK_RETURN).then_some(Info);
        }
        Some(match (ctrl, key) {
            (true, VK_OEM_PLUS | VK_ADD) => ZoomIn,
            (true, VK_OEM_MINUS | VK_SUBTRACT) => ZoomOut,
            (true, VK_0 | VK_NUMPAD0) => ZoomToFit,
            (true, VK_1 | VK_NUMPAD1) => ToggleFit,
            (true, VK_R) if shift => RotateLeft,
            (true, VK_R) => RotateRight,
            (true, VK_O) => Open,
            (true, VK_E) => Edit,
            (true, VK_P) => Print,
            (true, VK_S) => SaveAs,
            (true, VK_C) if shift => CopyPath,
            (true, VK_C) => Copy,
            (true, VK_T) => ScanText,
            (true, VK_A) => SelectAll,
            (true, VK_Z) if shift => Redo,
            (true, VK_Z) => Undo,
            (true, VK_Y) => Redo,
            (true, VK_W) => Close,
            (false, VK_ADD | VK_OEM_PLUS) => ZoomIn,
            (false, VK_SUBTRACT | VK_OEM_MINUS) => ZoomOut,
            (false, VK_LEFT | VK_PRIOR) => Previous,
            (false, VK_RIGHT | VK_NEXT) => Next,
            (false, VK_HOME) => First,
            (false, VK_END) => Last,
            (false, VK_DELETE) => Delete,
            (false, VK_F) => Filmstrip,
            (false, VK_F5) => Slideshow,
            (false, VK_F11) => Fullscreen,
            (false, VK_ESCAPE) => Back,
            _ => return None,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ids_round_trip() {
        for &command in Command::ALL {
            assert_eq!(Command::from_id(command.id()), Some(command));
        }
        assert_eq!(Command::from_id(0), None);
        assert_eq!(Command::from_id(Command::ALL.len() + 1), None);
    }

    #[test]
    fn modifiers_select_the_command() {
        let key = |key, ctrl, shift, alt| Command::from_key(key, ctrl, shift, alt);
        assert_eq!(key(VK_R, true, false, false), Some(Command::RotateRight));
        assert_eq!(key(VK_R, true, true, false), Some(Command::RotateLeft));
        assert_eq!(key(VK_R, false, false, false), None);
        assert_eq!(key(VK_OEM_PLUS, true, false, false), Some(Command::ZoomIn));
        assert_eq!(key(VK_0, true, false, false), Some(Command::ZoomToFit));
        assert_eq!(key(VK_RETURN, false, false, true), Some(Command::Info));
        assert_eq!(key(VK_LEFT, false, false, true), None);
    }
}
