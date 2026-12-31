//! Pictures on the screen that the window manager moves by itself.
//!
//! This is DirectComposition without a graphics device: each picture is a small hidden window
//! whose content the compositor shows wherever it's told. Creating a Direct3D device just to
//! hold a few bitmaps would take several times the memory the whole notch may use, and the
//! animations are the same ones (native/DECISIONS.md, step 2).

use notch_core::motion::{Loop, Moves, STEPS_A_SECOND};
use notch_core::raster::Bitmap;
use std::cell::Cell;
use windows::core::{w, Interface, Result, BOOL, PCWSTR};
use windows::Win32::Foundation::{COLORREF, HINSTANCE, HWND, POINT, SIZE};
use windows::Win32::Graphics::DirectComposition::{DCompositionCreateDevice2, IDCompositionAnimation, IDCompositionDesktopDevice, IDCompositionRectangleClip, IDCompositionTarget, IDCompositionVisual2, IDCompositionVisual3};
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_CLOAK};
use windows::Win32::Graphics::Gdi::{CreateCompatibleDC, CreateDIBSection, DeleteDC, DeleteObject, SelectObject, BITMAPINFO, BITMAPINFOHEADER, BLENDFUNCTION, DIB_RGB_COLORS};
use windows::Win32::UI::WindowsAndMessaging::*;

pub const PICTURES: PCWSTR = w!("claude-nonstop picture");

#[derive(Clone)]
pub struct Composer {
    dev: IDCompositionDesktopDevice,
    pub inst: HINSTANCE,
}

impl Composer {
    pub fn new(inst: HINSTANCE) -> Result<Composer> {
        Ok(Composer { dev: unsafe { DCompositionCreateDevice2(None)? }, inst })
    }
    /// Shows everything that was changed since the last time, all at once.
    pub fn show(&self) {
        let _ = unsafe { self.dev.Commit() };
    }
    /// Waits until that is on the screen, for the moment before a window goes away.
    pub fn settle(&self) {
        let _ = unsafe { self.dev.WaitForCommitCompletion() };
    }
    fn animation(&self) -> Result<IDCompositionAnimation> {
        unsafe { self.dev.CreateAnimation() }
    }
    fn moves(&self, m: &Moves) -> Result<IDCompositionAnimation> {
        let a = self.animation()?;
        unsafe {
            for p in &m.pieces {
                a.AddCubic(p.at, p.c[0], p.c[1], p.c[2], p.c[3])?;
            }
            a.End(m.end, m.to)?;
        }
        Ok(a)
    }
    fn steps(&self, l: Loop) -> Result<IDCompositionAnimation> {
        let a = self.animation()?;
        unsafe {
            for (at, value) in l.steps() {
                a.AddCubic(at, value, 0.0, 0.0, 0.0)?;
            }
            let period = l.steps().len() as f64 / STEPS_A_SECOND as f64;
            a.AddRepeat(period, period)?;
        }
        Ok(a)
    }
}

/// A window that only shows pictures: never clicked, never focused, in no list of windows.
pub struct Stage {
    pub hwnd: HWND,
    composer: Composer,
    _target: IDCompositionTarget,
    pub root: Group,
}

impl Stage {
    pub fn new(composer: &Composer) -> Result<Stage> {
        unsafe {
            let ex = WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE | WS_EX_LAYERED | WS_EX_TRANSPARENT;
            let hwnd = CreateWindowExW(ex, PICTURES, None, WS_POPUP, 0, 0, 1, 1, None, None, Some(composer.inst), None)?;
            let target = composer.dev.CreateTargetForHwnd(hwnd, true)?;
            let root = Group::new(composer)?;
            target.SetRoot(&root.visual)?;
            Ok(Stage { hwnd, composer: composer.clone(), _target: target, root })
        }
    }
    pub fn place(&self, x: i32, y: i32, w: i32, h: i32) {
        let _ = unsafe { SetWindowPos(self.hwnd, Some(HWND_TOPMOST), x, y, w, h, SWP_NOACTIVATE | SWP_NOOWNERZORDER | SWP_SHOWWINDOW) };
    }
    pub fn hide(&self) {
        let _ = unsafe { ShowWindow(self.hwnd, SW_HIDE) };
    }
    pub fn picture(&self, b: &Bitmap) -> Result<Picture> {
        Picture::new(&self.composer, self.hwnd, b)
    }
}

impl Drop for Stage {
    fn drop(&mut self) {
        // Its pictures are windows inside it, and go with it.
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}

/// Pictures that move together. Everything about it can be set, or animated.
pub struct Group {
    composer: Composer,
    pub visual: IDCompositionVisual2,
}

impl Group {
    pub fn new(composer: &Composer) -> Result<Group> {
        Ok(Group { composer: composer.clone(), visual: unsafe { composer.dev.CreateVisual()? } })
    }
    /// Puts something on top of what's already in it.
    pub fn add(&self, child: &IDCompositionVisual2) {
        let _ = unsafe { self.visual.AddVisual(child, false, None) };
    }
    pub fn remove(&self, child: &IDCompositionVisual2) {
        let _ = unsafe { self.visual.RemoveVisual(child) };
    }
    pub fn at(&self, x: f32, y: f32) {
        unsafe {
            let _ = self.visual.SetOffsetX2(x);
            let _ = self.visual.SetOffsetY2(y);
        }
    }
    pub fn opacity(&self, v: f32) {
        if let Ok(o) = self.visual.cast::<IDCompositionVisual3>() {
            let _ = unsafe { o.SetOpacity2(v) };
        }
    }
    pub fn fade(&self, m: &Moves) -> Result<()> {
        let o = self.visual.cast::<IDCompositionVisual3>()?;
        unsafe { o.SetOpacity(&self.composer.moves(m)?) }
    }
    pub fn slide(&self, x: &Moves, y: &Moves) -> Result<()> {
        unsafe {
            self.visual.SetOffsetX(&self.composer.moves(x)?)?;
            self.visual.SetOffsetY(&self.composer.moves(y)?)
        }
    }
    /// Grows or shrinks around a point.
    pub fn scale(&self, x: &Moves, y: &Moves, cx: f32, cy: f32) -> Result<()> {
        unsafe {
            let t = self.composer.dev.CreateScaleTransform()?;
            t.SetScaleX(&self.composer.moves(x)?)?;
            t.SetScaleY(&self.composer.moves(y)?)?;
            t.SetCenterX2(cx)?;
            t.SetCenterY2(cy)?;
            self.visual.SetTransform(&t)
        }
    }
    pub fn unscaled(&self) {
        let _ = unsafe { self.visual.SetTransform(None) };
    }
}

/// A rounded rectangle that everything in a group is cut to, and that can move and grow.
pub struct Clip {
    composer: Composer,
    clip: IDCompositionRectangleClip,
}

impl Clip {
    pub fn on(composer: &Composer, group: &Group) -> Result<Clip> {
        unsafe {
            let clip = composer.dev.CreateRectangleClip()?;
            group.visual.SetClip(&clip)?;
            Ok(Clip { composer: composer.clone(), clip })
        }
    }
    /// Left, top, right and bottom.
    pub fn moves(&self, sides: [&Moves; 4]) -> Result<()> {
        unsafe {
            self.clip.SetLeft(&self.composer.moves(sides[0])?)?;
            self.clip.SetTop(&self.composer.moves(sides[1])?)?;
            self.clip.SetRight(&self.composer.moves(sides[2])?)?;
            self.clip.SetBottom(&self.composer.moves(sides[3])?)
        }
    }
    /// The corners' radius: top left, top right, bottom right, bottom left. 0 stays sharp.
    pub fn round(&self, r: &Moves, corners: [bool; 4]) -> Result<()> {
        unsafe {
            let a = &self.composer.moves(r)?;
            let c = &self.clip;
            if corners[0] {
                c.SetTopLeftRadiusX(a)?;
                c.SetTopLeftRadiusY(a)?;
            }
            if corners[1] {
                c.SetTopRightRadiusX(a)?;
                c.SetTopRightRadiusY(a)?;
            }
            if corners[2] {
                c.SetBottomRightRadiusX(a)?;
                c.SetBottomRightRadiusY(a)?;
            }
            if corners[3] {
                c.SetBottomLeftRadiusX(a)?;
                c.SetBottomLeftRadiusY(a)?;
            }
            Ok(())
        }
    }
}

/// One bitmap on a stage.
pub struct Picture {
    hwnd: HWND,
    composer: Composer,
    pub visual: IDCompositionVisual2,
    size: Cell<(usize, usize)>,
}

impl Picture {
    fn new(composer: &Composer, stage: HWND, b: &Bitmap) -> Result<Picture> {
        unsafe {
            let hwnd = CreateWindowExW(WS_EX_LAYERED | WS_EX_TRANSPARENT, PICTURES, None, WS_CHILD | WS_VISIBLE, 0, 0, b.w as i32, b.h as i32, Some(stage), None, Some(composer.inst), None)?;
            // The window itself is never seen, only what the compositor makes of its content.
            let hidden = BOOL(1);
            let _ = DwmSetWindowAttribute(hwnd, DWMWA_CLOAK, (&hidden as *const BOOL).cast(), 4);
            let visual = composer.dev.CreateVisual()?;
            let p = Picture { hwnd, composer: composer.clone(), visual, size: Cell::new((0, 0)) };
            p.draw(b)?;
            p.visual.SetContent(&composer.dev.CreateSurfaceFromHwnd(hwnd)?)?;
            Ok(p)
        }
    }
    /// Shows another bitmap in its place.
    pub fn draw(&self, b: &Bitmap) -> Result<()> {
        unsafe {
            let dc = CreateCompatibleDC(None);
            let info = BITMAPINFO {
                bmiHeader: BITMAPINFOHEADER { biSize: size_of::<BITMAPINFOHEADER>() as u32, biWidth: b.w as i32, biHeight: -(b.h as i32), biPlanes: 1, biBitCount: 32, ..Default::default() },
                ..Default::default()
            };
            let mut bits = std::ptr::null_mut();
            let bitmap = CreateDIBSection(Some(dc), &info, DIB_RGB_COLORS, &mut bits, None, 0)?;
            std::ptr::copy_nonoverlapping(b.px.as_ptr(), bits.cast::<u32>(), b.px.len());
            let before = SelectObject(dc, bitmap.into());
            let size = SIZE { cx: b.w as i32, cy: b.h as i32 };
            let from = POINT::default();
            let blend = BLENDFUNCTION { BlendOp: 0, BlendFlags: 0, SourceConstantAlpha: 255, AlphaFormat: 1 };
            let done = UpdateLayeredWindow(self.hwnd, None, None, Some(&size), Some(dc), Some(&from), COLORREF(0), Some(&blend), ULW_ALPHA);
            SelectObject(dc, before);
            let _ = DeleteObject(bitmap.into());
            let _ = DeleteDC(dc);
            // A surface keeps the size it was made with.
            if self.size.replace((b.w, b.h)) != (b.w, b.h) && self.size.get() != (0, 0) {
                self.visual.SetContent(&self.composer.dev.CreateSurfaceFromHwnd(self.hwnd)?)?;
            }
            done
        }
    }
    pub fn at(&self, x: f32, y: f32) {
        unsafe {
            let _ = self.visual.SetOffsetX2(x);
            let _ = self.visual.SetOffsetY2(y);
        }
    }
    /// Shown this much larger than it was drawn: for plain black, and for shadows.
    pub fn stretched(&self, x: f32, y: f32) -> Result<()> {
        unsafe {
            let t = self.composer.dev.CreateScaleTransform()?;
            t.SetScaleX2(x)?;
            t.SetScaleY2(y)?;
            self.visual.SetTransform(&t)
        }
    }
    pub fn slide(&self, x: &Moves, y: &Moves) -> Result<()> {
        unsafe {
            self.visual.SetOffsetX(&self.composer.moves(x)?)?;
            self.visual.SetOffsetY(&self.composer.moves(y)?)
        }
    }
    /// Turns around a point of its own, for as long as it's there.
    pub fn turn(&self, l: Loop, cx: f32, cy: f32) -> Result<()> {
        unsafe {
            let t = self.composer.dev.CreateRotateTransform()?;
            t.SetAngle(&self.composer.steps(l)?)?;
            t.SetCenterX2(cx)?;
            t.SetCenterY2(cy)?;
            self.visual.SetTransform(&t)
        }
    }
    pub fn stretch(&self, l: Loop, cx: f32, cy: f32) -> Result<()> {
        unsafe {
            let t = self.composer.dev.CreateScaleTransform()?;
            t.SetScaleX2(1.0)?;
            t.SetScaleY(&self.composer.steps(l)?)?;
            t.SetCenterX2(cx)?;
            t.SetCenterY2(cy)?;
            self.visual.SetTransform(&t)
        }
    }
    pub fn pulse(&self, l: Loop) -> Result<()> {
        let o = self.visual.cast::<IDCompositionVisual3>()?;
        unsafe { o.SetOpacity(&self.composer.steps(l)?) }
    }
}

impl Drop for Picture {
    fn drop(&mut self) {
        let _ = unsafe { DestroyWindow(self.hwnd) };
    }
}
