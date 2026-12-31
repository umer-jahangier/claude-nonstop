// A notch-sized window that sleeps until the gateway or the screen has something to say.
use std::{
    io::{Read, Write},
    net::TcpStream,
    os::fd::AsRawFd,
};
use x11rb::{
    connection::Connection,
    protocol::{xproto::*, Event},
    wrapper::ConnectionExt as _,
};
const W: u16 = 72;
const H: u16 = 28;
const C: [[u8; 3]; 5] = [
    [255, 122, 26],
    [43, 221, 123],
    [255, 255, 255],
    [255, 70, 57],
    [76, 155, 255],
];
fn paint(state: usize, left: f32) -> Vec<u8> {
    let mut p = vec![0u8; W as usize * H as usize * 4];
    let c = C[state];
    for y in 0..H as usize {
        for x in 0..W as usize {
            let (dx, dy) = (x as f32 - 49.5, y as f32 - 13.5);
            let r = (dx * dx + dy * dy).sqrt();
            let a = (dx.atan2(-dy) / std::f32::consts::TAU).rem_euclid(1.0);
            let ring = (1.6 - (r - 8.3).abs()).clamp(0.0, 1.0);
            let glow = (-((r - 8.3).abs()) / 2.6).exp() * 0.45;
            let k = if a < left {
                (ring + glow).min(1.0)
            } else {
                ring * 0.17
            };
            let (ix, iy) = (x as f32 - 22.0, y as f32 - 13.5);
            let d = (5.0 - (ix * ix + iy * iy).sqrt() + 0.5).clamp(0.0, 1.0);
            let i = (y * W as usize + x) * 4;
            let k = k.max(d);
            p[i] = (c[2] as f32 * k) as u8;
            p[i + 1] = (c[1] as f32 * k) as u8;
            p[i + 2] = (c[0] as f32 * k) as u8;
            p[i + 3] = 255;
        }
    }
    p
}
fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut a = std::env::args().skip(1);
    let port: u16 = a.next().unwrap().parse()?;
    let cookie = a.next().unwrap_or_default();
    let (x, n) = x11rb::connect(None)?;
    let s = &x.setup().roots[n];
    let (win, gc) = (x.generate_id()?, x.generate_id()?);
    x.create_window(
        s.root_depth,
        win,
        s.root,
        ((s.width_in_pixels - W) / 2) as i16,
        0,
        W,
        H,
        0,
        WindowClass::INPUT_OUTPUT,
        s.root_visual,
        &CreateWindowAux::new()
            .override_redirect(1)
            .background_pixel(s.black_pixel)
            .event_mask(EventMask::EXPOSURE | EventMask::ENTER_WINDOW),
    )?;
    x.create_gc(gc, win, &CreateGCAux::new())?;
    x.map_window(win)?;
    let (depth, mut state) = (s.root_depth, 4usize);
    let mut img = paint(state, 0.81);
    let draw = |img: &[u8]| -> Result<(), Box<dyn std::error::Error>> {
        x.put_image(ImageFormat::Z_PIXMAP, win, gc, W, H, 0, 0, 0, depth, img)?;
        x.flush()?;
        Ok(())
    };
    draw(&img)?;
    x.sync()?;
    let mut net = TcpStream::connect(("127.0.0.1", port))?;
    write!(net, "GET /api/events HTTP/1.1\r\nHost: 127.0.0.1:{port}\r\nCookie: cn_ui={cookie}\r\nAccept: text/event-stream\r\n\r\n")?;
    let mut buf = [0u8; 4096];
    loop {
        while let Some(e) = x.poll_for_event()? {
            if let Event::Expose(_) = e {
                draw(&img)?;
            }
        }
        let mut f = [
            libc::pollfd {
                fd: x.stream().as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
            libc::pollfd {
                fd: net.as_raw_fd(),
                events: libc::POLLIN,
                revents: 0,
            },
        ];
        unsafe { libc::poll(f.as_mut_ptr(), 2, -1) };
        if f[1].revents != 0 {
            let n = net.read(&mut buf)?;
            if n == 0 {
                return Ok(());
            }
            let t = &buf[..n];
            let has = |w: &[u8]| t.windows(w.len()).any(|q| q == w);
            let next = if has(b"\"thinking\"") {
                0
            } else if has(b"\"working\"") {
                1
            } else if has(b"\"needs\"") {
                2
            } else if has(b"\"limit\"") {
                3
            } else {
                state
            };
            if next != state {
                state = next;
                img = paint(state, 0.81);
                draw(&img)?;
            }
        }
    }
}
