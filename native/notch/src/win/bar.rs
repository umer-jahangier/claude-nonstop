//! The taskbar widget on Windows. Windows 11 lets no program into its taskbar, so this is a
//! small window of ours that stands over an empty part of it: never inside Explorer, and out of
//! the way as soon as the taskbar needs the room. Where there's none, a normal tray icon takes
//! its place.
//!
//! Explorer says when something on the taskbar moves. Only then is it asked where everything is.

use super::compose::{Composer, Group, Picture, Stage};
use super::face::icon_pictures;
use super::system;
use notch_core::place::Area;
use notch_core::raster::Bitmap;
use notch_core::widget::{self, View, H, HALO, MARGIN};
use std::cell::Cell;
use windows::core::{w, Result, PCWSTR};
use windows::Win32::Foundation::{HWND, LPARAM, POINT, RECT, WPARAM};
use windows::Win32::UI::Accessibility::{SetWinEventHook, UnhookWinEvent, HWINEVENTHOOK};
use windows::Win32::UI::Shell::{Shell_NotifyIconGetRect, Shell_NotifyIconW, NIF_ICON, NIF_MESSAGE, NIF_SHOWTIP, NIF_TIP, NIM_ADD, NIM_DELETE, NIM_MODIFY, NIM_SETVERSION, NOTIFYICONDATAW, NOTIFYICONIDENTIFIER, NOTIFYICON_VERSION_4};
use windows::Win32::UI::WindowsAndMessaging::*;

/// The widget's window that feels the pointer.
pub const TOUCH: PCWSTR = w!("claude-nonstop widget");
/// To the notch's window: the taskbar said something moved, what's on it (the list's address),
/// and what happened on the tray icon.
pub const MOVED: u32 = WM_APP + 20;
pub const TAKEN: u32 = WM_APP + 21;
pub const TRAY: u32 = WM_APP + 22;

/// What's on the taskbar, from left to right, in pixels.
pub type Taken = Vec<(f32, f32)>;

thread_local! {
    static HAND: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
    static TOLD: Cell<bool> = const { Cell::new(false) };
    static BAR: Cell<HWND> = const { Cell::new(HWND(std::ptr::null_mut())) };
}

unsafe extern "system" fn heard(_: HWINEVENTHOOK, event: u32, hwnd: HWND, object: i32, child: i32, _: u32, _: u32) {
    // The taskbar and what's on it, not Explorer's tips and previews, and one message for however
    // many of them moved, came or went. A taskbar that comes before everything else is a change
    // in the order of the desktop's windows.
    let bar = BAR.get();
    let wanted = if event == EVENT_OBJECT_REORDER { hwnd == unsafe { GetDesktopWindow() } } else { object == OBJID_WINDOW.0 && child == 0 && (hwnd == bar || unsafe { IsChild(bar, hwnd) }.as_bool()) };
    if wanted && !TOLD.replace(true) {
        let _ = unsafe { PostMessageW(Some(HAND.get()), MOVED, WPARAM(0), LPARAM(0)) };
    }
}

/// Explorer's taskbar on the main screen.
struct Taskbar {
    hwnd: HWND,
    hooks: [HWINEVENTHOOK; 2],
}

impl Taskbar {
    fn find(class: &str) -> Option<Taskbar> {
        unsafe {
            let hwnd = FindWindowW(PCWSTR(system::wide(class).as_ptr()), None).ok()?;
            let mut process = 0;
            let thread = GetWindowThreadProcessId(hwnd, Some(&mut process));
            BAR.set(hwnd);
            let hooks = [(EVENT_OBJECT_SHOW, EVENT_OBJECT_REORDER), (EVENT_OBJECT_LOCATIONCHANGE, EVENT_OBJECT_LOCATIONCHANGE)].map(|(from, to)| SetWinEventHook(from, to, None, Some(heard), process, thread, WINEVENT_OUTOFCONTEXT | WINEVENT_SKIPOWNPROCESS));
            Some(Taskbar { hwnd, hooks })
        }
    }
    fn alive(&self) -> bool {
        unsafe { IsWindow(Some(self.hwnd)).as_bool() }
    }
    fn part(&self, class: PCWSTR) -> Option<Area> {
        unsafe { FindWindowExW(Some(self.hwnd), None, class, None).ok().and_then(area) }
    }
    /// Whether it's there to be seen: one that hides itself leaves two pixels on the screen.
    fn up(&self, screen: Area) -> Option<Area> {
        let a = area(self.hwnd).filter(|_| unsafe { IsWindowVisible(self.hwnd) }.as_bool())?;
        (a.x >= screen.x - 1.0 && a.y >= screen.y - 1.0 && a.x + a.w <= screen.x + screen.w + 1.0 && a.y + a.h <= screen.y + screen.h + 1.0).then_some(a)
    }
    /// Without an answer from Explorer: Windows 11 centres its buttons, and Start is the first.
    fn guess(&self, bar: Area) -> Taken {
        let Some(start) = self.part(w!("Start")) else { return Vec::new() };
        let from = start.x;
        vec![(from, if from <= bar.x + 1.0 { bar.x + bar.w / 2.0 } else { (2.0 * bar.x + bar.w - from).max(start.x + start.w) })]
    }
}

impl Drop for Taskbar {
    fn drop(&mut self) {
        for h in self.hooks {
            let _ = unsafe { UnhookWinEvent(h) };
        }
    }
}

fn area(h: HWND) -> Option<Area> {
    let mut r = RECT::default();
    unsafe { GetWindowRect(h, &mut r).ok()? };
    Some(Area::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32))
}

/// Where every button on the taskbar is. The accessibility tree is the only thing that knows:
/// the taskbar's own windows haven't told the truth since Windows 11. Runs on a thread of its
/// own, for as long as the answer takes, so a slow Explorer can't hold us up.
fn ask(bar: usize, to: usize) {
    use windows::Win32::System::Com::{CoCreateInstance, CoInitializeEx, CoUninitialize, CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED};
    use windows::Win32::System::Variant::VARIANT;
    use windows::Win32::UI::Accessibility::*;
    unsafe fn find(bar: HWND) -> Result<Taken> {
        unsafe {
            let ui: IUIAutomation2 = CoCreateInstance(&CUIAutomation8, None, CLSCTX_INPROC_SERVER)?;
            ui.SetConnectionTimeout(1000)?;
            ui.SetTransactionTimeout(1000)?;
            let what = |kind: UIA_CONTROLTYPE_ID| ui.CreatePropertyCondition(UIA_ControlTypePropertyId, &VARIANT::from(kind.0));
            let mut any = what(UIA_ButtonControlTypeId)?;
            for kind in [UIA_SplitButtonControlTypeId, UIA_CheckBoxControlTypeId, UIA_ListItemControlTypeId, UIA_MenuItemControlTypeId, UIA_EditControlTypeId] {
                any = ui.CreateOrCondition(&any, &what(kind)?)?;
            }
            let wanted = ui.CreateCacheRequest()?;
            wanted.AddProperty(UIA_BoundingRectanglePropertyId)?;
            wanted.SetAutomationElementMode(AutomationElementMode_None)?;
            let all = ui.ElementFromHandle(bar)?.FindAllBuildCache(TreeScope_Descendants, &any, &wanted)?;
            #[cfg(debug_assertions)]
            eprintln!("on the taskbar: {}", all.Length()?);
            (0..all.Length()?)
                .map(|i| all.GetElement(i)?.CachedBoundingRectangle().map(|r| (r.left as f32, r.right as f32)))
                .filter(|r| r.as_ref().map_or(true, |r| r.1 > r.0))
                .collect()
        }
    }
    let _ = std::thread::Builder::new().stack_size(256 * 1024).spawn(move || unsafe {
        if CoInitializeEx(None, COINIT_MULTITHREADED).is_err() {
            return;
        }
        let found = find(HWND(bar as *mut _));
        CoUninitialize();
        if let Err(e) = &found {
            crate::log(&format!("the taskbar didn't say what's on it: {e}"));
        }
        // 0 when it couldn't be found out.
        let list = found.map_or(0, |t| Box::into_raw(Box::new(t)) as isize);
        let _ = PostMessageW(Some(HWND(to as *mut _)), TAKEN, WPARAM(0), LPARAM(list));
    });
}

/// The list that came with TAKEN.
pub fn taken(l: LPARAM) -> Option<Taken> {
    (l.0 != 0).then(|| *unsafe { Box::from_raw(l.0 as *mut Taken) })
}

/// The widget on the screen, and the tray icon that takes its place.
pub struct Bar {
    composer: Composer,
    touch: HWND,
    /// Which window class the taskbar has. Tests have one of their own.
    class: String,
    taskbar: Option<Taskbar>,
    /// What's on it. None until the first answer.
    taken: Option<Taken>,
    stage: Option<Stage>,
    group: Option<Group>,
    ground: Option<Picture>,
    parts: Vec<Picture>,
    light: Option<Picture>,
    drawn: Option<(View, f32, bool)>,
    /// Where it stands now.
    pub place: Option<Area>,
    tray: Option<Tray>,
}

/// What the widget should be, given the settings and the screen.
pub struct Wish {
    pub view: View,
    pub scale: f32,
    pub screen: Area,
    pub left: bool,
    /// Always the tray icon.
    pub tray: bool,
    pub moving: bool,
    /// Something is full screen, or nobody can see it.
    pub away: bool,
    pub words: String,
}

impl Bar {
    pub fn new(composer: &Composer, touch: HWND, class: String) -> Bar {
        Bar { composer: composer.clone(), touch, class, taskbar: None, taken: None, stage: None, group: None, ground: None, parts: Vec::new(), light: None, drawn: None, place: None, tray: None }
    }

    /// The taskbar says something moved, or was started anew. True when a new answer is wanted.
    pub fn moved(&mut self) -> bool {
        TOLD.set(false);
        self.taskbar.is_some()
    }
    /// Explorer has started again: its old window is gone, and so is our tray icon.
    pub fn started_anew(&mut self) {
        self.taskbar = None;
        self.taken = None;
        if let Some(t) = &mut self.tray {
            t.there = false;
        }
    }
    pub fn ask(&self, to: HWND) {
        if let Some(t) = &self.taskbar {
            ask(t.hwnd.0 as usize, to.0 as usize);
        }
    }
    pub fn answer(&mut self, taken: Option<Taken>) {
        let guess = || self.taskbar.as_ref().and_then(|t| Some(t.guess(area(t.hwnd)?)));
        self.taken = taken.filter(|t| !t.is_empty()).or_else(guess);
    }

    /// Shows what fits. `to` hears from the taskbar and the tray icon.
    pub fn show(&mut self, wish: Option<&Wish>, to: HWND) -> Result<()> {
        let Some(wish) = wish else {
            self.taskbar = None;
            self.taken = None;
            self.tray = None;
            return self.gone();
        };
        if wish.tray {
            self.taskbar = None;
            self.taken = None;
            self.gone()?;
            return self.show_tray(wish, to);
        }
        if self.taskbar.as_ref().is_none_or(|t| !t.alive()) {
            HAND.set(to);
            self.taskbar = Taskbar::find(&self.class);
            self.taken = None;
            self.ask(to);
        }
        let Some(taskbar) = &self.taskbar else {
            self.gone()?;
            return self.show_tray(wish, to);
        };
        let Some(bar) = taskbar.up(wish.screen).filter(|_| !wish.away) else { return self.hide() };
        // Until the taskbar has answered there's nothing to go by.
        let Some(taken) = &self.taken else { return Ok(()) };
        let end = taskbar.part(w!("TrayNotifyWnd")).map_or(bar.x + bar.w, |t| t.x);
        // On a low taskbar it's a little smaller.
        let scale = wish.scale.min(bar.h / H);
        let (w, h) = ((wish.view.width() * scale).round(), (H * scale).round());
        let x = if bar.w > bar.h { widget::room((bar.x, bar.x + bar.w), end, taken, w, (MARGIN * scale).round(), wish.left) } else { None };
        let Some(x) = x else {
            self.gone()?;
            return self.show_tray(wish, to);
        };
        self.tray = None;
        self.stand(wish, scale, Area::new(x.round(), (bar.y + (bar.h - h) / 2.0).round(), w, h))
    }

    fn stand(&mut self, wish: &Wish, scale: f32, place: Area) -> Result<()> {
        if self.stage.is_none() {
            let stage = Stage::new(&self.composer)?;
            let group = Group::new(&self.composer)?;
            stage.root.add(&group.visual);
            (self.stage, self.group) = (Some(stage), Some(group));
        }
        let (Some(stage), Some(group)) = (&self.stage, &self.group) else { return Ok(()) };
        let new = (wish.view.clone(), scale, wish.moving);
        let mut gone = Vec::new();
        if self.drawn.as_ref() != Some(&new) {
            let same_icon = self.drawn.as_ref().is_some_and(|d| (d.0.state, d.0.icon(), d.1, d.2) == (new.0.state, new.0.icon(), new.1, new.2));
            let b = wish.view.picture(scale);
            match &self.ground {
                Some(p) => p.draw(&b)?,
                None => {
                    let p = stage.picture(&b)?;
                    group.add(&p.visual);
                    self.ground = Some(p);
                }
            }
            if !same_icon {
                for p in self.parts.drain(..) {
                    group.remove(&p.visual);
                    gone.push(p);
                }
                if let Some((x, y, size)) = wish.view.icon() {
                    self.parts = icon_pictures(stage, group, wish.view.state, (x + HALO, y + HALO), size, scale, wish.moving)?;
                }
            }
            if let Some(p) = self.light.take() {
                group.remove(&p.visual);
                gone.push(p);
            }
            self.drawn = Some(new);
        }
        let halo = (HALO * scale).round();
        // Every time anew: a taskbar that comes to the front would cover it.
        stage.place((place.x - halo) as i32, (place.y - halo) as i32, (place.w + 2.0 * halo) as i32, (place.h + 2.0 * halo) as i32);
        unsafe {
            let _ = SetWindowPos(self.touch, Some(HWND_TOPMOST), place.x as i32, place.y as i32, place.w as i32, place.h as i32, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW);
            let _ = SetWindowTextW(self.touch, PCWSTR(system::wide(&wish.words).as_ptr()));
        }
        self.composer.show();
        if !gone.is_empty() {
            self.composer.settle();
        }
        self.place = Some(place);
        Ok(())
    }

    /// Out of sight for now, with everything ready to come back.
    fn hide(&mut self) -> Result<()> {
        self.place = None;
        let _ = unsafe { ShowWindow(self.touch, SW_HIDE) };
        if let Some(s) = &self.stage {
            s.hide();
        }
        Ok(())
    }
    /// Not wanted: nothing of it is kept.
    fn gone(&mut self) -> Result<()> {
        self.hide()?;
        self.light = None;
        self.parts.clear();
        self.ground = None;
        self.drawn = None;
        self.group = None;
        self.stage = None;
        Ok(())
    }

    /// The light under the pointer.
    pub fn pointed(&mut self, on: bool) {
        let (Some(stage), Some(group), Some((view, scale, _))) = (&self.stage, &self.group, &self.drawn) else { return };
        if on == self.light.is_some() {
            return;
        }
        if on {
            if let Ok(p) = stage.picture(&view.hover(*scale)) {
                let halo = (HALO * scale).round();
                p.at(halo, halo);
                group.add(&p.visual);
                self.light = Some(p);
            }
            self.composer.show();
        } else if let Some(p) = self.light.take() {
            group.remove(&p.visual);
            self.composer.show();
            self.composer.settle();
        }
    }

    fn show_tray(&mut self, wish: &Wish, to: HWND) -> Result<()> {
        self.tray.get_or_insert_with(|| Tray { to, there: false, shown: None, icon: HICON::default() }).show(wish)
    }

    /// Whether anything of it can be seen, and where its panel belongs.
    pub fn anchor(&self) -> Option<Area> {
        self.place.or_else(|| self.tray.as_ref()?.place())
    }
}

/// The plain icon in the notification area: the one way Windows supports.
struct Tray {
    to: HWND,
    there: bool,
    shown: Option<(notch_core::model::State, i32, bool, i32, String)>,
    icon: HICON,
}

impl Tray {
    fn data(&self) -> NOTIFYICONDATAW {
        let mut d = NOTIFYICONDATAW { cbSize: size_of::<NOTIFYICONDATAW>() as u32, hWnd: self.to, uID: 1, uCallbackMessage: TRAY, hIcon: self.icon, uFlags: NIF_MESSAGE | NIF_ICON | NIF_TIP | NIF_SHOWTIP, ..Default::default() };
        d.Anonymous.uVersion = NOTIFYICON_VERSION_4;
        d
    }
    fn show(&mut self, wish: &Wish) -> Result<()> {
        use windows::Win32::UI::HiDpi::GetSystemMetricsForDpi;
        let px = unsafe { GetSystemMetricsForDpi(SM_CXSMICON, (wish.scale * 96.0).round() as u32) }.max(16);
        let level = if wish.view.state == notch_core::model::State::Limit { 0 } else { wish.view.left.0.min(wish.view.left.1) };
        let new = (wish.view.state, level, wish.view.plate, px, wish.words.clone());
        if self.there && self.shown.as_ref() == Some(&new) {
            return Ok(());
        }
        let old = self.icon;
        self.icon = icon(&widget::tray(new.0, level as f32, new.2, px as usize))?;
        let mut d = self.data();
        let text: Vec<u16> = wish.words.encode_utf16().take(d.szTip.len() - 1).collect();
        d.szTip[..text.len()].copy_from_slice(&text);
        unsafe {
            if !(self.there && Shell_NotifyIconW(NIM_MODIFY, &d).as_bool()) {
                self.there = Shell_NotifyIconW(NIM_ADD, &d).as_bool();
                let _ = Shell_NotifyIconW(NIM_SETVERSION, &d);
            }
            if !old.is_invalid() {
                let _ = DestroyIcon(old);
            }
        }
        self.shown = Some(new);
        Ok(())
    }
    fn place(&self) -> Option<Area> {
        let id = NOTIFYICONIDENTIFIER { cbSize: size_of::<NOTIFYICONIDENTIFIER>() as u32, hWnd: self.to, uID: 1, ..Default::default() };
        let r = unsafe { Shell_NotifyIconGetRect(&id) }.ok().filter(|_| self.there)?;
        Some(Area::new(r.left as f32, r.top as f32, (r.right - r.left) as f32, (r.bottom - r.top) as f32))
    }
}

impl Drop for Tray {
    fn drop(&mut self) {
        unsafe {
            if self.there {
                let _ = Shell_NotifyIconW(NIM_DELETE, &self.data());
            }
            if !self.icon.is_invalid() {
                let _ = DestroyIcon(self.icon);
            }
        }
    }
}

/// A picture as Windows wants an icon.
fn icon(b: &Bitmap) -> Result<HICON> {
    use windows::Win32::Graphics::Gdi::{CreateBitmap, CreateDIBSection, DeleteObject, BITMAPINFO, BITMAPINFOHEADER, DIB_RGB_COLORS};
    unsafe {
        let info = BITMAPINFO { bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: b.w as i32, biHeight: -(b.h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() }, ..Default::default() };
        let mut bits = std::ptr::null_mut();
        let color = CreateDIBSection(None, &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
        // Icons keep their colours without the transparency already in them.
        let plain: Vec<u32> = b
            .px
            .iter()
            .map(|p| {
                let a = p >> 24;
                let un = |sh: u32| (((p >> sh) & 255) * 255 + a / 2).checked_div(a).unwrap_or(0).min(255) << sh;
                a << 24 | un(16) | un(8) | un(0)
            })
            .collect();
        std::ptr::copy_nonoverlapping(plain.as_ptr(), bits.cast::<u32>(), plain.len());
        let mask = CreateBitmap(b.w as i32, b.h as i32, 1, 1, None);
        let made = CreateIconIndirect(&ICONINFO { fIcon: true.into(), hbmMask: mask, hbmColor: color, ..Default::default() });
        let _ = DeleteObject(color.into());
        let _ = DeleteObject(mask.into());
        made
    }
}

/// What was done on the tray icon, from its message.
pub enum Click {
    Open { keyboard: bool },
    Menu(POINT),
}
pub fn click(w: WPARAM, l: LPARAM) -> Option<Click> {
    // NIN_SELECT and NIN_KEYSELECT.
    match l.0 as u32 & 0xFFFF {
        0x0400 => Some(Click::Open { keyboard: false }),
        0x0401 => Some(Click::Open { keyboard: true }),
        WM_CONTEXTMENU => Some(Click::Menu(POINT { x: w.0 as i16 as i32, y: (w.0 >> 16) as i16 as i32 })),
        _ => None,
    }
}
