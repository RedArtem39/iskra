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

pub static SHADERS: &[(&str, &str)] = &[
    ("crt.hlsl", include_str!("../assets/shaders/crt.hlsl")),
    ("bloom.hlsl", include_str!("../assets/shaders/bloom.hlsl")),
    ("grain.hlsl", include_str!("../assets/shaders/grain.hlsl")),
    ("cursor-spark.glsl", include_str!("../assets/shaders/cursor-spark.glsl")),
    ("cursor-comet.glsl", include_str!("../assets/shaders/cursor-comet.glsl")),
    ("cursor-ripple.glsl", include_str!("../assets/shaders/cursor-ripple.glsl")),
    ("mouse-trail.glsl", include_str!("../assets/shaders/mouse-trail.glsl")),
    ("mouse-click.glsl", include_str!("../assets/shaders/mouse-click.glsl")),
    ("snow.glsl", include_str!("../assets/shaders/snow.glsl")),
    ("rain-glass.glsl", include_str!("../assets/shaders/rain-glass.glsl")),
    ("aurora.hlsl", include_str!("../assets/shaders/aurora.hlsl")),
    ("aurora-maple.hlsl", include_str!("../assets/shaders/aurora-maple.hlsl")),
    ("aurora-amber.hlsl", include_str!("../assets/shaders/aurora-amber.hlsl")),
    ("aurora-rose.hlsl", include_str!("../assets/shaders/aurora-rose.hlsl")),
    ("aurora-ice.hlsl", include_str!("../assets/shaders/aurora-ice.hlsl")),
    ("vhs.hlsl", include_str!("../assets/shaders/vhs.hlsl")),
    ("phosphor.hlsl", include_str!("../assets/shaders/phosphor.hlsl")),
];
/// Каждый пример кладём один раз: список уже выданных лежит в .shipped, поэтому удалённые и правленые не возвращаются.
fn first_run() {
    let d = config::dir().join("shaders");
    let list = d.join(".shipped");
    let had = std::fs::read_to_string(&list).unwrap_or_else(|_| if d.exists() { "crt.hlsl\nbloom.hlsl\ngrain.hlsl\ncursor-spark.glsl\n".into() } else { String::new() });
    if SHADERS.iter().all(|s| had.lines().any(|h| h == s.0)) || std::fs::create_dir_all(&d).is_err() { return; }
    let mut now = had.clone();
    for (n, s) in SHADERS.iter().filter(|s| !had.lines().any(|h| h == s.0)) {
        if !d.join(n).exists() { let _ = std::fs::write(d.join(n), s); }
        now += &format!("{n}\n");
    }
    let _ = std::fs::write(list, now);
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
