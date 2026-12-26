//! icat файл...: показывает картинки прямо в терминале (протокол Kitty).
#[path = "../image.rs"]
#[allow(dead_code)]
mod image;
#[cfg(windows)]
#[path = "../pty.rs"]
#[allow(dead_code)]
mod pty;
use std::io::Write;
#[cfg(windows)]
use windows::Win32::System::Console::*;

/// Ширина терминала в столбцах.
#[cfg(unix)]
fn columns() -> u32 {
    let mut s: libc::winsize = unsafe { std::mem::zeroed() };
    if unsafe { libc::ioctl(1, libc::TIOCGWINSZ, &mut s) } == 0 && s.ws_col > 0 { s.ws_col as u32 } else { 80 }
}
#[cfg(windows)]
fn columns() -> u32 {
    let mut cols = 80;
    unsafe {
        if let Ok(h) = GetStdHandle(STD_OUTPUT_HANDLE) {
            let mut m = CONSOLE_MODE(0);
            if GetConsoleMode(h, &mut m).is_ok() { let _ = SetConsoleMode(h, m | ENABLE_VIRTUAL_TERMINAL_PROCESSING); }
            let mut i = CONSOLE_SCREEN_BUFFER_INFO::default();
            if GetConsoleScreenBufferInfo(h, &mut i).is_ok() { cols = (i.srWindow.Right - i.srWindow.Left + 1) as u32; }
        }
    }
    cols
}

fn base64(d: &[u8]) -> Vec<u8> {
    const T: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    d.chunks(3).flat_map(|c| {
        let n = (c[0] as u32) << 16 | (*c.get(1).unwrap_or(&0) as u32) << 8 | *c.get(2).unwrap_or(&0) as u32;
        let g = |s: u32| T[(n >> s & 63) as usize];
        [g(18), g(12), if c.len() > 1 { g(6) } else { b'=' }, if c.len() > 2 { g(0) } else { b'=' }]
    }).collect()
}
fn main() {
    let (mut files, mut width) = (vec![], None);
    let mut it = std::env::args().skip(1);
    while let Some(a) = it.next() { if a == "-w" { width = it.next().and_then(|w| w.parse::<u32>().ok()); } else { files.push(a); } }
    if files.is_empty() { eprintln!("icat [-w столбцов] файл..."); std::process::exit(2); }
    let cols = columns();
    let mut code = 0;
    let mut out = std::io::stdout().lock();
    for f in files {
        let Some((data, img)) = std::fs::read(&f).ok().and_then(|d| { let i = image::decode(&d)?; Some((d, i)) }) else { eprintln!("{f}: не картинка или нет доступа"); code = 1; continue };
        // Клетка 10x20: тем же размером терминал отвечает программам
        let c = width.unwrap_or(img.w.div_ceil(10)).clamp(1, cols);
        let r = (c as f32 * 10.0 * img.h as f32 / img.w as f32 / 20.0).ceil().max(1.0) as u32;
        let mut s = vec![b'\n'; r as usize];
        // Место освобождаем заранее и курсор не двигаем картинкой: консоль о ней не знает и сбилась бы со счёта
        s.extend(format!("\x1b[{r}A").bytes());
        let b = base64(&data);
        let n = b.len().div_ceil(4096);
        for (i, p) in b.chunks(4096).enumerate() {
            let more = (i + 1 < n) as u8;
            s.extend(if i == 0 { format!("\x1b_Ga=T,f=100,q=2,C=1,c={c},r={r},m={more};") } else { format!("\x1b_Gm={more};") }.bytes());
            s.extend_from_slice(p);
            s.extend(b"\x1b\\");
        }
        s.extend(format!("\x1b[{r}B").bytes());
        if out.write_all(&s).and_then(|_| out.flush()).is_err() { code = 1; }
    }
    std::process::exit(code);
}
