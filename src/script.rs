//! Прогон без окна: сценарий нажимает клавиши и мышь, снимает кадры в PNG. Экран, буфер обмена и настройки пользователя не трогает.
use crate::app::*;
use crate::config::{Config, Profile, Val};
use std::time::{Duration, Instant};

pub fn run(path: &str) -> i32 {
    let Ok(text) = std::fs::read_to_string(path) else { eprintln!("нет сценария {path}"); return 2 };
    if std::env::var_os("ISKRA_CONFIG_DIR").is_none() { eprintln!("задай ISKRA_CONFIG_DIR, чтобы не тронуть настоящие настройки"); return 2; }
    let mut a = App::new(None, Config::load().0, 1200, 760, 1.0).expect("рендер");
    let mut fails = 0;
    for (n, l) in text.lines().enumerate() {
        let l = l.trim();
        if l.is_empty() || l.starts_with('#') { continue; }
        let (c, r) = l.split_once(' ').unwrap_or((l, ""));
        let f: Vec<f32> = r.split(' ').filter_map(|x| x.parse().ok()).collect();
        let mut bad = |s: String| { println!("ОШИБКА, строка {}: {s}", n + 1); fails += 1; };
        match c {
            "size" => a.resize(f[0], f[1]),
            "dpi" => { a.dpi = f[0]; let c = a.cfg.clone(); a.apply(Some(&c)); }
            "run" => { a.open(Profile { name: "Проверка".into(), command: r.into(), dir: String::new() }, None); }
            "wait" => spin(&mut a, Duration::from_millis(f[0] as u64), |_| false),
            "waitfor" => { let t = Instant::now(); spin(&mut a, Duration::from_secs(15), |a| screen(a).contains(r)); if !screen(&a).contains(r) { bad(format!("не дождались «{r}» за {:?}, на экране:\n{}", t.elapsed(), screen(&a))); } }
            "absent" => if screen(&a).contains(r) { bad(format!("на экране есть «{r}»")); },
            "expect" => { let (k, v) = r.split_once(' ').unwrap_or((r, "")); let got = state(&a, k); if got != v { bad(format!("{k}: ждали «{v}», получили «{got}»")); } }
            "type" => for ch in r.chars() { let mut b = [0; 2]; let u = ch.encode_utf16(&mut b).to_vec(); let vk = if ch.is_ascii_alphanumeric() { ch.to_ascii_uppercase() as u16 } else { 0 }; a.key(vk, 0, &u, false, 1, 0); a.key_up(vk, 0, u[0], false, 0); },
            "text" => a.text_input(r),
            "clipfile" => { let s = std::fs::read_to_string(r).unwrap(); a.set_clip(&s); }
            "clip" => a.set_clip(r),
            "rclick" => { a.press(f[0], f[1], Btn::Right); a.release(f[0], f[1], Btn::Right); }
            "key" => {
                let k = r.rsplit('+').next().unwrap();
                a.mods = Mods { ctrl: r.contains("ctrl+"), shift: r.contains("shift+"), alt: r.contains("alt+") };
                let Some(vk) = vk_of(k) else { bad(format!("клавиша {k}")); continue };
                let ch: Vec<u16> = match vk { 13 => vec![13], 8 => vec![8], 9 => vec![9], 27 => vec![27], 32 => vec![32], 65..=90 if a.mods.ctrl => vec![vk - 64], 65..=90 => vec![vk + if a.mods.shift { 0 } else { 32 }], _ => vec![] };
                let st = (a.mods.ctrl as u32) << 3 | (a.mods.shift as u32) << 4 | (a.mods.alt as u32) << 1;
                let (sc, ext) = (unsafe { windows::Win32::UI::Input::KeyboardAndMouse::MapVirtualKeyW(vk as u32, Default::default()) } as u16, (33..=46).contains(&vk));
                a.key(vk, sc, &ch, ext, 1, st);
                a.key_up(vk, sc, ch.first().copied().unwrap_or(0), ext, st);
                a.mods = Mods::default();
            }
            "mods" => a.mods = Mods { ctrl: r.contains("ctrl"), shift: r.contains("shift"), alt: r.contains("alt") },
            "do" => { a.run(r); }
            "move" => a.moved(f[0], f[1]),
            "down" => a.press(f[0], f[1], Btn::Left),
            "up" => a.release(f[0], f[1], Btn::Left),
            "click" => { a.moved(f[0], f[1]); a.press(f[0], f[1], Btn::Left); a.release(f[0], f[1], Btn::Left); }
            // Нажать элемент интерфейса по имени из списка Hot
            "hit" => {
                // @ключ заменяется номером настройки
                let r = &r.split_inclusive(['(', ',', ')']).map(|w| w.strip_prefix('@').and_then(|k| { let n = k.trim_end_matches([',', ')']); Some(format!("{}{}", crate::config::ITEMS.iter().position(|i| i.key == n)?, &k[n.len()..])) }).unwrap_or(w.into())).collect::<String>(); spin(&mut a, Duration::from_millis(30), |_| false); match a.hot.iter().rev().find(|h| format!("{:?}", h.1) == *r).cloned() { Some(h) => { let (x, y) = (h.0.x + h.0.w / 2.0, h.0.y + h.0.h / 2.0); a.moved(x, y); a.press(x, y, Btn::Left); a.release(x, y, Btn::Left); } None => bad(format!("нет элемента {r}")) } }
            // Байты сразу в терминал, минуя ConPTY: с чем сравнивать
            "feed" => { let b = std::fs::read(r).unwrap(); let t = Instant::now(); crate::vt::Parser::default().feed(&b, &mut *a.tabs[a.active].sh.lock()); println!("разбор: {:.0} МБ/с", b.len() as f64 / 1e6 / t.elapsed().as_secs_f64()); }
            "wheel" => a.wheel(f[0], f[1], f[2]),
            "focus" => a.focus(r == "1"),
            "set" => {
                let (k, v) = r.split_once(' ').unwrap_or((r, ""));
                let v = match a.cfg.get(k) { Some(Val::B(_)) => Val::B(v == "true"), Some(Val::N(_)) => Val::N(v.parse().unwrap()), Some(Val::L(_)) => Val::L(v.split(',').filter(|s| !s.is_empty()).map(String::from).collect()), _ => Val::S(v.into()) };
                let old = a.cfg.clone();
                if !a.cfg.set(k, &v) { bad(format!("настройка {k}")); }
                a.changed(old);
            }
            "shot" => { a.dirty = true; a.output(); a.draw().unwrap(); let (w, h, mut p) = a.gfx.pixels().unwrap(); for q in p.chunks_exact_mut(4) { q[3] = 255; } crate::image::save_png(r, w, h, &p).unwrap(); }
            // Сколько миллисекунд ждать текст на экране
            "timefor" => { let t = Instant::now(); while !screen(&a).contains(r) && t.elapsed() < Duration::from_secs(25) { a.output(); a.draw().unwrap(); std::thread::sleep(Duration::from_millis(6)); } let mb = a.tabs[a.active].sh.bytes.load(std::sync::atomic::Ordering::Relaxed) as f64 / 1e6; println!("«{r}»: {:.2} с, {mb:.1} МБ, {:.1} МБ/с", t.elapsed().as_secs_f64(), mb / t.elapsed().as_secs_f64()); }
            "bench" => {
                let t = Instant::now();
                for _ in 0..200 { a.draw().unwrap(); }
                println!("кадр: {:.3} мс", t.elapsed().as_secs_f64() * 5.0);
            }
            "print" => println!("{}", if r.is_empty() { screen(&a) } else { state(&a, r) }),
            _ => bad(format!("команда {c}")),
        }
    }
    println!("{}", if fails == 0 { "готово" } else { "есть ошибки" });
    a.tabs.clear();
    std::thread::sleep(Duration::from_millis(100));
    (fails > 0) as i32
}
fn spin(a: &mut App, d: Duration, done: impl Fn(&App) -> bool) {
    let t = Instant::now();
    while t.elapsed() < d {
        a.output();
        a.draw().unwrap();
        if done(a) { return; }
        std::thread::sleep(Duration::from_millis(7));
    }
}
fn screen(a: &App) -> String {
    let Some(t) = a.tabs.get(a.active) else { return String::new() };
    let m = t.sh.lock();
    m.text((m.screen_top(), 0), (m.screen_top() + m.rows as i64 - 1, usize::MAX), false).trim_end().replace("\r\n", "\n")
}
fn state(a: &App, k: &str) -> String {
    let Some(t) = a.tabs.get(a.active) else { return "0".into() };
    let m = t.sh.lock();
    match k {
        "tabs" => a.tabs.len().to_string(), "active" => a.active.to_string(), "title" => t.title.clone(), "scroll" => t.scroll.to_string(), "alt" => m.is_alt().to_string(),
        "grid" => format!("{}x{}", m.cols, m.rows), "cursor" => format!("{},{}", m.screen().x, m.screen().y), "images" => m.screen().placements.len().to_string(), "history" => m.top_index().to_string(),
        "pix" => m.screen().placements.iter().map(|p| format!("{}x{}:{:08x} ", p.image.w, p.image.h, p.image.rgba.iter().fold(5381u32, |h, &b| h.wrapping_mul(33) ^ b as u32))).collect(),
        "hits" => a.search.as_ref().map_or(0, |s| s.hits.len()).to_string(), "panel" => a.panel.open.to_string(), "clip" => a.get_clip().unwrap_or_default().replace("\r\n", "|"),
        "asks" => format!("{:?}", a.asks), "errors" => format!("{:?}", a.shader_errors), "mb" => (t.sh.bytes.load(std::sync::atomic::Ordering::Relaxed) >> 20).to_string(),
        "hot" => a.hot.iter().map(|h| format!("{:?} {:?}\n", h.1, h.0)).collect(),
        k => match a.cfg.get(k) { Some(Val::S(s)) => s, Some(Val::N(n)) => n.to_string(), Some(Val::B(b)) => b.to_string(), Some(Val::L(l)) => l.join(","), None => "?".into() },
    }
}
