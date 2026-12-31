//! Our pictures and the notch's outline as macOS has them.

use notch_core::model::Edge;
use notch_core::raster::Bitmap;
use objc2::runtime::AnyObject;
use objc2_core_foundation::{CFData, CFRetained};
use objc2_core_graphics::{CGBitmapInfo, CGColorRenderingIntent, CGColorSpace, CGDataProvider, CGImage, CGImageAlphaInfo, CGImageByteOrderInfo, CGMutablePath, CGPath};

/// Core Foundation's things are objects as well, which is how layers and animations take them.
pub fn object<T>(v: &T) -> &AnyObject {
    // SAFETY: only used for CGImage and CGPath, which are Objective-C objects at run time.
    unsafe { &*(v as *const T).cast::<AnyObject>() }
}

pub fn image(b: &Bitmap) -> Option<CFRetained<CGImage>> {
    let bytes: Vec<u8> = b.px.iter().flat_map(|p| p.to_le_bytes()).collect();
    let provider = CGDataProvider::with_cf_data(Some(&CFData::from_bytes(&bytes)))?;
    let space = CGColorSpace::new_device_rgb()?;
    // 0xAARRGGBB in memory order, with the transparency multiplied in.
    let info = CGBitmapInfo(CGImageAlphaInfo::PremultipliedFirst.0 | CGImageByteOrderInfo::Order32Little.0);
    unsafe { CGImage::new(b.w, b.h, 8, 32, b.w * 4, Some(&space), info, Some(&provider), std::ptr::null(), false, CGColorRenderingIntent::RenderingIntentDefault) }
}

/// The same outline as notch_core::draw::notch_path, with curves instead of short lines, and so
/// with the same number of points at every size: one can become the other.
pub fn notch(edge: Edge, at: (f64, f64), size: (f64, f64), r: f64) -> CFRetained<CGPath> {
    const K: f64 = 0.552_284_8;
    let e = 6.0;
    let (l, t) = if edge.side() { (size.1, size.0) } else { (size.0, size.1) };
    let r = r.min((t - e).max(0.0)).min(l / 2.0 - e);
    // From along the edge and away from it, to across and down.
    let p = |x: f64, y: f64| {
        let (x, y) = match edge {
            Edge::Top => (x, y),
            Edge::Bottom => (x, t - y),
            Edge::Left => (y, x),
            Edge::Right => (t - y, x),
        };
        (at.0 + x, at.1 + y)
    };
    let path = CGMutablePath::new();
    let line = |x: f64, y: f64| {
        let (x, y) = p(x, y);
        unsafe { CGMutablePath::add_line_to_point(Some(&path), std::ptr::null(), x, y) };
    };
    let curve = |a: (f64, f64), b: (f64, f64), c: (f64, f64)| {
        let (a, b, c) = (p(a.0, a.1), p(b.0, b.1), p(c.0, c.1));
        unsafe { CGMutablePath::add_curve_to_point(Some(&path), std::ptr::null(), a.0, a.1, b.0, b.1, c.0, c.1) };
    };
    let start = p(0.0, 0.0);
    unsafe { CGMutablePath::move_to_point(Some(&path), std::ptr::null(), start.0, start.1) };
    curve((K * e, 0.0), (e, e - K * e), (e, e));
    line(e, t - r);
    curve((e, t - r + K * r), (e + r - K * r, t), (e + r, t));
    line(l - e - r, t);
    curve((l - e - r + K * r, t), (l - e, t - r + K * r), (l - e, t - r));
    line(l - e, e);
    curve((l - e, e - K * e), (l - K * e, 0.0), (l, 0.0));
    CGMutablePath::close_subpath(Some(&path));
    // SAFETY: a CGMutablePath is a CGPath.
    unsafe { CFRetained::cast_unchecked(path) }
}

#[cfg(test)]
pub fn points(p: &CGPath) -> usize {
    use objc2_core_graphics::CGPathElement;
    use std::ffi::c_void;
    use std::ptr::NonNull;
    unsafe extern "C-unwind" fn each(n: *mut c_void, _: NonNull<CGPathElement>) {
        unsafe { *n.cast::<usize>() += 1 };
    }
    let mut n = 0usize;
    unsafe { CGPath::apply(Some(p), (&mut n as *mut usize).cast(), Some(each)) };
    n
}
