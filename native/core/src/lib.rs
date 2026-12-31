//! What the notch, the widget and the panel show, worked out and drawn into bitmaps, the same on
//! every system. Nothing here talks to the system: each platform makes the window, hands these
//! bitmaps to its compositor, and tells what the pointer did.
//!
//! Sizes are in the design's units (100% scaling). Every drawing takes the screen's scale.

pub mod draw;
pub mod json;
pub mod model;
pub mod motion;
pub mod panel;
pub mod place;
pub mod raster;
pub mod text;
pub mod widget;
