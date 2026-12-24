//! Состояние окна: вкладки, ввод, рисование терминала. Работает и без окна, для проверок.
use crate::config::{self, Config, Profile, Theme};
use crate::font::{Fonts, Part, Shaped, Spec};
use crate::gfx::*;
use crate::pty::{self, Handle, Pty};
use crate::term::*;
use crate::ui::{Hot, Panel};
use crate::vt::Parser;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering::*};
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};
use windows::Win32::Foundation::*;
use windows::Win32::UI::WindowsAndMessaging::*;

pub const WM_OUTPUT: u32 = WM_APP + 1;
pub const WM_EXITED: u32 = WM_APP + 2;

pub struct Shared { pub term: Mutex<Term>, want: AtomicBool, posted: AtomicBool, hwnd: isize, pub bytes: AtomicU64 }
impl Shared {
    /// Блокировка для окна: читающий поток уступает, иначе при потоке вывода окно голодает.
    pub fn lock(&self) -> MutexGuard<'_, Term> {
        self.want.store(true, SeqCst);
        let g = self.term.lock().unwrap();
        self.want.store(false, SeqCst);
        g
    }
}
#[derive(Clone, Copy, PartialEq, Debug)]
pub struct Sel { pub a: (i64, usize), pub b: (i64, usize), pub block: bool }
impl Sel { pub fn order(&self) -> ((i64, usize), (i64, usize)) { if self.a <= self.b { (self.a, self.b) } else { (self.b, self.a) } } }

pub struct Tab {
    pub uid: u64,
    pub sh: Arc<Shared>,
    pub pty: Pty,
    pub profile: Profile,
    pub title: String,
    pub scroll: f32, // строк от низа
    pub pos: f32,    // то же, с анимацией
    seen_top: i64,
    pub sel: Option<Sel>,
    pub exited: Option<u32>,
    pub progress: (u8, u8),
    pub alert: bool,
    pub x: f32,
    pub w: f32,
}
pub struct Search { pub query: String, pub hits: Vec<(i64, usize, usize)>, pub at: usize, seen: u64 }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Drag { None, Select, Report(u8), Scrollbar(f32), Tab(u64, f32, bool), Slider(usize, Rect), Pick(usize, Rect, bool) }
#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub struct Mods { pub ctrl: bool, pub shift: bool, pub alt: bool }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Btn { Left, Right, Middle }
/// Просьбы к окну: сам App о Win32-окне почти ничего не знает.
#[derive(Clone, PartialEq, Debug)]
pub enum Ask { Close, Minimize, Maximize, Fullscreen, NewWindow, Look, Beep, Open(String), Progress(u8, u8) }

pub struct App {
    pub hwnd: Option<HWND>,
    pub gfx: Gfx,
    pub fonts: Fonts,
    ui_cache: HashMap<(String, u32, u8), Rc<(Vec<Shaped>, f32)>>,
    pub cfg: Config,
    pub themes: Vec<Theme>,
    pub theme: Theme,
    pub tabs: Vec<Tab>,
    pub active: usize,
    pub size: (f32, f32),
    pub dpi: f32,
    pub focused: bool,
    pub maximized: bool,
    pub fullscreen: bool,
    pub live_blur: bool, // под окном сейчас настоящий блюр от DWM
    pub origin: (f32, f32), // положение клиентской области на мониторе, для блюра обоев
    pub mouse: (f32, f32),
    pub mods: Mods,
    pub drag: Drag,
    click: (Instant, f32, f32, u8),
    pub hot: Vec<(Rect, Hot)>,
    pub panel: Panel,
    pub island: f32, // выезд кнопок окна без полосы вкладок
    select_step: Instant,
    pub menu: Option<f32>, // раскрытие меню 0..1
    pub search: Option<Search>,
    pub paste_ask: Option<String>,
    pub asks: Vec<Ask>,
    pub profiles: Vec<Profile>,
    posts: Vec<Post>,
    pub shader_errors: HashMap<String, String>,
    pub notes: Vec<(String, Instant)>,
    pub dirty: bool,
    pub animating: bool,
    // Мышь для шейдеров
    pub held: bool,
    just_clicked: bool,
    sh_mouse: [f32; 4],
    clicks: [[f32; 4]; 4],
    trail: [[f32; 4]; 32],
    last: Instant,
    start: Instant,
    pub activity: Instant,
    flash: Option<Instant>,
    pub scroll_seen: Instant,
    corners: Option<([[f32; 2]; 4], u64)>,
    cursor_now: [f32; 4],
    cursor_prev: [f32; 4],
    cursor_at: f32,
    frames: u64,
    hover_link: Option<(i64, usize, usize, String)>,
    clip: Option<String>, // буфер обмена для работы без окна
    pub save_at: Option<Instant>,
    pub theme_unsaved: Option<String>,
    image_key: (String, u32),
    wall_key: (String, u32),
    pub wallpaper_path: String,
    report_cell: (usize, usize),
    wheel: f32,
}

fn ease(from: f32, to: f32, dt: f32, time: f32) -> f32 {
    if time <= 0.0 || (to - from).abs() < 0.002 { return to; }
    from + (to - from) * (1.0 - (-dt * 4.0 / (time / 1000.0)).exp())
}
pub fn hex(s: &str) -> Option<u32> { parse_color(s) }

impl App {
    pub fn new(hwnd: Option<HWND>, cfg: Config, w: u32, h: u32, dpi: f32) -> windows::core::Result<App> {
        let themes = config::themes();
        let gfx = Gfx::new(hwnd, w, h)?;
        let fonts = Fonts::new(spec(&cfg, dpi))?;
        let now = Instant::now();
        let mut a = App {
            hwnd, gfx, fonts, ui_cache: HashMap::new(), theme: themes[0].clone(), themes, cfg, tabs: vec![], active: 0, size: (w as f32, h as f32), dpi, focused: true, maximized: false, fullscreen: false,
            live_blur: false, origin: (0.0, 0.0), mouse: (-1.0, -1.0), mods: Mods::default(), drag: Drag::None, click: (now, 0.0, 0.0, 0), hot: vec![], panel: Panel::default(), island: 0.0, select_step: now, menu: None, search: None, paste_ask: None,
            asks: vec![], profiles: vec![], posts: vec![], shader_errors: HashMap::new(), notes: vec![], dirty: true, animating: false, held: false, just_clicked: false, sh_mouse: [0.0; 4], clicks: [[0.0, 0.0, -100.0, 0.0]; 4], trail: [[0.0, 0.0, -100.0, 0.0]; 32], last: now, start: now, activity: now, flash: None, scroll_seen: now - Duration::from_secs(9),
            corners: None, cursor_now: [0.0; 4], cursor_prev: [0.0; 4], cursor_at: 0.0, frames: 0, hover_link: None, clip: None, save_at: None, theme_unsaved: None, image_key: Default::default(), wall_key: Default::default(), wallpaper_path: String::new(), report_cell: (0, 0), wheel: 0.0,
        };
        a.apply(None);
        Ok(a)
    }
    pub fn px(&self, v: f32) -> f32 { (v * self.dpi).round() }

    // ---- настройки

    /// Применяет cfg; old: прежние настройки, чтобы не пересоздавать лишнее.
    pub fn apply(&mut self, old: Option<&Config>) {
        let t = self.themes.iter().find(|t| t.name == self.cfg.theme).unwrap_or(&self.themes[0]).clone();
        self.theme = t;
        for (s, f) in [(&self.cfg.background, 0), (&self.cfg.foreground, 1), (&self.cfg.cursor_color, 2), (&self.cfg.selection_color, 3)] {
            if let Some(c) = hex(s) { *[&mut self.theme.bg, &mut self.theme.fg, &mut self.theme.cursor, &mut self.theme.selection][f] = c; }
        }
        let s = spec(&self.cfg, self.dpi);
        if s != self.fonts.spec { self.fonts.set(s); self.gfx.forget_glyphs(); self.ui_cache.clear(); }
        self.gfx.contrast = self.cfg.text_contrast;
        self.profiles = profiles(&self.cfg);
        if old.is_none_or(|o| o.shaders != self.cfg.shaders) { self.load_shaders(); }
        self.load_images();
        let table = self.theme.table();
        for t in &self.tabs { let mut m = t.sh.lock(); m.theme = table.clone(); m.history = self.cfg.history as usize; }
        self.layout();
        self.asks.push(Ask::Look);
        self.dirty = true;
    }
    pub fn load_shaders(&mut self) {
        self.shader_errors.clear();
        self.posts.clear();
        for n in &self.cfg.shaders {
            let r = std::fs::read_to_string(config::dir().join("shaders").join(n)).map_err(|e| e.to_string()).and_then(|s| self.gfx.post(&s));
            match r { Ok(p) => self.posts.push(p), Err(e) => { self.shader_errors.insert(n.clone(), e); } }
        }
        self.dirty = true;
    }
    fn load_images(&mut self) {
        let k = (self.cfg.image.trim_matches('"').to_string(), self.px(self.cfg.image_blur) as u32);
        if k != self.image_key {
            self.gfx.background = self.picture(&k.0, k.1 as f32);
            self.image_key = k;
        }
        // Без dwmx живого блюра нет: размываем обои своим Kawase и двигаем их вместе с окном
        let want = self.cfg.blur == "kawase" && !self.live_blur && self.cfg.opacity < 1.0;
        let k = if want { (self.wallpaper_path.clone(), self.cfg.blur_radius as u32) } else { Default::default() };
        if k != self.wall_key {
            self.gfx.wallpaper = self.picture(&k.0, k.1 as f32);
            self.wall_key = k;
        }
    }
    fn picture(&self, path: &str, blur: f32) -> Option<(windows::Win32::Graphics::Direct3D11::ID3D11ShaderResourceView, u32, u32)> {
        if path.is_empty() { return None; }
        let img = crate::image::decode(&std::fs::read(path).ok()?)?;
        self.gfx.kawase(&img, blur * img.h as f32 / self.size.1.max(1.0)).ok()
    }
    pub fn changed(&mut self, old: Config) {
        if old == self.cfg { return; }
        self.apply(Some(&old));
        self.save_at = Some(Instant::now() + Duration::from_millis(400));
    }
    /// Пишет на диск то, что ещё не записано.
    pub fn flush(&mut self) {
        if self.save_at.take().is_none() || self.hwnd.is_none() && std::env::var_os("ISKRA_CONFIG_DIR").is_none() { return; }
        if let Err(e) = self.cfg.save() { self.note(format!("Не удалось сохранить настройки: {e}")); }
        if let Some(n) = self.theme_unsaved.take() {
            if let Some(Err(e)) = self.themes.iter_mut().find(|t| t.own && t.name == n).map(|t| t.save()) { self.note(format!("Не удалось сохранить тему: {e}")); }
        }
    }
    pub fn save_soon(&mut self) { self.save_at = Some(Instant::now() + Duration::from_millis(400)); }
    pub fn reload(&mut self) {
        let (c, bad) = Config::load();
        for b in bad { self.note(b); }
        self.themes = config::themes();
        let old = std::mem::replace(&mut self.cfg, c);
        self.apply(Some(&old));
    }
    pub fn note(&mut self, s: impl Into<String>) { self.notes.push((s.into(), Instant::now())); self.dirty = true; }

    // ---- вкладки

    pub fn open(&mut self, p: Profile, cwd: Option<String>) {
        static UID: AtomicU64 = AtomicU64::new(1);
        let (cols, rows) = self.grid(self.tabs.len() + 1);
        let cwd = cwd.filter(|d| !d.is_empty()).or(Some(expand(&p.dir)).filter(|d| !d.is_empty())).or(std::env::var("USERPROFILE").ok());
        let pty = match Pty::spawn(&expand(&p.command), cwd.as_deref(), cols as u16, rows as u16) { Ok(p) => p, Err(e) => { self.note(format!("Не удалось запустить «{}»: {}", p.command, e.message())); return; } };
        let mut term = Term::new(cols, rows, self.cfg.history as usize);
        term.theme = self.theme.table();
        term.cwd = cwd;
        term.writer = Some(pty.writer.clone());
        let sh = Arc::new(Shared { term: Mutex::new(term), want: AtomicBool::new(false), posted: AtomicBool::new(false), hwnd: self.hwnd.map_or(0, |h| h.0 as isize), bytes: AtomicU64::new(0) });
        let uid = UID.fetch_add(1, SeqCst);
        reader(sh.clone(), pty.output, pty.process, uid);
        let at = if self.tabs.is_empty() { 0 } else { self.active + 1 };
        let x = self.tabs.get(self.active).map_or(0.0, |t| t.x + t.w);
        self.tabs.insert(at, Tab { uid, sh, pty, title: p.name.clone(), profile: p, scroll: 0.0, pos: 0.0, seen_top: 0, sel: None, exited: None, progress: (0, 0), alert: false, x, w: if self.cfg.animations { 0.0 } else { -1.0 } });
        self.go(at);
        self.layout();
    }
    pub fn open_default(&mut self) {
        let p = self.profiles.iter().find(|p| p.name == self.cfg.profile).or(self.profiles.first()).cloned();
        if let Some(p) = p { let d = self.cwd_for(&p); self.open(p, d); }
    }
    fn cwd_for(&self, p: &Profile) -> Option<String> {
        let t = self.tabs.get(self.active)?;
        // Папку текущей вкладки знаем, только если оболочка её сообщает
        if t.profile.name == p.name { t.sh.lock().cwd.clone() } else { None }
    }
    pub fn go(&mut self, i: usize) {
        if i >= self.tabs.len() { return; }
        if i != self.active && self.tabs.get(self.active).is_some() { self.report_focus(false); }
        self.active = i;
        self.tabs[i].alert = false;
        self.corners = None;
        self.search = None;
        self.hover_link = None;
        self.report_focus(self.focused);
        self.dirty = true;
    }
    pub fn close(&mut self, i: usize) {
        if i >= self.tabs.len() { return; }
        self.tabs.remove(i);
        if self.tabs.is_empty() { self.asks.push(Ask::Close); return; }
        let n = if i < self.active || self.active >= self.tabs.len() { self.active.saturating_sub(1) } else { self.active };
        self.active = n;
        self.go(n);
        self.layout();
    }
    fn report_focus(&self, on: bool) {
        if let Some(t) = self.tabs.get(self.active) { if t.sh.lock().modes.focus { t.pty.write(if on { b"\x1b[I" } else { b"\x1b[O" }); } }
    }
    pub fn focus(&mut self, on: bool) { self.focused = on; self.report_focus(on); self.activity = Instant::now(); self.dirty = true; }

    // ---- геометрия

    pub fn bar_height(&self, tabs: usize) -> f32 {
        let show = !self.fullscreen && match self.cfg.tab_bar.as_str() { "always" => true, "multiple" => tabs > 1, _ => false };
        if show { self.px(self.cfg.tab_height) } else { 0.0 }
    }
    pub fn term_rect(&self, tabs: usize) -> Rect {
        let (px, py, bar) = (self.px(self.cfg.padding_x), self.px(self.cfg.padding_y), self.bar_height(tabs));
        Rect::new(px, bar + py, self.size.0 - 2.0 * px, self.size.1 - bar - 2.0 * py)
    }
    fn grid(&self, tabs: usize) -> (usize, usize) {
        let r = self.term_rect(tabs);
        ((r.w / self.fonts.cell.0 as f32).max(2.0) as usize, (r.h / self.fonts.cell.1 as f32).max(1.0) as usize)
    }
    pub fn layout(&mut self) {
        let (c, r) = self.grid(self.tabs.len());
        for t in &mut self.tabs {
            let mut m = t.sh.lock();
            if (m.cols, m.rows) != (c, r) { m.resize(c, r); t.pty.resize(c as u16, r as u16); t.sel = None; }
        }
        self.dirty = true;
    }
    pub fn resize(&mut self, w: f32, h: f32) {
        if (w, h) == self.size { return; }
        self.size = (w, h);
        let _ = self.gfx.resize(w as u32, h as u32);
        self.corners = None;
        self.layout();
    }
    /// Клетка под точкой: абсолютная строка, столбец, правая ли половина.
    fn cell_at(&self, x: f32, y: f32) -> (i64, usize, bool) {
        let (r, t) = (self.term_rect(self.tabs.len()), &self.tabs[self.active]);
        let m = t.sh.lock();
        let (cw, ch) = (self.fonts.cell.0 as f32, self.fonts.cell.1 as f32);
        let fx = ((x - r.x) / cw).max(0.0);
        let line = m.screen_top() + ((((y - r.y) / ch).clamp(0.0, m.rows as f32 - 0.01)) - t.pos).floor() as i64;
        (line.clamp(m.screen().base, m.screen_top() + m.rows as i64 - 1), (fx as usize).min(m.cols - 1), fx.fract() > 0.5 || fx >= m.cols as f32)
    }

    // ---- события

    pub fn output(&mut self) {
        let mut asks = vec![];
        let (mut copy, mut bell) = (None, false);
        let active = self.active;
        for (i, t) in self.tabs.iter_mut().enumerate() {
            t.sh.posted.store(false, SeqCst);
            let mut m = t.sh.lock();
            let ev = std::mem::take(&mut m.events);
            let top = m.screen_top();
            // Прокрученный вид стоит на месте, пока снизу прибывают строки
            if t.scroll > 0.0 { let d = (top - t.seen_top) as f32; t.scroll += d; t.pos += d; }
            t.seen_top = top;
            let max = m.top_index() as f32;
            t.scroll = t.scroll.clamp(0.0, max);
            t.pos = t.pos.clamp(0.0, max);
            if m.is_alt() && t.scroll > 0.0 { (t.scroll, t.pos) = (0.0, 0.0); }
            if let Some(s) = t.sel { if s.order().0.0 < m.screen().base { t.sel = None; } }
            drop(m);
            for e in ev {
                match e {
                    Event::Title(s) => t.title = if s.trim().is_empty() { t.profile.name.clone() } else { s },
                    Event::Bell => { bell |= i == active; t.alert |= i != active; }
                    Event::Copy(s) => copy = Some(s),
                    Event::Progress(a, b) => { t.progress = (a, b); if i == active { asks.push(Ask::Progress(a, b)); } }
                }
            }
        }
        self.asks.extend(asks);
        if let Some(s) = copy { self.set_clip(&s); }
        if bell { match self.cfg.bell.as_str() { "flash" => self.flash = Some(Instant::now()), "sound" => self.asks.push(Ask::Beep), _ => {} } }
        self.dirty = true;
    }
    pub fn exited(&mut self, uid: u64, code: u32) {
        self.output();
        let Some(i) = self.tabs.iter().position(|t| t.uid == uid) else { return };
        if code == 0 || code == 0xC000013A { self.close(i); return; }
        self.tabs[i].exited = Some(code);
        let s = format!("\r\n\x1b[0;2m[процесс завершился с кодом {code}: Enter запустит заново, Ctrl+D закроет вкладку]\x1b[0m");
        Parser::default().feed(s.as_bytes(), &mut *self.tabs[i].sh.lock());
        self.dirty = true;
    }
    pub fn write(&mut self, b: &[u8]) {
        let anim = self.cfg.animations;
        if let Some(t) = self.tabs.get_mut(self.active) {
            t.pty.write(b);
            t.scroll = 0.0;
            if !anim { t.pos = 0.0; }
        }
        self.activity = Instant::now();
    }
    /// Нажатие: vk и скан-код, chars: что дала раскладка. Возвращает true, если клавиша поглощена.
    pub fn key(&mut self, vk: u16, scan: u16, chars: &[u16], ext: bool, repeat: u16, state: u32) -> bool {
        self.activity = Instant::now();
        self.dirty = true;
        let name = key_name(vk, self.mods);
        if self.paste_ask.is_some() {
            match vk { 13 => self.confirm_paste(true), 27 => self.confirm_paste(false), _ => {} }
            return true;
        }
        if let Some(a) = name.as_deref().and_then(|n| self.binding(n)) { if self.run(&a) { return true; } }
        if self.menu.is_some() && vk == 27 { self.menu = None; return true; }
        if self.panel.editing() && self.panel_key(vk, chars) { return true; }
        if self.panel.open && vk == 27 { self.panel.open = false; return true; }
        if self.search.is_some() && self.search_key(vk, chars) { return true; }
        let Some(t) = self.tabs.get_mut(self.active) else { return true };
        if t.exited.is_some() {
            let i = self.active;
            if vk == 13 { let p = t.profile.clone(); let d = t.sh.lock().cwd.clone(); self.open(p, d); self.close(i); } else if vk == b'D' as u16 && self.mods.ctrl { self.close(i); }
            return true;
        }
        if !matches!(vk, 16..=18 | 20 | 91 | 92 | 144) { t.sel = None; }
        let modes = t.sh.lock().modes.clone();
        let mut out = String::new();
        if modes.win32_input {
            for (i, &c) in (if chars.is_empty() { &[0][..] } else { chars }).iter().enumerate() {
                let (v, s) = if i == 0 { (vk, scan) } else { (0, 0) };
                out += &format!("\x1b[{v};{s};{c};1;{};{}_", state | if ext { 0x100 } else { 0 }, repeat.max(1));
            }
        } else { out = legacy(vk, chars, self.mods, &modes); }
        if matches!(vk, 16..=18 | 20 | 91 | 92 | 144 | 145) { t.pty.write(out.as_bytes()); } else { self.write(out.as_bytes()); }
        true
    }
    pub fn key_up(&mut self, vk: u16, scan: u16, ch: u16, ext: bool, state: u32) {
        if self.panel.editing() || self.search.is_some() || self.paste_ask.is_some() { return; }
        if let Some(t) = self.tabs.get(self.active) {
            if t.exited.is_none() && t.sh.lock().modes.win32_input { t.pty.write(format!("\x1b[{vk};{scan};{ch};0;{};1_", state | if ext { 0x100 } else { 0 }).as_bytes()); }
        }
    }
    /// Текст мимо клавиш: IME, эмодзи-панель, проверки.
    pub fn text_input(&mut self, s: &str) {
        self.dirty = true;
        let u: Vec<u16> = s.encode_utf16().collect();
        if self.panel.editing() && self.panel_key(0, &u) || self.search.is_some() && self.search_key(0, &u) { return; }
        self.write(s.as_bytes());
    }
    fn binding(&self, k: &str) -> Option<String> {
        if let Some(a) = self.cfg.keys.get(k) { return Some(a.clone()); }
        KEYS.iter().find(|x| x.0 == k).map(|x| x.1.to_string())
    }
    /// false: действие не к месту, клавиша уйдёт программе.
    pub fn run(&mut self, a: &str) -> bool {
        let (name, arg) = a.split_once(':').unwrap_or((a, ""));
        let n = arg.parse::<usize>().unwrap_or(1).max(1) - 1;
        let rows = self.tabs.get(self.active).map_or(1, |t| t.sh.lock().rows) as f32;
        let old = self.cfg.clone();
        let editing = self.panel.editing() || self.search.is_some();
        match name {
            "none" => return false,
            "new_tab" => if arg.is_empty() { self.open_default() } else if let Some(p) = self.profiles.get(n).cloned() { let d = self.cwd_for(&p); self.open(p, d) },
            "close_tab" => self.close(self.active),
            "next_tab" => self.go((self.active + 1) % self.tabs.len().max(1)),
            "prev_tab" => self.go((self.active + self.tabs.len().max(1) - 1) % self.tabs.len().max(1)),
            "tab" => self.go(if n == 8 { self.tabs.len().saturating_sub(1) } else { n }),
            "copy" => return self.copy(),
            "paste" => { if editing { return false; } if let Some(s) = self.get_clip() { self.paste(&s); } }
            "find" => { if self.search.is_none() { self.search = Some(Search { query: String::new(), hits: vec![], at: 0, seen: 0 }); } else { self.search = None; } }
            "settings" => { self.finish_edit(); self.panel.open = !self.panel.open; self.menu = None; }
            "fullscreen" => self.asks.push(Ask::Fullscreen),
            "font_up" => self.cfg.font_size = (self.cfg.font_size + 1.0).min(40.0),
            "font_down" => self.cfg.font_size = (self.cfg.font_size - 1.0).max(6.0),
            "font_reset" => self.cfg.font_size = Config::default().font_size,
            "scroll_up" => self.scroll_by(1.0),
            "scroll_down" => self.scroll_by(-1.0),
            "page_up" => self.scroll_by(rows - 1.0),
            "page_down" => self.scroll_by(1.0 - rows),
            "top" => self.scroll_by(1e9),
            "bottom" => self.scroll_by(-1e9),
            "prev_prompt" | "next_prompt" => self.prompt(name == "prev_prompt"),
            "select_all" => if let Some(t) = self.tabs.get_mut(self.active) { let m = t.sh.lock(); t.sel = Some(Sel { a: (m.screen().base, 0), b: (m.screen_top() + m.rows as i64 - 1, m.cols), block: false }); },
            "clear" => if let Some(t) = self.tabs.get(self.active) { Parser::default().feed(b"\x1b[3J", &mut *t.sh.lock()); t.pty.write(b"\x0c"); },
            "new_window" => self.asks.push(Ask::NewWindow),
            "text" => self.write(arg.replace("\\n", "\r").replace("\\e", "\x1b").as_bytes()),
            _ => { self.note(format!("Неизвестное действие «{a}»")); }
        }
        self.changed(old);
        self.dirty = true;
        true
    }
    fn prompt(&mut self, up: bool) {
        let Some(t) = self.tabs.get(self.active) else { return };
        let m = t.sh.lock();
        let view = m.screen_top() - t.scroll as i64;
        let (base, top) = (m.screen().base, m.screen_top());
        let hit = |l: &i64| m.line(*l).is_some_and(|r| r.prompt);
        let to = if up { (base..view).rev().find(hit) } else { (view + 1..=top).find(hit) };
        drop(m);
        if let Some(l) = to.or((!up).then_some(top)) { let d = (view - l) as f32; self.scroll_by(d); }
    }
    pub fn scroll_by(&mut self, d: f32) {
        let anim = self.cfg.animations && self.cfg.scroll_time > 0.0;
        if let Some(t) = self.tabs.get_mut(self.active) {
            let m = t.sh.lock();
            if m.is_alt() { return; }
            t.scroll = (t.scroll + d).round().clamp(0.0, m.top_index() as f32);
            t.seen_top = m.screen_top();
            if !anim { t.pos = t.scroll; }
        }
        self.scroll_seen = Instant::now();
        self.dirty = true;
    }

    // ---- буфер обмена

    pub fn set_clip(&mut self, s: &str) { if self.hwnd.is_some() { crate::win::set_clipboard(self.hwnd.unwrap(), s); } else { self.clip = Some(s.into()); } }
    pub fn get_clip(&self) -> Option<String> { match self.hwnd { Some(h) => crate::win::get_clipboard(h), None => self.clip.clone() } }
    pub fn selected(&self) -> Option<String> {
        let t = self.tabs.get(self.active)?;
        let s = t.sel?;
        let (a, b) = s.order();
        (a != b).then(|| t.sh.lock().text(a, b, s.block)).filter(|s| !s.is_empty())
    }
    pub fn copy(&mut self) -> bool {
        let Some(s) = self.selected() else { return false };
        self.set_clip(&s);
        self.tabs[self.active].sel = None;
        true
    }
    pub fn paste(&mut self, s: &str) {
        let bracketed = self.tabs.get(self.active).is_some_and(|t| t.sh.lock().modes.paste);
        let many = s.trim_end_matches(['\r', '\n']).contains('\n');
        if many && !bracketed && self.cfg.warn_paste { self.paste_ask = Some(s.into()); self.dirty = true; return; }
        self.paste_now(s);
    }
    pub fn confirm_paste(&mut self, yes: bool) { if let Some(s) = self.paste_ask.take() { if yes { self.paste_now(&s); } } self.dirty = true; }
    fn paste_now(&mut self, s: &str) {
        // Управляющие символы из буфера могли бы выполнить команду или закрыть скобки вставки
        let s: String = s.replace("\r\n", "\r").replace('\n', "\r").chars().filter(|&c| !c.is_control() || c == '\r' || c == '\t').collect();
        let b = self.tabs.get(self.active).is_some_and(|t| t.sh.lock().modes.paste);
        self.write(if b { format!("\x1b[200~{s}\x1b[201~") } else { s }.as_bytes());
    }

    // ---- поиск

    fn search_key(&mut self, vk: u16, chars: &[u16]) -> bool {
        let shift = self.mods.shift;
        let clip = if self.mods.ctrl && vk == b'V' as u16 || self.mods.shift && vk == 45 { self.get_clip() } else { None };
        let Some(s) = &mut self.search else { return false };
        match vk {
            27 => { self.search = None; return true; }
            13 | 38 | 40 => {
                if !s.hits.is_empty() { let n = s.hits.len(); s.at = if (vk == 13) != shift && vk != 40 || vk == 38 { (s.at + n - 1) % n } else { (s.at + 1) % n }; }
                self.show_hit();
                return true;
            }
            8 => { if self.mods.ctrl { s.query.clear(); } else { s.query.pop(); } }
            _ => {
                if let Some(c) = clip { s.query.push_str(c.lines().next().unwrap_or("")); }
                else {
                    let t: String = String::from_utf16_lossy(chars).chars().filter(|c| !c.is_control()).collect();
                    if t.is_empty() { return !self.mods.ctrl && !self.mods.alt && vk != 33 && vk != 34; }
                    s.query.push_str(&t);
                }
            }
        }
        s.seen = 0;
        self.find();
        if let Some(s) = &mut self.search { s.at = s.hits.len().saturating_sub(1); }
        self.show_hit();
        true
    }
    fn find(&mut self) {
        let Some(s) = &mut self.search else { return };
        let t = &self.tabs[self.active];
        let ver = t.sh.bytes.load(Relaxed) + 1;
        if s.seen == ver { return; }
        s.seen = ver;
        s.hits.clear();
        let low = |c: char| c.to_lowercase().next().unwrap_or(c);
        let q: Vec<char> = s.query.chars().map(low).collect();
        if q.is_empty() { return; }
        let m = t.sh.lock();
        for l in m.screen().base..m.screen_top() + m.rows as i64 {
            let c: Vec<(char, usize)> = m.chars(l).into_iter().map(|(c, x)| (low(c), x)).collect();
            let mut i = 0;
            while i + q.len() <= c.len() {
                if c[i..i + q.len()].iter().zip(&q).all(|(a, b)| a.0 == *b) { s.hits.push((l, c[i].1, c[i + q.len() - 1].1 + 1)); i += q.len(); } else { i += 1; }
            }
            if s.hits.len() > 20_000 { break; }
        }
        s.at = s.at.min(s.hits.len().saturating_sub(1));
    }
    pub fn step_hit(&mut self, back: bool) { self.search_key(if back { 38 } else { 40 }, &[]); }
    fn show_hit(&mut self) {
        let Some(&(l, ..)) = self.search.as_ref().and_then(|s| s.hits.get(s.at)) else { return };
        let t = &self.tabs[self.active];
        let (top, rows) = { let m = t.sh.lock(); (m.screen_top(), m.rows as i64) };
        let y = l - (top - t.scroll as i64);
        if y < 0 || y >= rows { let d = (top - l + rows / 2) as f32 - t.scroll; self.scroll_by(d); }
    }

    // ---- мышь

    fn mouse_report(&mut self, b: u8, x: f32, y: f32, down: bool) -> bool {
        let r = self.term_rect(self.tabs.len());
        let Some(t) = self.tabs.get(self.active) else { return false };
        let m = t.sh.lock();
        let c = (((x - r.x) / self.fonts.cell.0 as f32).max(0.0) as usize).min(m.cols - 1);
        let l = (((y - r.y) / self.fonts.cell.1 as f32).max(0.0) as usize).min(m.rows - 1);
        if b & 32 != 0 && self.report_cell == (c, l) { return true; }
        self.report_cell = (c, l);
        let b = b | if self.mods.shift { 4 } else { 0 } | if self.mods.alt { 8 } else { 0 } | if self.mods.ctrl { 16 } else { 0 };
        if m.modes.sgr_mouse { t.pty.write(format!("\x1b[<{b};{};{}{}", c + 1, l + 1, if down { 'M' } else { 'm' }).as_bytes()); }
        else if c < 223 && l < 223 { t.pty.write(&[27, b'[', b'M', 32 + if down { b } else { 3 }, 33 + c as u8, 33 + l as u8]); }
        true
    }
    fn mouse_mode(&self) -> Mouse { if self.mods.shift { return Mouse::Off; } self.tabs.get(self.active).map_or(Mouse::Off, |t| t.sh.lock().modes.mouse) }
    pub fn hot_at(&self, x: f32, y: f32) -> Option<(Rect, Hot)> { self.hot.iter().rev().find(|h| h.0.has(x, y)).cloned() }
    /// Точка пути указателя. Точки идут не чаще 12 мс, поэтому 32 штук хватает на 0.38 с при любой частоте мыши.
    fn track(&mut self, x: f32, y: f32) {
        let t = self.start.elapsed().as_secs_f32();
        let (a, b) = (self.trail[30], self.trail[31]);
        let joined = self.mouse.0 >= 0.0 && t - b[2] < 0.15;
        if joined && b[3] > 0.5 && b[2] - a[2] < 0.012 { self.trail[31] = [x, y, t, 1.0]; }
        else { self.trail.rotate_left(1); self.trail[31] = [x, y, t, joined as u32 as f32]; }
        if self.held { self.sh_mouse[0] = x; self.sh_mouse[1] = y; }
    }
    pub fn press(&mut self, x: f32, y: f32, b: Btn) {
        if b == Btn::Left {
            self.held = true;
            self.just_clicked = true;
            self.sh_mouse = [x, y, x, y];
            self.clicks.rotate_left(1);
            self.clicks[3] = [x, y, self.start.elapsed().as_secs_f32(), 0.0];
        }
        self.mouse = (x, y);
        self.dirty = true;
        let now = Instant::now();
        let same = now - self.click.0 < Duration::from_millis(400) && (x - self.click.1).abs() + (y - self.click.2).abs() < 6.0;
        self.click = (now, x, y, if same && b == Btn::Left { self.click.3 % 3 + 1 } else { 1 });
        if let Some((r, h)) = self.hot_at(x, y) { self.press_hot(r, h, b, x, y); return; }
        if self.menu.take().is_some() || self.tabs.is_empty() { return; }
        self.finish_edit();
        if self.mouse_mode() != Mouse::Off {
            let n = match b { Btn::Left => 0, Btn::Middle => 1, Btn::Right => 2 };
            self.mouse_report(n, x, y, true);
            self.drag = Drag::Report(n);
            return;
        }
        match b {
            Btn::Left => {
                if self.mods.ctrl { if let Some(u) = self.link_at(x, y) { self.asks.push(Ask::Open(u.3)); return; } }
                let (l, c, right) = self.cell_at(x, y);
                let n = self.click.3;
                let t = &mut self.tabs[self.active];
                let m = t.sh.lock();
                t.sel = Some(match n {
                    2 => { let (a, b) = word(&m, l, c); Sel { a: (l, a), b: (l, b), block: false } }
                    3 => {
                        let (mut a, mut b) = (l, l);
                        while m.line(a - 1).is_some_and(|r| r.wrapped) { a -= 1; }
                        while m.line(b).is_some_and(|r| r.wrapped) { b += 1; }
                        Sel { a: (a, 0), b: (b, m.cols), block: false }
                    }
                    _ => { let p = (l, c + right as usize); match t.sel { Some(s) if self.mods.shift => Sel { b: p, ..s }, _ => Sel { a: p, b: p, block: self.mods.alt } } }
                });
                drop(m);
                self.drag = if n == 1 { Drag::Select } else { Drag::None };
                if n > 1 && self.cfg.copy_on_select { if let Some(s) = self.selected() { self.set_clip(&s); } }
            }
            Btn::Right if self.cfg.right_click == "paste" => if !self.copy() { if let Some(s) = self.get_clip() { self.paste(&s); } },
            _ => {}
        }
    }
    pub fn moved(&mut self, x: f32, y: f32) {
        if (x, y) == self.mouse { return; }
        self.track(x, y);
        self.mouse = (x, y);
        match self.drag {
            Drag::Select => {
                let (l, c, right) = self.cell_at(x, y);
                if let Some(s) = &mut self.tabs[self.active].sel { s.b = (l, c + right as usize); }
            }
            Drag::Report(n) => if matches!(self.mouse_mode(), Mouse::Drag | Mouse::Move) { self.mouse_report(n | 32, x, y, true); },
            Drag::None => {
                if !self.tabs.is_empty() && self.hot_at(x, y).is_none() {
                    if self.mouse_mode() == Mouse::Move { self.mouse_report(35, x, y, true); }
                    let r = self.term_rect(self.tabs.len());
                    if x > self.size.0 - self.px(18.0).max(r.x) { self.scroll_seen = Instant::now(); }
                }
            }
            _ => self.drag_ui(x, y),
        }
        self.hover_link = if self.mods.ctrl && !self.tabs.is_empty() && self.hot_at(x, y).is_none() { self.link_at(x, y) } else { None };
        self.dirty = true;
    }
    pub fn release(&mut self, x: f32, y: f32, b: Btn) {
        if b == Btn::Left { self.held = false; }
        match std::mem::replace(&mut self.drag, Drag::None) {
            Drag::Report(n) => { self.mouse_report(n, x, y, false); }
            Drag::Select => {
                if self.tabs.get(self.active).and_then(|t| t.sel).is_some_and(|s| s.a == s.b) { self.tabs[self.active].sel = None; }
                else if self.cfg.copy_on_select && b == Btn::Left { if let Some(s) = self.selected() { self.set_clip(&s); } }
            }
            _ => {}
        }
        self.dirty = true;
    }
    pub fn wheel(&mut self, x: f32, y: f32, notches: f32) {
        self.mouse = (x, y);
        self.dirty = true;
        if self.wheel_ui(x, y, notches) { return; }
        if self.mods.ctrl { self.run(if notches > 0.0 { "font_up" } else { "font_down" }); return; }
        self.wheel += notches * self.cfg.scroll_lines;
        let n = self.wheel.trunc();
        self.wheel -= n;
        if n == 0.0 || self.tabs.is_empty() { return; }
        if self.mouse_mode() != Mouse::Off {
            for _ in 0..(n.abs() / self.cfg.scroll_lines).ceil() as usize { self.mouse_report(if n > 0.0 { 64 } else { 65 }, x, y, true); }
            return;
        }
        let (alt, send, app) = { let m = self.tabs[self.active].sh.lock(); (m.is_alt(), m.modes.alt_scroll, m.modes.app_cursor) };
        if alt {
            // Полноэкранные программы без поддержки мыши получают стрелки
            if send { for _ in 0..n.abs() as usize { self.tabs[self.active].pty.write(match (n > 0.0, app) { (true, true) => b"\x1bOA", (true, _) => b"\x1b[A", (_, true) => b"\x1bOB", _ => b"\x1b[B" }); } }
            return;
        }
        self.scroll_by(n);
    }
    fn link_at(&self, x: f32, y: f32) -> Option<(i64, usize, usize, String)> {
        let (l, c, _) = self.cell_at(x, y);
        let m = self.tabs[self.active].sh.lock();
        let r = m.line(l)?;
        let id = r.cells.get(c)?.link;
        if id != 0 {
            let a = (0..=c).rev().take_while(|&i| r.cells[i].link == id).last()?;
            let b = (c..r.cells.len()).take_while(|&i| r.cells[i].link == id).last()? + 1;
            return Some((l, a, b, m.links.get(id as usize - 1)?.clone())).filter(|u| safe_link(&u.3));
        }
        let ch = m.chars(l);
        let s: String = ch.iter().map(|c| c.0).collect();
        for p in ["https://", "http://"] {
            for (at, _) in s.match_indices(p) {
                let from = s[..at].chars().count();
                let mut u: String = s[at..].chars().take_while(|c| !c.is_whitespace() && !"\"'<>`│|".contains(*c)).collect();
                while u.ends_with(['.', ',', ';', ':', '!', '?']) || u.ends_with(')') && !u.contains('(') || u.ends_with(']') && !u.contains('[') { u.pop(); }
                let (a, b) = (ch[from].1, ch[from + u.chars().count() - 1].1 + 1);
                if (a..b).contains(&c) { return Some((l, a, b, u)); }
            }
        }
        None
    }

    // ---- кадр

    /// Когда нужен следующий кадр: None, если ждать событий.
    pub fn next_frame(&self) -> Option<Duration> {
        if self.dirty || self.animating { return Some(Duration::ZERO); }
        let mut t: Option<Duration> = self.save_at.map(|s| s.saturating_duration_since(Instant::now()));
        let mut add = |d: Duration| t = Some(t.map_or(d, |x| x.min(d)));
        if !self.posts.is_empty() && self.cfg.shader_animate { add(Duration::from_secs_f32(1.0 / self.cfg.shader_fps).saturating_sub(self.last.elapsed())); }
        if let Some(d) = self.blink().1 { add(d); }
        if !self.notes.is_empty() { add(Duration::from_millis(500)); }
        if let Some(d) = self.scrollbar_wait() { add(d); }
        t
    }
    /// Видимость курсора и время до её смены.
    fn blink(&self) -> (f32, Option<Duration>) {
        let on = self.tabs.get(self.active).and_then(|t| t.sh.lock().cursor.map(|c| c.1)).unwrap_or(true) && self.cfg.cursor_blink;
        let since = self.activity.elapsed().as_secs_f32();
        // Через 30 секунд без ввода курсор замирает, чтобы не будить видеокарту
        if !on || !self.focused || since > 30.0 { return (1.0, None); }
        let p = self.cfg.cursor_period / 1000.0;
        let t = since % p;
        if self.cfg.cursor_fade && self.cfg.animations {
            let f = 0.16f32.min(p / 4.0);
            let half = p / 2.0;
            let a = if t < half - f { 1.0 } else if t < half { (half - t) / f } else if t < p - f { 0.0 } else { (t - p + f) / f };
            let wait = if t < half - f { half - f - t } else if t >= half && t < p - f { p - f - t } else { 0.015 }; // само угасание идёт на 60 кадрах
            return (a * a * (3.0 - 2.0 * a), Some(Duration::from_secs_f32(wait)));
        }
        (if t < p / 2.0 { 1.0 } else { 0.0 }, Some(Duration::from_secs_f32(p / 2.0 - t % (p / 2.0) + 0.001)))
    }
    pub fn synced(&self) -> bool { self.tabs.get(self.active).is_some_and(|t| t.sh.lock().sync.is_some_and(|s| s.elapsed() < Duration::from_millis(150))) }
    pub fn anim(&mut self, from: f32, to: f32, dt: f32) -> f32 {
        let v = ease(from, to, dt, if self.cfg.animations { self.cfg.ui_time } else { 0.0 });
        if v != to { self.animating = true; }
        v
    }
    pub fn ui_text(&mut self, s: &str, size: f32, bold: bool, icon: bool) -> Rc<(Vec<Shaped>, f32)> {
        let k = (s.to_string(), (size * self.dpi * 64.0) as u32, bold as u8 | (icon as u8) << 1);
        if let Some(r) = self.ui_cache.get(&k) { return r.clone(); }
        if self.ui_cache.len() > 3000 { self.ui_cache.clear(); }
        let r = Rc::new(self.fonts.ui(s, size * self.dpi, bold, icon));
        self.ui_cache.insert(k, r.clone());
        r
    }
    pub fn draw(&mut self) -> windows::core::Result<()> {
        let now = Instant::now();
        let dt = (now - self.last).as_secs_f32().min(0.1);
        self.last = now;
        self.dirty = false;
        self.animating = false;
        if self.save_at.is_some_and(|t| now >= t) { self.flush(); }
        self.gfx.begin();
        let (mut l, mut ui) = (List::new(), List::new());
        self.draw_back(&mut l);
        if !self.tabs.is_empty() { self.draw_term(&mut l, dt); }
        self.draw_ui(&mut ui, dt);
        self.frames += 1;
        let time = (now - self.start).as_secs_f32();
        // z > 0, пока кнопка нажата; w > 0 только в кадре нажатия
        let m = self.sh_mouse;
        let mouse = [m[0], m[1], if self.held { m[2] } else { -m[2] }, if self.just_clicked { m[3] } else { -m[3] }];
        self.just_clicked = false;
        let p = PostParams {
            time, scale: self.dpi, resolution: [self.size.0, self.size.1], background: rgba(self.theme.bg, 1.0), cursor: self.cursor_now, prev_cursor: self.cursor_prev, cursor_color: rgba(self.theme.cursor, 1.0),
            cursor_time: self.cursor_at, focus: self.focused as u32 as f32, frame: self.frames as f32, delta: dt,
            mouse, clicks: self.clicks, trail: self.trail,
        };
        self.gfx.render(&l, &ui, &self.posts, &p)
    }
    fn draw_back(&mut self, l: &mut List) {
        let full = Rect::new(0.0, 0.0, self.size.0, self.size.1);
        let mut a = self.cfg.opacity;
        if !self.focused { a *= self.cfg.opacity_inactive; }
        if let Some((_, w, h)) = &self.gfx.wallpaper {
            // Обои стоят на мониторе, окно по ним ездит
            let (mw, mh) = crate::win::monitor_size(self.hwnd).unwrap_or(self.size);
            let k = (mw / *w as f32).max(mh / *h as f32);
            let (sw, sh) = (*w as f32 * k, *h as f32 * k);
            l.image(full, [(self.origin.0 + (sw - mw) / 2.0) / sw, (self.origin.1 + (sh - mh) / 2.0) / sh, full.w / sw, full.h / sh], Tex::Wallpaper, 1.0);
        }
        l.rect(full, rgba(self.theme.bg, a));
        if let Some((_, w, h)) = &self.gfx.background {
            let (kx, ky) = (full.w / *w as f32, full.h / *h as f32);
            let o = self.cfg.image_opacity;
            match self.cfg.image_fit.as_str() {
                "stretch" => l.image(full, [0.0, 0.0, 1.0, 1.0], Tex::Background, o),
                "contain" => { let k = kx.min(ky); let (w, h) = (*w as f32 * k, *h as f32 * k); l.image(Rect::new((full.w - w) / 2.0, (full.h - h) / 2.0, w, h), [0.0, 0.0, 1.0, 1.0], Tex::Background, o) }
                _ => { let k = kx.max(ky); let (u, v) = (kx / k, ky / k); l.image(full, [(1.0 - u) / 2.0, (1.0 - v) / 2.0, u, v], Tex::Background, o) }
            }
        }
    }
    fn draw_term(&mut self, l: &mut List, dt: f32) {
        self.find();
        let area = self.term_rect(self.tabs.len());
        // Выделение, вытянутое за край, прокручивает историю
        if self.drag == Drag::Select {
            let y = self.mouse.1;
            let d = if y < area.y { 1.0 } else if y > area.y + area.h { -1.0 } else { 0.0 };
            if d != 0.0 {
                if self.select_step.elapsed() > Duration::from_millis(35) {
                    self.select_step = Instant::now();
                    self.scroll_by(d);
                    let (l, c, right) = self.cell_at(self.mouse.0, y);
                    if let Some(s) = &mut self.tabs[self.active].sel { s.b = (l, c + right as usize); }
                }
                self.animating = true;
            }
        }
        let (cw, ch) = (self.fonts.cell.0 as f32, self.fonts.cell.1 as f32);
        let (blink, _) = self.blink();
        let anim = self.cfg.animations;
        let t = &mut self.tabs[self.active];
        t.pos = ease(t.pos, t.scroll, dt, if anim { self.cfg.scroll_time } else { 0.0 });
        if t.pos != t.scroll { self.animating = true; self.scroll_seen = Instant::now(); }
        let (pos, uid, sel, exited) = (t.pos, t.uid, t.sel, t.exited.is_some());
        let sh = t.sh.clone();
        let m = sh.lock();
        let mut pal = self.theme.table();
        for (&k, &c) in &m.palette { if let Some(p) = pal.get_mut(k) { *p = c; } }
        let (fg0, bg0, cur0) = (pal[256], pal[257], pal[258]);
        if m.palette.contains_key(&257) { l.rect(Rect::new(0.0, area.y - self.cfg.padding_y * self.dpi, self.size.0, self.size.1), rgba(bg0, self.cfg.opacity)); }
        let bright = self.cfg.bold_bright;
        let color = |c: Color, d: u32| match c >> 24 { 0 => d, 1 => pal[(c & 255) as usize], _ => c & 0xffffff };
        let rev = m.modes.reverse;
        let look = |c: &Cell| -> (u32, u32, bool) {
            let f = if bright && c.flags & BOLD != 0 && c.fg >> 24 == 1 && c.fg & 255 < 8 { c.fg + 8 } else { c.fg };
            let (mut f, mut b) = (color(f, fg0), color(c.bg, bg0));
            let mut plain = c.bg == 0;
            if (c.flags & INVERSE != 0) != rev { std::mem::swap(&mut f, &mut b); plain = false; }
            (f, b, plain)
        };
        let view = m.screen_top() as f64 - pos as f64;
        let first = view.floor() as i64;
        let shift = ((view - first as f64) as f32 * ch).round();
        let clip = Rect::new(0.0, if pos == pos.round() { 0.0 } else { area.y }, self.size.0, if pos == pos.round() { self.size.1 } else { m.rows as f32 * ch });
        l.clip(clip);
        let lines: Vec<(i64, f32)> = (0..=m.rows as i64).map(|i| (first + i, area.y + i as f32 * ch - shift)).filter(|p| p.1 < area.y + m.rows as f32 * ch).collect();
        // Фон клеток, выделение, находки
        let cell_a = if self.cfg.opaque_cells { 1.0 } else { self.cfg.opacity };
        let sel_c = rgba(self.theme.selection, 1.0);
        for &(ln, y) in &lines {
            let Some(r) = m.line(ln) else { continue };
            let (mut x0, mut last) = (0, None);
            for x in 0..=r.cells.len() {
                let b = r.cells.get(x).and_then(|c| { let (_, b, p) = look(c); (!p).then_some(b) });
                if b != last || x == r.cells.len() {
                    if let Some(b) = last { l.rect(Rect::new(area.x + x0 as f32 * cw, y, (x - x0) as f32 * cw, ch), rgba(b, cell_a)); }
                    (x0, last) = (x, b);
                }
            }
            if let Some(s) = sel {
                let (a, b) = s.order();
                if ln >= a.0 && ln <= b.0 {
                    let (from, to) = if s.block { (a.1.min(b.1), a.1.max(b.1)) } else { (if ln == a.0 { a.1 } else { 0 }, if ln == b.0 { b.1 } else { m.cols }) };
                    if to > from { l.rect(Rect::new(area.x + from as f32 * cw, y, (to.min(m.cols) - from.min(m.cols)) as f32 * cw, ch), sel_c); }
                }
            }
            if let Some(s) = &self.search {
                let i0 = s.hits.partition_point(|h| h.0 < ln);
                for (i, h) in s.hits.iter().enumerate().skip(i0).take_while(|h| h.1.0 == ln) {
                    l.round(Rect::new(area.x + h.1 as f32 * cw, y, (h.2 - h.1) as f32 * cw, ch), 3.0, rgba(self.theme.colors[3], if i == s.at { 0.85 } else { 0.35 }));
                }
            }
        }
        let place = |g: &mut Gfx, l: &mut List, under: bool| {
            let mut v: Vec<_> = m.screen().placements.iter().filter(|p| (p.z < 0) == under && p.line + p.rows as i64 >= first && p.line <= first + m.rows as i64).collect();
            v.sort_by_key(|p| p.z);
            for p in v {
                let tex = g.use_image(&p.image);
                if tex == Tex::None { continue; }
                let (iw, ih) = (p.image.w as f32, p.image.h as f32);
                let r = Rect::new(area.x + p.col as f32 * cw + p.offset[0], area.y + (p.line - first) as f32 * ch - shift + p.offset[1], p.size[0] * cw, p.size[1] * ch);
                let uv = [p.src[0] / iw, p.src[1] / ih, p.src[2] / iw, p.src[3] / ih];
                let Some(h) = &p.holes else { l.image(r, uv, tex, 1.0); continue };
                for row in 0..p.rows {
                    let mut x = 0;
                    while x < p.cols {
                        let n = h[row * p.cols + x..(row + 1) * p.cols].iter().take_while(|&&h| !h).count();
                        if n > 0 {
                            let (fx, fy) = (x as f32 / p.size[0], row as f32 / p.size[1]);
                            let (fw, fh) = ((n as f32 / p.size[0]).min(1.0 - fx), (1.0 / p.size[1]).min(1.0 - fy));
                            if fw > 0.0 && fh > 0.0 { l.image(Rect::new(r.x + fx * r.w, r.y + fy * r.h, fw * r.w, fh * r.h), [uv[0] + fx * uv[2], uv[1] + fy * uv[3], fw * uv[2], fh * uv[3]], tex, 1.0); }
                        }
                        x += n + 1;
                    }
                }
            }
        };
        place(&mut self.gfx, l, true);
        // Текст
        let base = self.fonts.baseline;
        let lw = self.fonts.line_width as f32;
        let und = self.fonts.underline;
        let ink = |c: &Cell| { let (f, b, _) = look(c); let f = rgba(f, 1.0); if c.flags & DIM != 0 { mix(f, rgba(b, 1.0), 0.45) } else { f } };
        for &(ln, y) in &lines {
            let Some(r) = m.line(ln) else { continue };
            let used = r.cells.iter().rposition(|c| c.ch > 32 || c.flags != 0).map_or(0, |p| p + 1);
            if used == 0 { continue; }
            let cells = &r.cells[..used];
            let mut h = 0xcbf29ce484222325u64;
            for c in cells {
                let mut v = (c.ch as u64) << 16 | (c.flags & (BOLD | ITALIC | WIDE | SPACER)) as u64;
                if c.ch & CLUSTER != 0 { v ^= uid << 48; }
                h = (h.rotate_left(5) ^ v).wrapping_mul(0x517cc1b727220a95);
            }
            let row = self.fonts.row(h, || parts(&m, cells));
            for g in row.iter() {
                let c = &cells[g.col as usize];
                if c.flags & HIDDEN != 0 { continue; }
                let gy = if g.key.face == crate::font::BUILTIN { y } else { y + base - g.y };
                self.gfx.glyph(l, &self.fonts, g.key, area.x + g.col as f32 * cw + g.x, gy, ink(c));
            }
            // Линии одним куском на одинаковые клетки
            let mut x = 0;
            while x < used {
                let c = cells[x];
                let style = |c: &Cell| (c.flags & (UL_MASK | STRIKE | OVERLINE | INVERSE | DIM), c.ul, c.fg, c.link != 0);
                let n = cells[x..].iter().take_while(|d| style(d) == style(&c)).count();
                if c.flags & (UL_MASK | STRIKE | OVERLINE) != 0 || c.link != 0 {
                    let (px, w) = (area.x + x as f32 * cw, n as f32 * cw);
                    let f = ink(&c);
                    let u = if c.ul == 0 { f } else { rgba(color(c.ul, fg0), 1.0) };
                    let uy = (y + und).min(y + ch - lw);
                    match c.flags >> UL_SHIFT & 7 {
                        0 => if c.link != 0 { l.dots(Rect::new(px, uy, w, lw), 4.0 * lw, 0.5, [f[0], f[1], f[2], 0.6]); },
                        1 => l.rect(Rect::new(px, uy, w, lw), u),
                        2 => { let y2 = (uy + lw).min(y + ch - lw); l.rect(Rect::new(px, y2, w, lw), u); l.rect(Rect::new(px, y2 - 2.0 * lw, w, lw), u); }
                        3 => { let hh = (4.0 * lw).max(5.0).min(ch / 3.0); l.wave(Rect::new(px, (uy + lw / 2.0 - hh / 2.0).min(y + ch - hh), w, hh), (cw * 0.8).max(6.0), lw, u); }
                        4 => l.dots(Rect::new(px, uy, w, lw), 2.0 * lw, 0.5, u),
                        _ => l.dots(Rect::new(px, uy, w, lw), cw, 0.6, u),
                    }
                    if c.flags & STRIKE != 0 { l.rect(Rect::new(px, (y + base - ch * 0.23).round(), w, lw), f); }
                    if c.flags & OVERLINE != 0 { l.rect(Rect::new(px, y, w, lw), f); }
                }
                x += n;
            }
            if let Some(h) = &self.hover_link { if h.0 == ln { l.rect(Rect::new(area.x + h.1 as f32 * cw, y + und, (h.2 - h.1) as f32 * cw, lw), rgba(fg0, 1.0)); } }
        }
        place(&mut self.gfx, l, false);
        // Курсор
        let s = m.screen();
        if !m.modes.hide_cursor && !exited {
            let cell = m.line(m.screen_top() + s.y as i64).and_then(|r| r.cells.get(s.x)).copied().unwrap_or_default();
            let wide = if cell.flags & WIDE != 0 { 2.0 } else { 1.0 };
            let (x, y) = (area.x + s.x as f32 * cw, area.y + s.y as f32 * ch + (pos * ch).round());
            let shape = m.cursor.map(|c| c.0).unwrap_or(match self.cfg.cursor_shape.as_str() { "block" => Shape::Block, "under" => Shape::Under, _ => Shape::Bar });
            let th = (self.cfg.cursor_width * self.dpi).round().max(1.0);
            let r = match shape { Shape::Block => Rect::new(x, y, cw * wide, ch), Shape::Bar => Rect::new(x, y, th, ch), Shape::Under => Rect::new(x, y + ch - th, cw * wide, th) };
            let now = [r.x, r.y, r.w, r.h];
            if now != self.cursor_now { self.cursor_prev = self.cursor_now; self.cursor_now = now; self.cursor_at = (self.last - self.start).as_secs_f32(); }
            let goal = [[r.x, r.y], [r.x + r.w, r.y], [r.x + r.w, r.y + r.h], [r.x, r.y + r.h]];
            let c = rgba(cur0, 1.0);
            let from = match self.corners { Some((q, u)) if u == uid && anim && self.cfg.cursor_move > 0.0 && pos == 0.0 => q, _ => goal };
            // Передние углы успевают первыми, задние отстают: так получается шлейф
            let center = |q: &[[f32; 2]; 4]| [q.iter().map(|p| p[0]).sum::<f32>() / 4.0, q.iter().map(|p| p[1]).sum::<f32>() / 4.0];
            let (a, b) = (center(&from), center(&goal));
            let dir = [b[0] - a[0], b[1] - a[1]];
            let far = (dir[0] * dir[0] + dir[1] * dir[1]).sqrt().max(0.001);
            let mut q = from;
            let mut still = true;
            for i in 0..4 {
                let side = ((goal[i][0] - b[0]) * dir[0] + (goal[i][1] - b[1]) * dir[1]) / far / (r.w + r.h).max(1.0) * 2.0;
                let time = self.cfg.cursor_move * (1.0 - self.cfg.cursor_trail * side.clamp(-1.0, 1.0) * 0.9 + self.cfg.cursor_trail * 0.4);
                for k in 0..2 {
                    q[i][k] = ease(from[i][k], goal[i][k], dt, time.max(1.0));
                    if (q[i][k] - goal[i][k]).abs() < 0.3 { q[i][k] = goal[i][k]; } else { still = false; }
                }
            }
            self.corners = Some((q, uid));
            if !still { self.animating = true; }
            if y < area.y + m.rows as f32 * ch {
                let alpha = if still { blink } else { 1.0 };
                if !self.focused { l.corners(Rect::new(x, y, cw * wide, ch), [0.0; 4], self.dpi.round(), c); }
                else if still {
                    l.rect(r, [c[0], c[1], c[2], alpha]);
                    if shape == Shape::Block && cell.ch > 32 && alpha > 0.5 {
                        let r = m.line(m.screen_top() + s.y as i64).unwrap();
                        let row = self.fonts.row(0x9e37 ^ (cell.ch as u64) << 20 ^ (cell.flags as u64) << 4 ^ if cell.ch & CLUSTER != 0 { uid << 52 } else { 0 }, || {
                            let mut p = parts(&m, &r.cells[s.x..=s.x]);
                            for q in &mut p { q.cols.fill(0); }
                            p
                        });
                        for g in row.iter() { let gy = if g.key.face == crate::font::BUILTIN { y } else { y + base - g.y }; self.gfx.glyph(l, &self.fonts, g.key, x + g.x, gy, rgba(look(&cell).1, 1.0)); }
                    }
                } else { l.quad(q, c); }
            }
        }
        l.unclip();
        // Полоса прокрутки
        let (hist, rows) = (m.top_index() as f32, m.rows as f32);
        let alt = m.is_alt();
        drop(m);
        if hist > 0.0 && !alt && self.cfg.scrollbar != "never" {
            let since = self.scroll_seen.elapsed().as_secs_f32();
            let grab = matches!(self.drag, Drag::Scrollbar(_));
            let a = if self.cfg.scrollbar == "always" || grab { 1.0 } else { ((1.6 - since) / 0.4).clamp(0.0, 1.0) };
            if a > 0.0 {
                let (top, h) = (area.y - self.px(self.cfg.padding_y) + self.px(3.0), self.size.1 - area.y + self.px(self.cfg.padding_y) - self.px(6.0));
                let th = (h * rows / (rows + hist)).max(self.px(28.0));
                let y = top + (h - th) * (1.0 - pos / hist);
                let over = grab || self.mouse.0 > self.size.0 - self.px(16.0);
                let w = self.px(if over { 8.0 } else { 4.0 });
                l.round(Rect::new(self.size.0 - w - self.px(3.0), y, w, th), w / 2.0, rgba(fg0, a * if over { 0.45 } else { 0.28 }));
                self.hot.retain(|h| !matches!(h.1, Hot::Scrollbar(..)));
                self.hot.insert(0, (Rect::new(self.size.0 - self.px(14.0), top, self.px(14.0), h), Hot::Scrollbar(y, th, top, h)));
                self.animating |= self.cfg.scrollbar == "auto" && since > 1.1;
            }
        }
        if let Some(f) = self.flash {
            let a = 1.0 - f.elapsed().as_secs_f32() / 0.25;
            if a > 0.0 { l.rect(Rect::new(0.0, 0.0, self.size.0, self.size.1), rgba(fg0, a * 0.12)); self.animating = true; } else { self.flash = None; }
        }
    }
    /// Полоса прокрутки должна погаснуть сама, даже если ничего не происходит.
    fn scrollbar_wait(&self) -> Option<Duration> {
        let s = self.scroll_seen.elapsed();
        (self.cfg.scrollbar == "auto" && s < Duration::from_millis(1700)).then(|| Duration::from_millis(1150).saturating_sub(s).max(Duration::from_millis(16)))
    }
}

/// Делит строку на куски с одним начертанием; пробелы разрывают, рамки идут отдельно.
fn parts(m: &Term, cells: &[Cell]) -> Vec<Part> {
    let mut v: Vec<Part> = vec![];
    let mut open = false;
    let mut s = String::new();
    for (x, c) in cells.iter().enumerate() {
        if c.flags & SPACER != 0 { continue; }
        if c.ch <= 32 { open = false; continue; }
        let (bold, italic) = (c.flags & BOLD != 0, c.flags & ITALIC != 0);
        if crate::boxes::is_builtin(c.ch) { v.push(Part { text: vec![], cols: vec![x as u32], widths: vec![1], bold, italic, builtin: Some(c.ch) }); open = false; continue; }
        if !open || v.last().is_none_or(|p| (p.bold, p.italic) != (bold, italic)) { v.push(Part { text: vec![], cols: vec![], widths: vec![], bold, italic, builtin: None }); open = true; }
        let p = v.last_mut().unwrap();
        s.clear();
        m.text_of(c.ch, &mut s);
        for u in s.encode_utf16() { p.text.push(u); p.cols.push(x as u32); p.widths.push(if c.flags & WIDE != 0 { 2 } else { 1 }); }
    }
    v
}
fn word(m: &Term, l: i64, c: usize) -> (usize, usize) {
    let v = m.chars(l);
    let kind = |c: char| if c.is_whitespace() { 0 } else if c.is_alphanumeric() || "_-./\\~:@%+#=?&".contains(c) { 1 } else { 2 };
    let Some(i) = v.iter().rposition(|p| p.1 <= c) else { return (c, c + 1) };
    let k = kind(v[i].0);
    let a = (0..=i).rev().take_while(|&j| kind(v[j].0) == k).last().unwrap_or(i);
    let b = (i..v.len()).take_while(|&j| kind(v[j].0) == k).last().unwrap_or(i);
    (v[a].1, v.get(b + 1).map_or(m.line(l).map_or(c + 1, |r| r.cells.len()), |p| p.1))
}
/// Открываем только веб и почту: ссылка file:// или своя схема из вывода программы могла бы запустить что угодно.
fn safe_link(u: &str) -> bool { ["https://", "http://", "mailto:"].iter().any(|p| u.to_ascii_lowercase().starts_with(p)) }

fn spec(c: &Config, dpi: f32) -> Spec {
    Spec { family: c.font.clone(), size: c.font_size * 96.0 / 72.0 * dpi, weight: c.font_weight as i32, line: c.line_height, width: c.cell_width, ligatures: c.ligatures, features: c.font_features.clone() }
}
fn reader(sh: Arc<Shared>, out: Handle, process: Handle, uid: u64) {
    // Два потока на вкладку: один читает вывод, другой ждёт конца процесса
    let post = |hwnd: isize, m, w, l| if hwnd != 0 { unsafe { let _ = PostMessageW(Some(HWND(hwnd as _)), m, WPARAM(w), LPARAM(l)); } };
    let h = sh.hwnd;
    let mut own = HANDLE::default();
    unsafe {
        use windows::Win32::System::Threading::*;
        let me = GetCurrentProcess();
        // Своя копия дескриптора: вкладку могут закрыть раньше, чем поток дождётся
        if DuplicateHandle(me, process.0, me, &mut own, 0, false, DUPLICATE_SAME_ACCESS).is_ok() {
            let own = Handle(own);
            std::thread::spawn(move || {
                let own = own;
                WaitForSingleObject(own.0, INFINITE);
                let mut code = 0;
                let _ = GetExitCodeProcess(own.0, &mut code);
                let _ = CloseHandle(own.0);
                std::thread::sleep(Duration::from_millis(80)); // последний вывод ещё в пути
                post(h, WM_EXITED, uid as usize, code as isize);
            });
        }
    }
    std::thread::spawn(move || {
        let mut p = Parser::default();
        let mut buf = vec![0u8; 1 << 17];
        while let Some(n) = pty::read(out, &mut buf) {
            while sh.want.load(SeqCst) { std::thread::yield_now(); }
            let reply = {
                let mut t = sh.term.lock().unwrap();
                p.feed(&buf[..n], &mut *t);
                t.version += 1;
                std::mem::take(&mut t.reply)
            };
            sh.bytes.fetch_add(n as u64, Relaxed);
            if !reply.is_empty() { sh.answer(reply); }
            if !sh.posted.swap(true, SeqCst) { post(h, WM_OUTPUT, 0, 0); }
        }
        unsafe { let _ = CloseHandle(out.0); }
    });
}
impl Shared {
    fn answer(&self, b: Vec<u8>) { if let Some(w) = self.term.lock().unwrap().writer.as_ref() { let _ = w.send(b); } }
}

static KEYS: &[(&str, &str)] = &[
    ("ctrl+shift+t", "new_tab"), ("ctrl+shift+w", "close_tab"), ("ctrl+tab", "next_tab"), ("ctrl+shift+tab", "prev_tab"), ("ctrl+shift+n", "new_window"),
    ("ctrl+shift+c", "copy"), ("ctrl+c", "copy"), ("ctrl+insert", "copy"), ("ctrl+shift+v", "paste"), ("ctrl+v", "paste"), ("shift+insert", "paste"), ("ctrl+shift+a", "select_all"),
    ("ctrl+shift+f", "find"), ("ctrl+comma", "settings"), ("f11", "fullscreen"), ("alt+enter", "fullscreen"), ("ctrl+shift+k", "clear"),
    ("ctrl+plus", "font_up"), ("ctrl+shift+plus", "font_up"), ("ctrl+minus", "font_down"), ("ctrl+0", "font_reset"),
    ("ctrl+shift+up", "scroll_up"), ("ctrl+shift+down", "scroll_down"), ("shift+pageup", "page_up"), ("shift+pagedown", "page_down"), ("ctrl+shift+pageup", "page_up"), ("ctrl+shift+pagedown", "page_down"),
    ("ctrl+shift+home", "top"), ("ctrl+shift+end", "bottom"), ("ctrl+alt+up", "prev_prompt"), ("ctrl+alt+down", "next_prompt"),
    ("ctrl+alt+1", "tab:1"), ("ctrl+alt+2", "tab:2"), ("ctrl+alt+3", "tab:3"), ("ctrl+alt+4", "tab:4"), ("ctrl+alt+5", "tab:5"), ("ctrl+alt+6", "tab:6"), ("ctrl+alt+7", "tab:7"), ("ctrl+alt+8", "tab:8"), ("ctrl+alt+9", "tab:9"),
    ("ctrl+shift+1", "new_tab:1"), ("ctrl+shift+2", "new_tab:2"), ("ctrl+shift+3", "new_tab:3"), ("ctrl+shift+4", "new_tab:4"), ("ctrl+shift+5", "new_tab:5"), ("ctrl+shift+6", "new_tab:6"),
];
static VKS: &[(u16, &str)] = &[
    (8, "backspace"), (9, "tab"), (13, "enter"), (27, "escape"), (32, "space"), (33, "pageup"), (34, "pagedown"), (35, "end"), (36, "home"), (37, "left"), (38, "up"), (39, "right"), (40, "down"), (45, "insert"), (46, "delete"),
    (0xbb, "plus"), (0x6b, "plus"), (0xbd, "minus"), (0x6d, "minus"), (0xbc, "comma"), (0xbe, "period"), (0xba, "semicolon"), (0xbf, "slash"), (0xc0, "grave"), (0xdb, "bracketleft"), (0xdd, "bracketright"), (0xdc, "backslash"), (0xde, "quote"),
];
pub fn vk_of(n: &str) -> Option<u16> {
    let b = n.as_bytes();
    if b.len() == 1 && b[0].is_ascii_alphanumeric() { return Some(b[0].to_ascii_uppercase() as u16); }
    if let Some(k) = n.strip_prefix('f').and_then(|n| n.parse::<u16>().ok()) { return Some(0x6f + k); }
    VKS.iter().find(|v| v.1 == n).map(|v| v.0)
}
fn key_name(vk: u16, m: Mods) -> Option<String> {
    let k = match vk { 0x30..=0x39 | 0x41..=0x5a => (vk as u8 as char).to_ascii_lowercase().to_string(), 0x70..=0x87 => format!("f{}", vk - 0x6f), _ => VKS.iter().find(|v| v.0 == vk)?.1.to_string() };
    Some(format!("{}{}{}{k}", if m.ctrl { "ctrl+" } else { "" }, if m.alt { "alt+" } else { "" }, if m.shift { "shift+" } else { "" }).replace("ctrl+alt+shift+", "ctrl+shift+alt+"))
}
/// Обычные последовательности xterm: нужны, если режим win32-input выключен.
fn legacy(vk: u16, chars: &[u16], m: Mods, t: &Modes) -> String {
    let k = 1 + m.shift as u8 + 2 * m.alt as u8 + 4 * m.ctrl as u8;
    let cur = |c: char| if k > 1 { format!("\x1b[1;{k}{c}") } else if t.app_cursor { format!("\x1bO{c}") } else { format!("\x1b[{c}") };
    let tilde = |n: u8| if k > 1 { format!("\x1b[{n};{k}~") } else { format!("\x1b[{n}~") };
    match vk {
        38 => cur('A'), 40 => cur('B'), 39 => cur('C'), 37 => cur('D'), 36 => cur('H'), 35 => cur('F'),
        45 => tilde(2), 46 => tilde(3), 33 => tilde(5), 34 => tilde(6),
        0x70..=0x73 => { let c = (b'P' + (vk - 0x70) as u8) as char; if k > 1 { format!("\x1b[1;{k}{c}") } else { format!("\x1bO{c}") } }
        0x74..=0x7b => tilde([15, 17, 18, 19, 20, 21, 23, 24][(vk - 0x74) as usize]),
        8 => if m.ctrl { "\x08".into() } else { "\x7f".into() },
        9 if m.shift => "\x1b[Z".into(),
        _ => { let s = String::from_utf16_lossy(chars); if m.alt && !m.ctrl && !s.is_empty() { format!("\x1b{s}") } else { s } }
    }
}

/// Подставляет переменные среды: %USERPROFILE%\x. Незнакомые оставляет как есть.
pub fn expand(s: &str) -> String {
    let (mut out, mut rest) = (String::new(), s);
    while let Some(a) = rest.find('%') {
        out += &rest[..a];
        rest = &rest[a + 1..];
        match rest.find('%').and_then(|b| std::env::var(&rest[..b]).ok().map(|v| (b, v))) { Some((b, v)) => { out += &v; rest = &rest[b + 1..]; } None => out.push('%') }
    }
    out + rest
}
/// Профили из настроек и найденные в системе.
pub fn profiles(c: &Config) -> Vec<Profile> {
    let mut v = c.profiles.clone();
    v.retain(|p| !p.command.is_empty());
    let mut add = |name: &str, command: String| if !v.iter().any(|p| p.name == name) { v.push(Profile { name: name.into(), command, dir: String::new() }); };
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let pwsh = format!("{}\\PowerShell\\7\\pwsh.exe", env("ProgramFiles"));
    if std::path::Path::new(&pwsh).exists() { add("PowerShell 7", format!("\"{pwsh}\" -NoLogo")); }
    let sys = format!("{}\\System32", env("SystemRoot"));
    add("PowerShell", format!("{sys}\\WindowsPowerShell\\v1.0\\powershell.exe -NoLogo"));
    add("Командная строка", format!("{sys}\\cmd.exe"));
    let bash = format!("{}\\Git\\bin\\bash.exe", env("ProgramFiles"));
    if std::path::Path::new(&bash).exists() { add("Git Bash", format!("\"{bash}\" -i -l")); }
    for d in crate::win::wsl_distros() { let q = d.replace('"', ""); add(&d, format!("{sys}\\wsl.exe -d \"{q}\" --cd ~")); }
    v
}
impl App {
    pub fn replace_gfx(&mut self, g: Gfx) {
        self.gfx = g;
        (self.image_key, self.wall_key) = Default::default();
        self.apply(None);
    }
    /// Левый нижний угол курсора: туда встаёт окно IME.
    pub fn cursor_point(&self) -> (f32, f32) { (self.cursor_now[0], self.cursor_now[1] + self.cursor_now[3]) }
}
