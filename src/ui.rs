//! Интерфейс поверх терминала: вкладки, меню, поиск, панель настроек. Каждый кадр рисуется заново, а список hot говорит, что под мышью.
use crate::app::*;
use crate::config::{self, Config, ITEMS, Kind, Val};
use crate::gfx::*;
use std::time::Duration;

#[derive(Clone, PartialEq, Debug)]
pub enum Hot {
    Tab(usize), CloseTab(usize), NewTab, MenuButton, MenuItem(usize), MenuSettings, Minimize, Maximize, Close, Bar, Block,
    Scrollbar(f32, f32, f32, f32),
    PanelClose, Nav(usize), Toggle(usize), Slider(usize), Choice(usize, usize), Text(usize), Swatch(usize), Pick(usize, bool), Reset(usize),
    FontList, FontAll, Font(String), Theme(String), Profile(String), ProfileEdit(usize), ProfileCopy(String), ProfileRun(usize), ProfileDelete(usize), ProfileAdd, ThemeNew, ThemePaste, ThemeFolder, ThemeEdit(String), ThemeDone, ThemeDelete, Shader(String), ShaderFolder, ConfigFile,
    PasteYes, PasteNo, FindPrev, FindNext, FindClose,
}
pub struct Edit { pub item: usize, pub text: String, pos: usize, fresh: bool, was: String }
#[derive(Default)]
pub struct Panel {
    pub open: bool, t: f32, scroll: f32, pos: f32, height: f32, pub edit: Option<Edit>, pick: Option<(usize, [f32; 3])>,
    font_open: bool, all_fonts: bool, fonts: Vec<(String, bool)>, shaders: Vec<String>, was_open: bool, sections: Vec<f32>, knobs: Vec<f32>,
    theme: bool, // правим текущую тему
    profile: Option<usize>, sure: bool, reveal: bool, reveal_theme: bool, // раскрытый профиль, второе нажатие «Удалить», доехать до него
}
impl Panel {
    pub fn editing(&self) -> bool { self.open && self.edit.is_some() }
}
const NEW: &str = "Новый профиль";
/// Номера полей своей темы: двадцать цветов (Theme::color) и название.
const THEME: usize = 1_000_000;
const THEME_NAME: usize = THEME + 20;
const COLORS: [&str; 20] = ["Чёрный", "Красный", "Зелёный", "Жёлтый", "Синий", "Пурпурный", "Голубой", "Белый", "Яркий чёрный", "Яркий красный", "Яркий зелёный", "Яркий жёлтый", "Яркий синий", "Яркий пурпурный", "Яркий голубой", "Яркий белый", "Текст", "Фон", "Курсор", "Выделение"];
/// Имя программы, если строка целиком и есть путь к файлу. Путь с пробелами может быть в кавычках.
fn program(s: &str) -> Option<String> {
    let s = crate::win::expand(s.trim().trim_matches('"'));
    let p = std::path::Path::new(&s);
    (p.is_absolute() && p.is_file()).then(|| p.file_stem().unwrap_or_default().to_string_lossy().into_owned())
}
fn hsv(h: f32, s: f32, v: f32) -> u32 {
    let f = |n: f32| { let k = (n + h * 6.0) % 6.0; ((v - v * s * k.min(4.0 - k).clamp(0.0, 1.0)) * 255.0).round() as u32 };
    f(5.0) << 16 | f(3.0) << 8 | f(1.0)
}
fn to_hsv(c: u32) -> [f32; 3] {
    let [r, g, b, _] = rgba(c, 1.0);
    let (mx, mn) = (r.max(g).max(b), r.min(g).min(b));
    let d = mx - mn;
    let h = if d == 0.0 { 0.0 } else if mx == r { ((g - b) / d).rem_euclid(6.0) } else if mx == g { (b - r) / d + 2.0 } else { (r - g) / d + 4.0 } / 6.0;
    [h, if mx == 0.0 { 0.0 } else { d / mx }, mx]
}
fn sections() -> Vec<&'static str> { let mut v: Vec<&str> = vec![]; for i in ITEMS { if v.last() != Some(&i.section) { v.push(i.section); } } v }
fn number(v: f32, unit: &str) -> String {
    if unit == "%" { return format!("{}%", (v * 100.0).round()); }
    let s = format!("{v:.3}");
    format!("{}{unit}", s.trim_end_matches('0').trim_end_matches('.'))
}

struct Pal { fg: Rgba, dim: Rgba, line: Rgba, hover: Rgba, surface: Rgba, field: Rgba, accent: Rgba, on: Rgba }

impl App {
    fn pal(&self) -> Pal {
        let (bg, fg) = (rgba(self.theme.bg, 1.0), rgba(self.theme.fg, 1.0));
        let accent = rgba(hex(&self.cfg.accent).unwrap_or(self.theme.colors[4]), 1.0);
        let lum = accent[0] * 0.3 + accent[1] * 0.59 + accent[2] * 0.11;
        let a = |k| [fg[0], fg[1], fg[2], k];
        Pal { fg, dim: a(0.62), line: a(0.09), hover: a(0.08), surface: mix(bg, fg, 0.045), field: a(0.07), accent, on: if lum > 0.5 { [0.05, 0.05, 0.08, 1.0] } else { [1.0; 4] } }
    }
    fn over(&self, r: Rect) -> bool { self.drag == Drag::None && r.has(self.mouse.0, self.mouse.1) }
    /// Текст по центру строки yc, не шире max. Возвращает ширину.
    fn label(&mut self, l: &mut List, s: &str, x: f32, yc: f32, max: f32, size: f32, c: Rgba, bold: bool) -> f32 {
        let t = self.ui_text(s, size, bold, false);
        let y = (yc + size * self.dpi * 0.355).round();
        if t.1 <= max + 0.5 { self.gfx.text(l, &self.fonts, &t.0, x, y, c); return t.1; }
        let e = self.ui_text("…", size, bold, false);
        let n = t.0.iter().take_while(|g| g.x + size * self.dpi * 0.55 < max - e.1).count();
        self.gfx.text(l, &self.fonts, &t.0[..n], x, y, c);
        let at = t.0.get(n).map_or(0.0, |g| g.x);
        self.gfx.text(l, &self.fonts, &e.0, x + at, y, c);
        at + e.1
    }
    fn center(&mut self, l: &mut List, s: &str, r: Rect, size: f32, c: Rgba, bold: bool) {
        let w = self.ui_text(s, size, bold, false).1.min(r.w);
        self.label(l, s, (r.x + (r.w - w) / 2.0).round(), r.y + r.h / 2.0, r.w, size, c, bold);
    }
    fn icon(&mut self, l: &mut List, code: char, r: Rect, size: f32, c: Rgba) {
        let t = self.ui_text(code.encode_utf8(&mut [0; 4]), size, false, true);
        self.gfx.text(l, &self.fonts, &t.0, (r.x + (r.w - t.1) / 2.0).round(), (r.y + r.h / 2.0 + size * self.dpi / 2.0).round(), c);
    }
    fn icon_button(&mut self, l: &mut List, code: char, r: Rect, size: f32, h: Hot) {
        let p = self.pal();
        let o = self.over(r);
        if o { l.round(r, self.px(6.0), p.hover); }
        self.icon(l, code, r, size, if o { p.fg } else { p.dim });
        self.hot.push((r, h));
    }

    pub fn draw_ui(&mut self, l: &mut List, dt: f32) {
        let keep = self.hot.first().filter(|h| matches!(h.1, Hot::Scrollbar(..))).cloned();
        self.hot.clear();
        self.hot.extend(keep);
        self.draw_bar(l, dt);
        if self.search.is_some() { self.draw_search(l); }
        self.draw_panel(l, dt);
        self.draw_menu(l, dt);
        if self.paste_ask.is_some() { self.draw_paste(l); }
        self.notes.retain(|n| n.1.elapsed() < Duration::from_secs(7));
        let p = self.pal();
        let mut y = self.size.1 - self.px(16.0);
        for (s, _) in self.notes.clone().iter().rev().take(4) {
            let w = (self.ui_text(s, 12.5, false, false).1 + self.px(28.0)).min(self.size.0 - self.px(32.0));
            y -= self.px(36.0);
            let r = Rect::new(self.px(16.0), y, w, self.px(32.0));
            l.shadow(r, self.px(8.0), self.px(10.0), [0.0, 0.0, 0.0, 0.3]);
            l.round(r, self.px(8.0), p.surface);
            l.corners(r, [self.px(8.0); 4], 1.0, p.line);
            self.label(l, s, r.x + self.px(14.0), r.y + r.h / 2.0, r.w - self.px(28.0), 12.5, p.fg, false);
        }
    }

    // ---- вкладки

    fn draw_bar(&mut self, l: &mut List, dt: f32) {
        let p = self.pal();
        let h = self.bar_height(self.tabs.len());
        let w = self.size.0;
        if h == 0.0 {
            self.draw_island(l, dt);
            return;
        }
        let bar = Rect::new(0.0, 0.0, w, h);
        let dark = { let b = rgba(self.theme.bg, 1.0); b[0] + b[1] + b[2] < 1.5 };
        l.rect(bar, [0.0, 0.0, 0.0, if dark { 0.25 } else { 0.07 }]);
        self.hot.push((bar, Hot::Bar));
        let bw = self.px(46.0);
        let buttons = if self.cfg.window_buttons { bw * 3.0 } else { 0.0 };
        let side = self.px(34.0);
        let left = self.px(if self.cfg.tab_style == "slant" { 0.0 } else { 8.0 });
        let n = self.tabs.len().max(1) as f32;
        let gap = self.px(match self.cfg.tab_style.as_str() { "pill" => 4.0, "slant" => 0.0, _ => 2.0 });
        let room = w - buttons - left - side * 2.0 - self.px(40.0);
        let tw = (room / n - gap).min(self.px(self.cfg.tab_width)).max(self.px(28.0)).floor();
        let fs = self.cfg.tab_font_size;
        let style = self.cfg.tab_style.clone();
        let mut x = left;
        // Активную рисуем последней, чтобы при перетаскивании она шла над соседями
        let mut order = vec![];
        for i in 0..self.tabs.len() {
            let dragged = matches!(self.drag, Drag::Tab(u, _, true) if u == self.tabs[i].uid);
            let (cx, cw) = (self.tabs[i].x, self.tabs[i].w);
            let nw = if cw < 0.0 { tw } else { self.anim(cw, tw, dt) };
            let nx = if dragged { cx } else if cw < 0.0 { x } else { self.anim(cx, x, dt) };
            (self.tabs[i].x, self.tabs[i].w) = (nx, nw);
            order.push(i);
            x += nw + gap;
        }
        order.sort_by_key(|&i| i == self.active);
        for i in order {
            let on = i == self.active;
            let t = &self.tabs[i];
            let (title, progress, alert) = (t.title.clone(), t.progress, t.alert);
            let r = match style.as_str() { "card" => Rect::new(t.x, self.px(6.0), t.w, h - self.px(6.0)), "pill" => Rect::new(t.x, self.px(6.0), t.w, h - self.px(12.0)), _ => Rect::new(t.x, 0.0, t.w, h) };
            let o = self.over(r);
            let k = self.px(self.cfg.tab_radius);
            let bg = rgba(self.theme.bg, 1.0);
            match style.as_str() {
                "card" => {
                    if on { l.corners(r, [k, k, 0.0, 0.0], 0.0, [bg[0], bg[1], bg[2], self.cfg.opacity.max(0.35)]); l.corners(r, [k, k, 0.0, 0.0], 0.0, p.line); }
                    else if o { l.corners(Rect { h: r.h - self.px(4.0), ..r }, [k; 4], 0.0, p.hover); }
                }
                "pill" => l.round(r, self.px(self.cfg.tab_radius * 2.0), if on { p.accent } else if o { p.line } else { p.field }),
                "slant" => {
                    let s = h * 0.35;
                    let c = if on { p.accent } else { mix(bg, p.fg, if o { 0.2 } else { 0.12 }) };
                    l.quad([[r.x - if i == 0 { 0.0 } else { s * 0.5 }, 0.0], [r.x + r.w - s * 0.5, 0.0], [r.x + r.w + s * 0.5, h], [r.x + if i == 0 { 0.0 } else { s * 0.5 }, h]], c);
                }
                _ => {
                    if o || on { l.rect(r, [p.fg[0], p.fg[1], p.fg[2], if on { 0.07 } else { 0.04 }]); }
                    if on { l.rect(Rect::new(r.x, h - self.px(2.0), r.w, self.px(2.0)), p.accent); }
                }
            }
            let filled = on && matches!(style.as_str(), "pill" | "slant");
            let c = if filled { p.on } else if on || o { p.fg } else { p.dim };
            let pad = self.px(if style == "slant" { 18.0 } else { 12.0 });
            let small = r.w < self.px(70.0);
            let cb = Rect::new(r.x + r.w - self.px(30.0), r.y + (r.h - self.px(22.0)) / 2.0, self.px(22.0), self.px(22.0));
            let show = (on || o) && !small;
            l.clip(r);
            let mut tx = r.x + pad;
            if alert { l.round(Rect::new(tx, r.y + r.h / 2.0 - self.px(3.0), self.px(6.0), self.px(6.0)), self.px(3.0), rgba(self.theme.colors[3], 1.0)); tx += self.px(12.0); }
            let max = if show { cb.x - tx - self.px(2.0) } else { r.x + r.w - pad - tx };
            self.label(l, &title, tx, r.y + r.h / 2.0, max.max(0.0), fs, c, on && filled);
            if progress.0 > 0 {
                let c = match progress.0 { 2 => rgba(self.theme.colors[1], 1.0), 4 => rgba(self.theme.colors[3], 1.0), _ => p.accent };
                let k = if progress.0 == 3 { 1.0 } else { progress.1 as f32 / 100.0 };
                l.rect(Rect::new(r.x, r.y + r.h - self.px(2.0), r.w * k, self.px(2.0)), if progress.0 == 3 { [c[0], c[1], c[2], 0.5] } else { c });
            }
            l.unclip();
            self.hot.push((r, Hot::Tab(i)));
            if show {
                if self.over(cb) { l.round(cb, self.px(5.0), [c[0], c[1], c[2], 0.16]); }
                self.icon(l, '\u{e711}', cb, 9.5, c);
                self.hot.push((cb, Hot::CloseTab(i)));
            }
        }
        let y = ((h - self.px(28.0)) / 2.0).round();
        let x = x + self.px(if style == "slant" { 12.0 } else { 4.0 });
        self.icon_button(l, '\u{e710}', Rect::new(x, y, side - self.px(4.0), self.px(28.0)), 11.0, Hot::NewTab);
        self.icon_button(l, '\u{e70d}', Rect::new(x + side - self.px(2.0), y, side - self.px(10.0), self.px(28.0)), 9.0, Hot::MenuButton);
        if self.cfg.window_buttons {
            for (i, (c, hot)) in [('\u{e921}', Hot::Minimize), (if self.maximized { '\u{e923}' } else { '\u{e922}' }, Hot::Maximize), ('\u{e8bb}', Hot::Close)].into_iter().enumerate() {
                let r = Rect::new(w - bw * (3 - i) as f32, 0.0, bw, h.min(self.px(40.0)));
                let o = self.over(r);
                if o { l.rect(r, if hot == Hot::Close { rgba(0xc42b1c, 1.0) } else { p.hover }); }
                self.icon(l, c, r, 10.0, if o && hot == Hot::Close { [1.0; 4] } else if self.focused { p.fg } else { p.dim });
                self.hot.push((r, hot));
            }
        }
    }
    /// Полосы вкладок нет: кнопки и ручка для перетаскивания выезжают, когда мышь у правого верхнего края.
    fn draw_island(&mut self, l: &mut List, dt: f32) {
        let (bw, h) = (self.px(40.0), self.px(32.0));
        let full = Rect::new(self.size.0 - bw * 4.0 - self.px(6.0), 0.0, bw * 4.0 + self.px(6.0), h + self.px(6.0));
        let (x, y) = self.mouse;
        let near = full.has(x, y) && (self.island > 0.5 || y < self.px(self.cfg.padding_y.clamp(4.0, 8.0)));
        let show = near && self.drag == Drag::None && !self.fullscreen && self.cfg.window_buttons && self.paste_ask.is_none();
        self.island = self.anim(self.island, show as u32 as f32, dt);
        if self.island < 0.01 { self.island = 0.0; return; }
        let p = self.pal();
        let r = Rect::new(full.x, self.px(6.0) - (1.0 - self.island) * (h + self.px(12.0)), bw * 4.0, h);
        self.card(l, r);
        if !show { return; }
        self.hot.push((full, Hot::Bar));
        for i in 0..3 { l.round(Rect::new(r.x + bw / 2.0 - self.px(8.0), r.y + h / 2.0 + self.px(4.0 * i as f32 - 5.0), self.px(16.0), self.px(1.5)), 1.0, p.dim); }
        for (i, (c, hot)) in [('\u{e921}', Hot::Minimize), (if self.maximized { '\u{e923}' } else { '\u{e922}' }, Hot::Maximize), ('\u{e8bb}', Hot::Close)].into_iter().enumerate() {
            let q = Rect::new(r.x + bw * (i + 1) as f32, r.y, bw, h);
            self.icon_button(l, c, q.inset(self.px(3.0)), 10.0, hot);
        }
    }
    fn draw_menu(&mut self, l: &mut List, dt: f32) {
        let Some(t) = self.menu else { return };
        let t = self.anim(t, 1.0, dt);
        self.menu = Some(t);
        let p = self.pal();
        let bar = self.bar_height(self.tabs.len());
        let x = self.hot.iter().find(|h| h.1 == Hot::MenuButton).map_or(self.px(8.0), |h| h.0.x);
        let (w, rh) = (self.px(270.0), self.px(34.0));
        let h = rh * (self.profiles.len() + 1) as f32 + self.px(21.0);
        let r = Rect::new(x.min(self.size.0 - w - self.px(8.0)).max(0.0), bar + self.px(4.0) - (1.0 - t) * self.px(8.0), w, h);
        l.alpha = t;
        self.card(l, r);
        self.hot.push((r, Hot::Block));
        let mut y = r.y + self.px(6.0);
        for i in 0..=self.profiles.len() {
            let last = i == self.profiles.len();
            if last { l.rect(Rect::new(r.x, y + self.px(4.0), w, 1.0), p.line); y += self.px(9.0); }
            let q = Rect::new(r.x + self.px(6.0), y, w - self.px(12.0), rh);
            if self.over(q) { l.round(q, self.px(6.0), p.hover); }
            let (name, key) = if last { ("Настройки".to_string(), "Ctrl+,".to_string()) } else { (self.profiles[i].name.clone(), if i < 6 { format!("Ctrl+Shift+{}", i + 1) } else { String::new() }) };
            let kw = self.ui_text(&key, 11.0, false, false).1;
            self.label(l, &name, q.x + self.px(10.0), q.y + rh / 2.0, q.w - kw - self.px(30.0), 13.0, p.fg, false);
            self.label(l, &key, q.x + q.w - kw - self.px(10.0), q.y + rh / 2.0, kw, 11.0, p.dim, false);
            self.hot.push((q, if last { Hot::MenuSettings } else { Hot::MenuItem(i) }));
            y += rh;
        }
        l.alpha = 1.0;
    }
    fn card(&mut self, l: &mut List, r: Rect) {
        let p = self.pal();
        l.shadow(Rect { y: r.y + self.px(4.0), ..r }, self.px(10.0), self.px(16.0), [0.0, 0.0, 0.0, 0.35]);
        l.round(r, self.px(10.0), p.surface);
        l.corners(r, [self.px(10.0); 4], self.dpi.round(), p.line);
    }
    fn draw_search(&mut self, l: &mut List) {
        let p = self.pal();
        let w = self.px(360.0).min(self.size.0 - self.px(24.0));
        let right = if self.panel.open { self.panel_rect().x } else { self.size.0 };
        let r = Rect::new((right - w - self.px(20.0)).max(self.px(8.0)), self.bar_height(self.tabs.len()) + self.px(10.0), w, self.px(42.0));
        self.card(l, r);
        self.hot.push((r, Hot::Block));
        let s = self.search.as_ref().unwrap();
        let (q, n, at) = (s.query.clone(), s.hits.len(), s.at);
        let count = if q.is_empty() { String::new() } else if n == 0 { "нет".into() } else { format!("{} из {n}", at + 1) };
        let yc = r.y + r.h / 2.0;
        let b = self.px(30.0);
        let mut x = r.x + r.w - self.px(6.0) - b;
        for (c, h) in [('\u{e711}', Hot::FindClose), ('\u{e70d}', Hot::FindNext), ('\u{e70e}', Hot::FindPrev)] { self.icon_button(l, c, Rect::new(x, yc - b / 2.0, b, b), 10.0, h); x -= b; }
        let cw = self.ui_text(&count, 11.5, false, false).1;
        x += b - cw - self.px(8.0);
        self.label(l, &count, x, yc, cw, 11.5, p.dim, false);
        self.icon(l, '\u{e721}', Rect::new(r.x + self.px(8.0), r.y, self.px(24.0), r.h), 12.0, p.dim);
        let tx = r.x + self.px(38.0);
        let f = Rect::new(tx, r.y, x - tx - self.px(8.0), r.h);
        let tw = self.ui_text(&q, 13.0, false, false).1;
        let off = (tw - f.w + self.px(3.0)).max(0.0);
        l.clip(f);
        if q.is_empty() { self.label(l, "Найти в выводе", tx, yc, f.w, 13.0, [p.dim[0], p.dim[1], p.dim[2], 0.4], false); }
        self.label(l, &q, tx - off, yc, 1e6, 13.0, p.fg, false);
        l.rect(Rect::new(tx - off + tw + 1.0, yc - self.px(9.0), self.px(1.5), self.px(18.0)), p.accent);
        l.unclip();
    }
    fn draw_paste(&mut self, l: &mut List) {
        let p = self.pal();
        let text = self.paste_ask.clone().unwrap();
        l.rect(Rect::new(0.0, 0.0, self.size.0, self.size.1), [0.0, 0.0, 0.0, 0.4]);
        self.hot.push((Rect::new(0.0, 0.0, self.size.0, self.size.1), Hot::Block));
        let n = text.trim_end().lines().count();
        let lines: Vec<&str> = text.lines().take(6).collect();
        let (w, rh) = (self.px(480.0).min(self.size.0 - self.px(32.0)), self.px(20.0));
        let h = self.px(122.0) + rh * lines.len() as f32;
        let r = Rect::new((self.size.0 - w) / 2.0, ((self.size.1 - h) / 2.0).max(0.0), w, h);
        self.card(l, r);
        let x = r.x + self.px(20.0);
        self.label(l, &format!("Вставить строк: {n}?"), x, r.y + self.px(28.0), w, 15.0, p.fg, true);
        let b = Rect::new(x, r.y + self.px(50.0), w - self.px(40.0), rh * lines.len() as f32 + self.px(8.0));
        l.round(b, self.px(6.0), p.field);
        for (i, s) in lines.iter().enumerate() { self.label(l, &s.replace('\t', "    "), b.x + self.px(10.0), b.y + self.px(4.0) + rh * (i as f32 + 0.5), b.w - self.px(20.0), 12.0, p.dim, false); }
        let bw = self.px(110.0);
        for (i, (s, hot, c, t)) in [("Вставить", Hot::PasteYes, p.accent, p.on), ("Отмена", Hot::PasteNo, p.field, p.fg)].into_iter().enumerate() {
            let q = Rect::new(r.x + w - self.px(20.0) - bw * (i + 1) as f32 - self.px(8.0) * i as f32, r.y + h - self.px(48.0), bw, self.px(32.0));
            l.round(q, self.px(6.0), c);
            if self.over(q) { l.round(q, self.px(6.0), p.hover); }
            self.center(l, s, q, 13.0, t, false);
            self.hot.push((q, hot));
        }
    }

    // ---- настройки

    fn panel_rect(&self) -> Rect {
        let w = self.px(if self.size.0 > 880.0 * self.dpi { 600.0 } else { 440.0 }).min(self.size.0);
        let y = self.bar_height(self.tabs.len());
        Rect::new(self.size.0 - w * self.panel.t, y, w, self.size.1 - y)
    }
    fn draw_panel(&mut self, l: &mut List, dt: f32) {
        self.panel.t = self.anim(self.panel.t, self.panel.open as u32 as f32, dt);
        if self.panel.open && !self.panel.was_open {
            self.panel.fonts = self.fonts.families();
            self.panel.shaders = shader_files();
            self.flush();
            self.themes = config::themes();
        }
        self.panel.was_open = self.panel.open;
        if self.panel.t < 0.004 { self.panel.t = 0.0; return; }
        if self.panel.knobs.len() != ITEMS.len() { self.panel.knobs = ITEMS.iter().map(|i| matches!(self.cfg.get(i.key), Some(Val::B(true))) as u32 as f32).collect(); }
        let p = self.pal();
        let r = self.panel_rect();
        l.shadow(r, 0.0, self.px(14.0), [0.0, 0.0, 0.0, 0.3]);
        l.rect(r, p.surface);
        l.rect(Rect::new(r.x, r.y, 1.0, r.h), p.line);
        self.hot.push((r, Hot::Block));
        let head = self.px(52.0);
        self.label(l, "Настройки", r.x + self.px(20.0), r.y + head / 2.0, r.w, 17.0, p.fg, true);
        let b = self.px(32.0);
        self.icon_button(l, '\u{e711}', Rect::new(r.x + r.w - b - self.px(12.0), r.y + self.px(10.0), b, b), 11.0, Hot::PanelClose);
        let bw = self.ui_text("config.toml", 12.0, false, false).1 + self.px(24.0);
        let q = Rect::new(r.x + r.w - b - self.px(20.0) - bw, r.y + self.px(12.0), bw, self.px(28.0));
        l.round(q, self.px(6.0), if self.over(q) { p.line } else { p.field });
        self.center(l, "config.toml", q, 12.0, p.fg, false);
        self.hot.push((q, Hot::ConfigFile));
        let body = Rect::new(r.x, r.y + head, r.w, r.h - head);
        let nav = if r.w > self.px(500.0) { self.px(140.0) } else { 0.0 };
        self.panel.scroll = self.panel.scroll.clamp(0.0, (self.panel.height - body.h).max(0.0));
        self.panel.pos = self.anim(self.panel.pos, self.panel.scroll, dt);
        let top = body.y - self.panel.pos.round();
        let secs = sections();
        if nav > 0.0 {
            let cur = self.panel.sections.iter().rposition(|&y| y <= self.panel.pos + self.px(80.0)).unwrap_or(0);
            for (i, s) in secs.iter().enumerate() {
                let q = Rect::new(r.x + self.px(12.0), body.y + self.px(34.0) * i as f32, nav - self.px(12.0), self.px(32.0));
                if i == cur { l.round(q, self.px(6.0), p.field); l.round(Rect::new(q.x, q.y + self.px(8.0), self.px(3.0), q.h - self.px(16.0)), self.px(1.5), p.accent); } else if self.over(q) { l.round(q, self.px(6.0), p.hover); }
                self.label(l, s, q.x + self.px(12.0), q.y + q.h / 2.0, q.w, 13.0, if i == cur { p.fg } else { p.dim }, false);
                self.hot.push((q, Hot::Nav(i)));
            }
        }
        l.clip(body);
        let from = self.hot.len();
        let (x, w) = (body.x + nav + self.px(20.0), body.w - nav - self.px(40.0));
        let mut y = top;
        let mut ys = vec![];
        let def = Config::default();
        let mut sec = "";
        for (i, it) in ITEMS.iter().enumerate() {
            if cfg!(unix) && matches!(it.key, "blur_radius" | "blur_saturation" | "blur_grain") { continue; } // размывает композитор, по своим настройкам
            if it.section != sec {
                sec = it.section;
                if !ys.is_empty() { y += self.px(18.0); }
                ys.push(y - top);
                self.label(l, sec, x, y + self.px(16.0), w, 14.5, p.accent, true);
                y += self.px(36.0);
            }
            let rh = self.px(38.0);
            let yc = y + rh / 2.0;
            let v = self.cfg.get(it.key).unwrap();
            // Строки за краем панели считаем, но не рисуем
            let seen = y < body.y + body.h && y + rh > body.y - self.px(900.0);
            let changed = Some(&v) != def.get(it.key).as_ref();
            if seen && !matches!(it.kind, Kind::Theme | Kind::Shaders | Kind::Profile) {
                let lw = self.label(l, it.label, x, yc, w * 0.5, 13.0, p.fg, false);
                if changed {
                    let q = Rect::new(x + lw + self.px(4.0), yc - self.px(11.0), self.px(22.0), self.px(22.0));
                    self.icon_button(l, '\u{e7a7}', q, 9.5, Hot::Reset(i));
                }
            }
            let right = x + w;
            match it.kind {
                Kind::Toggle => {
                    let on = v == Val::B(true);
                    let k = self.panel.knobs[i];
                    let k = self.anim(k, on as u32 as f32, dt);
                    self.panel.knobs[i] = k;
                    let q = Rect::new(right - self.px(40.0), yc - self.px(10.0), self.px(40.0), self.px(20.0));
                    l.round(q, q.h / 2.0, mix([p.fg[0], p.fg[1], p.fg[2], 0.16], p.accent, k));
                    let d = self.px(14.0);
                    l.round(Rect::new(q.x + self.px(3.0) + k * (q.w - d - self.px(6.0)), yc - d / 2.0, d, d), d / 2.0, mix(p.fg, p.on, k));
                    self.hot.push((Rect::new(right - self.px(60.0), y, self.px(60.0), rh), Hot::Toggle(i)));
                }
                Kind::Slider { min, max, unit, .. } => {
                    let Val::N(n) = v else { unreachable!() };
                    let vw = self.px(62.0);
                    let tw = (w * 0.5 - vw - self.px(8.0)).max(self.px(60.0));
                    let tr = Rect::new(right - vw - self.px(10.0) - tw, yc - self.px(2.0), tw, self.px(4.0));
                    let k = ((n as f32 - min) / (max - min)).clamp(0.0, 1.0);
                    l.round(tr, tr.h / 2.0, [p.fg[0], p.fg[1], p.fg[2], 0.16]);
                    l.round(Rect { w: tr.w * k, ..tr }, tr.h / 2.0, p.accent);
                    let grab = matches!(self.drag, Drag::Slider(j, _) if j == i);
                    let area = Rect::new(tr.x - self.px(8.0), y, tr.w + self.px(16.0), rh);
                    let d = self.px(if grab || self.over(area) { 16.0 } else { 14.0 });
                    l.round(Rect::new(tr.x + tr.w * k - d / 2.0, yc - d / 2.0, d, d), d / 2.0, p.accent);
                    self.hot.push((area, Hot::Slider(i)));
                    self.field(l, i, Rect::new(right - vw, yc - self.px(13.0), vw, self.px(26.0)), &if it.key == "corner_radius" && n < 0.0 { "авто".into() } else { number(n as f32, unit) }, "");
                }
                Kind::Choice(o) => {
                    let Val::S(s) = v else { unreachable!() };
                    let ws: Vec<f32> = o.iter().map(|x| self.ui_text(x.1, 12.0, false, false).1 + self.px(20.0)).collect();
                    let total: f32 = ws.iter().sum::<f32>() + self.px(4.0);
                    let lw = self.ui_text(it.label, 13.0, false, false).1 + self.px(36.0);
                    if total + lw > w { y += self.px(30.0); }
                    let yc = y + rh / 2.0;
                    let q = Rect::new((right - total).max(x), yc - self.px(15.0), total, self.px(30.0));
                    l.round(q, self.px(7.0), p.field);
                    let mut cx = q.x + self.px(2.0);
                    for (j, x) in o.iter().enumerate() {
                        let c = Rect::new(cx, q.y + self.px(2.0), ws[j], q.h - self.px(4.0));
                        let on = x.0 == s;
                        if on { l.round(c, self.px(5.0), p.accent); } else if self.over(c) { l.round(c, self.px(5.0), p.hover); }
                        self.center(l, x.1, c, 12.0, if on { p.on } else { p.fg }, false);
                        self.hot.push((c, Hot::Choice(i, j)));
                        cx += ws[j];
                    }
                }
                Kind::Text(hint) => { let Val::S(s) = v else { unreachable!() }; self.field(l, i, Rect::new(right - w * 0.5, yc - self.px(14.0), w * 0.5, self.px(28.0)), &s, hint); }
                Kind::Color => {
                    let Val::S(s) = v else { unreachable!() };
                    let auto = match it.key { "background" => self.theme.bg, "foreground" => self.theme.fg, "cursor_color" => self.theme.cursor, "selection_color" => self.theme.selection, "accent" => self.theme.colors[4], _ => 0x808080 };
                    let c = hex(&s).unwrap_or(auto);
                    let fw = self.px(92.0);
                    self.field(l, i, Rect::new(right - fw, yc - self.px(13.0), fw, self.px(26.0)), &s, if it.key == "border_color" { "системный" } else { "из темы" });
                    let q = Rect::new(right - fw - self.px(34.0), yc - self.px(13.0), self.px(26.0), self.px(26.0));
                    l.round(q, self.px(6.0), rgba(c, 1.0));
                    l.corners(q, [self.px(6.0); 4], self.dpi.round(), [p.fg[0], p.fg[1], p.fg[2], 0.3]);
                    self.hot.push((q, Hot::Swatch(i)));
                    if let Some((j, hv)) = self.panel.pick { if j == i {
                        self.picker(l, i, hv, right - self.px(240.0), y + rh);
                        y += self.px(130.0 + 30.0);
                    } }
                }
                Kind::Font => {
                    let q = Rect::new(right - w * 0.5, yc - self.px(14.0), w * 0.5, self.px(28.0));
                    l.round(q, self.px(6.0), if self.over(q) { p.line } else { p.field });
                    let name = self.cfg.font.clone();
                    self.label(l, &name, q.x + self.px(10.0), yc, q.w - self.px(40.0), 12.5, p.fg, false);
                    self.icon(l, if self.panel.font_open { '\u{e70e}' } else { '\u{e70d}' }, Rect::new(q.x + q.w - self.px(28.0), q.y, self.px(24.0), q.h), 9.0, p.dim);
                    self.hot.push((q, Hot::FontList));
                    if self.panel.font_open {
                        y += rh;
                        let all = self.panel.all_fonts;
                        let list: Vec<String> = self.panel.fonts.iter().filter(|f| f.1 || all).map(|f| f.0.clone()).collect();
                        for f in &list {
                            let q = Rect::new(x, y, w, self.px(30.0));
                            if y + q.h > body.y && y < body.y + body.h {
                                if *f == name { l.round(q, self.px(6.0), p.field); } else if self.over(q) { l.round(q, self.px(6.0), p.hover); }
                                self.label(l, f, q.x + self.px(12.0), q.y + q.h / 2.0, w, 12.5, if *f == name { p.accent } else { p.fg }, false);
                                self.hot.push((q, Hot::Font(f.clone())));
                            }
                            y += q.h;
                        }
                        let q = Rect::new(x, y, w, self.px(30.0));
                        self.label(l, if all { "Только моноширинные" } else { "Показать все шрифты" }, q.x + self.px(12.0), q.y + q.h / 2.0, w, 12.5, p.accent, false);
                        self.hot.push((q, Hot::FontAll));
                        y += self.px(38.0) - rh;
                    }
                }
                Kind::Theme => {
                    let n = if w > self.px(360.0) { 3 } else { 2 };
                    let g = self.px(8.0);
                    let cw = ((w - g * (n - 1) as f32) / n as f32).floor();
                    let chh = self.px(62.0);
                    let names: Vec<_> = self.themes.clone();
                    for (j, t) in names.iter().enumerate() {
                        let q = Rect::new(x + (cw + g) * (j % n) as f32, y + (chh + g) * (j / n) as f32, cw, chh);
                        if q.y + chh < body.y || q.y > body.y + body.h { continue; }
                        let on = t.name == self.cfg.theme;
                        l.round(q, self.px(8.0), rgba(t.bg, 1.0));
                        l.corners(q, [self.px(8.0); 4], self.px(if on { 2.0 } else { 1.0 }), if on { p.accent } else if self.over(q) { p.dim } else { [p.fg[0], p.fg[1], p.fg[2], 0.18] });
                        self.label(l, &t.name, q.x + self.px(10.0), q.y + self.px(18.0), cw - self.px(20.0), 11.5, rgba(t.fg, 1.0), false);
                        let d = (cw - self.px(20.0)) / 8.0;
                        for k in 0..8 { let dd = self.px(9.0); l.round(Rect::new(q.x + self.px(10.0) + d * k as f32, q.y + self.px(38.0), dd, dd), dd / 2.0, rgba(t.colors[if k == 0 { 8 } else { k }], 1.0)); }
                        self.hot.push((q, Hot::Theme(t.name.clone())));
                        if t.own {
                            let e = Rect::new(q.x + q.w - self.px(30.0), q.y + self.px(5.0), self.px(25.0), self.px(25.0));
                            if self.over(e) { l.round(e, self.px(6.0), [0.5, 0.5, 0.5, 0.3]); }
                            self.icon(l, '\u{e70f}', e, 10.5, rgba(t.fg, 1.0));
                            self.hot.push((e, Hot::ThemeEdit(t.name.clone())));
                        }
                    }
                    y += (chh + g) * names.len().div_ceil(n) as f32 + self.px(2.0);
                    let mut cx = x;
                    for (s, h) in [("Создать на основе текущей", Hot::ThemeNew), ("Вставить из буфера", Hot::ThemePaste), ("Папка", Hot::ThemeFolder)] { cx += self.button(l, s, cx, y, p.fg, h) + self.px(8.0); }
                    y += self.px(40.0);
                    let cur = self.themes.iter().find(|t| t.own && t.name == self.cfg.theme).cloned();
                    if let Some(t) = cur.filter(|_| self.panel.theme) { y = self.theme_editor(l, t, x, y, w); }
                    if std::mem::take(&mut self.panel.reveal_theme) { self.panel.scroll = self.panel.scroll.max(y - top + self.px(20.0) - body.h); self.animating = true; }
                    y += self.px(4.0) - rh;
                }
                Kind::Shaders => {
                    self.label(l, it.label, x, yc, w * 0.6, 13.0, p.dim, false);
                    let bw = self.px(130.0);
                    let q = Rect::new(right - bw, yc - self.px(14.0), bw, self.px(28.0));
                    l.round(q, self.px(6.0), if self.over(q) { p.line } else { p.field });
                    self.center(l, "Открыть папку", q, 12.0, p.fg, false);
                    self.hot.push((q, Hot::ShaderFolder));
                    for f in self.panel.shaders.clone() {
                        y += rh;
                        let at = self.cfg.shaders.iter().position(|s| *s == f);
                        let q = Rect::new(x, y, w, rh - self.px(4.0));
                        l.round(q, self.px(7.0), if self.over(q) { p.line } else { p.field });
                        let yc = q.y + q.h / 2.0;
                        let b = Rect::new(q.x + self.px(10.0), yc - self.px(9.0), self.px(18.0), self.px(18.0));
                        if let Some(n) = at { l.round(b, self.px(5.0), p.accent); self.center(l, &(n + 1).to_string(), b, 11.0, p.on, true); } else { l.corners(b, [self.px(5.0); 4], self.px(1.5), p.dim); }
                        self.label(l, &f, q.x + self.px(38.0), yc, w * 0.6, 12.5, p.fg, false);
                        self.hot.push((q, Hot::Shader(f.clone())));
                        if let Some(e) = self.shader_errors.get(&f).cloned() {
                            y += self.px(24.0);
                            self.label(l, e.lines().next().unwrap_or(""), x + self.px(10.0), y + rh - self.px(12.0), w - self.px(20.0), 11.0, rgba(self.theme.colors[1], 1.0), false);
                        }
                    }
                }
                Kind::Profile => {
                    self.label(l, it.label, x, yc, w, 13.0, p.dim, false);
                    y += rh;
                    let cur = if self.profiles.iter().any(|p| p.name == self.cfg.profile) { self.cfg.profile.clone() } else { self.profiles.first().map_or(String::new(), |p| p.name.clone()) };
                    let own = self.cfg.profiles.clone();
                    let found: Vec<_> = self.profiles.iter().filter(|p| !own.iter().any(|o| o.name == p.name && !o.command.is_empty())).cloned().collect();
                    for (k, f) in own.iter().chain(&found).enumerate() {
                        let mine = k < own.len();
                        let open = mine && self.panel.profile == Some(k);
                        let q = Rect::new(x, y, w, self.px(30.0));
                        let yc = q.y + q.h / 2.0;
                        if self.over(q) { l.round(q, self.px(6.0), p.hover); }
                        let d = self.px(16.0);
                        let b = Rect::new(q.x + self.px(8.0), yc - d / 2.0, d, d);
                        let on = f.name == cur && !f.command.is_empty();
                        l.corners(b, [d / 2.0; 4], if on { self.px(5.0) } else { self.px(1.5) }, if on { p.accent } else { p.dim });
                        self.label(l, &f.name, q.x + self.px(34.0), yc, w * 0.4 - self.px(34.0), 12.5, p.fg, false);
                        self.label(l, if f.command.is_empty() { "нет команды" } else { &f.command }, q.x + w * 0.42, yc, w * 0.58 - self.px(40.0), 11.0, p.dim, false);
                        self.hot.push((q, if f.command.is_empty() { Hot::ProfileEdit(k) } else { Hot::Profile(f.name.clone()) }));
                        let e = Rect::new(right - self.px(30.0), q.y + self.px(1.0), self.px(28.0), self.px(28.0));
                        self.icon_button(l, if open { '\u{e70e}' } else { '\u{e70f}' }, e, 11.0, if mine { Hot::ProfileEdit(k) } else { Hot::ProfileCopy(f.name.clone()) });
                        y += self.px(32.0);
                        if !open { continue; }
                        let (bx, bw) = (x + self.px(34.0), w - self.px(34.0));
                        for (j, (name, v, hint)) in [("Название", &f.name, "как в меню"), ("Команда", &f.command, "что запускать: путь к exe, ssh user@host"), ("Папка", &f.dir, "где открыть, пусто: домашняя")].into_iter().enumerate() {
                            let yc = y + self.px(17.0);
                            self.label(l, name, bx, yc, self.px(80.0), 12.5, p.fg, false);
                            self.field(l, ITEMS.len() + k * 3 + j, Rect::new(bx + self.px(80.0), yc - self.px(14.0), bw - self.px(80.0), self.px(28.0)), v, hint);
                            y += self.px(34.0);
                        }
                        let mut cx = bx + self.px(80.0);
                        if !f.command.is_empty() { cx += self.button(l, "Запустить", cx, y + self.px(4.0), p.fg, Hot::ProfileRun(k)) + self.px(8.0); }
                        let red = rgba(self.theme.colors[1], 1.0);
                        self.button(l, if self.panel.sure { "Точно удалить?" } else { "Удалить" }, cx, y + self.px(4.0), red, Hot::ProfileDelete(k));
                        y += self.px(44.0);
                        if std::mem::take(&mut self.panel.reveal) { self.panel.scroll = self.panel.scroll.max(y - top + self.px(50.0) - body.h); self.animating = true; }
                    }
                    self.button(l, "Добавить профиль", x, y + self.px(6.0), p.accent, Hot::ProfileAdd);
                    y += self.px(44.0) - rh;
                }
            }
            y += rh;
        }
        l.unclip();
        // Кнопки, уехавшие под заголовок или за низ, не нажимаются
        let mut k = 0;
        self.hot.retain(|h| { k += 1; k <= from || h.0.y + h.0.h > body.y && h.0.y < body.y + body.h });
        for h in self.hot.iter_mut().skip(from) { if h.0.y < body.y { h.0.h -= body.y - h.0.y; h.0.y = body.y; } }
        self.panel.height = y - top + self.px(24.0);
        self.panel.sections = ys;
        if self.panel.height > body.h {
            let th = (body.h * body.h / self.panel.height).max(self.px(30.0));
            l.round(Rect::new(r.x + r.w - self.px(6.0), body.y + (body.h - th) * (self.panel.pos / (self.panel.height - body.h)).clamp(0.0, 1.0), self.px(4.0), th), self.px(2.0), [p.fg[0], p.fg[1], p.fg[2], 0.2]);
        }
    }
    fn picker(&mut self, l: &mut List, i: usize, hv: [f32; 3], x: f32, y: f32) {
        let p = self.pal();
        let sq = Rect::new(x, y, self.px(240.0), self.px(130.0));
        l.hsv(sq, rgba(hsv(hv[0], 1.0, 1.0), 1.0));
        let hu = Rect::new(sq.x, sq.y + sq.h + self.px(8.0), sq.w, self.px(14.0));
        l.hue(hu);
        let d = self.px(12.0);
        l.corners(Rect::new(sq.x + sq.w * hv[1] - d / 2.0, sq.y + sq.h * (1.0 - hv[2]) - d / 2.0, d, d), [d / 2.0; 4], self.px(2.0), [1.0; 4]);
        l.rect(Rect::new(hu.x + hu.w * hv[0] - self.px(1.5), hu.y - self.px(2.0), self.px(3.0), hu.h + self.px(4.0)), p.fg);
        self.hot.push((sq, Hot::Pick(i, false)));
        self.hot.push((hu, Hot::Pick(i, true)));
    }
    /// Правка своей темы: название, двадцать цветов, палитра для выбранного. Возвращает нижний край.
    fn theme_editor(&mut self, l: &mut List, mut t: config::Theme, x: f32, top: f32, w: f32) -> f32 {
        let p = self.pal();
        let picked = self.panel.pick.filter(|k| (THEME..THEME_NAME).contains(&k.0));
        let pad = self.px(14.0);
        let (ix, iw, right) = (x + pad, w - 2.0 * pad, x + w - pad);
        let h = self.px(if picked.is_some() { 402.0 } else { 256.0 });
        l.round(Rect::new(x, top, w, h), self.px(10.0), [p.fg[0], p.fg[1], p.fg[2], 0.05]);
        let mut y = top + self.px(12.0);
        self.label(l, "Название", ix, y + self.px(14.0), iw * 0.4, 12.5, p.fg, false);
        self.field(l, THEME_NAME, Rect::new(ix + self.px(80.0), y, iw - self.px(80.0), self.px(28.0)), &t.name.clone(), "");
        y += self.px(42.0);
        let cw = iw / 4.0;
        let ring = |on: bool| if on { p.accent } else { [p.fg[0], p.fg[1], p.fg[2], 0.3] };
        for k in 16..20 {
            let q = Rect::new(ix + cw * (k - 16) as f32, y, self.px(28.0), self.px(28.0));
            let on = picked.is_some_and(|c| c.0 == THEME + k);
            l.round(q, self.px(6.0), rgba(*t.color(k), 1.0));
            l.corners(q, [self.px(6.0); 4], self.px(if on { 2.0 } else { 1.0 }), ring(on));
            self.label(l, COLORS[k], q.x, q.y + q.h + self.px(12.0), cw - self.px(4.0), 11.5, p.dim, false);
            self.hot.push((q, Hot::Swatch(THEME + k)));
        }
        y += self.px(56.0);
        let (g, cw) = (self.px(6.0), iw / 8.0);
        for k in 0..16 {
            let q = Rect::new(ix + cw * (k % 8) as f32, y + self.px(34.0) * (k / 8) as f32, cw - g, self.px(28.0));
            let on = picked.is_some_and(|c| c.0 == THEME + k);
            l.round(q, self.px(6.0), rgba(*t.color(k), 1.0));
            l.corners(q, [self.px(6.0); 4], self.px(if on { 2.0 } else { 1.0 }), ring(on));
            self.hot.push((q, Hot::Swatch(THEME + k)));
        }
        y += self.px(76.0);
        if let Some((i, hv)) = picked {
            self.picker(l, i, hv, ix, y);
            let tx = ix + self.px(254.0);
            self.label(l, COLORS[i - THEME], tx, y + self.px(12.0), right - tx, 12.5, p.fg, false);
            let v = format!("#{:06x}", *t.color(i - THEME));
            self.field(l, i, Rect::new(tx, y + self.px(28.0), (right - tx).min(self.px(100.0)), self.px(28.0)), &v, "");
        } else { self.label(l, "Щёлкни по цвету, чтобы изменить", ix, y + self.px(8.0), iw, 11.5, p.dim, false); }
        y = top + h - self.px(40.0);
        let bw = self.button(l, "Готово", ix, y, p.accent, Hot::ThemeDone);
        let red = rgba(self.theme.colors[1], 1.0);
        self.button(l, if self.panel.sure { "Точно удалить?" } else { "Удалить" }, ix + bw + self.px(8.0), y, red, Hot::ThemeDelete);
        top + h + self.px(8.0)
    }
    fn free_theme(&self, s: &str) -> String {
        let s = Some(config::theme_name(s)).filter(|s| !s.is_empty()).unwrap_or("Моя тема".into());
        let busy = |n: &str| self.themes.iter().any(|t| t.name.to_lowercase() == n.to_lowercase());
        if !busy(&s) { return s; }
        (2..).map(|k| format!("{s} {k}")).find(|n| !busy(n)).unwrap()
    }
    /// Новая своя тема сразу становится текущей и открывается для правки.
    fn add_theme(&mut self, mut t: config::Theme) {
        self.flush();
        t.name = self.free_theme(&t.name);
        t.own = true;
        if let Err(e) = t.save() { self.note(format!("Не удалось сохранить тему: {e}")); return; }
        let old = self.cfg.clone();
        self.cfg.theme = t.name.clone();
        // Отдельно заданные цвета перекрыли бы новую тему
        for s in [&mut self.cfg.background, &mut self.cfg.foreground, &mut self.cfg.cursor_color, &mut self.cfg.selection_color] { s.clear(); }
        self.themes.push(t);
        (self.panel.theme, self.panel.reveal_theme, self.panel.pick, self.panel.sure) = (true, true, None, false);
        self.changed(old);
    }
    fn own_theme(&mut self) -> Option<&mut config::Theme> { self.themes.iter_mut().find(|t| t.own && t.name == self.cfg.theme) }
    fn set_theme_color(&mut self, k: usize, c: u32) {
        let Some(t) = self.own_theme() else { return };
        *t.color(k) = c;
        self.theme_unsaved = Some(self.cfg.theme.clone());
        let old = self.cfg.clone();
        match k { 16 => self.cfg.foreground.clear(), 17 => self.cfg.background.clear(), 18 => self.cfg.cursor_color.clear(), 19 => self.cfg.selection_color.clear(), _ => {} }
        self.apply(Some(&old));
        self.save_soon();
    }
    fn rename_theme(&mut self, s: &str) {
        let was = self.cfg.theme.clone();
        let s = config::theme_name(s);
        if s.is_empty() || s == was || self.own_theme().is_none() { return; }
        self.save_soon();
        self.flush();
        // Смена одного регистра букв не считается занятым именем
        let name = if s.to_lowercase() == was.to_lowercase() { s } else { self.free_theme(&s) };
        if let Err(e) = std::fs::rename(config::theme_path(&was), config::theme_path(&name)) { self.note(format!("Не удалось переименовать тему: {e}")); return; }
        if let Some(t) = self.own_theme() { t.name = name.clone(); }
        let old = self.cfg.clone();
        self.cfg.theme = name;
        self.changed(old);
    }
    fn button(&mut self, l: &mut List, s: &str, x: f32, y: f32, c: Rgba, h: Hot) -> f32 {
        let p = self.pal();
        let q = Rect::new(x, y, self.ui_text(s, 12.0, false, false).1 + self.px(24.0), self.px(28.0));
        l.round(q, self.px(6.0), if self.over(q) { p.line } else { p.field });
        self.center(l, s, q, 12.0, c, false);
        self.hot.push((q, h));
        q.w
    }
    /// Поле ввода. Номера после ITEMS: название, команда и папка своих профилей, по три на профиль.
    fn field(&mut self, l: &mut List, i: usize, r: Rect, value: &str, hint: &str) {
        let p = self.pal();
        l.round(r, self.px(6.0), if self.over(r) { p.line } else { p.field });
        let yc = r.y + r.h / 2.0;
        let pad = self.px(8.0);
        let inner = Rect::new(r.x + pad, r.y, r.w - 2.0 * pad, r.h);
        self.hot.push((r, Hot::Text(i)));
        if let Some(e) = self.panel.edit.as_ref().filter(|e| e.item == i) {
            let (text, pos, fresh) = (e.text.clone(), e.pos, e.fresh);
            l.corners(r, [self.px(6.0); 4], self.px(1.5), p.accent);
            let cx = self.ui_text(&text[..pos], 12.5, false, false).1;
            let off = (cx - inner.w + self.px(2.0)).max(0.0);
            l.clip(inner);
            if fresh && !text.is_empty() { let w = self.ui_text(&text, 12.5, false, false).1; l.rect(Rect::new(inner.x - off, yc - self.px(9.0), w, self.px(18.0)), [p.accent[0], p.accent[1], p.accent[2], 0.35]); }
            self.label(l, &text, inner.x - off, yc, 1e6, 12.5, p.fg, false);
            l.rect(Rect::new(inner.x - off + cx, yc - self.px(8.0), self.px(1.5), self.px(16.0)), p.accent);
            l.unclip();
        } else if value.is_empty() { self.label(l, hint, inner.x, yc, inner.w, 12.0, [p.fg[0], p.fg[1], p.fg[2], 0.38], false); }
        else { self.label(l, value, inner.x, yc, inner.w, 12.5, p.fg, false); }
    }
    /// Клавиша в поле ввода. false: пусть обрабатывается дальше.
    pub fn panel_key(&mut self, vk: u16, chars: &[u16]) -> bool {
        self.dirty = true;
        let ctrl = self.mods.ctrl && !self.mods.alt;
        let clip = if ctrl && vk == b'V' as u16 || self.mods.shift && vk == 45 { self.get_clip() } else { None };
        if ctrl && matches!(vk, 0x43 | 0x58) { if let Some(t) = self.panel.edit.as_ref().map(|e| e.text.clone()).filter(|t| !t.is_empty()) { self.set_clip(&t); } }
        let Some(e) = &mut self.panel.edit else { return false };
        let prev = |s: &str, p: usize| s[..p].char_indices().next_back().map_or(0, |c| c.0);
        let next = |s: &str, p: usize| s[p..].chars().next().map_or(p, |c| p + c.len_utf8());
        match vk {
            27 => {
                let e = self.panel.edit.take().unwrap();
                if e.item >= THEME { if let Some(c) = hex(&e.was) { self.set_theme_color(e.item - THEME, c); self.panel.pick = Some((e.item, to_hsv(c))); } }
                else if e.item >= ITEMS.len() { let n = e.item - ITEMS.len(); self.set_profile(n / 3, n % 3, e.was); }
                return true;
            }
            13 | 9 => {
                let i = e.item;
                self.finish_edit();
                // Tab ведёт по полям профиля
                if vk == 9 && (ITEMS.len()..THEME).contains(&i) { let n = i - ITEMS.len(); self.edit_profile(n / 3, (n + if self.mods.shift { 2 } else { 1 }) % 3); }
                return true;
            }
            37 => { e.pos = prev(&e.text, e.pos); e.fresh = false; return true; }
            39 => { e.pos = next(&e.text, e.pos); e.fresh = false; return true; }
            36 => { e.pos = 0; e.fresh = false; return true; }
            35 => { e.pos = e.text.len(); e.fresh = false; return true; }
            0x41 if ctrl => { e.fresh = true; e.pos = e.text.len(); return true; }
            0x43 if ctrl => return true,
            0x58 if ctrl => { e.text.clear(); e.pos = 0; }
            8 | 46 if e.fresh || ctrl => { e.text.clear(); e.pos = 0; }
            8 => { let a = prev(&e.text, e.pos); e.text.replace_range(a..e.pos, ""); e.pos = a; }
            46 => { let b = next(&e.text, e.pos); let p = e.pos; e.text.replace_range(p..b, ""); }
            _ => {
                let t: String = clip.unwrap_or_else(|| String::from_utf16_lossy(chars)).chars().filter(|c| !c.is_control() && !matches!(c, '\u{200b}'..='\u{200f}' | '\u{202a}'..='\u{202e}' | '\u{feff}')).collect(); // невидимые знаки приезжают из свойств файла
                // Пока поле открыто, в терминал не уходит ничего
                if t.is_empty() { return true; }
                if e.fresh { e.text.clear(); e.pos = 0; }
                e.text.insert_str(e.pos, &t);
                e.pos += t.len();
            }
        }
        e.fresh = false;
        self.commit(false);
        true
    }
    pub fn finish_edit(&mut self) { if self.panel.edit.is_some() { self.commit(true); self.panel.edit = None; } }
    fn edit_profile(&mut self, i: usize, field: usize) {
        let Some(p) = self.cfg.profiles.get(i) else { return };
        let text = [&p.name, &p.command, &p.dir][field].clone();
        self.panel.edit = Some(Edit { item: ITEMS.len() + i * 3 + field, pos: text.len(), was: text.clone(), text, fresh: true });
    }
    fn set_profile(&mut self, i: usize, field: usize, s: String) {
        let old = self.cfg.clone();
        let name = if field == 0 { self.free_name(&s, i) } else { String::new() };
        let Some(p) = self.cfg.profiles.get_mut(i) else { return };
        match field {
            0 if s.is_empty() => return,
            0 => { let was = std::mem::replace(&mut p.name, name.clone()); if self.cfg.profile == was { self.cfg.profile = name; } }
            1 => {
                let name = program(&s).filter(|_| p.name.starts_with(NEW));
                p.command = s;
                if let Some(n) = name { let n = self.free_name(&n, i); self.cfg.profiles[i].name = n; }
            }
            _ => p.dir = s.trim_matches('"').into(),
        }
        self.changed(old);
    }
    fn edit_theme_name(&mut self) { let text = self.cfg.theme.clone(); self.panel.edit = Some(Edit { item: THEME_NAME, pos: text.len(), was: text.clone(), text, fresh: true }); }
    fn free_name(&self, s: &str, except: usize) -> String {
        let busy = |n: &str| self.cfg.profiles.iter().enumerate().any(|(j, p)| j != except && p.name == n);
        if !busy(s) { return s.into(); }
        (2..).map(|k| format!("{s} {k}")).find(|n| !busy(n)).unwrap()
    }
    fn add_profile(&mut self, p: config::Profile) {
        let old = self.cfg.clone();
        // Свои профили стоят первыми, поэтому прежний основной закрепляем явно
        if !self.profiles.iter().any(|p| p.name == self.cfg.profile) { if let Some(f) = self.profiles.first() { self.cfg.profile = f.name.clone(); } }
        self.cfg.profiles.push(p);
        let i = self.cfg.profiles.len() - 1;
        (self.panel.profile, self.panel.sure, self.panel.reveal) = (Some(i), false, true);
        self.changed(old);
        self.edit_profile(i, 0);
    }
    /// Текст и цвета применяются на ходу, числа и названия профилей только по Enter или щелчку мимо.
    fn commit(&mut self, done: bool) {
        let Some(e) = &self.panel.edit else { return };
        if e.item >= THEME {
            let (i, s) = (e.item, e.text.trim().to_string());
            if i == THEME_NAME { if done { self.rename_theme(&s); } return; }
            if let Some(c) = hex(&s).or(hex(&format!("#{s}")).filter(|_| s.len() == 6)) { self.set_theme_color(i - THEME, c); self.panel.pick = Some((i, to_hsv(c))); }
            return;
        }
        // Команда и папка действуют сразу, название после Enter: иначе по пути совпадало бы с чужими
        if e.item >= ITEMS.len() { let (n, t) = (e.item - ITEMS.len(), e.text.trim().to_string());
            // Путь к программе вставили в название или папку: это команда, а название берём из имени файла
            if n % 3 != 1 && self.cfg.profiles.get(n / 3).is_some_and(|p| p.command.is_empty()) { if let Some(name) = program(&t) {
                self.set_profile(n / 3, 1, t);
                self.set_profile(n / 3, n % 3, if n % 3 == 0 { name } else { String::new() });
                if !done { self.edit_profile(n / 3, n % 3); }
                return;
            } }
            if done || n % 3 > 0 { self.set_profile(n / 3, n % 3, t); } return; }
        let it = &ITEMS[e.item];
        let s = e.text.trim().trim_matches('"').to_string();
        let v = match it.kind {
            Kind::Slider { min, max, unit, .. } if done => {
                let k = if unit == "%" { 0.01 } else { 1.0 };
                let digits: String = s.replace(',', ".").chars().filter(|c| c.is_ascii_digit() || matches!(c, '.' | '-')).collect();
                match digits.parse::<f32>() { Ok(n) => Val::N((n * k).clamp(min, max) as f64), Err(_) => return }
            }
            Kind::Color if !s.is_empty() && hex(&s).is_none() => { let t = format!("#{s}"); if s.len() == 6 && hex(&t).is_some() { Val::S(t) } else { return } }
            Kind::Color | Kind::Text(_) => Val::S(s),
            _ => return,
        };
        self.set(e.item, v);
    }
    fn set(&mut self, i: usize, v: Val) {
        if i >= THEME { if let Val::S(s) = v { if let Some(c) = hex(&s) { self.set_theme_color(i - THEME, c); } } return; }
        let old = self.cfg.clone(); self.cfg.set(ITEMS[i].key, &v); self.changed(old); }

    // ---- мышь в интерфейсе

    pub fn press_hot(&mut self, r: Rect, h: Hot, b: Btn, x: f32, y: f32) {
        if b == Btn::Middle { if let Hot::Tab(i) | Hot::CloseTab(i) = h { self.close(i); } return; }
        if b == Btn::Right {
            // Как в терминале: правая кнопка вставляет
            if let Hot::Text(i) = h {
                if self.panel.edit.as_ref().is_none_or(|e| e.item != i) { self.press_hot(r, h, Btn::Left, x, y); }
                if let Some(c) = self.get_clip() { self.panel_key(0, &c.encode_utf16().collect::<Vec<_>>()); }
            }
            return;
        }
        if !matches!(h, Hot::MenuButton) && !matches!(h, Hot::Block) { self.menu = None; }
        self.finish_edit();
        if !matches!(h, Hot::ProfileDelete(_) | Hot::ThemeDelete | Hot::Block) { self.panel.sure = false; }
        let old = self.cfg.clone();
        match h {
            Hot::Tab(i) => { self.go(i); self.drag = Drag::Tab(self.tabs[i].uid, x - self.tabs[i].x, false); }
            Hot::CloseTab(i) => self.close(i),
            Hot::NewTab => self.open_default(),
            Hot::MenuButton => self.menu = if self.menu.is_some() { None } else { Some(0.0) },
            Hot::MenuItem(i) => { let p = self.profiles[i].clone(); self.open(p, None); }
            Hot::MenuSettings => self.panel.open = true,
            Hot::Minimize => self.asks.push(Ask::Minimize),
            Hot::Maximize => self.asks.push(Ask::Maximize),
            Hot::Close => self.asks.push(Ask::Close),
            Hot::Scrollbar(ty, th, top, hh) => { self.drag = Drag::Scrollbar(if y >= ty && y < ty + th { y - ty } else { th / 2.0 }); let _ = (top, hh); self.drag_ui(x, y); }
            Hot::PanelClose => self.panel.open = false,
            Hot::Nav(i) => self.panel.scroll = self.panel.sections.get(i).copied().unwrap_or(0.0),
            Hot::Toggle(i) => { let v = self.cfg.get(ITEMS[i].key) == Some(Val::B(true)); self.set(i, Val::B(!v)); }
            Hot::Slider(i) => { let g = self.px(8.0); self.drag = Drag::Slider(i, Rect::new(r.x + g, r.y, r.w - 2.0 * g, r.h)); self.drag_ui(x, y); }
            Hot::Choice(i, j) => if let Kind::Choice(o) = ITEMS[i].kind { self.set(i, Val::S(o[j].0.into())); },
            Hot::Text(i) if i >= THEME => if let Some(t) = self.own_theme() {
                let text = if i == THEME_NAME { t.name.clone() } else { format!("#{:06x}", *t.color(i - THEME)) };
                self.panel.edit = Some(Edit { item: i, pos: text.len(), was: text.clone(), text, fresh: true });
            },
            Hot::Swatch(i) if i >= THEME => if let Some(c) = self.own_theme().map(|t| *t.color(i - THEME)) {
                self.panel.pick = if self.panel.pick.is_some_and(|p| p.0 == i) { None } else { Some((i, to_hsv(c))) };
                self.panel.reveal_theme = true;
            },
            Hot::ThemeNew => { let mut t = self.theme.clone(); t.name = "Моя тема".into(); self.add_theme(t); self.edit_theme_name(); }
            Hot::ThemePaste => match self.get_clip().and_then(|s| config::Theme::from_text(&s, &self.theme)) {
                Some(t) => self.add_theme(t),
                None => self.note("В буфере нет темы. Подходит .conf от kitty или схема Windows Terminal"),
            },
            Hot::ThemeFolder => self.asks.push(Ask::Open(config::dir().join("themes").to_string_lossy().into())),
            // Тему только что переименовали этим же щелчком
            Hot::Theme(t) | Hot::ThemeEdit(t) if !self.themes.iter().any(|x| x.name == t) => {}
            Hot::ThemeEdit(t) => {
                let open = !(self.panel.theme && self.cfg.theme == t);
                (self.panel.theme, self.panel.reveal_theme, self.panel.pick) = (open, open, None);
                self.cfg.theme = t;
                self.changed(old);
            }
            Hot::ThemeDone => (self.panel.theme, self.panel.pick) = (false, None),
            Hot::ThemeDelete => if !self.panel.sure { self.panel.sure = true; } else if self.own_theme().is_some() {
                let name = self.cfg.theme.clone();
                (self.panel.theme, self.panel.pick, self.panel.sure, self.theme_unsaved) = (false, None, false, None);
                if let Err(e) = std::fs::remove_file(config::theme_path(&name)) { self.note(format!("Не удалось удалить тему: {e}")); }
                self.themes = config::themes();
                self.cfg.theme = Config::default().theme;
                self.changed(old);
            },
            Hot::Text(i) if i >= ITEMS.len() => { let n = i - ITEMS.len(); self.edit_profile(n / 3, n % 3); }
            Hot::Text(i) => {
                let text = match (self.cfg.get(ITEMS[i].key), ITEMS[i].kind) { (Some(Val::S(s)), _) => s, (Some(Val::N(n)), Kind::Slider { unit, .. }) => number(n as f32, unit).trim_end_matches(unit).to_string(), _ => String::new() };
                self.panel.edit = Some(Edit { item: i, pos: text.len(), was: text.clone(), text, fresh: true });
            }
            Hot::Swatch(i) => {
                let c = match self.cfg.get(ITEMS[i].key) { Some(Val::S(s)) => hex(&s), _ => None }.unwrap_or(match ITEMS[i].key { "background" => self.theme.bg, "foreground" => self.theme.fg, "cursor_color" => self.theme.cursor, "selection_color" => self.theme.selection, _ => self.theme.colors[4] });
                self.panel.pick = if self.panel.pick.is_some_and(|p| p.0 == i) { None } else { Some((i, to_hsv(c))) };
            }
            Hot::Pick(i, hue) => { self.drag = Drag::Pick(i, r, hue); self.drag_ui(x, y); }
            Hot::Reset(i) => { if let Some(v) = Config::default().get(ITEMS[i].key) { self.set(i, v); } }
            Hot::FontList => self.panel.font_open = !self.panel.font_open,
            Hot::FontAll => self.panel.all_fonts = !self.panel.all_fonts,
            Hot::Font(f) => { self.cfg.font = f; self.changed(old); }
            Hot::Theme(t) => { self.cfg.theme = t; self.changed(old); }
            Hot::Profile(t) => { self.cfg.profile = t; self.changed(old); }
            Hot::ProfileEdit(i) => (self.panel.profile, self.panel.reveal) = if self.panel.profile == Some(i) { (None, false) } else { (Some(i), true) },
            Hot::ProfileCopy(n) => if let Some(p) = self.profiles.iter().find(|p| p.name == n).cloned() { self.add_profile(p); },
            Hot::ProfileAdd => { let name = self.free_name(NEW, usize::MAX); self.add_profile(config::Profile { name, ..Default::default() }); }
            Hot::ProfileRun(i) => if let Some(p) = self.cfg.profiles.get(i).cloned() { self.open(p, None); },
            Hot::ProfileDelete(i) => if !self.panel.sure { self.panel.sure = true; } else if i < self.cfg.profiles.len() {
                let p = self.cfg.profiles.remove(i);
                if self.cfg.profile == p.name {
                    // Основным снова становится первый найденный в системе
                    self.cfg.profile = profiles(&self.cfg).into_iter().find(|p| !self.cfg.profiles.contains(p)).map_or(String::new(), |p| p.name);
                }
                (self.panel.profile, self.panel.sure) = (None, false);
                self.changed(old);
            },
            Hot::Shader(s) => { if let Some(i) = self.cfg.shaders.iter().position(|x| *x == s) { self.cfg.shaders.remove(i); } else { self.cfg.shaders.push(s); } self.changed(old); }
            Hot::ShaderFolder => self.asks.push(Ask::Open(config::dir().join("shaders").to_string_lossy().into())),
            Hot::ConfigFile => { let _ = self.cfg.save(); self.asks.push(Ask::Open(config::path().to_string_lossy().into())); }
            Hot::PasteYes => self.confirm_paste(true),
            Hot::PasteNo => self.confirm_paste(false),
            Hot::FindPrev => self.step_hit(true),
            Hot::FindNext => self.step_hit(false),
            Hot::FindClose => self.search = None,
            Hot::Bar | Hot::Block => {}
        }
        self.dirty = true;
    }
    pub fn drag_ui(&mut self, x: f32, y: f32) {
        match self.drag {
            Drag::Scrollbar(grab) => {
                let Some(&Hot::Scrollbar(_, th, top, h)) = self.hot.iter().map(|h| &h.1).find(|h| matches!(h, Hot::Scrollbar(..))) else { return };
                let t = &mut self.tabs[self.active];
                let max = t.sh.lock().top_index() as f32;
                let k = ((y - grab - top) / (h - th).max(1.0)).clamp(0.0, 1.0);
                t.scroll = (max * (1.0 - k)).round();
                t.pos = t.scroll;
                self.scroll_seen = std::time::Instant::now();
            }
            Drag::Tab(uid, grab, moved) => {
                let Some(i) = self.tabs.iter().position(|t| t.uid == uid) else { return };
                if !moved && (x - grab - self.tabs[i].x).abs() < self.px(6.0) { return; }
                self.drag = Drag::Tab(uid, grab, true);
                self.tabs[i].x = (x - grab).max(0.0);
                let (a, w) = (self.tabs[i].x, self.tabs[i].w);
                let j = if i > 0 && a < self.tabs[i - 1].x + self.tabs[i - 1].w * 0.4 { i - 1 } else if i + 1 < self.tabs.len() && a + w > self.tabs[i + 1].x + self.tabs[i + 1].w * 0.6 { i + 1 } else { i };
                if j != i { self.tabs.swap(i, j); self.active = j; }
            }
            Drag::Slider(i, r) => if let Kind::Slider { min, max, step, .. } = ITEMS[i].kind {
                let v = min + ((x - r.x) / r.w).clamp(0.0, 1.0) * (max - min);
                self.set(i, Val::N(((v / step).round() * step).clamp(min, max) as f64));
            },
            Drag::Pick(i, r, hue) => {
                let Some((j, mut c)) = self.panel.pick else { return };
                let (kx, ky) = (((x - r.x) / r.w).clamp(0.0, 1.0), ((y - r.y) / r.h).clamp(0.0, 1.0));
                if hue { c[0] = kx.min(0.999); } else { (c[1], c[2]) = (kx, 1.0 - ky); }
                self.panel.pick = Some((j, c));
                self.set(i, Val::S(format!("#{:06x}", hsv(c[0], c[1], c[2]))));
            }
            _ => {}
        }
        self.dirty = true;
    }
    pub fn wheel_ui(&mut self, x: f32, y: f32, n: f32) -> bool {
        if self.panel.open && self.panel_rect().has(x, y) { self.panel.scroll -= n * self.px(90.0); return true; }
        if self.bar_height(self.tabs.len()) > y { if self.tabs.len() > 1 { self.run(if n > 0.0 { "prev_tab" } else { "next_tab" }); } return true; }
        self.paste_ask.is_some() || self.menu.is_some()
    }
}
impl App {
    /// Новые файлы в папке появляются в открытых настройках сами.
    pub fn refresh_shaders(&mut self) {
        if self.panel.open { let v = shader_files(); if v != self.panel.shaders { self.panel.shaders = v; self.dirty = true; } }
    }
}
pub fn shader_files() -> Vec<String> {
    let mut v: Vec<String> = std::fs::read_dir(config::dir().join("shaders")).into_iter().flatten().flatten().map(|e| e.file_name().to_string_lossy().into_owned()).filter(|n| [".hlsl", ".glsl", ".frag"].iter().any(|e| n.ends_with(e))).collect();
    v.sort();
    v
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn hsv_round_trip() { for c in [0xff0000, 0x00ff00, 0x0000ff, 0x123456, 0xfedcba, 0x808080, 0, 0xffffff] { let h = to_hsv(c); assert_eq!(hsv(h[0], h[1], h[2]), c, "{c:x} {h:?}"); } }
}
