//! UI Automation, for screen readers and tools that press buttons by name. Nothing here runs, and
//! its DLL is not loaded, before some program asks for it.

#![allow(non_upper_case_globals, reason = "Windows' names, matched on")]

use crate::app::{Key, Node};
use crate::window::with_app;
use std::cell::Cell;
use std::hash::{DefaultHasher, Hash, Hasher};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Gdi::{ClientToScreen, ScreenToClient};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Ole::{SafeArrayCreateVector, SafeArrayPutElement};
use windows::Win32::System::Variant::{VARIANT, VT_I4};
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::{PostMessageW, WM_APP};
use windows::core::*;

/// Does what `take_invoked` returns, after the program that asked for it has its answer.
pub const WM_INVOKE: u32 = WM_APP + 2;

thread_local! {
    static INVOKED: Cell<Option<Key>> = const { Cell::new(None) };
    static OPEN: Cell<bool> = const { Cell::new(false) };
    /// Some program looks into the window.
    static WATCHED: Cell<bool> = const { Cell::new(false) };
    static LAST_FOCUS: Cell<Option<Key>> = const { Cell::new(None) };
}

/// COM is ready, so programs can be answered from now on.
pub fn start() {
    OPEN.set(true);
}

/// Answers WM_GETOBJECT, or leaves it to Windows while the window is still opening.
pub fn answer(window: HWND, wparam: WPARAM, lparam: LPARAM) -> Option<LRESULT> {
    if !OPEN.get() {
        return None;
    }
    WATCHED.set(true);
    let root: IRawElementProviderSimple = Element::new(window, None).into();
    Some(unsafe { UiaReturnRawElementProvider(window, wparam, lparam, &root) })
}

pub fn take_invoked() -> Option<Key> {
    INVOKED.take()
}

/// Reports where the keyboard has moved to.
pub fn follow_focus(window: HWND) {
    if !WATCHED.get() {
        return;
    }
    let focus = with_app(window, |app| app.focused_key()).flatten();
    if LAST_FOCUS.replace(focus) != focus && focus.is_some() {
        let element: IRawElementProviderSimple = Element::new(window, focus).into();
        // Nothing to do about a listener that is gone.
        let _ = unsafe { UiaRaiseAutomationEvent(&element, UIA_AutomationFocusChangedEventId) };
    }
}

/// The window, or something in it. It looks its state up each time and holds none itself.
#[implement(
    IRawElementProviderSimple,
    IRawElementProviderFragment,
    IRawElementProviderFragmentRoot,
    IInvokeProvider,
    Agile = false
)]
struct Element {
    /// A handle as a number, since COM objects have to be free of pointers to be shared.
    window: isize,
    /// None is the window.
    key: Option<Key>,
}

fn gone() -> Error {
    HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32).into()
}

impl Element {
    fn new(window: HWND, key: Option<Key>) -> Self {
        let window = window.0 as isize;
        Self { window, key }
    }

    fn window(&self) -> HWND {
        HWND(self.window as _)
    }

    fn nodes(&self) -> Result<Vec<Node>> {
        with_app(self.window(), |app| app.nodes()).ok_or_else(gone)
    }

    fn node(&self) -> Result<Node> {
        let mut nodes = self.nodes()?.into_iter();
        nodes.find(|n| Some(n.key) == self.key).ok_or_else(gone)
    }

    fn focus(&self) -> Option<Key> {
        with_app(self.window(), |app| app.focused_key()).flatten()
    }

    fn other<T: From<Element>>(&self, key: Option<Key>) -> T {
        Element::new(self.window(), key).into()
    }
}

impl IRawElementProviderSimple_Impl for Element_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(ProviderOptions_ServerSideProvider | ProviderOptions_UseComThreading)
    }

    fn GetPatternProvider(&self, pattern: UIA_PATTERN_ID) -> Result<IUnknown> {
        let pressed = [
            UIA_ButtonControlTypeId,
            UIA_HyperlinkControlTypeId,
            UIA_MenuItemControlTypeId,
        ];
        if pattern == UIA_InvokePatternId && pressed.contains(&self.node()?.role) {
            Ok(self.other(self.key))
        } else {
            Err(Error::empty())
        }
    }

    fn GetPropertyValue(&self, property: UIA_PROPERTY_ID) -> Result<VARIANT> {
        if self.key.is_none() {
            // The rest comes from the window itself.
            return Ok(VARIANT::default());
        }
        let node = self.node()?;
        Ok(match property {
            UIA_NamePropertyId => node.name.as_str().into(),
            UIA_ControlTypePropertyId => node.role.0.into(),
            UIA_ItemStatusPropertyId if node.active => "On".into(),
            UIA_IsEnabledPropertyId => node.enabled.into(),
            UIA_HasKeyboardFocusPropertyId => (self.focus() == self.key).into(),
            UIA_IsKeyboardFocusablePropertyId => {
                (node.enabled && matches!(node.key, Key::Control(_))).into()
            }
            UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => true.into(),
            _ => VARIANT::default(),
        })
    }

    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        match self.key {
            None => unsafe { UiaHostProviderFromHwnd(self.window()) },
            Some(_) => Err(Error::empty()),
        }
    }
}

impl IRawElementProviderFragment_Impl for Element_Impl {
    fn Navigate(&self, direction: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let nodes = self.nodes()?;
        let at = nodes.iter().position(|n| Some(n.key) == self.key);
        let to = match (direction, at) {
            (NavigateDirection_Parent, _) if self.key.is_some() => return Ok(self.other(None)),
            (NavigateDirection_FirstChild, _) if self.key.is_none() => nodes.first(),
            (NavigateDirection_LastChild, _) if self.key.is_none() => nodes.last(),
            (NavigateDirection_NextSibling, Some(at)) => nodes.get(at + 1),
            (NavigateDirection_PreviousSibling, Some(at)) if at > 0 => nodes.get(at - 1),
            _ => None,
        };
        to.map(|n| self.other(Some(n.key))).ok_or_else(Error::empty)
    }

    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        let Some(key) = self.key else {
            return Ok(std::ptr::null_mut());
        };
        let mut hasher = DefaultHasher::new();
        format!("{key:?}").hash(&mut hasher);
        let id = [UiaAppendRuntimeId as i32, hasher.finish() as i32];
        unsafe {
            let array = SafeArrayCreateVector(VT_I4, 0, 2);
            for (i, part) in id.iter().enumerate() {
                SafeArrayPutElement(array, &(i as i32), (&raw const *part).cast())?;
            }
            Ok(array)
        }
    }

    fn BoundingRectangle(&self) -> Result<UiaRect> {
        if self.key.is_none() {
            // Windows knows where the window is.
            return Ok(UiaRect::default());
        }
        let mut corner = POINT::default();
        let _ = unsafe { ClientToScreen(self.window(), &mut corner) };
        let r = self.node()?.rect;
        Ok(UiaRect {
            left: (corner.x as f32 + r.x).into(),
            top: (corner.y as f32 + r.y).into(),
            width: r.w.into(),
            height: r.h.into(),
        })
    }

    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }

    /// Tab moves the focus. Controls also work without it.
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }

    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.other(None))
    }
}

impl IRawElementProviderFragmentRoot_Impl for Element_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let (x, y) = (x as i32, y as i32);
        let mut at = POINT { x, y };
        let _ = unsafe { ScreenToClient(self.window(), &mut at) };
        let nodes = self.nodes()?;
        let under = |n: &&Node| n.rect.contains(at.x as f32, at.y as f32);
        Ok(self.other(nodes.iter().rev().find(under).map(|n| n.key)))
    }

    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        self.focus()
            .map(|key| self.other(Some(key)))
            .ok_or_else(Error::empty)
    }
}

impl IInvokeProvider_Impl for Element_Impl {
    /// Later, since a command can open a dialog and would keep the other program waiting.
    fn Invoke(&self) -> Result<()> {
        if !self.node()?.enabled {
            return Err(HRESULT(UIA_E_ELEMENTNOTENABLED as i32).into());
        }
        INVOKED.set(self.key);
        unsafe { PostMessageW(Some(self.window()), WM_INVOKE, WPARAM(0), LPARAM(0)) }
    }
}
