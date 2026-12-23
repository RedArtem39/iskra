#![windows_subsystem = "windows"]
#![allow(static_mut_refs)]
mod app;
mod boxes;
mod config;
mod font;
mod gfx;
mod image;
mod pty;
mod script;
mod term;
mod ui;
mod vt;
mod win;

/// Примеры шейдеров кладём один раз; удалённые и правленые не возвращаем.
fn first_run() {
    let d = config::dir().join("shaders");
    if d.exists() || std::fs::create_dir_all(&d).is_err() { return; }
    for (n, s) in [
        ("crt.hlsl", include_str!("../assets/shaders/crt.hlsl")), ("bloom.hlsl", include_str!("../assets/shaders/bloom.hlsl")),
        ("grain.hlsl", include_str!("../assets/shaders/grain.hlsl")), ("cursor-spark.glsl", include_str!("../assets/shaders/cursor-spark.glsl")),
    ] { let _ = std::fs::write(d.join(n), s); }
    let _ = std::fs::create_dir_all(config::dir().join("themes"));
}
fn main() {
    let mut args = std::env::args().skip(1);
    let (mut dir, mut cmd) = (None, None);
    while let Some(a) = args.next() {
        match a.as_str() {
            "--script" => { first_run(); std::process::exit(script::run(&args.next().unwrap_or_default())); }
            "-d" | "--dir" => dir = args.next(),
            "-e" | "--" => {
                let v: Vec<String> = args.by_ref().map(|a| if a.contains([' ', '\t']) && !a.contains('"') { format!("\"{a}\"") } else { a }).collect();
                if !v.is_empty() { cmd = Some(v.join(" ")); }
            }
            // Папка первым аргументом: так запускает «Открыть в терминале»
            p if std::path::Path::new(p).is_dir() => dir = Some(p.into()),
            _ => {}
        }
    }
    first_run();
    let (cfg, bad) = config::Config::load();
    if let Err(e) = win::run(cfg, bad, cmd, dir) {
        unsafe { windows::Win32::UI::WindowsAndMessaging::MessageBoxW(None, windows::core::PCWSTR(pty::wide(&format!("Не удалось запустить: {e}")).as_ptr()), windows::core::w!("Iskra"), Default::default()); }
    }
}
