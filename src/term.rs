//! Модель терминала: экран, история, режимы, картинки. О рисовании ничего не знает.
use crate::image::{self, Image, Kitty, KittyDo, Placement, num};
use crate::vt::{Params, Sink};
use std::collections::{HashMap, VecDeque};
use std::sync::Arc;
use unicode_width::{UnicodeWidthChar, UnicodeWidthStr};

pub const BOLD: u16 = 1;
pub const DIM: u16 = 2;
pub const ITALIC: u16 = 4;
pub const BLINK: u16 = 8;
pub const INVERSE: u16 = 16;
pub const HIDDEN: u16 = 32;
pub const STRIKE: u16 = 64;
pub const OVERLINE: u16 = 128;
pub const WIDE: u16 = 256;
pub const SPACER: u16 = 512;
pub const UL_SHIFT: u16 = 10; // 3 бита: 1 линия, 2 двойная, 3 волна, 4 точки, 5 штрихи
pub const UL_MASK: u16 = 7 << UL_SHIFT;

/// Цвет: 0 = по умолчанию, 1<<24 | n = палитра, 2<<24 | rgb = прямой.
pub type Color = u32;
pub const CLUSTER: u32 = 0x8000_0000;

/// Виртуальная клетка, в которой ConPTY считает размер Sixel. С другой цифрой его курсор разойдётся с нашим.
pub const VCELL: (usize, usize) = (10, 20);

#[derive(Clone, Copy, PartialEq, Debug, Default)]
#[repr(C)]
pub struct Cell { pub ch: u32, pub fg: Color, pub bg: Color, pub ul: Color, pub flags: u16, pub link: u16 }

#[derive(Clone, Default, Debug)]
pub struct Row { pub cells: Vec<Cell>, pub wrapped: bool, pub prompt: bool }
impl Row {
    fn new(cols: usize, blank: Cell) -> Row { Row { cells: vec![blank; cols], wrapped: false, prompt: false } }
    fn used(&self) -> usize { self.cells.iter().rposition(|c| *c != Cell::default()).map_or(0, |p| p + 1) }
}

#[derive(Clone, Copy, Default)]
struct Saved { x: usize, y: usize, pen: Cell, origin: bool, wrap: bool, gl: usize, sets: [u8; 4] }

pub struct Screen {
    pub lines: VecDeque<Row>,
    /// Сколько строк уже ушло из начала истории: абсолютный номер строки = base + индекс.
    pub base: i64,
    pub x: usize,
    pub y: usize,
    pending_wrap: bool,
    top: usize,
    bottom: usize, // не включая
    saved: Saved,
    pub placements: Vec<Placement>,
}
impl Screen {
    fn new(cols: usize, rows: usize) -> Screen {
        Screen { lines: (0..rows).map(|_| Row::new(cols, Cell::default())).collect(), base: 0, x: 0, y: 0, pending_wrap: false, top: 0, bottom: rows, saved: Saved::default(), placements: vec![] }
    }
}

#[derive(Clone, Copy, PartialEq, Default, Debug)]
pub enum Mouse { #[default] Off, Click, Drag, Move }
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Shape { Block, Under, Bar }

pub enum Event { Title(String), Bell, Copy(String), Progress(u8, u8) }

#[derive(Clone, Default)]
pub struct Modes {
    pub app_cursor: bool, pub app_keypad: bool, pub mouse: Mouse, pub sgr_mouse: bool, pub focus: bool, pub paste: bool,
    pub win32_input: bool, pub hide_cursor: bool, pub reverse: bool, pub alt_scroll: bool,
    no_wrap: bool, origin: bool, insert: bool,
}

pub struct Term {
    pub cols: usize,
    pub rows: usize,
    pub main: Screen,
    alt: Option<Screen>,
    pub history: usize,
    pen: Cell,
    pub modes: Modes,
    tabs: Vec<bool>,
    gl: usize,
    sets: [u8; 4],
    last: char,
    clusters: Vec<Box<str>>,
    cluster_ids: HashMap<Box<str>, u32>,
    pub links: Vec<String>,
    kitty: Kitty,
    /// Палитра, если программа её поменяла: 0..255, затем текст, фон, курсор.
    pub palette: HashMap<usize, u32>,
    /// Цвета темы, чтобы отвечать на запросы OSC 4/10/11/12.
    pub theme: Vec<u32>,
    pub cursor: Option<(Shape, bool)>,
    pub sync: Option<std::time::Instant>,
    pub reply: Vec<u8>,
    pub events: Vec<Event>,
    pub cwd: Option<String>,
    pub version: u64,
    /// Куда отвечать на запросы программы.
    pub writer: Option<std::sync::mpsc::Sender<Vec<u8>>>,
}

fn rgb_text(c: u32) -> String {
    let (r, g, b) = (c >> 16 & 255, c >> 8 & 255, c & 255);
    format!("rgb:{r:02x}{r:02x}/{g:02x}{g:02x}/{b:02x}{b:02x}")
}
pub fn parse_color(s: &str) -> Option<u32> {
    let s = s.trim();
    if let Some(h) = s.strip_prefix('#') {
        if !h.is_ascii() { return None; }
        return match h.len() {
            3 => { let v = u32::from_str_radix(h, 16).ok()?; Some((v >> 8 & 15) * 17 << 16 | (v >> 4 & 15) * 17 << 8 | (v & 15) * 17) }
            6 => u32::from_str_radix(h, 16).ok(),
            _ => None,
        };
    }
    let mut out = 0;
    let parts: Vec<&str> = s.strip_prefix("rgb:")?.split('/').collect();
    if parts.len() != 3 { return None; }
    for p in parts {
        if p.is_empty() || p.len() > 4 { return None; }
        let v = u32::from_str_radix(p, 16).ok()?;
        out = out << 8 | v * 255 / ((1 << (4 * p.len())) - 1);
    }
    Some(out)
}

impl Term {
    pub fn new(cols: usize, rows: usize, history: usize) -> Term {
        let (cols, rows) = (cols.max(2), rows.max(1));
        Term {
            cols, rows, main: Screen::new(cols, rows), alt: None, history, pen: Cell::default(), modes: Modes { alt_scroll: true, ..Default::default() },
            tabs: (0..cols).map(|i| i % 8 == 0).collect(), gl: 0, sets: [b'B'; 4], last: ' ', clusters: vec![], cluster_ids: HashMap::new(),
            links: vec![], kitty: Kitty::default(), palette: HashMap::new(), theme: vec![], cursor: None, sync: None, reply: vec![], events: vec![], cwd: None, version: 0, writer: None,
        }
    }
    pub fn is_alt(&self) -> bool { self.alt.is_some() }
    pub fn screen(&self) -> &Screen { self.alt.as_ref().unwrap_or(&self.main) }
    fn s(&mut self) -> &mut Screen { self.alt.as_mut().unwrap_or(&mut self.main) }
    /// Индекс первой строки экрана внутри lines.
    pub fn top_index(&self) -> usize { self.screen().lines.len() - self.rows }
    pub fn screen_top(&self) -> i64 { self.screen().base + self.top_index() as i64 }
    pub fn line(&self, abs: i64) -> Option<&Row> {
        let s = self.screen();
        usize::try_from(abs - s.base).ok().and_then(|i| s.lines.get(i))
    }
    fn row(&mut self, y: usize) -> &mut Row {
        let top = self.top_index();
        &mut self.s().lines[top + y]
    }
    fn blank(&self) -> Cell { Cell { bg: self.pen.bg, ..Cell::default() } }
    pub fn text_of(&self, ch: u32, out: &mut String) {
        if ch & CLUSTER != 0 { out.push_str(&self.clusters[(ch & !CLUSTER) as usize]); }
        else { out.push(char::from_u32(ch).filter(|&c| c != '\0').unwrap_or(' ')); }
    }
    fn cluster(&mut self, s: &str) -> Option<u32> {
        if let Some(&i) = self.cluster_ids.get(s) { return Some(i | CLUSTER); }
        if self.clusters.len() >= 1 << 18 { return None; }
        let i = self.clusters.len() as u32;
        self.clusters.push(s.into());
        self.cluster_ids.insert(s.into(), i);
        Some(i | CLUSTER)
    }

    // ---- печать

    fn put(&mut self, ch: u32, w: usize) {
        let cols = self.cols;
        if self.screen().pending_wrap {
            if !self.modes.no_wrap {
                let y = self.screen().y;
                self.row(y).wrapped = true;
                self.s().x = 0;
                self.index();
            }
            self.s().pending_wrap = false;
        }
        if w == 2 && self.screen().x + 1 >= cols {
            if self.modes.no_wrap { return; }
            let (y, x, b) = (self.screen().y, self.screen().x, self.blank());
            let r = self.row(y);
            r.cells[x] = b;
            r.wrapped = true;
            self.s().x = 0;
            self.index();
        }
        let (x, y) = (self.screen().x, self.screen().y);
        if self.modes.insert {
            let r = self.row(y);
            for _ in 0..w { r.cells.pop(); r.cells.insert(x, Cell::default()); }
        }
        let mut c = self.pen;
        c.ch = ch;
        if w == 2 { c.flags |= WIDE; }
        self.split_wide(x, x + w);
        let r = self.row(y);
        r.cells[x] = c;
        if w == 2 {
            c.ch = 0;
            c.flags = c.flags & !WIDE | SPACER;
            r.cells[x + 1] = c;
        }
        if !self.screen().placements.is_empty() { self.punch(y, x, x + w); }
        let s = self.s();
        if x + w >= cols { s.x = cols - 1; s.pending_wrap = true; } else { s.x = x + w; }
    }
    /// Стирая половину широкого символа, убираем и вторую.
    fn split_wide(&mut self, a: usize, b: usize) {
        let (y, cols) = (self.screen().y, self.cols);
        let r = self.row(y);
        if a > 0 && r.cells[a].flags & SPACER != 0 { r.cells[a - 1].ch = 0; r.cells[a - 1].flags &= !WIDE; }
        if b < cols && r.cells[b].flags & SPACER != 0 { r.cells[b].flags &= !SPACER; }
    }
    /// Текст поверх Sixel вырезает в нём клетки.
    fn punch(&mut self, y: usize, a: usize, b: usize) {
        let abs = self.screen_top() + y as i64;
        for p in &mut self.s().placements {
            if p.id != 0 || abs < p.line || abs >= p.line + p.rows as i64 || b <= p.col || a >= p.col + p.cols { continue; }
            let row = (abs - p.line) as usize;
            let n = p.rows * p.cols;
            let h = p.holes.get_or_insert_with(|| vec![false; n]);
            for c in a.max(p.col)..b.min(p.col + p.cols) { h[row * p.cols + c - p.col] = true; }
        }
        self.s().placements.retain(|p| !p.holes.as_ref().is_some_and(|h| h.iter().all(|&x| x)));
    }
    /// Приклеивает символ нулевой ширины (или часть эмодзи) к предыдущей клетке.
    fn join(&mut self, c: char, widen: bool) -> bool {
        let (mut x, y) = (self.screen().x, self.screen().y);
        if !self.screen().pending_wrap { if x == 0 { return false; } x -= 1; }
        if self.row(y).cells[x].flags & SPACER != 0 && x > 0 { x -= 1; }
        let cell = self.row(y).cells[x];
        if cell.ch == 0 { return false; }
        let mut s = String::new();
        self.text_of(cell.ch, &mut s);
        if s.len() > 64 { return true; }
        s.push(c);
        let Some(id) = self.cluster(&s) else { return true };
        self.row(y).cells[x].ch = id;
        if widen && cell.flags & WIDE == 0 && x + 1 < self.cols && !self.screen().pending_wrap {
            self.row(y).cells[x].flags |= WIDE;
            let mut sp = cell;
            sp.ch = 0;
            sp.flags |= SPACER;
            self.row(y).cells[x + 1] = sp;
            let cols = self.cols;
            let s = self.s();
            if x + 2 >= cols { s.x = cols - 1; s.pending_wrap = true; } else { s.x = x + 2; }
        }
        true
    }
    fn prev_text(&self) -> String {
        let s = self.screen();
        let mut out = String::new();
        let mut x = s.x;
        if !s.pending_wrap { if x == 0 { return out; } x -= 1; }
        let r = &s.lines[self.top_index() + s.y];
        if r.cells[x].flags & SPACER != 0 && x > 0 { x -= 1; }
        self.text_of(r.cells[x].ch, &mut out);
        out
    }

    // ---- движение и прокрутка

    fn index(&mut self) {
        let (y, bottom, rows) = (self.screen().y, self.screen().bottom, self.rows);
        if y + 1 == bottom { self.scroll_up(1); } else if y + 1 < rows { self.s().y += 1; }
    }
    fn scroll_up(&mut self, n: usize) {
        let (cols, b, history) = (self.cols, self.blank(), self.history);
        let (alt, rows) = (self.alt.is_some(), self.rows);
        let s = self.s();
        let n = n.min(s.bottom - s.top);
        for _ in 0..n {
            let first = s.lines.len() - rows;
            if s.top == 0 && !alt {
                // Верх области уходит в историю
                let at = first + s.bottom;
                let row = Row::new(cols, b);
                if at == s.lines.len() { s.lines.push_back(row); } else { s.lines.insert(at, row); }
                let gone = &mut s.lines[first];
                let used = gone.used();
                gone.cells.truncate(used);
                gone.cells.shrink_to_fit();
                if s.lines.len() > rows + history { s.lines.pop_front(); s.base += 1; }
            } else {
                let at = first + s.top;
                let mut row = s.lines.remove(at).unwrap();
                row.cells.fill(b);
                (row.wrapped, row.prompt) = (false, false);
                s.lines.insert(first + s.bottom - 1, row);
                let (a, z) = (s.base + (first + s.top) as i64, s.base + (first + s.bottom) as i64);
                for p in &mut s.placements { if p.line >= a && p.line < z { p.line -= 1; } }
            }
        }
        let base = s.base;
        s.placements.retain(|p| p.line + p.rows as i64 > base);
    }
    fn scroll_down(&mut self, n: usize) {
        let b = self.blank();
        let rows = self.rows;
        let s = self.s();
        let first = s.lines.len() - rows;
        for _ in 0..n.min(s.bottom - s.top) {
            let mut row = s.lines.remove(first + s.bottom - 1).unwrap();
            row.cells.fill(b);
            (row.wrapped, row.prompt) = (false, false);
            s.lines.insert(first + s.top, row);
            let (a, z) = (s.base + (first + s.top) as i64, s.base + (first + s.bottom) as i64);
            for p in &mut s.placements { if p.line >= a && p.line < z { p.line += 1; } }
        }
    }
    fn goto(&mut self, x: usize, y: usize) {
        let (cols, rows, origin) = (self.cols, self.rows, self.modes.origin);
        let s = self.s();
        let (lo, hi) = if origin { (s.top, s.bottom - 1) } else { (0, rows - 1) };
        s.x = x.min(cols - 1);
        s.y = (y + lo).min(hi);
        s.pending_wrap = false;
    }
    fn erase(&mut self, y: usize, a: usize, b: usize) {
        let blank = self.blank();
        let b = b.min(self.cols);
        if a >= b { return; }
        if y == self.screen().y { self.split_wide(a, b); }
        let r = self.row(y);
        r.cells[a..b].fill(blank);
        if b == r.cells.len() { r.wrapped = false; }
        if !self.screen().placements.is_empty() { self.punch(y, a, b); }
    }
    fn erase_images(&mut self, y0: usize, y1: usize) {
        let t = self.screen_top();
        let (a, b) = (t + y0 as i64, t + y1 as i64);
        self.s().placements.retain(|p| p.line + p.rows as i64 <= a || p.line >= b);
    }
    fn save(&mut self) {
        let (pen, origin, gl, sets) = (self.pen, self.modes.origin, self.gl, self.sets);
        let s = self.s();
        s.saved = Saved { x: s.x, y: s.y, pen, origin, wrap: s.pending_wrap, gl, sets };
    }
    fn restore(&mut self) {
        let v = self.screen().saved;
        self.pen = v.pen;
        self.modes.origin = v.origin;
        self.gl = v.gl;
        self.sets = if v.sets == [0; 4] { [b'B'; 4] } else { v.sets };
        let (c, r) = (self.cols - 1, self.rows - 1);
        let s = self.s();
        (s.x, s.y, s.pending_wrap) = (v.x.min(c), v.y.min(r), v.wrap && v.x >= c);
    }
    fn set_alt(&mut self, on: bool) {
        if on == self.alt.is_some() { return; }
        if on {
            let mut a = Screen::new(self.cols, self.rows);
            (a.x, a.y) = (self.main.x, self.main.y);
            self.alt = Some(a);
        } else if let Some(a) = self.alt.take() {
            (self.main.x, self.main.y) = (a.x.min(self.cols - 1), a.y.min(self.rows - 1));
            self.main.pending_wrap = false;
        }
    }
    fn reset(&mut self) {
        let mut n = Term::new(self.cols, self.rows, self.history);
        n.theme = std::mem::take(&mut self.theme);
        n.reply = std::mem::take(&mut self.reply);
        n.events = std::mem::take(&mut self.events);
        n.cwd = self.cwd.take();
        // Этот режим включает сам ConPTY один раз при старте, программа внутри его не вернёт.
        n.modes.win32_input = self.modes.win32_input;
        n.modes.focus = self.modes.focus;
        n.version = self.version;
        n.writer = self.writer.take();
        n.main.base = self.main.base + self.main.lines.len() as i64;
        *self = n;
    }

    // ---- размер

    pub fn resize(&mut self, cols: usize, rows: usize) {
        let (cols, rows) = (cols.max(2), rows.max(1));
        if (cols, rows) == (self.cols, self.rows) { return; }
        let old_rows = self.rows;
        reflow(&mut self.main, old_rows, cols, rows, self.history);
        if let Some(a) = &mut self.alt {
            for r in &mut a.lines { r.cells.resize(cols, Cell::default()); r.wrapped = false; }
            while a.lines.len() > rows { if a.y >= rows { a.lines.pop_front(); a.y -= 1; a.base += 1; } else { a.lines.pop_back(); } }
            while a.lines.len() < rows { a.lines.push_back(Row::new(cols, Cell::default())); }
            a.x = a.x.min(cols - 1);
            a.y = a.y.min(rows - 1);
            (a.top, a.bottom, a.pending_wrap) = (0, rows, false);
        }
        self.cols = cols;
        self.rows = rows;
        self.tabs = (0..cols).map(|i| i % 8 == 0).collect();
        self.version += 1;
    }

    // ---- текст

    /// Текст между двумя точками (абсолютная строка, столбец), конец не включается.
    pub fn text(&self, a: (i64, usize), b: (i64, usize), block: bool) -> String {
        let mut out = String::new();
        for l in a.0..=b.0 {
            let Some(r) = self.line(l) else { continue };
            let (from, to) = if block { (a.1.min(b.1), a.1.max(b.1)) } else { (if l == a.0 { a.1 } else { 0 }, if l == b.0 { b.1 } else { usize::MAX }) };
            let mut s = String::new();
            for c in r.cells.iter().take(to).skip(from) { if c.flags & SPACER == 0 { self.text_of(c.ch, &mut s); } }
            let joined = r.wrapped && !block && l != b.0;
            out.push_str(if joined { &s } else { s.trim_end() });
            if l != b.0 && !joined { out.push_str("\r\n"); }
        }
        out
    }
    /// Строка целиком: символ и столбец, где он стоит (для поиска и ссылок).
    pub fn chars(&self, abs: i64) -> Vec<(char, usize)> {
        let mut v = vec![];
        let mut s = String::new();
        if let Some(r) = self.line(abs) {
            for (i, c) in r.cells.iter().enumerate() {
                if c.flags & SPACER != 0 { continue; }
                s.clear();
                self.text_of(c.ch, &mut s);
                v.extend(s.chars().map(|ch| (ch, i)));
            }
        }
        v
    }

    // ---- картинки

    fn place(&mut self, image: Arc<Image>, id: u32, k: &HashMap<u8, String>, sixel: bool) {
        let n = |c, d| num(k, c).unwrap_or(d);
        let (iw, ih) = (image.w as f32, image.h as f32);
        let sx = (n(b'x', 0).max(0) as f32).min(iw);
        let sy = (n(b'y', 0).max(0) as f32).min(ih);
        let mut sw = n(b'w', 0).max(0) as f32;
        let mut sh = n(b'h', 0).max(0) as f32;
        if sw == 0.0 { sw = iw; }
        if sh == 0.0 { sh = ih; }
        (sw, sh) = (sw.min(iw - sx), sh.min(ih - sy));
        if sw <= 0.0 || sh <= 0.0 { return; }
        let (vw, vh) = (VCELL.0 as f32, VCELL.1 as f32);
        let (c, r) = (n(b'c', 0).clamp(0, 1000) as f32, n(b'r', 0).clamp(0, 1000) as f32);
        let size = match (c > 0.0, r > 0.0) {
            (true, true) => [c, r],
            (true, false) => [c, c * vw * sh / sw / vh],
            (false, true) => [r * vh * sw / sh / vw, r],
            _ => [sw / vw, sh / vh],
        };
        let (cols, rows) = ((size[0].ceil() as usize).max(1), (size[1].ceil() as usize).max(1));
        let pid = n(b'p', 0) as u32;
        let (x, y) = (self.screen().x, self.screen().y);
        let mut line = self.screen_top() + y as i64;
        if sixel {
            // Картинка сама прокручивает экран, курсор остаётся на её последней строке
            for _ in 1..rows { self.index(); }
            line = self.screen_top() + self.screen().y as i64 - (rows as i64 - 1);
        }
        let p = Placement { image, id, pid, line, col: x, cols, rows, src: [sx, sy, sw, sh], size, offset: [n(b'X', 0) as f32, n(b'Y', 0) as f32], z: n(b'z', if sixel { -1 } else { 0 }) as i32, holes: None };
        let s = self.s();
        s.placements.retain(|q| if sixel { !(q.id == 0 && q.line >= line && q.line + q.rows as i64 <= line + rows as i64 && q.col >= x && q.col + q.cols <= x + cols) } else { !(q.id == id && pid != 0 && q.pid == pid) });
        s.placements.push(p);
        if s.placements.len() > 2000 { s.placements.remove(0); }
        if !sixel && n(b'C', 0) != 1 {
            for _ in 1..rows { self.index(); }
            let cols_max = self.cols - 1;
            let s = self.s();
            s.x = (x + cols).min(cols_max);
            s.pending_wrap = false;
        }
    }
    fn kitty_delete(&mut self, k: &HashMap<u8, String>) {
        let d = k.get(&b'd').and_then(|s| s.bytes().next()).unwrap_or(b'a');
        let n = |c| num(k, c).unwrap_or(0);
        let top = self.screen_top();
        let (cx, cy) = (self.screen().x, top + self.screen().y as i64);
        let (id, pid, x, y, z) = (n(b'i') as u32, n(b'p') as u32, n(b'x') - 1, top + n(b'y') - 1, n(b'z') as i32);
        let rows = self.rows as i64;
        let hit = |p: &Placement, x: i64, y: i64| x >= p.col as i64 && x < (p.col + p.cols) as i64 && y >= p.line && y < p.line + p.rows as i64;
        let mut gone = vec![];
        self.s().placements.retain(|p| {
            if p.id == 0 { return true; }
            let del = match d.to_ascii_lowercase() {
                b'a' => p.line + p.rows as i64 > top && p.line < top + rows,
                b'i' => p.id == id && (pid == 0 || p.pid == pid),
                b'c' => hit(p, cx as i64, cy),
                b'p' => hit(p, x, y),
                b'q' => hit(p, x, y) && p.z == z,
                b'x' => x >= p.col as i64 && x < (p.col + p.cols) as i64,
                b'y' => y >= p.line && y < p.line + p.rows as i64,
                b'z' => p.z == z,
                _ => false,
            };
            if del { gone.push(p.id); }
            !del
        });
        if d.is_ascii_uppercase() {
            if d == b'I' { gone.push(id); }
            for g in gone { if !self.screen().placements.iter().any(|p| p.id == g) { self.kitty.forget(g); } }
        }
    }

    // ---- SGR

    fn sgr(&mut self, p: &Params) {
        let g = p.groups();
        let mut i = 0;
        while i < g.len() {
            let c = &g[i];
            let pen = &mut self.pen;
            match c[0] {
                0 => *pen = Cell { link: pen.link, ..Cell::default() },
                1 => pen.flags |= BOLD,
                2 => pen.flags |= DIM,
                3 => pen.flags |= ITALIC,
                4 => { let s = c.get(1).copied().unwrap_or(1).min(5) as u16; pen.flags = pen.flags & !UL_MASK | s << UL_SHIFT; }
                5 | 6 => pen.flags |= BLINK,
                7 => pen.flags |= INVERSE,
                8 => pen.flags |= HIDDEN,
                9 => pen.flags |= STRIKE,
                21 => pen.flags = pen.flags & !UL_MASK | 2 << UL_SHIFT,
                22 => pen.flags &= !(BOLD | DIM),
                23 => pen.flags &= !ITALIC,
                24 => pen.flags &= !UL_MASK,
                25 => pen.flags &= !BLINK,
                27 => pen.flags &= !INVERSE,
                28 => pen.flags &= !HIDDEN,
                29 => pen.flags &= !STRIKE,
                53 => pen.flags |= OVERLINE,
                55 => pen.flags &= !OVERLINE,
                n @ 30..=37 => pen.fg = 1 << 24 | n - 30,
                n @ 40..=47 => pen.bg = 1 << 24 | n - 40,
                n @ 90..=97 => pen.fg = 1 << 24 | n - 82,
                n @ 100..=107 => pen.bg = 1 << 24 | n - 92,
                39 => pen.fg = 0,
                49 => pen.bg = 0,
                59 => pen.ul = 0,
                n @ (38 | 48 | 58) => {
                    let col = if c.len() > 1 {
                        match (c[1], c.len()) {
                            (5, 3..) => Some(1 << 24 | c[2] & 255),
                            (2, 6..) => Some(rgb(c[3], c[4], c[5])),
                            (2, 5) => Some(rgb(c[2], c[3], c[4])),
                            _ => None,
                        }
                    } else {
                        let at = |k: usize| g.get(i + k).map_or(0, |v| v[0]);
                        match at(1) {
                            5 => { let v = at(2); i += 2; Some(1 << 24 | v & 255) }
                            2 => { let v = rgb(at(2), at(3), at(4)); i += 4; Some(v) }
                            _ => None,
                        }
                    };
                    if let Some(v) = col { match n { 38 => pen.fg = v, 48 => pen.bg = v, _ => pen.ul = v } }
                }
                _ => {}
            }
            i += 1;
        }
    }
    fn mode(&mut self, n: u32, on: bool) {
        let m = &mut self.modes;
        match n {
            1 => m.app_cursor = on,
            5 => m.reverse = on,
            6 => { m.origin = on; self.goto(0, 0); }
            7 => m.no_wrap = !on,
            12 => { let s = self.cursor.map_or(Shape::Block, |c| c.0); self.cursor = Some((s, on)); }
            25 => m.hide_cursor = !on,
            9 | 1000 => m.mouse = if on { Mouse::Click } else { Mouse::Off },
            1002 => m.mouse = if on { Mouse::Drag } else { Mouse::Off },
            1003 => m.mouse = if on { Mouse::Move } else { Mouse::Off },
            1004 => m.focus = on,
            1006 => m.sgr_mouse = on,
            1007 => m.alt_scroll = on,
            2004 => m.paste = on,
            2026 => self.sync = on.then(std::time::Instant::now),
            9001 => m.win32_input = on && cfg!(windows),
            47 | 1047 => self.set_alt(on),
            1048 => if on { self.save() } else { self.restore() },
            1049 => if on { if !self.is_alt() { self.save(); } self.set_alt(true); } else if self.is_alt() { self.set_alt(false); self.restore(); },
            _ => {}
        }
    }
    fn mode_state(&self, n: u32) -> u32 {
        let m = &self.modes;
        let on = match n {
            1 => m.app_cursor, 5 => m.reverse, 6 => m.origin, 7 => !m.no_wrap, 25 => !m.hide_cursor,
            1000 => m.mouse == Mouse::Click, 1002 => m.mouse == Mouse::Drag, 1003 => m.mouse == Mouse::Move,
            1004 => m.focus, 1006 => m.sgr_mouse, 1007 => m.alt_scroll, 2004 => m.paste, 2026 => self.sync.is_some(), 9001 => m.win32_input,
            47 | 1047 | 1049 => self.is_alt(),
            _ => return 0,
        };
        if on { 1 } else { 2 }
    }
    fn answer(&mut self, s: impl AsRef<str>) { self.reply.extend_from_slice(s.as_ref().as_bytes()); }
    fn color_query(&mut self, slot: usize, head: &str, v: &str) {
        if v == "?" {
            let c = self.palette.get(&slot).or_else(|| self.theme.get(slot)).copied().unwrap_or(0);
            self.answer(format!("\x1b]{head};{}\x1b\\", rgb_text(c)));
        } else if let Some(c) = parse_color(v) { self.palette.insert(slot, c); }
    }
    fn link(&mut self, uri: &str) {
        self.pen.link = if uri.is_empty() { 0 } else if let Some(i) = self.links.iter().rposition(|l| l == uri) { i as u16 + 1 }
            else if self.links.len() < 65000 { self.links.push(uri.into()); self.links.len() as u16 } else { 0 };
    }
}
fn rgb(r: u32, g: u32, b: u32) -> u32 { 2 << 24 | r.min(255) << 16 | g.min(255) << 8 | b.min(255) }

/// Перенос строк при смене размера. Экран и история переносятся отдельно: так же делает ConPTY,
/// который истории не видит, и только так курсор у нас и у него остаётся на одной строке.
fn reflow(s: &mut Screen, old_rows: usize, cols: usize, rows: usize, history: usize) {
    let first = s.lines.len() - old_rows;
    let old_base = s.base;
    let all: Vec<Row> = s.lines.drain(..).collect();
    let cur = first + s.y;
    // Куда попала каждая старая строка (для картинок)
    let mut moved: Vec<usize> = Vec::with_capacity(all.len());
    let mut out: Vec<Row> = Vec::with_capacity(all.len());
    let (mut nx, mut ny) = (0, 0);
    let mut screen_at = 0;
    let last_used = all.iter().rposition(|r| r.used() > 0).unwrap_or(0).max(cur);
    let mut i = 0;
    while i < all.len() && i <= last_used {
        if i == first { screen_at = out.len(); }
        // Логическая строка: до конца переноса, но не через границу экрана
        let mut j = i;
        while all[j].wrapped && j + 1 < all.len() && j + 1 != first && j < last_used { j += 1; }
        let start = out.len();
        let mut row = Row { cells: Vec::with_capacity(cols), wrapped: false, prompt: all[i].prompt };
        for k in i..=j {
            let r = &all[k];
            let used = if r.wrapped && k < j { r.cells.len() } else { r.used() };
            if r.wrapped && k == j && j + 1 == first { /* хвост истории, продолжается на экране */ }
            moved.push(out.len());
            for (x, c) in r.cells[..used].iter().enumerate() {
                if c.flags & SPACER != 0 { continue; }
                let w = if c.flags & WIDE != 0 { 2 } else { 1 };
                if row.cells.len() + w > cols {
                    row.cells.resize(cols, Cell::default());
                    row.wrapped = true;
                    out.push(std::mem::take(&mut row));
                }
                if k == cur && x == s.x { (nx, ny) = (row.cells.len(), out.len()); }
                row.cells.push(*c);
                if w == 2 { row.cells.push(Cell { ch: 0, flags: c.flags & !WIDE | SPACER, ..*c }); }
            }
            if k == cur && s.x >= used { (nx, ny) = ((row.cells.len() + s.x - used).min(cols - 1), out.len()); }
        }
        row.wrapped = all[j].wrapped && j + 1 == first;
        out.push(row);
        debug_assert!(out.len() > start);
        i = j + 1;
    }
    if first > last_used || first >= all.len() { screen_at = out.len(); }
    // Лишнее сверху уходит в историю, недостающее дополняется пустыми строками снизу
    while out.len() - screen_at > rows {
        if ny + 1 < out.len() && out.last().is_some_and(|r| r.used() == 0) { out.pop(); } else { screen_at += 1; }
    }
    if ny < screen_at { screen_at = ny; out.truncate(screen_at + rows); }
    let blank = Cell::default();
    while out.len() - screen_at < rows { out.push(Row::new(cols, blank)); }
    for r in &mut out[screen_at..] { r.cells.resize(cols, blank); }
    s.lines = out.into();
    let total = s.lines.len();
    for p in &mut s.placements {
        if let Some(&m) = usize::try_from(p.line - old_base).ok().and_then(|i| moved.get(i)) { p.line = old_base + m as i64; }
    }
    s.placements.retain(|p| p.line < old_base + total as i64);
    while s.lines.len() > rows + history { s.lines.pop_front(); s.base += 1; }
    s.y = ny + rows - total;
    s.x = nx.min(cols - 1);
    (s.top, s.bottom, s.pending_wrap) = (0, rows, false);
    s.saved.x = s.saved.x.min(cols - 1);
    s.saved.y = s.saved.y.min(rows - 1);
}

fn emoji_mod(c: char) -> bool { ('\u{1f3fb}'..='\u{1f3ff}').contains(&c) }
fn regional(c: char) -> bool { ('\u{1f1e6}'..='\u{1f1ff}').contains(&c) }

impl Sink for Term {
    fn ascii(&mut self, s: &[u8]) {
        if self.sets[self.gl] != b'B' || self.modes.insert || self.modes.no_wrap || !self.screen().placements.is_empty() {
            for &b in s { self.print(b as char); }
            return;
        }
        self.last = s[s.len() - 1] as char;
        let cols = self.cols;
        let mut rest = s;
        while !rest.is_empty() {
            if self.screen().pending_wrap {
                let y = self.screen().y;
                self.row(y).wrapped = true;
                self.s().x = 0;
                self.s().pending_wrap = false;
                self.index();
            }
            let (x, y) = (self.screen().x, self.screen().y);
            let n = rest.len().min(cols - x);
            self.split_wide(x, x + n);
            let pen = self.pen;
            for (c, &b) in self.row(y).cells[x..x + n].iter_mut().zip(rest) { *c = Cell { ch: b as u32, ..pen }; }
            let s = self.s();
            if x + n >= cols { s.x = cols - 1; s.pending_wrap = true; } else { s.x = x + n; }
            rest = &rest[n..];
        }
    }
    fn print(&mut self, c: char) {
        let c = match (self.sets[self.gl], c) {
            (b'0', '`'..='~') => ['◆', '▒', '␉', '␌', '␍', '␊', '°', '±', '␤', '␋', '┘', '┐', '┌', '└', '┼', '⎺', '⎻', '─', '⎼', '⎽', '├', '┤', '┴', '┬', '│', '≤', '≥', 'π', '≠', '£', '·'][c as usize - 0x60],
            _ => c,
        };
        if (c as u32) >= 0x300 {
            let w = c.width().unwrap_or(0);
            if w == 0 {
                self.join(c, c == '\u{fe0f}');
                return;
            }
            if emoji_mod(c) || regional(c) || w == 2 {
                let prev = self.prev_text();
                let mut pc = prev.chars();
                let glue = prev.ends_with('\u{200d}')
                    || emoji_mod(c) && prev.width() == 2 && !prev.is_ascii()
                    || regional(c) && pc.next().is_some_and(regional) && pc.next().is_none();
                if glue && self.join(c, true) { return; }
            }
            self.last = c;
            self.put(c as u32, w);
        } else {
            if (0x80..0xa0).contains(&(c as u32)) { return; }
            self.last = c;
            self.put(c as u32, 1);
        }
    }
    fn control(&mut self, b: u8) {
        match b {
            7 => self.events.push(Event::Bell),
            8 => { let s = self.s(); s.x = s.x.saturating_sub(1); s.pending_wrap = false; }
            9 => {
                let from = self.screen().x + 1;
                let x = (from..self.cols).find(|&i| self.tabs[i]).unwrap_or(self.cols - 1);
                self.s().x = x;
            }
            10..=12 => { self.index(); self.s().pending_wrap = false; }
            13 => { let s = self.s(); s.x = 0; s.pending_wrap = false; }
            14 => self.gl = 1,
            15 => self.gl = 0,
            _ => {}
        }
    }
    fn esc(&mut self, inter: u8, f: u8) {
        match (inter, f) {
            (0, b'7') => self.save(),
            (0, b'8') => self.restore(),
            (0, b'D') => self.index(),
            (0, b'E') => { self.s().x = 0; self.index(); }
            (0, b'M') => { if self.screen().y == self.screen().top { self.scroll_down(1) } else { let s = self.s(); s.y = s.y.saturating_sub(1); } }
            (0, b'H') => { let x = self.screen().x; self.tabs[x] = true; }
            (0, b'c') => self.reset(),
            (0, b'=') => self.modes.app_keypad = true,
            (0, b'>') => self.modes.app_keypad = false,
            (b'(', _) => self.sets[0] = f,
            (b')', _) => self.sets[1] = f,
            (b'*', _) => self.sets[2] = f,
            (b'+', _) => self.sets[3] = f,
            (b'#', b'8') => for y in 0..self.rows { self.row(y).cells.fill(Cell { ch: 'E' as u32, ..Cell::default() }); },
            _ => {}
        }
        // Неизвестный набор символов считаем обычным ASCII
        for s in &mut self.sets { if *s != b'0' { *s = b'B'; } }
    }
    fn csi(&mut self, p: &Params, private: u8, inter: u8, f: u8) {
        let n = p.get(0, 1) as usize;
        let (x, y, cols, rows) = (self.screen().x, self.screen().y, self.cols, self.rows);
        let (top, bottom) = (self.screen().top, self.screen().bottom);
        match (private, inter, f) {
            (0, 0, b'A') => { let lo = if y >= top { top } else { 0 }; let s = self.s(); s.y = y.saturating_sub(n).max(lo); s.pending_wrap = false; }
            (0, 0, b'B' | b'e') => { let hi = if y < bottom { bottom } else { rows }; let s = self.s(); s.y = (y + n).min(hi - 1); s.pending_wrap = false; }
            (0, 0, b'C' | b'a') => { let s = self.s(); s.x = (x + n).min(cols - 1); s.pending_wrap = false; }
            (0, 0, b'D') => { let s = self.s(); s.x = x.saturating_sub(n); s.pending_wrap = false; }
            (0, 0, b'E') => { let s = self.s(); s.x = 0; s.y = (y + n).min(rows - 1); s.pending_wrap = false; }
            (0, 0, b'F') => { let s = self.s(); s.x = 0; s.y = y.saturating_sub(n); s.pending_wrap = false; }
            (0, 0, b'G' | b'`') => { let s = self.s(); s.x = (n - 1).min(cols - 1); s.pending_wrap = false; }
            (0, 0, b'd') => self.goto(x, n - 1),
            (0, 0, b'H' | b'f') => self.goto(p.get(1, 1) as usize - 1, n - 1),
            (0, 0, b'I') => for _ in 0..n.min(cols) { self.control(9); },
            (0, 0, b'Z') => for _ in 0..n.min(cols) { let x = self.screen().x; self.s().x = (0..x).rev().find(|&i| self.tabs[i]).unwrap_or(0); },
            (0 | b'?', 0, b'J') => match p.raw(0) {
                0 => { self.erase(y, x, cols); for r in y + 1..rows { self.erase(r, 0, cols); } }
                1 => { for r in 0..y { self.erase(r, 0, cols); } self.erase(y, 0, x + 1); }
                2 => {
                    for r in 0..rows { self.erase(r, 0, cols); }
                    self.erase_images(0, rows);
                }
                3 => if !self.is_alt() {
                    let n = self.top_index();
                    self.main.lines.drain(..n);
                    self.main.base += n as i64;
                    let b = self.main.base;
                    self.main.placements.retain(|p| p.line >= b);
                },
                _ => {}
            },
            (0 | b'?', 0, b'K') => match p.raw(0) {
                0 => self.erase(y, x, cols),
                1 => self.erase(y, 0, x + 1),
                2 => self.erase(y, 0, cols),
                _ => {}
            },
            (0, 0, b'X') => self.erase(y, x, x + n.min(cols)),
            (0, 0, b'P') => {
                let (b, n) = (self.blank(), n.min(cols - x));
                self.split_wide(x, (x + n).min(cols));
                let r = self.row(y);
                r.cells.drain(x..x + n);
                r.cells.resize(cols, b);
            }
            (0, 0, b'@') => {
                let (b, n) = (self.blank(), n.min(cols - x));
                self.split_wide(x, x);
                let r = self.row(y);
                r.cells.splice(x..x, std::iter::repeat_n(b, n));
                r.cells.truncate(cols);
                if r.cells[cols - 1].flags & WIDE != 0 { r.cells[cols - 1] = b; }
            }
            (0, 0, b'L' | b'M') => if y >= top && y < bottom {
                self.s().top = y;
                // Вставка и удаление строк не пополняют историю
                if f == b'L' { self.scroll_down(n) } else { self.delete_lines(n) }
                let s = self.s();
                (s.top, s.x, s.pending_wrap) = (top, 0, false);
            },
            (0, 0, b'S') => self.scroll_up(n),
            (0, 0, b'T') if p.len() <= 1 => self.scroll_down(n),
            (0, 0, b'b') => { let c = self.last; for _ in 0..n.min(cols * rows) { self.print(c); } }
            (0, 0, b'g') => match p.raw(0) { 0 => self.tabs[x] = false, 3 => self.tabs.fill(false), _ => {} },
            (0, 0, b'h' | b'l') => for i in 0..p.len() { if p.raw(i) == 4 { self.modes.insert = f == b'h'; } },
            (b'?', 0, b'h' | b'l') => for i in 0..p.len() { self.mode(p.raw(i), f == b'h'); },
            (b'?', b'$', b'p') => { let m = p.raw(0); let s = self.mode_state(m); self.answer(format!("\x1b[?{m};{s}$y")); }
            (0, 0, b'm') => self.sgr(p),
            (0, 0, b'n') => match p.raw(0) {
                5 => self.answer("\x1b[0n"),
                6 => { let oy = if self.modes.origin { top } else { 0 }; self.answer(format!("\x1b[{};{}R", y - oy + 1, x + 1)); }
                _ => {}
            },
            (0, 0, b'c') => self.answer("\x1b[?62;4;22;52c"),
            (b'>', 0, b'c') => self.answer("\x1b[>1;10;0c"),
            (b'>', 0, b'q') => self.answer(concat!("\x1bP>|Iskra ", env!("CARGO_PKG_VERSION"), "\x1b\\")),
            (0, 0, b't') => match p.raw(0) {
                14 => self.answer(format!("\x1b[4;{};{}t", rows * VCELL.1, cols * VCELL.0)),
                16 => self.answer(format!("\x1b[6;{};{}t", VCELL.1, VCELL.0)),
                18 => self.answer(format!("\x1b[8;{rows};{cols}t")),
                _ => {}
            },
            (0, 0, b'r') => {
                let (a, b) = (n - 1, (p.get(1, rows as u32) as usize).min(rows));
                if a + 1 < b { let s = self.s(); (s.top, s.bottom) = (a, b); self.goto(0, 0); }
            }
            (0, 0, b's') => self.save(),
            (0, 0, b'u') => self.restore(),
            (0, b' ', b'q') => self.cursor = match p.raw(0) {
                0 => None, 1 => Some((Shape::Block, true)), 2 => Some((Shape::Block, false)), 3 => Some((Shape::Under, true)),
                4 => Some((Shape::Under, false)), 5 => Some((Shape::Bar, true)), 6 => Some((Shape::Bar, false)), _ => self.cursor,
            },
            (0, b'!', b'p') => {
                let keep = (self.modes.win32_input, self.modes.focus);
                self.modes = Modes { win32_input: keep.0, focus: keep.1, alt_scroll: true, ..Default::default() };
                self.pen = Cell::default();
                self.cursor = None;
                let s = self.s();
                (s.top, s.bottom) = (0, rows);
            }
            _ => {}
        }
    }
    fn osc(&mut self, s: &[u8]) {
        let s = String::from_utf8_lossy(s).into_owned();
        let (code, rest) = s.split_once(';').unwrap_or((&s, ""));
        match code {
            "0" | "2" => self.events.push(Event::Title(rest.chars().filter(|c| !c.is_control()).take(300).collect())),
            "4" => {
                let v: Vec<&str> = rest.split(';').collect();
                for kv in v.chunks_exact(2) { if let Some(n) = kv[0].parse::<usize>().ok().filter(|&n| n < 256) { self.color_query(n, &format!("4;{n}"), kv[1]); } }
            }
            "10" | "11" | "12" => {
                let c0: usize = code.parse().unwrap();
                for (i, v) in rest.split(';').enumerate() { if c0 + i <= 12 { self.color_query(246 + c0 + i, &(c0 + i).to_string(), v); } }
            }
            "104" => if rest.is_empty() { self.palette.retain(|&k, _| k > 255); } else { for n in rest.split(';').filter_map(|n| n.parse().ok()) { self.palette.remove(&n); } },
            "110" | "111" | "112" => { self.palette.remove(&(code.parse::<usize>().unwrap() + 146)); }
            "7" => {
                let p = rest.strip_prefix("file://").map(|p| p.split_once('/').map_or(p, |x| x.1)).unwrap_or(rest);
                let p = if cfg!(unix) { format!("/{}", percent(p).trim_start_matches('/')) } else { percent(p).replace('/', "\\") };
                if cfg!(unix) || p.as_bytes().get(1) == Some(&b':') { self.cwd = Some(p); }
            }
            "8" => { let uri = rest.split_once(';').map_or("", |x| x.1).to_string(); self.link(&uri); }
            "9" => {
                if let Some(d) = rest.strip_prefix("9;") { self.cwd = Some(d.trim_matches('"').to_string()); }
                else if let Some(d) = rest.strip_prefix("4;") {
                    let mut n = d.split(';').map(|v| v.parse::<u8>().unwrap_or(0));
                    self.events.push(Event::Progress(n.next().unwrap_or(0), n.next().unwrap_or(0).min(100)));
                }
            }
            // Только запись: чтение буфера обмена отдало бы его любой программе, даже по SSH
            "52" => if let Some((_, d)) = rest.split_once(';') { if d != "?" { if let Ok(t) = String::from_utf8(image::base64(d.as_bytes())) { self.events.push(Event::Copy(t)); } } },
            "133" => if rest.starts_with('A') { let y = self.screen().y; self.row(y).prompt = true; },
            "1337" => if let Some((head, data)) = rest.strip_prefix("File=").and_then(|r| r.split_once(':')) {
                let get = |k: &str| head.split(';').find_map(|kv| kv.strip_prefix(k)?.strip_prefix('='));
                if get("inline") == Some("1") { if let Some(img) = image::decode(&image::base64(data.as_bytes())) {
                    let mut k = HashMap::new();
                    for (name, key, v, all) in [("width", b'c', VCELL.0, cols_of(self)), ("height", b'r', VCELL.1, self.rows)] {
                        let Some(t) = get(name) else { continue };
                        let c = if let Some(px) = t.strip_suffix("px") { px.parse().ok().map(|n: usize| n.div_ceil(v)) }
                            else if let Some(pc) = t.strip_suffix('%') { pc.parse().ok().map(|n: usize| (n * all / 100).max(1)) } else { t.parse().ok() };
                        if let Some(c) = c { k.insert(key, c.to_string()); }
                    }
                    self.place(Arc::new(img), 0, &k, true);
                } }
            },
            _ => {}
        }
    }
    fn dcs(&mut self, p: &Params, private: u8, inter: u8, f: u8, data: &[u8]) {
        match (private, inter, f) {
            (0, 0, b'q') => if let Some(img) = image::sixel(p.raw(0), p.raw(1), data) { self.place(Arc::new(img), 0, &HashMap::new(), true); },
            (0, b'$', b'q') => {
                let r = match data { b"r" => format!("{};{}r", self.screen().top + 1, self.screen().bottom), b"m" => "0m".into(), _ => String::new() };
                self.answer(if r.is_empty() { "\x1bP0$r\x1b\\".to_string() } else { format!("\x1bP1$r{r}\x1b\\") });
            }
            (0, b'+', b'q') => self.answer(format!("\x1bP0+r{}\x1b\\", String::from_utf8_lossy(data))),
            _ => {}
        }
    }
    fn apc(&mut self, s: &[u8]) {
        let (act, reply) = self.kitty.command(s);
        match act {
            KittyDo::Place { image, id, keys } => self.place(image, id, &keys, false),
            KittyDo::Delete(k) => self.kitty_delete(&k),
            KittyDo::Nothing => {}
        }
        if let Some(r) = reply { self.answer(r); }
    }
}
fn cols_of(t: &Term) -> usize { t.cols }
impl Term {
    fn delete_lines(&mut self, n: usize) {
        // scroll_up при top == 0 кладёт строки в историю, а здесь это не нужно
        let b = self.blank();
        let rows = self.rows;
        let s = self.s();
        let first = s.lines.len() - rows;
        for _ in 0..n.min(s.bottom - s.top) {
            let mut row = s.lines.remove(first + s.top).unwrap();
            row.cells.fill(b);
            (row.wrapped, row.prompt) = (false, false);
            s.lines.insert(first + s.bottom - 1, row);
        }
    }
}
fn percent(s: &str) -> String {
    let b = s.as_bytes();
    let (mut out, mut i) = (vec![], 0);
    while i < b.len() {
        if b[i] == b'%' && i + 2 < b.len() + 0 && b[i + 1].is_ascii_hexdigit() && b[i + 2].is_ascii_hexdigit() {
            out.push(u8::from_str_radix(&s[i + 1..i + 3], 16).unwrap());
            i += 3;
        } else { out.push(b[i]); i += 1; }
    }
    String::from_utf8_lossy(&out).into_owned()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::vt::Parser;
    fn run(c: usize, r: usize, s: &str) -> Term { let mut t = Term::new(c, r, 100); Parser::default().feed(s.as_bytes(), &mut t); t }
    fn screen(t: &Term) -> Vec<String> { (0..t.rows as i64).map(|y| t.text((t.screen_top() + y, 0), (t.screen_top() + y, 999), false)).collect() }
    fn pos(t: &Term) -> (usize, usize) { (t.screen().x, t.screen().y) }

    #[test] fn wrap_and_history() {
        let t = run(4, 2, "abcdefgh\r\nij");
        assert_eq!(screen(&t), ["efgh", "ij"]);
        assert_eq!(t.top_index(), 1);
        assert_eq!(t.text((0, 0), (2, 9), false), "abcdefgh\r\nij");
    }
    #[test] fn split_input_is_the_same() {
        let s = "\x1b[1;31mПривет 👨‍👩‍👧 \x1b]0;Заголовок\x07\x1b[4:3mx\x1b[0m\x1bPq#1~~\x1b\\\r\nend 世界";
        let whole = run(30, 5, s);
        let mut t = Term::new(30, 5, 100);
        let mut p = Parser::default();
        for b in s.as_bytes() { p.feed(&[*b], &mut t); }
        assert_eq!(screen(&whole), screen(&t));
        assert_eq!(pos(&whole), pos(&t));
        assert_eq!(t.screen().placements.len(), 1);
    }
    #[test] fn emoji_width() {
        assert_eq!(pos(&run(20, 2, "👨‍👩‍👧")).0, 2);
        assert_eq!(pos(&run(20, 2, "🇺🇦🇺🇦")).0, 4);
        assert_eq!(pos(&run(20, 2, "❤️")).0, 2);
        assert_eq!(pos(&run(20, 2, "👍🏽")).0, 2);
        assert_eq!(pos(&run(20, 2, "e\u{301}")).0, 1);
    }
    #[test] fn wide_overwrite() {
        assert_eq!(screen(&run(6, 1, "世界\x1b[1;2Hx"))[0], " x界");
        assert_eq!(screen(&run(3, 2, "ab世")), ["ab", "世"]);
    }
    #[test] fn regions() {
        assert_eq!(screen(&run(5, 4, "1\r\n2\r\n3\r\n4\x1b[2;3r\x1b[3;1H\n")), ["1", "3", "", "4"]);
        assert_eq!(screen(&run(5, 4, "1\r\n2\r\n3\r\n4\x1b[2;1H\x1b[L")), ["1", "", "2", "3"]);
        let t = run(5, 4, "1\r\n2\r\n3\r\n4\x1b[1;1H\x1b[2M");
        assert_eq!(screen(&t), ["3", "4", "", ""]);
        assert_eq!(t.top_index(), 0);
    }
    #[test] fn alt_screen() {
        let mut t = run(5, 2, "ab\x1b[?1049h\x1b[Hzz");
        assert_eq!(screen(&t), ["zz", ""]);
        Parser::default().feed(b"\x1b[?1049l", &mut t);
        assert_eq!((screen(&t)[0].as_str(), pos(&t)), ("ab", (2, 0)));
    }
    #[test] fn colors() {
        let t = run(9, 1, "\x1b[38;2;1;2;3ma\x1b[38:2::4:5:6mb\x1b[38;5;200mc\x1b[91md\x1b[48;5;7;1me");
        let c = &t.line(0).unwrap().cells;
        assert_eq!([c[0].fg, c[1].fg, c[2].fg, c[3].fg, c[4].bg], [0x2010203, 0x2040506, 1 << 24 | 200, 1 << 24 | 9, 1 << 24 | 7]);
        assert!(c[4].flags & BOLD != 0);
    }
    #[test] fn reflow_round_trip() {
        let mut t = run(10, 4, "hello world wide\r\n> ab");
        let before = (screen(&t), pos(&t));
        t.resize(5, 4);
        assert_eq!(screen(&t), ["hello", " worl", "d wid", "e"].map(String::from).iter().skip(1).cloned().chain(["> ab".into()]).collect::<Vec<_>>());
        assert_eq!(pos(&t), (4, 3));
        t.resize(10, 4);
        assert_eq!(pos(&t).0, before.1.0);
        assert_eq!(t.text((0, 0), (t.screen_top() + 3, 99), false).trim_end().lines().last(), Some("> ab"));
    }
    #[test] fn taller_keeps_cursor_row() {
        let mut t = run(5, 2, "1\r\n2\r\n3\r\n4");
        t.resize(5, 5);
        assert_eq!((screen(&t), pos(&t)), (vec!["3".into(), "4".into(), "".into(), "".into(), "".into()], (1, 1)));
    }
    #[test] fn kitty_and_sixel() {
        let mut t = run(20, 6, "\x1b_Ga=T,f=24,s=1,v=1,i=7,c=3,r=2;/wAA\x1b\\");
        assert_eq!(String::from_utf8_lossy(&t.reply), "\x1b_Gi=7;OK\x1b\\");
        assert_eq!((t.screen().placements.len(), pos(&t)), (1, (3, 1)));
        assert_eq!(t.screen().placements[0].image.rgba, [255, 0, 0, 255]);
        Parser::default().feed(b"\x1b_Ga=d\x1b\\", &mut t);
        assert!(t.screen().placements.is_empty());
        let t = run(20, 6, "\x1bP0;1q\"1;1;20;40#1;2;100;0;0!20~-!20~\x1b\\X");
        let p = &t.screen().placements[0];
        assert_eq!((p.image.w, p.image.h, p.cols, p.rows, pos(&t)), (20, 40, 2, 2, (1, 1)));
        assert_eq!(p.holes.as_ref().unwrap(), &[false, false, true, false]);
        let mut t = run(20, 6, "\x1b_Ga=T,t=f,i=3;Ly9ob3N0L3g=\x1b\\");
        assert!(String::from_utf8(std::mem::take(&mut t.reply)).unwrap().contains("EPERM"));
    }
    #[test] fn garbage_never_panics() {
        let mut x = 12345u64;
        let bits: [&[u8]; 20] = [b"\x1b[", b"\x1b]", b"\x1bP", b"\x1b_G", b"q", b";", b"?1049h", b"?1049l", b"99999999", b"L", b"M", b"r", b"\xe4\xb8\x96", b"\n", b"@", b"P", b"\x1b\\", b"\xf0\x9f", b"b", b"J"];
        let mut rnd = |n: u64| { x ^= x << 13; x ^= x >> 7; x ^= x << 17; x % n };
        let (mut t, mut p) = (Term::new(17, 7, 30), Parser::default());
        for _ in 0..200_000 {
            if rnd(3) == 0 { p.feed(&[rnd(256) as u8], &mut t); } else { p.feed(bits[rnd(20) as usize], &mut t); }
            if rnd(50) == 0 { t.resize(2 + rnd(40) as usize, 1 + rnd(20) as usize); }
            assert!(t.screen().lines.len() >= t.rows && t.screen().x < t.cols && t.screen().y < t.rows);
            assert!((t.top_index()..t.screen().lines.len()).all(|i| t.screen().lines[i].cells.len() == t.cols));
        }
    }
}
