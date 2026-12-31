use std::io::{Read, Write};
fn main() {
    let mut b = Vec::new();
    let _ = std::io::stdin().read_to_end(&mut b);
    if let Ok(mut f) = std::fs::OpenOptions::new()
        .create(true)
        .append(true)
        .open("/tmp/hook.log")
    {
        let _ = f.write_all(&b);
    }
}
