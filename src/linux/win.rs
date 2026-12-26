//! Окно Linux: Wayland, а без него X11. Ввод, буфер обмена, внешний вид.
use crate::app::*;
use crate::config::{self, Config};
use crate::ui::Hot;
use glutin::config::{ConfigSurfaceTypes, ConfigTemplateBuilder, GlConfig};
use glutin::context::{ContextApi, ContextAttributesBuilder, GlProfile, NotCurrentGlContext, PossiblyCurrentContext, Version};
use glutin::display::{Display, DisplayApiPreference, GetGlDisplay, GlDisplay};
use glutin::platform::x11::X11GlConfigExt;
use glutin::surface::{GlSurface, Surface, SurfaceAttributesBuilder, SwapInterval, WindowSurface};
use raw_window_handle::{HasDisplayHandle, HasWindowHandle, RawDisplayHandle};
use std::cell::{Cell, RefCell};
use std::num::NonZeroU32;
use std::process::{Command, Stdio};
use std::rc::Rc;
use std::time::{Duration, Instant};
use winit::application::ApplicationHandler;
use winit::dpi::{LogicalSize, PhysicalPosition, PhysicalSize};
use winit::event::{ElementState, Ime, KeyEvent, MouseButton, MouseScrollDelta, StartCause, WindowEvent};
use winit::event_loop::{ActiveEventLoop, ControlFlow, EventLoop, EventLoopProxy};
use winit::keyboard::{Key, KeyCode, NamedKey, PhysicalKey};
use winit::platform::modifier_supplement::KeyEventExtModifierSupplement;
use winit::platform::{wayland::WindowAttributesExtWayland, x11::WindowAttributesExtX11};
use winit::window::{CursorIcon, Fullscreen, ResizeDirection, UserAttentionType, WindowId};

pub type Result<T> = std::result::Result<T, String>;
fn text(e: impl std::fmt::Display) -> String { e.to_string() }

// ---- система

pub fn home() -> Option<String> { std::env::var("HOME").ok() }
/// ~/x, $HOME/x и ${HOME}/x. Незнакомые переменные оставляет как есть.
pub fn expand(s: &str) -> String {
    let s = if s == "~" || s.starts_with("~/") { format!("{}{}", home().unwrap_or_default(), &s[1..]) } else { s.to_string() };
    let (mut out, mut rest) = (String::new(), &s[..]);
    while let Some(a) = rest.find('$') {
        out += &rest[..a];
        rest = &rest[a..];
        let (name, end) = match rest.strip_prefix("${") {
            Some(r) => r.find('}').map_or(("", 1), |e| (&r[..e], e + 3)),
            None => { let n = rest[1..].find(|c: char| !c.is_ascii_alphanumeric() && c != '_').unwrap_or(rest.len() - 1); (&rest[1..1 + n], n + 1) }
        };
        out += &std::env::var(name).unwrap_or_else(|_| rest[..end].into());
        rest = &rest[end..];
    }
    out + rest
}
/// Команду разбирает sh, свои подстановки только помешали бы.
pub fn command(s: &str) -> String { s.into() }
pub fn quote(a: String) -> String {
    if !a.is_empty() && a.chars().all(|c| c.is_alphanumeric() || "-_./:=@%+,".contains(c)) { a } else { format!("'{}'", a.replace('\'', "'\\''")) }
}
pub fn fatal(s: &str) { eprintln!("iskra: {s}"); std::process::exit(1); }
pub fn scan_code(_: u16) -> u16 { 0 }
pub fn monitor_size(_: Option<Window>) -> Option<(f32, f32)> { None }
/// Оболочка пользователя первой, за ней остальные из /etc/shells.
pub fn shells() -> Vec<(String, String)> {
    let login = || unsafe {
        let p = libc::getpwuid(libc::getuid());
        (!p.is_null()).then(|| std::ffi::CStr::from_ptr((*p).pw_shell).to_string_lossy().into_owned())
    };
    let list = std::fs::read_to_string("/etc/shells").unwrap_or_default();
    let mine = std::env::var("SHELL").ok().filter(|s| !s.is_empty()).or_else(login);
    let mut v: Vec<(String, String)> = vec![];
    for p in mine.into_iter().chain(list.lines().map(|l| l.trim().to_string())).chain(["/bin/sh".to_string()]) {
        let name = p.rsplit('/').next().unwrap_or("").to_string();
        let side = !v.is_empty() && matches!(name.as_str(), "sh" | "dash" | "rbash" | "tmux" | "screen" | "nologin" | "false" | "git-shell" | "systemd-home-fallback-shell");
        if p.starts_with('/') && !side && !v.iter().any(|x| x.0 == name) && std::path::Path::new(&p).exists() { v.push((name, p)); }
    }
    v
}
/// Чужая программа без связи с нами; ждём её в отдельном потоке, чтобы не осталось зомби.
fn start(mut c: Command) -> bool {
    match c.stdin(Stdio::null()).stdout(Stdio::null()).stderr(Stdio::null()).spawn() { Ok(mut p) => { std::thread::spawn(move || p.wait()); true } Err(_) => false }
}

// ---- OpenGL

fn contexts() -> [glutin::context::ContextAttributes; 2] {
    let make = |api| ContextAttributesBuilder::new().with_profile(GlProfile::Core).with_context_api(api).build(None);
    let mut v = [make(ContextApi::OpenGl(Some(Version::new(3, 3)))), make(ContextApi::Gles(Some(Version::new(3, 1))))];
    if std::env::var_os("ISKRA_GLES").is_some() { v.reverse(); }
    v
}
fn loader(d: &Display) -> Rc<glow::Context> { Rc::new(unsafe { glow::Context::from_loader_function_cstr(|s| d.get_proc_address(s) as *const _) }) }

/// Контекст без окна: проверки и снимки идут и там, где нет ни экрана, ни композитора.
pub struct Offscreen { pub gl: Rc<glow::Context>, _ctx: glutin::api::egl::context::PossiblyCurrentContext }
impl Offscreen {
    pub fn new() -> Result<Offscreen> {
        use glutin::api::egl::{device::Device, display::Display as Egl};
        let mut last = "нет устройств EGL".to_string();
        for d in Device::query_devices().map_err(text)? {
            let r = (|| {
                let d = unsafe { Egl::with_device(&d, None).map_err(text)? };
                let c = unsafe { d.find_configs(ConfigTemplateBuilder::new().with_surface_type(ConfigSurfaceTypes::empty()).build()).map_err(text)? }.next().ok_or("нет формата кадра")?;
                let mut e = String::new();
                for a in contexts() {
                    match unsafe { d.create_context(&c, &a) }.and_then(|x| x.make_current_surfaceless()) {
                        Ok(x) => return Ok(Offscreen { gl: Rc::new(unsafe { glow::Context::from_loader_function_cstr(|s| d.get_proc_address(s) as *const _) }), _ctx: x }),
                        Err(x) => e = text(x),
                    }
                }
                Err(e)
            })();
            match r { Ok(o) => return Ok(o), Err(e) => last = e }
        }
        Err(format!("OpenGL не запускается: {last}"))
    }
}

enum Clip { Wayland(smithay_clipboard::Clipboard), X11(Option<arboard::Clipboard>) }
/// Порядок полей это порядок уборки: поверхность исчезает раньше окна.
pub struct Inner { blur: RefCell<Option<crate::blur::Blur>>, surface: Surface<WindowSurface>, ctx: PossiblyCurrentContext, gl: Rc<glow::Context>, clip: RefCell<Clip>, proxy: EventLoopProxy<Msg>, ime: Cell<(i32, i32)>, pub win: winit::window::Window }
#[derive(Clone)]
pub struct Window(Rc<Inner>);
impl std::ops::Deref for Window { type Target = Inner; fn deref(&self) -> &Inner { &self.0 } }
impl Window {
    pub fn gl(&self) -> Rc<glow::Context> { self.gl.clone() }
    pub fn resize_surface(&self, w: u32, h: u32) { self.surface.resize(&self.ctx, NonZeroU32::new(w).unwrap(), NonZeroU32::new(h).unwrap()); }
    pub fn swap(&self) -> Result<()> {
        self.win.pre_present_notify();
        self.surface.swap_buffers(&self.ctx).map_err(text)
    }
}
fn create(el: &ActiveEventLoop, proxy: EventLoopProxy<Msg>, attrs: winit::window::WindowAttributes) -> Result<Window> {
    let raw = el.display_handle().map_err(text)?.as_raw();
    let d = unsafe { Display::new(raw, DisplayApiPreference::Egl).map_err(|e| format!("EGL не запускается: {e}"))? };
    let t = ConfigTemplateBuilder::new().with_alpha_size(8).with_transparency(true).build();
    let all: Vec<_> = unsafe { d.find_configs(t).map_err(text)? }.collect();
    let c = all.iter().find(|c| c.supports_transparency().unwrap_or(true) && c.num_samples() == 0).or(all.first()).cloned();
    let c = match c { Some(c) => c, None => unsafe { d.find_configs(ConfigTemplateBuilder::new().build()).map_err(text)? }.next().ok_or("нет подходящего формата кадра")? };
    let attrs = match c.x11_visual() { Some(v) if !matches!(raw, RawDisplayHandle::Wayland(_)) => attrs.with_x11_visual(v.visual_id() as _), _ => attrs };
    let win = el.create_window(attrs).map_err(text)?;
    let h = win.window_handle().map_err(text)?.as_raw();
    let mut e = String::new();
    for a in contexts() {
        let ctx = match unsafe { d.create_context(&c, &a) } { Ok(x) => x, Err(x) => { e = text(x); continue } };
        let s = win.inner_size();
        let sa = SurfaceAttributesBuilder::<WindowSurface>::new().build(h, NonZeroU32::new(s.width.max(1)).unwrap(), NonZeroU32::new(s.height.max(1)).unwrap());
        let surface = unsafe { c.display().create_window_surface(&c, &sa).map_err(text)? };
        let ctx = ctx.make_current(&surface).map_err(text)?;
        let wl = match raw { RawDisplayHandle::Wayland(w) => Some(w.display.as_ptr()), _ => None };
        // На Wayland кадры отмеряет композитор: ожидание в драйвере подвесило бы скрытое окно
        let _ = surface.set_swap_interval(&ctx, if wl.is_some() { SwapInterval::DontWait } else { SwapInterval::Wait(NonZeroU32::MIN) });
        let clip = match wl { Some(p) => Clip::Wayland(unsafe { smithay_clipboard::Clipboard::new(p) }), None => Clip::X11(arboard::Clipboard::new().ok()) };
        return Ok(Window(Rc::new(Inner { blur: RefCell::new(crate::blur::Blur::new(raw, h)), gl: loader(&d), win, surface, ctx, clip: RefCell::new(clip), proxy, ime: Cell::new((-1, -1)) })));
    }
    Err(format!("нужен OpenGL 3.3 или ES 3.1: {e}"))
}

// ---- буфер обмена

pub fn set_clipboard(w: Window, s: &str) {
    let s = s.replace("\r\n", "\n");
    match &mut *w.clip.borrow_mut() { Clip::Wayland(c) => c.store(s), Clip::X11(Some(c)) => { let _ = c.set_text(s); } _ => {} }
}
pub fn get_clipboard(w: Window) -> Option<String> {
    match &mut *w.clip.borrow_mut() { Clip::Wayland(c) => c.load().ok(), Clip::X11(Some(c)) => c.get_text().ok(), _ => None }.filter(|s| !s.is_empty())
}
/// Выделенное мышью: вставляется средней кнопкой.
pub fn set_primary(w: Window, s: &str) {
    use arboard::SetExtLinux;
    let s = s.replace("\r\n", "\n");
    match &mut *w.clip.borrow_mut() { Clip::Wayland(c) => c.store_primary(s), Clip::X11(Some(c)) => { let _ = c.set().clipboard(arboard::LinuxClipboardKind::Primary).text(s); } _ => {} }
}
pub fn get_primary(w: Window) -> Option<String> {
    use arboard::GetExtLinux;
    match &mut *w.clip.borrow_mut() { Clip::Wayland(c) => c.load_primary().ok(), Clip::X11(Some(c)) => c.get().clipboard(arboard::LinuxClipboardKind::Primary).text().ok(), _ => None }.filter(|s| !s.is_empty())
}

// ---- события

#[derive(Debug)]
pub enum Msg { Output, Exited(u64, u32) }
/// Весть окну из потоков вкладки.
#[derive(Clone)]
pub struct Poster(Option<EventLoopProxy<Msg>>);
impl Poster {
    pub fn new(w: Option<&Window>) -> Poster { Poster(w.map(|w| w.proxy.clone())) }
    pub fn output(&self) { if let Some(p) = &self.0 { let _ = p.send_event(Msg::Output); } }
    pub fn exited(&self, uid: u64, code: u32) { if let Some(p) = &self.0 { let _ = p.send_event(Msg::Exited(uid, code)); } }
}

/// Номер клавиши Windows: на нём держатся сочетания в общем коде.
fn vk(e: &KeyEvent) -> u16 {
    let named = |k: &NamedKey| Some(match k {
        NamedKey::Backspace => 8, NamedKey::Tab => 9, NamedKey::Enter => 13, NamedKey::Escape => 27, NamedKey::Space => 32, NamedKey::PageUp => 33, NamedKey::PageDown => 34, NamedKey::End => 35, NamedKey::Home => 36,
        NamedKey::ArrowLeft => 37, NamedKey::ArrowUp => 38, NamedKey::ArrowRight => 39, NamedKey::ArrowDown => 40, NamedKey::Insert => 45, NamedKey::Delete => 46,
        NamedKey::Shift => 16, NamedKey::Control => 17, NamedKey::Alt | NamedKey::AltGraph => 18, NamedKey::CapsLock => 20, NamedKey::Super | NamedKey::Meta => 91, NamedKey::NumLock => 144, NamedKey::ScrollLock => 145,
        NamedKey::F1 => 0x70, NamedKey::F2 => 0x71, NamedKey::F3 => 0x72, NamedKey::F4 => 0x73, NamedKey::F5 => 0x74, NamedKey::F6 => 0x75, NamedKey::F7 => 0x76, NamedKey::F8 => 0x77, NamedKey::F9 => 0x78, NamedKey::F10 => 0x79, NamedKey::F11 => 0x7a, NamedKey::F12 => 0x7b,
        _ => return None,
    });
    let sign = |c: char| Some(match c { 'a'..='z' | '0'..='9' => c.to_ascii_uppercase() as u16, 'A'..='Z' => c as u16, '=' | '+' => 0xbb, '-' => 0xbd, ',' => 0xbc, '.' => 0xbe, ';' => 0xba, '/' => 0xbf, '`' => 0xc0, '[' => 0xdb, ']' => 0xdd, '\\' => 0xdc, '\'' => 0xde, ' ' => 32, _ => return None });
    let k = match e.key_without_modifiers() { Key::Named(n) => named(&n), Key::Character(s) => { let mut c = s.chars(); c.next().filter(|_| c.next().is_none()).and_then(sign) } _ => None };
    // В кириллице сочетания берём по месту клавиши, иначе Ctrl+C работал бы только в латинице
    k.or_else(|| {
        let PhysicalKey::Code(c) = e.physical_key else { return None };
        let n = format!("{c:?}");
        if let Some(l) = n.strip_prefix("Key").or(n.strip_prefix("Digit")) { return l.bytes().next().map(|b| b as u16); }
        sign(match c { KeyCode::Equal => '=', KeyCode::Minus => '-', KeyCode::Comma => ',', KeyCode::Period => '.', KeyCode::Semicolon => ';', KeyCode::Slash => '/', KeyCode::Backquote => '`', KeyCode::BracketLeft => '[', KeyCode::BracketRight => ']', KeyCode::Backslash => '\\', KeyCode::Quote => '\'', _ => return None })
    }).unwrap_or(0)
}
/// Символ, который терминал ждёт от Ctrl+клавиши.
fn control(vk: u16) -> Option<u16> {
    Some(match vk { 65..=90 => vk - 64, 32 | 50 => 0, 0xdb | 51 => 27, 0xdc | 52 => 28, 0xdd | 53 => 29, 54 => 30, 0xbf | 0xbd | 55 => 31, 56 => 127, 13 => 13, 9 => 9, 27 => 27, 8 => 8, _ => return None })
}

struct Host { start: Option<(Config, Vec<String>, Option<String>, Option<String>)>, proxy: EventLoopProxy<Msg>, app: Option<App>, meta: bool, title: String, icon: Option<CursorIcon>, bar_click: Option<Instant>, wake: Option<Instant>, tick: Instant, seen: Vec<Option<std::time::SystemTime>>, error: Option<String> }

impl Host {
    fn begin(&mut self, el: &ActiveEventLoop) -> Result<()> {
        let Some((cfg, bad, command, dir)) = self.start.take() else { return Ok(()) };
        let attrs = winit::window::Window::default_attributes().with_title("Iskra").with_decorations(false).with_transparent(true).with_min_inner_size(LogicalSize::new(360.0, 180.0)).with_inner_size(LogicalSize::new(1100.0, 700.0));
        let attrs = WindowAttributesExtX11::with_name(WindowAttributesExtWayland::with_name(attrs, "iskra", "iskra"), "iskra", "iskra");
        let w = create(el, self.proxy.clone(), attrs)?;
        let (s, dpi) = (w.win.inner_size(), w.win.scale_factor() as f32);
        let (cols, rows) = (cfg.start_cols, cfg.start_rows);
        let mut a = App::new(Some(w.clone()), cfg, s.width, s.height, dpi)?;
        for b in bad { a.note(b); }
        w.win.set_ime_allowed(true);
        // Размер из числа клеток, но не больше экрана; тайловый композитор всё равно решит сам
        let (mut cw, mut ch) = (cols * a.fonts.cell.0 as f32 + 2.0 * a.px(a.cfg.padding_x), rows * a.fonts.cell.1 as f32 + 2.0 * a.px(a.cfg.padding_y) + a.bar_height(1));
        if let Some(m) = w.win.current_monitor().or_else(|| w.win.available_monitors().next()) { let m = m.size(); if m.width > 0 { cw = cw.min(m.width as f32 * 0.95); ch = ch.min(m.height as f32 * 0.9); } }
        if let Some(s) = w.win.request_inner_size(PhysicalSize::new(cw as u32, ch as u32)) { a.resize(s.width as f32, s.height as f32); }
        match command {
            Some(c) => a.open(config::Profile { name: c.clone(), command: c, dir: String::new() }, dir),
            None if dir.is_some() => { let p = a.profiles.iter().find(|p| p.name == a.cfg.profile).or(a.profiles.first()).cloned(); if let Some(p) = p { a.open(p, dir); } }
            None => a.open_default(),
        }
        look(&mut a, &w);
        self.app = Some(a);
        self.frame(el);
        Ok(())
    }
    fn frame(&mut self, el: &ActiveEventLoop) {
        let Some(a) = &mut self.app else { return };
        if let Err(e) = a.draw().and_then(|_| a.gfx.present()) { self.error = Some(e); el.exit(); return; }
        let w = a.hwnd.clone().unwrap();
        let (x, y) = a.cursor_point();
        if w.ime.replace((x as i32, y as i32)) != (x as i32, y as i32) { w.win.set_ime_cursor_area(PhysicalPosition::new(x, y), PhysicalSize::new(a.fonts.cell.0 as u32, 2)); }
    }
    fn asks(&mut self, el: &ActiveEventLoop) {
        let Some(a) = &mut self.app else { return };
        let w = a.hwnd.clone().unwrap();
        for q in std::mem::take(&mut a.asks) {
            match q {
                Ask::Close => { a.finish_edit(); a.flush(); el.exit(); }
                Ask::Minimize => w.win.set_minimized(true),
                Ask::Maximize => w.win.set_maximized(!w.win.is_maximized()),
                Ask::Fullscreen => {
                    a.fullscreen = !a.fullscreen;
                    w.win.set_fullscreen(a.fullscreen.then_some(Fullscreen::Borderless(None)));
                    a.layout();
                    look(a, &w);
                }
                Ask::NewWindow => { if let Ok(e) = std::env::current_exe() { let mut c = Command::new(e); if let Some(d) = a.tabs.get(a.active).and_then(|t| t.pty.cwd()) { c.arg("-d").arg(d); } start(c); } }
                Ask::Look => look(a, &w),
                Ask::Beep => { let mut c = Command::new("canberra-gtk-play"); c.args(["-i", "bell"]); if !start(c) { w.win.request_user_attention(Some(UserAttentionType::Informational)); } }
                Ask::Open(u) => { let mut c = Command::new("xdg-open"); c.arg(&u); if !start(c) { a.note("Нет xdg-open: ссылку открыть нечем"); } }
                Ask::Progress(..) => {}
            }
        }
        if let Some(t) = a.tabs.get(a.active) { if t.title != self.title { self.title = t.title.clone(); w.win.set_title(&self.title); } }
    }
    fn key(&mut self, e: KeyEvent) {
        let Some(a) = &mut self.app else { return };
        let k = vk(&e);
        if e.state == ElementState::Released { a.key_up(k, 0, 0, false, 0); return; }
        // Сочетания с Super принадлежат композитору
        if self.meta { return; }
        let typed = || e.text.as_ref().map(|t| t.encode_utf16().collect::<Vec<u16>>()).unwrap_or_default();
        let chars = if matches!(k, 16..=18 | 20 | 91 | 144 | 145) { vec![] } else if a.mods.ctrl { control(k).map_or_else(typed, |c| vec![c]) } else { typed() };
        if k == 0 && chars.is_empty() { return; }
        a.preedit.clear();
        a.key(k, 0, &chars, false, 1, 0);
    }
    /// Край, за который тянут размер.
    fn edge(&self, x: f32, y: f32) -> Option<ResizeDirection> {
        let a = self.app.as_ref()?;
        if a.maximized || a.fullscreen { return None; }
        let (e, c) = (5.0 * a.dpi, 14.0 * a.dpi);
        let near = |v: f32, max: f32, d: f32| if v < d { -1 } else if v > max - d { 1 } else { 0 };
        let (ex, ey) = (near(x, a.size.0, e), near(y, a.size.1, e));
        if ex == 0 && ey == 0 { return None; }
        Some(match (near(x, a.size.0, c), near(y, a.size.1, c)) {
            (-1, -1) => ResizeDirection::NorthWest, (1, -1) => ResizeDirection::NorthEast, (-1, 1) => ResizeDirection::SouthWest, (1, 1) => ResizeDirection::SouthEast,
            _ if ex < 0 => ResizeDirection::West, _ if ex > 0 => ResizeDirection::East, _ if ey < 0 => ResizeDirection::North, _ => ResizeDirection::South,
        })
    }
    fn pointer(&mut self) {
        let edge = match &self.app { Some(a) if a.drag == Drag::None => self.edge(a.mouse.0, a.mouse.1), _ => None };
        let Some(a) = &self.app else { return };
        let i = match (edge, a.hot_at(a.mouse.0, a.mouse.1).map(|h| h.1)) { (Some(d), _) => d.into(), (_, None) if a.mods.ctrl && a.mouse.0 >= 0.0 => CursorIcon::Pointer, (_, None | Some(Hot::Text(_))) => CursorIcon::Text, _ => CursorIcon::Default };
        if self.icon != Some(i) { self.icon = Some(i); a.hwnd.as_ref().unwrap().win.set_cursor(i); }
    }
    fn button(&mut self, down: bool, b: MouseButton) {
        let Some(a) = &mut self.app else { return };
        let (x, y) = a.mouse;
        let n = match b { MouseButton::Left => Btn::Left, MouseButton::Right => Btn::Right, MouseButton::Middle => Btn::Middle, _ => return };
        if !down { a.release(x, y, n); return; }
        let win = a.hwnd.clone().unwrap();
        if n == Btn::Left {
            if let Some(d) = self.edge(x, y) { let _ = win.win.drag_resize_window(d); return; }
            let a = self.app.as_mut().unwrap();
            if matches!(a.hot_at(x, y), Some((_, Hot::Bar))) {
                a.menu = None;
                a.dirty = true;
                if self.bar_click.take().is_some_and(|t| t.elapsed() < Duration::from_millis(400)) { a.asks.push(Ask::Maximize); } else { self.bar_click = Some(Instant::now()); let _ = win.win.drag_window(); }
                return;
            }
            a.press(x, y, n);
        } else if n == Btn::Right && matches!(a.hot_at(x, y), Some((_, Hot::Bar))) { win.win.show_window_menu(PhysicalPosition::new(x, y)); }
        else { a.press(x, y, n); }
    }
    /// Раз в секунду: не поменяли ли config.toml, тему или шейдер в редакторе.
    fn watch(&mut self) {
        let Some(a) = &mut self.app else { return };
        let time = |p: std::path::PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
        let d = config::dir();
        let themes = std::fs::read_dir(d.join("themes")).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()?.modified().ok()).max().max(time(d.join("themes")));
        let mut now = vec![time(config::path()), themes];
        now.extend(a.cfg.shaders.iter().map(|s| time(d.join("shaders").join(s))));
        let old = std::mem::replace(&mut self.seen, now.clone());
        if !old.is_empty() {
            if old[..2] != now[..2] && a.save_at.is_none() { a.reload(); }
            if old.len() == now.len() && old[2..] != now[2..] { a.load_shaders(); }
        }
        a.refresh_shaders();
    }
}
fn look(a: &mut App, w: &Window) {
    let clear = a.cfg.opacity < 1.0 || a.cfg.opacity_inactive < 1.0;
    let flat = a.maximized || a.fullscreen;
    if let Some(b) = &mut *w.blur.borrow_mut() {
        let k = |v: f32| (v / a.dpi).round() as i32;
        b.set((clear && a.cfg.blur != "off").then(|| (k(a.size.0), k(a.size.1), if flat { 0 } else { a.cfg.corner_radius.max(0.0) as i32 })));
    }
    a.gfx.corner = if flat { 0.0 } else { (a.cfg.corner_radius * a.dpi).max(0.0) };
    a.gfx.border = hex(&a.cfg.border_color).filter(|_| !flat).map(|c| crate::draw::rgba(c, 1.0));
    a.live_blur = true;
    a.dirty = true;
}
impl ApplicationHandler<Msg> for Host {
    fn resumed(&mut self, el: &ActiveEventLoop) { if let Err(e) = self.begin(el) { self.error = Some(e); el.exit(); } }
    fn new_events(&mut self, _: &ActiveEventLoop, c: StartCause) {
        if let StartCause::ResumeTimeReached { .. } = c {
            if self.wake.is_some_and(|w| Instant::now() >= w) { self.wake = None; if let Some(a) = &mut self.app { a.dirty = true; } }
            if Instant::now() >= self.tick { self.tick = Instant::now() + Duration::from_secs(1); self.watch(); }
        }
    }
    fn user_event(&mut self, _: &ActiveEventLoop, m: Msg) { if let Some(a) = &mut self.app { match m { Msg::Output => a.output(), Msg::Exited(u, c) => a.exited(u, c) } } }
    fn window_event(&mut self, el: &ActiveEventLoop, _: WindowId, e: WindowEvent) {
        if let WindowEvent::RedrawRequested = e { self.frame(el); return; }
        let Some(a) = &mut self.app else { return };
        match e {
            WindowEvent::CloseRequested => a.asks.push(Ask::Close),
            WindowEvent::Resized(s) => {
                let w = a.hwnd.clone().unwrap();
                let (max, full) = (w.win.is_maximized(), w.win.fullscreen().is_some());
                if (a.maximized, a.fullscreen) != (max, full) { (a.maximized, a.fullscreen) = (max, full); a.layout(); }
                a.resize(s.width as f32, s.height as f32);
                look(a, &w);
                a.dirty = true;
            }
            WindowEvent::ScaleFactorChanged { scale_factor, .. } => { a.dpi = scale_factor as f32; let c = a.cfg.clone(); a.apply(Some(&c)); }
            WindowEvent::Focused(on) => a.focus(on),
            WindowEvent::ModifiersChanged(m) => { let s = m.state(); a.mods = Mods { ctrl: s.control_key(), shift: s.shift_key(), alt: s.alt_key() }; self.meta = s.super_key(); a.dirty = true; self.pointer(); }
            WindowEvent::KeyboardInput { event, is_synthetic: false, .. } => self.key(event),
            WindowEvent::Ime(Ime::Commit(s)) => { a.preedit.clear(); a.text_input(&s); }
            WindowEvent::Ime(Ime::Preedit(s, _)) => { a.preedit = s; a.dirty = true; }
            WindowEvent::Ime(Ime::Disabled) => { a.preedit.clear(); a.dirty = true; }
            WindowEvent::CursorMoved { position: p, .. } => { a.moved(p.x as f32, p.y as f32); self.pointer(); }
            WindowEvent::CursorLeft { .. } => if a.drag == Drag::None { a.mouse = (-1.0, -1.0); a.dirty = true; self.icon = None; },
            WindowEvent::MouseInput { state, button, .. } => self.button(state == ElementState::Pressed, button),
            WindowEvent::MouseWheel { delta, .. } => {
                let (x, y) = a.mouse;
                let n = match delta { MouseScrollDelta::LineDelta(_, n) => n, MouseScrollDelta::PixelDelta(p) => p.y as f32 / a.fonts.cell.1 as f32 / a.cfg.scroll_lines };
                if n != 0.0 { a.wheel(x, y, n); }
            }
            WindowEvent::DroppedFile(p) => { let s = quote(p.to_string_lossy().into_owned()); a.paste(&s); }
            _ => {}
        }
    }
    /// Окно убираем, пока живо соединение с композитором.
    fn exiting(&mut self, _: &ActiveEventLoop) { if let Some(a) = &mut self.app { a.tabs.clear(); } self.app = None; }
    fn about_to_wait(&mut self, el: &ActiveEventLoop) {
        self.asks(el);
        let Some(a) = &self.app else { return };
        let now = Instant::now();
        self.wake = match a.next_frame() {
            _ if a.tabs.is_empty() => None,
            // Программа просила не показывать недорисованное (режим 2026)
            Some(Duration::ZERO) if a.synced() => Some(now + Duration::from_millis(5)),
            Some(Duration::ZERO) => { a.hwnd.as_ref().unwrap().win.request_redraw(); None }
            d => d.map(|d| now + d),
        };
        el.set_control_flow(ControlFlow::WaitUntil(self.wake.map_or(self.tick, |w| w.min(self.tick))));
    }
}

pub fn run(cfg: Config, bad: Vec<String>, command: Option<String>, dir: Option<String>) -> Result<()> {
    let el = EventLoop::<Msg>::with_user_event().build().map_err(|e| format!("нет ни Wayland, ни X11: {e}"))?;
    let mut h = Host { start: Some((cfg, bad, command, dir)), proxy: el.create_proxy(), app: None, meta: false, title: String::new(), icon: None, bar_click: None, wake: None, tick: Instant::now() + Duration::from_secs(1), seen: vec![], error: None };
    let r = el.run_app(&mut h).map_err(text);
    match h.error { Some(e) => Err(e), None => r }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn names() {
        let h = home().unwrap();
        assert_eq!([expand("~/a b"), expand("$HOME/x$"), expand("${HOME}y"), expand("$NOPE_X/z ~"), expand("${")], [format!("{h}/a b"), format!("{h}/x$"), format!("{h}y"), "$NOPE_X/z ~".into(), "${".into()]);
        assert_eq!([quote("a-b".into()), quote("a b".into()), quote("it's".into()), quote("".into())], ["a-b", "'a b'", "'it'\\''s'", "''"]);
        assert!(!shells().is_empty());
        assert_eq!([control(67), control(32), control(112)], [Some(3), Some(0), None]);
    }
}
