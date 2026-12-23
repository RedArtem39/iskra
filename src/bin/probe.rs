#[path = "../pty.rs"]
#[allow(dead_code)]
mod pty;
use std::io::Write;
fn main() {
    let cmd = std::env::args().nth(1).unwrap();
    let p = pty::Pty::spawn(&cmd, None, 80, 25).unwrap();
    let h = p.output;
    p.write(b"\x1b[?62;4;22c");
    std::thread::spawn(move || {
        let mut b = [0u8; 65536];
        while let Some(n) = pty::read(h, &mut b) {
            print!("{}", b[..n].escape_ascii());
            std::io::stdout().flush().unwrap();
        }
    });
    std::thread::sleep(std::time::Duration::from_secs(5));
}
