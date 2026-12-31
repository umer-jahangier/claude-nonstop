//! What a screen reader finds in the open panel: every text, button and switch, where it is and
//! what it's called. Windows asks for it only when such a program runs, so it costs nothing
//! otherwise.

// Windows' own names for its constants.
#![allow(non_upper_case_globals)]

use notch_core::panel::{Element, Role};
use std::cell::RefCell;
use std::rc::Rc;
use windows::core::{implement, IUnknown, Interface, Result, BSTR};
use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::Com::SAFEARRAY;
use windows::Win32::System::Variant::VARIANT;
use windows::Win32::UI::Accessibility::*;
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows_core::IUnknownImpl;

/// What the panel has right now, shared by the parts below.
#[derive(Default)]
pub struct Shown {
    pub elements: Vec<Element>,
    /// The panel's corner on the screen, and its scale.
    pub x: f32,
    pub y: f32,
    pub scale: f32,
    pub focus: Option<usize>,
}

thread_local! {
    static SHOWN: RefCell<Shown> = RefCell::new(Shown::default());
    static ROOT: RefCell<Option<IRawElementProviderSimple>> = const { RefCell::new(None) };
}

/// A message to the window for "use this element", with its number.
pub const USE: u32 = windows::Win32::UI::WindowsAndMessaging::WM_APP + 5;

pub fn set(shown: Shown) {
    SHOWN.set(shown);
}

/// Tells a screen reader that another element has the keyboard now.
pub fn focused(hwnd: HWND, i: usize) {
    SHOWN.with_borrow_mut(|s| s.focus = Some(i));
    unsafe {
        if UiaClientsAreListening().as_bool() {
            let p: IRawElementProviderSimple = Part { hwnd, i }.into();
            let _ = UiaRaiseAutomationEvent(&p, UIA_AutomationFocusChangedEventId);
        }
    }
}

/// The answer to WM_GETOBJECT.
pub fn answer(hwnd: HWND, w: WPARAM, l: LPARAM) -> Option<LRESULT> {
    if l.0 as i32 != UiaRootObjectId {
        return None;
    }
    // Its questions come to this thread through COM, which is started when the first one comes.
    static READY: std::sync::Once = std::sync::Once::new();
    READY.call_once(|| {
        let _ = unsafe { windows::Win32::System::Com::CoInitializeEx(None, windows::Win32::System::Com::COINIT_APARTMENTTHREADED) };
    });
    let root = ROOT.with_borrow_mut(|r| r.get_or_insert_with(|| Root { hwnd, _here: Rc::new(()) }.into()).clone());
    Some(unsafe { UiaReturnRawElementProvider(hwnd, w, l, &root) })
}

fn read<T>(i: usize, f: impl FnOnce(&Element) -> T) -> Option<T> {
    SHOWN.with_borrow(|s| s.elements.get(i).map(f))
}

fn count() -> usize {
    SHOWN.with_borrow(|s| s.elements.len())
}

fn gone() -> windows::core::Error {
    windows::core::Error::from_hresult(windows::core::HRESULT(UIA_E_ELEMENTNOTAVAILABLE as i32))
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IRawElementProviderFragmentRoot)]
struct Root {
    hwnd: HWND,
    _here: Rc<()>,
}

#[implement(IRawElementProviderSimple, IRawElementProviderFragment, IInvokeProvider, IToggleProvider)]
struct Part {
    hwnd: HWND,
    i: usize,
}

const OPTIONS: ProviderOptions = ProviderOptions(ProviderOptions_ServerSideProvider.0 | ProviderOptions_UseComThreading.0);

impl IRawElementProviderSimple_Impl for Root_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(OPTIONS)
    }
    fn GetPatternProvider(&self, _: UIA_PATTERN_ID) -> Result<IUnknown> {
        Err(windows::core::Error::empty())
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        Ok(match id {
            UIA_NamePropertyId => VARIANT::from(BSTR::from("claude-nonstop")),
            UIA_ControlTypePropertyId => VARIANT::from(UIA_PaneControlTypeId.0),
            _ => VARIANT::default(),
        })
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        unsafe { UiaHostProviderFromHwnd(self.hwnd) }
    }
}

impl IRawElementProviderFragment_Impl for Root_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let n = count();
        match to {
            NavigateDirection_FirstChild if n > 0 => Ok(Part { hwnd: self.hwnd, i: 0 }.into()),
            NavigateDirection_LastChild if n > 0 => Ok(Part { hwnd: self.hwnd, i: n - 1 }.into()),
            _ => Err(windows::core::Error::empty()),
        }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        Ok(UiaRect::default())
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        Ok(self.to_interface())
    }
}

impl IRawElementProviderFragmentRoot_Impl for Root_Impl {
    fn ElementProviderFromPoint(&self, x: f64, y: f64) -> Result<IRawElementProviderFragment> {
        let i = SHOWN.with_borrow(|s| {
            let (x, y) = ((x as f32 - s.x) / s.scale, (y as f32 - s.y) / s.scale);
            // Buttons lie on top of the texts they belong to.
            let hit = |e: &Element| x >= e.x && y >= e.y && x < e.x + e.w && y < e.y + e.h;
            s.elements.iter().position(|e| e.action.is_some() && hit(e)).or_else(|| s.elements.iter().position(hit))
        });
        i.map(|i| Part { hwnd: self.hwnd, i }.into()).ok_or_else(windows::core::Error::empty)
    }
    fn GetFocus(&self) -> Result<IRawElementProviderFragment> {
        SHOWN.with_borrow(|s| s.focus).map(|i| Part { hwnd: self.hwnd, i }.into()).ok_or_else(windows::core::Error::empty)
    }
}

impl IRawElementProviderSimple_Impl for Part_Impl {
    fn ProviderOptions(&self) -> Result<ProviderOptions> {
        Ok(OPTIONS)
    }
    fn GetPatternProvider(&self, id: UIA_PATTERN_ID) -> Result<IUnknown> {
        let (role, usable) = read(self.i, |e| (e.role, e.action.is_some())).ok_or_else(gone)?;
        if id == UIA_TogglePatternId && role == Role::Switch {
            let p: IToggleProvider = self.to_interface();
            return p.cast();
        }
        if id == UIA_InvokePatternId && usable && role != Role::Switch {
            let p: IInvokeProvider = self.to_interface();
            return p.cast();
        }
        Err(windows::core::Error::empty())
    }
    fn GetPropertyValue(&self, id: UIA_PROPERTY_ID) -> Result<VARIANT> {
        let focus = SHOWN.with_borrow(|s| s.focus) == Some(self.i);
        read(self.i, |e| match id {
            UIA_NamePropertyId => VARIANT::from(BSTR::from(e.name.as_str())),
            UIA_ControlTypePropertyId => VARIANT::from(
                match e.role {
                    Role::Button | Role::Switch => UIA_ButtonControlTypeId,
                    Role::Link => UIA_HyperlinkControlTypeId,
                    Role::Text => UIA_TextControlTypeId,
                }
                .0,
            ),
            UIA_IsKeyboardFocusablePropertyId => VARIANT::from(e.action.is_some()),
            UIA_HasKeyboardFocusPropertyId => VARIANT::from(focus),
            UIA_IsEnabledPropertyId | UIA_IsControlElementPropertyId | UIA_IsContentElementPropertyId => VARIANT::from(true),
            _ => VARIANT::default(),
        })
        .ok_or_else(gone)
    }
    fn HostRawElementProvider(&self) -> Result<IRawElementProviderSimple> {
        Err(windows::core::Error::empty())
    }
}

impl IRawElementProviderFragment_Impl for Part_Impl {
    fn Navigate(&self, to: NavigateDirection) -> Result<IRawElementProviderFragment> {
        let (hwnd, i) = (self.hwnd, self.i);
        match to {
            NavigateDirection_Parent => {
                let root = ROOT.with_borrow(|r| r.clone()).ok_or_else(gone)?;
                root.cast()
            }
            NavigateDirection_NextSibling if i + 1 < count() => Ok(Part { hwnd, i: i + 1 }.into()),
            NavigateDirection_PreviousSibling if i > 0 => Ok(Part { hwnd, i: i - 1 }.into()),
            _ => Err(windows::core::Error::empty()),
        }
    }
    fn GetRuntimeId(&self) -> Result<*mut SAFEARRAY> {
        use windows::Win32::System::Com::SAFEARRAYBOUND;
        use windows::Win32::System::Ole::{SafeArrayCreate, SafeArrayPutElement};
        use windows::Win32::System::Variant::VT_I4;
        unsafe {
            let bound = SAFEARRAYBOUND { cElements: 2, lLbound: 0 };
            let a = SafeArrayCreate(VT_I4, 1, &bound);
            for (n, v) in [UiaAppendRuntimeId as i32, self.i as i32 + 1].iter().enumerate() {
                SafeArrayPutElement(a, &(n as i32), (v as *const i32).cast())?;
            }
            Ok(a)
        }
    }
    fn BoundingRectangle(&self) -> Result<UiaRect> {
        SHOWN.with_borrow(|s| s.elements.get(self.i).map(|e| UiaRect { left: (s.x + e.x * s.scale) as f64, top: (s.y + e.y * s.scale) as f64, width: (e.w * s.scale) as f64, height: (e.h * s.scale) as f64 })).ok_or_else(gone)
    }
    fn GetEmbeddedFragmentRoots(&self) -> Result<*mut SAFEARRAY> {
        Ok(std::ptr::null_mut())
    }
    fn SetFocus(&self) -> Result<()> {
        Ok(())
    }
    fn FragmentRoot(&self) -> Result<IRawElementProviderFragmentRoot> {
        ROOT.with_borrow(|r| r.clone()).ok_or_else(gone)?.cast()
    }
}

impl Part_Impl {
    fn press(&self) -> Result<()> {
        // Dealt with by the window, after this call has returned.
        unsafe { PostMessageW(Some(self.hwnd), USE, WPARAM(self.i), LPARAM(0)) }
    }
}

impl IInvokeProvider_Impl for Part_Impl {
    fn Invoke(&self) -> Result<()> {
        self.press()
    }
}

impl IToggleProvider_Impl for Part_Impl {
    fn Toggle(&self) -> Result<()> {
        self.press()
    }
    fn ToggleState(&self) -> Result<ToggleState> {
        Ok(if read(self.i, |e| e.on).unwrap_or(false) { ToggleState_On } else { ToggleState_Off })
    }
}
