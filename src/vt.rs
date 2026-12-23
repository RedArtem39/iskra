//! Разбор потока VT: состояния по схеме Пола Уильямса, UTF-8, строки OSC/DCS/APC.

#[derive(Default, Clone, Debug)]
pub struct Params {
    v: Vec<(u32, bool)>, // значение и признак «под-параметр» (через двоеточие)
}
impl Params {
    /// Параметр n, где 0 и пропуск означают значение по умолчанию.
    pub fn get(&self, n: usize, default: u32) -> u32 {
        match self.v.get(n) {
            Some(&(x, _)) if x != 0 => x,
            _ => default,
        }
    }
    pub fn len(&self) -> usize { self.v.len() }
    pub fn raw(&self, n: usize) -> u32 { self.v.get(n).map_or(0, |p| p.0) }
    /// Группы: главный параметр и его под-параметры.
    pub fn groups(&self) -> Vec<Vec<u32>> {
        let mut out: Vec<Vec<u32>> = vec![];
        for &(x, sub) in &self.v {
            match out.last_mut() {
                Some(g) if sub => g.push(x),
                _ => out.push(vec![x]),
            }
        }
        if out.is_empty() { out.push(vec![0]); }
        out
    }
    fn digit(&mut self, d: u32) {
        if self.v.is_empty() { self.v.push((0, false)); }
        let l = self.v.last_mut().unwrap();
        l.0 = l.0.saturating_mul(10).saturating_add(d).min(99_999_999);
    }
    fn next(&mut self, sub: bool) {
        if self.v.is_empty() { self.v.push((0, false)); }
        if self.v.len() < 64 { self.v.push((0, sub)); }
    }
}

pub trait Sink {
    fn ascii(&mut self, s: &[u8]);
    fn print(&mut self, c: char);
    fn control(&mut self, b: u8);
    fn esc(&mut self, inter: u8, f: u8);
    /// private: символ '?', '>', '<', '=' или 0; inter: промежуточный байт или 0.
    fn csi(&mut self, p: &Params, private: u8, inter: u8, f: u8);
    fn osc(&mut self, s: &[u8]);
    fn dcs(&mut self, p: &Params, private: u8, inter: u8, f: u8, data: &[u8]);
    fn apc(&mut self, s: &[u8]);
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum St { Ground, Esc, EscInter, Csi, CsiIgnore, Osc, DcsHead, Dcs, Apc, Skip }

/// Предел одной управляющей строки: картинка приходит одним Sixel на десятки мегабайт, но не бесконечно.
const MAX_STRING: usize = 96 << 20;

pub struct Parser {
    st: St,
    params: Params,
    private: u8,
    inter: u8,
    buf: Vec<u8>,
    dcs_final: u8,
    str_esc: bool, // внутри строки встретили ESC, ждём '\'
    utf: [u8; 4],
    utf_len: usize,
    utf_need: usize,
}
impl Default for Parser {
    fn default() -> Self {
        Parser { st: St::Ground, params: Params::default(), private: 0, inter: 0, buf: vec![], dcs_final: 0, str_esc: false, utf: [0; 4], utf_len: 0, utf_need: 0 }
    }
}

impl Parser {
    pub fn feed(&mut self, data: &[u8], t: &mut impl Sink) {
        let mut i = 0;
        while i < data.len() {
            let b = data[i];
            match self.st {
                St::Ground => {
                    if self.utf_need > 0 {
                        i += self.utf_next(b, t);
                        continue;
                    }
                    if (0x20..0x7f).contains(&b) {
                        let n = data[i..].iter().position(|b| !(0x20..0x7f).contains(b)).unwrap_or(data.len() - i);
                        t.ascii(&data[i..i + n]);
                        i += n;
                        continue;
                    }
                    match b {
                        0x1b => self.start_esc(),
                        0x7f => {}
                        0..=0x1f => t.control(b),
                        _ => {
                            self.utf_need = match b { 0xc2..=0xdf => 2, 0xe0..=0xef => 3, 0xf0..=0xf4 => 4, _ => 0 };
                            if self.utf_need == 0 { t.print('\u{fffd}'); }
                            self.utf[0] = b;
                            self.utf_len = 1;
                        }
                    }
                }
                St::Osc | St::Dcs | St::Apc | St::Skip => {
                    if self.str_esc {
                        self.str_esc = false;
                        self.finish_string(t);
                        if b != b'\\' {
                            // ESC оборвал строку и начал новую последовательность
                            self.start_esc();
                            continue;
                        }
                        i += 1;
                        continue;
                    }
                    let osc = self.st == St::Osc;
                    let n = data[i..].iter().position(|&b| matches!(b, 0x1b | 0x18 | 0x1a) || (osc && b == 7)).unwrap_or(data.len() - i);
                    if n > 0 {
                        if self.st != St::Skip { self.buf.extend_from_slice(&data[i..i + n]); }
                        if self.buf.len() > MAX_STRING {
                            self.buf = vec![];
                            self.st = St::Skip;
                        }
                        i += n;
                        continue;
                    }
                    match b {
                        0x1b => self.str_esc = true,
                        7 => self.finish_string(t),
                        _ => { self.buf.clear(); self.st = St::Ground; }
                    }
                }
                _ => match b {
                    0x1b => self.start_esc(),
                    0x18 | 0x1a => self.st = St::Ground,
                    0..=0x1f => t.control(b),
                    0x7f => {}
                    _ => self.sequence(b, t),
                },
            }
            i += 1;
        }
    }
    fn start_esc(&mut self) {
        self.st = St::Esc;
        self.params.v.clear();
        self.private = 0;
        self.inter = 0;
    }
    /// Возвращает, сколько байт съедено (0, если байт не продолжает символ).
    fn utf_next(&mut self, b: u8, t: &mut impl Sink) -> usize {
        if b & 0xc0 != 0x80 {
            self.utf_need = 0;
            t.print('\u{fffd}');
            return 0;
        }
        self.utf[self.utf_len] = b;
        self.utf_len += 1;
        if self.utf_len == self.utf_need {
            self.utf_need = 0;
            t.print(std::str::from_utf8(&self.utf[..self.utf_len]).ok().and_then(|s| s.chars().next()).unwrap_or('\u{fffd}'));
        }
        1
    }
    fn sequence(&mut self, b: u8, t: &mut impl Sink) {
        match self.st {
            St::Esc => match b {
                b'[' => self.st = St::Csi,
                b']' => self.string(St::Osc),
                b'P' => self.st = St::DcsHead,
                b'_' => self.string(St::Apc),
                b'X' | b'^' => self.string(St::Skip),
                0x20..=0x2f => { self.inter = b; self.st = St::EscInter; }
                _ => { self.st = St::Ground; t.esc(0, b); }
            },
            St::EscInter => {
                if b < 0x30 { self.inter = b; } else { self.st = St::Ground; t.esc(self.inter, b); }
            }
            St::Csi | St::DcsHead => match b {
                b'0'..=b'9' => self.params.digit((b - b'0') as u32),
                b';' => self.params.next(false),
                b':' => self.params.next(true),
                0x3c..=0x3f => self.private = b,
                0x20..=0x2f => self.inter = b,
                0x40..=0x7e if self.st == St::Csi => {
                    self.st = St::Ground;
                    t.csi(&self.params, self.private, self.inter, b);
                }
                0x40..=0x7e => { self.dcs_final = b; self.string(St::Dcs); }
                _ => self.st = St::CsiIgnore,
            },
            St::CsiIgnore => if (0x40..=0x7e).contains(&b) { self.st = St::Ground },
            _ => {}
        }
    }
    fn string(&mut self, st: St) {
        self.st = st;
        self.buf.clear();
        self.str_esc = false;
    }
    fn finish_string(&mut self, t: &mut impl Sink) {
        let buf = std::mem::take(&mut self.buf);
        match self.st {
            St::Osc => t.osc(&buf),
            St::Dcs => t.dcs(&self.params, self.private, self.inter, self.dcs_final, &buf),
            St::Apc => t.apc(&buf),
            _ => {}
        }
        if buf.capacity() < 1 << 20 { self.buf = buf; self.buf.clear(); }
        self.st = St::Ground;
    }
}
