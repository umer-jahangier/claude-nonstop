//! The window on macOS: the system's own three buttons over the page's title bar, and the desktop
//! showing through, blurred by the system (vibrancy).

use objc2::rc::Retained;
use objc2::{MainThreadMarker, MainThreadOnly};
use objc2_app_kit::{NSAutoresizingMaskOptions, NSView, NSVisualEffectBlendingMode, NSVisualEffectMaterial, NSVisualEffectState, NSVisualEffectView, NSWindow, NSWindowOrderingMode};
use tao::platform::macos::WindowExtMacOS;
use tao::window::Window;

/// Puts the blurred desktop behind everything else in the window. It follows its size.
pub fn dress(window: &Window) {
    let Some(mtm) = MainThreadMarker::new() else { return };
    // SAFETY: tao hands out its own NSWindow, which lives as long as `window`.
    let Some(ns) = (unsafe { Retained::retain(window.ns_window().cast::<NSWindow>()) }) else { return };
    let Some(content): Option<Retained<NSView>> = ns.contentView() else { return };
    let glass = NSVisualEffectView::initWithFrame(NSVisualEffectView::alloc(mtm), content.bounds());
    glass.setMaterial(NSVisualEffectMaterial::HUDWindow);
    glass.setBlendingMode(NSVisualEffectBlendingMode::BehindWindow);
    // Also while another window is in front, as on the other systems.
    glass.setState(NSVisualEffectState::Active);
    glass.setAutoresizingMask(NSAutoresizingMaskOptions::ViewWidthSizable | NSAutoresizingMaskOptions::ViewHeightSizable);
    content.addSubview_positioned_relativeTo(&glass, NSWindowOrderingMode::Below, None);
}
