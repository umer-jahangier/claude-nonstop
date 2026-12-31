//! The desktop behind a window, blurred. Windows does the blurring in its own process (its host
//! backdrop brush, Windows 11), so this costs a program next to nothing. The widget's panel and
//! the app window are made of it.
#![cfg(windows)]

mod effect;

use std::cell::RefCell;
use windows::core::{Interface, Result, BOOL};
use windows::Foundation::TimeSpan;
use windows::System::DispatcherQueueController;
use windows::Win32::Foundation::HWND;
use windows::Win32::Graphics::Dwm::{DwmSetWindowAttribute, DWMWA_USE_HOSTBACKDROPBRUSH};
use windows::Win32::System::WinRT::Composition::ICompositorDesktopInterop;
use windows::Win32::System::WinRT::{CreateDispatcherQueueController, DispatcherQueueOptions, DQTAT_COM_NONE, DQTYPE_THREAD_CURRENT};
use windows::UI::Composition::Desktop::DesktopWindowTarget;
use windows::UI::Composition::{CompositionAnimation, CompositionRoundedRectangleGeometry, Compositor, SpriteVisual};
use windows_numerics::{Vector2, Vector3};

thread_local! {
    /// The compositor wants one of these on its thread, once.
    static QUEUE: RefCell<Option<DispatcherQueueController>> = const { RefCell::new(None) };
}

/// What the glass does with what's behind it.
#[derive(Clone, Copy, Debug)]
pub struct Tone {
    /// How strong its colours are: 1 leaves them, 1.5 is the design's.
    pub color: f32,
    /// How bright white gets at most, from 0 to 1. Dark parts stay nearly as they are, so the
    /// desktop still glows through and words in front of a white window can still be read.
    pub white: f32,
}

/// A pane of glass in a window, behind everything else the window shows.
pub struct Glass {
    compositor: Compositor,
    _target: DesktopWindowTarget,
    pane: SpriteVisual,
    shape: CompositionRoundedRectangleGeometry,
    round: f32,
}

impl Glass {
    /// `at` and `size` are inside the window, in pixels. Fails where Windows can't do it (before
    /// Windows 11), and then whoever asked uses a plain dark ground.
    pub fn new(window: HWND, at: (f32, f32), size: (f32, f32), round: f32, tone: Tone) -> Result<Glass> {
        unsafe {
            QUEUE.with_borrow_mut(|q| -> Result<()> {
                if q.is_none() {
                    *q = Some(CreateDispatcherQueueController(DispatcherQueueOptions { dwSize: size_of::<DispatcherQueueOptions>() as u32, threadType: DQTYPE_THREAD_CURRENT, apartmentType: DQTAT_COM_NONE })?);
                }
                Ok(())
            })?;
            let on = BOOL(1);
            DwmSetWindowAttribute(window, DWMWA_USE_HOSTBACKDROPBRUSH, (&on as *const BOOL).cast(), 4)?;
            let compositor = Compositor::new()?;
            let target = compositor.cast::<ICompositorDesktopInterop>()?.CreateDesktopWindowTarget(window, false)?;
            let pane = compositor.CreateSpriteVisual()?;
            pane.SetOffset(Vector3 { X: at.0, Y: at.1, Z: 0.0 })?;
            let behind = compositor.CreateHostBackdropBrush()?;
            match effect::toned(&compositor, &behind, tone) {
                Ok(brush) => pane.SetBrush(&brush)?,
                // Plain blur is still glass.
                Err(_) => pane.SetBrush(&behind)?,
            }
            let shape = compositor.CreateRoundedRectangleGeometry()?;
            let glass = Glass { compositor, _target: target, pane, shape, round };
            glass.size(size.0, size.1)?;
            if round > 0.0 {
                glass.pane.SetClip(&glass.compositor.CreateGeometricClipWithGeometry(&glass.shape)?)?;
            }
            glass._target.SetRoot(&glass.pane)?;
            Ok(glass)
        }
    }

    pub fn size(&self, w: f32, h: f32) -> Result<()> {
        self.pane.SetSize(Vector2 { X: w, Y: h })?;
        self.pane.SetCenterPoint(Vector3 { X: w / 2.0, Y: h / 2.0, Z: 0.0 })?;
        if self.round <= 0.0 {
            return Ok(());
        }
        // Just inside the edge that's drawn over it, so nothing of it shows around the corners.
        self.shape.SetOffset(Vector2 { X: 0.75, Y: 0.75 })?;
        self.shape.SetSize(Vector2 { X: (w - 1.5).max(0.0), Y: (h - 1.5).max(0.0) })?;
        self.shape.SetCornerRadius(Vector2 { X: self.round - 0.75, Y: self.round - 0.75 })
    }

    /// Moves together with what's in front of it. `seconds` 0 puts it there at once; otherwise
    /// `at` gives, for a moment from 0 to 1, its offset from the window's top, its size (1 is
    /// whole) and its opacity.
    pub fn play(&self, seconds: f64, at: impl Fn(f32) -> (f32, f32, f32)) -> Result<()> {
        if seconds <= 0.0 {
            let (y, size, light) = at(1.0);
            self.pane.SetOpacity(light)?;
            self.pane.SetScale(Vector3 { X: size, Y: size, Z: 1.0 })?;
            let mut o = self.pane.Offset()?;
            o.Y = y;
            return self.pane.SetOffset(o);
        }
        const N: usize = 16;
        let c = &self.compositor;
        let time = TimeSpan { Duration: (seconds * 10_000_000.0) as i64 };
        let even = c.CreateLinearEasingFunction()?;
        let (fade, grow, drop) = (c.CreateScalarKeyFrameAnimation()?, c.CreateVector3KeyFrameAnimation()?, c.CreateScalarKeyFrameAnimation()?);
        fade.SetDuration(time)?;
        grow.SetDuration(time)?;
        drop.SetDuration(time)?;
        for i in 0..=N {
            let k = i as f32 / N as f32;
            let (y, size, light) = at(k);
            fade.InsertKeyFrameWithEasingFunction(k, light.clamp(0.0, 1.0), &even)?;
            grow.InsertKeyFrameWithEasingFunction(k, Vector3 { X: size, Y: size, Z: 1.0 }, &even)?;
            drop.InsertKeyFrameWithEasingFunction(k, y, &even)?;
        }
        let start = |name: &str, a: &CompositionAnimation| self.pane.StartAnimation(&name.into(), a);
        start("Opacity", &fade.cast()?)?;
        start("Scale", &grow.cast()?)?;
        start("Offset.Y", &drop.cast()?)
    }
}

impl Drop for Glass {
    fn drop(&mut self) {
        let _ = self.compositor.Close();
    }
}
