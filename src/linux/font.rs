//! Шрифты Linux: fontconfig ищет, HarfBuzz (rustybuzz) раскладывает, swash рисует.
pub use crate::glyph::*;
use std::cell::RefCell;
use std::collections::HashMap;
use std::rc::Rc;
use std::sync::Arc;
use swash::scale::{Render, ScaleContext, Source, StrikeWith, image::Content};
use swash::zeno::{Angle, Format, Transform};
use swash::{CacheKey, FontRef};
use unicode_width::UnicodeWidthChar;

const ICON: u16 = u16::MAX - 1; // значки интерфейса рисуем сами
const MONO: &[&str] = &["Cascadia Code", "Cascadia Mono", "JetBrains Mono", "JetBrainsMono Nerd Font", "Fira Code", "Hack", "Noto Sans Mono", "DejaVu Sans Mono", "Ubuntu Sans Mono", "Ubuntu Mono", "Liberation Mono", "FreeMono"];
const SANS: &[&str] = &["Inter", "Adwaita Sans", "Noto Sans", "Cantarell", "Ubuntu Sans", "Ubuntu", "Roboto", "Open Sans", "DejaVu Sans", "Liberation Sans"];

struct Face { data: Arc<dyn AsRef<[u8]> + Send + Sync>, index: u32, offset: u32, key: CacheKey, id: fontdb::ID, wght: Option<f32>, bold: bool, skew: bool, upem: f32 }
impl Face {
    fn font(&self) -> FontRef<'_> { FontRef { data: (*self.data).as_ref(), offset: self.offset, key: self.key } }
}

pub struct Fonts {
    db: fontdb::Database,
    names: HashMap<String, String>, // без регистра -> как в файле
    order: Vec<fontdb::ID>,         // очередь поиска незнакомых знаков
    faces: Vec<Face>,
    named: HashMap<(String, i32, bool), Option<u16>>,
    lost: HashMap<(char, i32, bool, bool), Option<u16>>,
    scale: RefCell<ScaleContext>,
    pub spec: Spec,
    pub cell: (usize, usize),
    pub baseline: f32,
    pub line_width: i32,
    pub underline: f32,
    natural: f32,
    rows: [HashMap<u64, Rc<Vec<Shaped>>>; 2],
}

fn emoji(c: char) -> bool { matches!(c as u32, 0x1f000..=0x1faff | 0x231a..=0x231b | 0x23e9..=0x23f3 | 0x25fd..=0x25fe | 0x2614..=0x2615 | 0x2648..=0x2653 | 0x267f | 0x2693 | 0x26a1 | 0x26aa..=0x26ab | 0x26bd..=0x26be | 0x26c4..=0x26c5 | 0x26ce | 0x26d4 | 0x26ea | 0x26f2..=0x26f3 | 0x26f5 | 0x26fa | 0x26fd | 0x2705 | 0x270a..=0x270b | 0x2728 | 0x274c | 0x274e | 0x2753..=0x2755 | 0x2757 | 0x2795..=0x2797 | 0x27b0 | 0x27bf | 0x2b1b..=0x2b1c | 0x2b50 | 0x2b55) }

impl Fonts {
    pub fn new(spec: Spec) -> Result<Fonts, String> {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        // Свои шрифты можно класть рядом с настройками
        db.load_fonts_dir(crate::config::dir().join("fonts"));
        if db.is_empty() { return Err("в системе нет шрифтов: поставь любой моноширинный, например ttf-dejavu".into()); }
        let names = db.faces().flat_map(|f| f.families.iter().map(|n| (n.0.to_lowercase(), n.0.clone()))).collect();
        let rank = |f: &fontdb::FaceInfo| {
            let n = f.families.first().map_or("", |n| n.0.as_str());
            (f.style != fontdb::Style::Normal, (f.weight.0 as i32 - 400).abs(), !f.monospaced, !SANS.contains(&n), !n.contains("Sans"), n.to_string())
        };
        let mut order: Vec<_> = db.faces().map(|f| (rank(f), f.id)).collect();
        order.sort_by(|a, b| a.0.cmp(&b.0));
        let order = order.into_iter().map(|x| x.1).collect();
        let mut f = Fonts { db, names, order, faces: vec![], named: HashMap::new(), lost: HashMap::new(), scale: RefCell::new(ScaleContext::new()), spec: spec.clone(), cell: (1, 1), baseline: 0.0, line_width: 1, underline: 0.0, natural: 1.0, rows: Default::default() };
        f.set(spec);
        Ok(f)
    }
    pub fn set(&mut self, spec: Spec) {
        self.spec = spec;
        self.rows = Default::default();
        let size = self.spec.size;
        let id = self.styled(false, false);
        let f = &self.faces[id as usize];
        let m = f.font().metrics(&[]);
        let k = size / f.upem;
        self.natural = self.advance_units(id, '0') * k;
        let (asc, desc, gap) = (m.ascent * k, m.descent.abs() * k, m.leading * k);
        let h = ((asc + desc + gap) * self.spec.line).round().max(2.0);
        self.cell = ((self.natural * self.spec.width).round().max(2.0) as usize, h as usize);
        self.baseline = (asc + (h - asc - desc) / 2.0).round();
        self.line_width = (m.stroke_size * k).round().max(1.0) as i32;
        self.underline = (self.baseline - m.underline_offset * k).round().min(h - self.line_width as f32);
    }
    fn advance_units(&self, id: u16, c: char) -> f32 {
        let f = &self.faces[id as usize];
        let r = f.font();
        let g = r.charmap().map(c);
        let a = r.glyph_metrics(&[]).advance_width(g);
        if g != 0 && a > 0.0 { a } else { f.upem * 0.6 }
    }
    pub fn families(&self) -> Vec<(String, bool)> {
        let mut v: HashMap<&str, bool> = HashMap::new();
        for f in self.db.faces() { if let Some(n) = f.families.first() { *v.entry(&n.0).or_default() |= f.monospaced; } }
        let mut v: Vec<_> = v.into_iter().map(|(n, m)| (n.to_string(), m)).collect();
        v.sort();
        v
    }
    fn add(&mut self, id: fontdb::ID, weight: i32, italic: bool) -> Option<u16> {
        let info = self.db.face(id)?;
        let (skew, light) = (italic && info.style == fontdb::Style::Normal, weight >= 600 && info.weight.0 < 600);
        // Файл отображается в память и живёт до конца работы: системные шрифты на месте не переписывают
        let (data, index) = unsafe { self.db.make_shared_face_data(id)? };
        let r = FontRef::from_index((*data).as_ref(), index as usize)?;
        let (offset, key, upem) = (r.offset, r.key, r.metrics(&[]).units_per_em as f32);
        let wght = r.variations().find_by_tag(swash::tag_from_bytes(b"wght")).map(|v| (weight as f32).clamp(v.min_value(), v.max_value()));
        let bold = light && wght.is_none();
        if let Some(i) = self.faces.iter().position(|f| f.id == id && f.wght == wght && (f.bold, f.skew) == (bold, skew)) { return Some(i as u16); }
        self.faces.push(Face { data, index, offset, key, id, wght, bold, skew, upem });
        Some(self.faces.len() as u16 - 1)
    }
    fn find(&mut self, family: &str, weight: i32, italic: bool) -> Option<u16> {
        let k = (family.to_string(), weight, italic);
        if let Some(r) = self.named.get(&k) { return *r; }
        let r = self.names.get(&family.to_lowercase()).and_then(|n| {
            self.db.query(&fontdb::Query { families: &[fontdb::Family::Name(n)], weight: fontdb::Weight(weight as u16), stretch: fontdb::Stretch::Normal, style: if italic { fontdb::Style::Italic } else { fontdb::Style::Normal } })
        }).and_then(|id| self.add(id, weight, italic));
        self.named.insert(k, r);
        r
    }
    /// Первый подходящий из списка, потом то, что назначено в fontconfig, потом что угодно.
    fn first(&mut self, list: &[&str], generic: fontdb::Family, mono: bool, w: i32, italic: bool) -> u16 {
        let set = self.db.family_name(&generic).to_string();
        if let Some(f) = list.iter().copied().chain([set.as_str()]).find_map(|n| self.find(n, w, italic)) { return f; }
        let order = self.order.clone();
        let any = order.iter().copied().filter(|&i| !mono || self.db.face(i).is_some_and(|f| f.monospaced)).collect::<Vec<_>>();
        any.into_iter().chain(order).find_map(|i| self.add(i, w, italic)).expect("в системе нет читаемых шрифтов")
    }
    fn styled(&mut self, bold: bool, italic: bool) -> u16 {
        let w = if bold { (self.spec.weight + 300).min(900) } else { self.spec.weight };
        let family = self.spec.family.clone();
        if let Some(f) = self.find(&family, w, italic) { return f; }
        self.first(MONO, fontdb::Family::Monospace, true, w, italic)
    }

    /// Строка терминала. text: символы, для каждого UTF-16 знака столбец; widths: ширина клетки в столбцах.
    pub fn row(&mut self, hash: u64, parts: impl FnOnce() -> Vec<Part>) -> Rc<Vec<Shaped>> {
        if let Some(r) = self.rows[0].get(&hash) { return r.clone(); }
        let r = if let Some(r) = self.rows[1].get(&hash) { r.clone() } else {
            let mut out = vec![];
            for p in parts() { self.part(&p, &mut out); }
            Rc::new(out)
        };
        if self.rows[0].len() > 1500 { self.rows.swap(0, 1); self.rows[0].clear(); }
        self.rows[0].insert(hash, r.clone());
        r
    }
    fn part(&mut self, p: &Part, out: &mut Vec<Shaped>) {
        if let Some(c) = p.builtin {
            out.push(Shaped { key: GlyphKey { face: BUILTIN, glyph: c, size: 0 }, x: 0.0, y: 0.0, col: p.cols[0] });
            return;
        }
        let base = self.styled(p.bold, p.italic);
        let size = self.spec.size;
        let feats = features(&self.spec.features, self.spec.ligatures);
        let (cw, natural) = (self.cell.0 as f32, self.natural);
        // Байт строки -> номер знака UTF-16
        let text = String::from_utf16_lossy(&p.text);
        let mut unit = vec![0; text.len() + 1];
        let mut n = 0;
        for (i, c) in text.char_indices() { unit[i] = n; n += c.len_utf16(); }
        unit[text.len()] = n;
        let w = if p.bold { (self.spec.weight + 300).min(900) } else { self.spec.weight };
        for (a, b, face) in self.map(&text, base, w, p.italic) {
            let primary = face == base;
            let g = self.shape(&text[a..b], face, size, &feats);
            let mut i = 0;
            while i < g.len() {
                let mut j = i + 1;
                while j < g.len() && g[j].at == g[i].at { j += 1; }
                let (from, to) = (unit[a + g[i].at], unit[g.get(j).map_or(b, |g| a + g.at)]);
                let col = p.cols[from];
                let span = (p.cols[to - 1] + p.widths[to - 1] as u32 - col) as f32 * cw;
                let total: f32 = g[i..j].iter().map(|g| g.adv).sum();
                let mut em = size;
                let (mut x, mut k) = (0.0, 1.0);
                if !primary {
                    if total > span + 0.5 { k = span / total; em *= k; } else { x = (span - total) / 2.0; }
                }
                for g in &g[i..j] {
                    out.push(Shaped { key: GlyphKey { face, glyph: g.id, size: (em * 64.0) as u32 }, x: x + g.x * k, y: g.y * k, col });
                    x += if primary { (g.adv / natural).round() * cw } else { g.adv * k };
                }
                i = j;
            }
        }
    }
    fn has(&self, face: u16, c: char) -> bool { self.faces[face as usize].font().charmap().map(c) != 0 }
    /// Разбивает текст по шрифтам: наш, пока в нём есть знаки, иначе первый, где они нашлись.
    fn map(&mut self, text: &str, base: u16, weight: i32, italic: bool) -> Vec<(usize, usize, u16)> {
        if text.is_empty() { return vec![]; }
        if text.chars().all(|c| (c as u32) < 0x250) || !text.chars().any(|c| emoji(c) || c == '\u{fe0f}') && text.chars().all(|c| self.has(base, c)) { return vec![(0, text.len(), base)]; }
        let mut v: Vec<(usize, usize, u16)> = vec![];
        let ch: Vec<(usize, char)> = text.char_indices().collect();
        let mut i = 0;
        while i < ch.len() {
            // Знак вместе с огласовками, оттенками кожи и склейками идёт одним шрифтом
            let mut j = i + 1;
            let flag = |c: char| (0x1f1e6..=0x1f1ff).contains(&(c as u32));
            if flag(ch[i].1) && ch.get(j).is_some_and(|c| flag(c.1)) { j += 1; }
            while j < ch.len() && (ch[j].1.width() == Some(0) || ch[j - 1].1 == '\u{200d}' || (0x1f3fb..=0x1f3ff).contains(&(ch[j].1 as u32))) { j += 1; }
            let c = ch[i].1;
            let picture = emoji(c) && !ch[i..j].iter().any(|c| c.1 == '\u{fe0e}') || ch[i..j].iter().any(|c| c.1 == '\u{fe0f}');
            let (a, b) = (ch[i].0, ch.get(j).map_or(text.len(), |c| c.0));
            let f = if !picture && self.has(base, c) { base } else { self.lost(c, weight, italic, picture).unwrap_or(base) };
            match v.last_mut() { Some(l) if l.2 == f => l.1 = b, _ => v.push((a, b, f)) }
            i = j;
        }
        v
    }
    fn lost(&mut self, c: char, weight: i32, italic: bool, picture: bool) -> Option<u16> {
        let k = (c, weight, italic, picture);
        if let Some(r) = self.lost.get(&k) { return *r; }
        let r = (|| {
            let have = |id: fontdb::ID| self.db.with_face_data(id, |d, i| FontRef::from_index(d, i as usize).is_some_and(|f| f.charmap().map(c) != 0)).unwrap_or(false);
            let colored = |id: &fontdb::ID| self.db.face(*id).is_some_and(|f| f.families.iter().any(|n| n.0.contains("Emoji")));
            let id = if picture { self.order.iter().copied().filter(colored).find(|&i| have(i)) } else { None };
            id.or_else(|| self.order.iter().copied().filter(|i| !colored(i)).find(|&i| have(i))).or_else(|| self.order.iter().copied().find(|&i| have(i)))
        })();
        // Начертание ищем в той же семье
        let r = r.and_then(|id| {
            let n = self.db.face(id)?.families.first()?.0.clone();
            self.find(&n, weight, italic).filter(|&f| self.has(f, c)).or_else(|| self.add(id, weight, italic))
        });
        self.lost.insert(k, r);
        r
    }
    fn shape(&self, text: &str, face: u16, em: f32, feats: &[rustybuzz::Feature]) -> Vec<Out> {
        let f = &self.faces[face as usize];
        let Some(mut r) = rustybuzz::Face::from_slice((*f.data).as_ref(), f.index) else { return vec![] };
        if let Some(w) = f.wght { r.set_variations(&[rustybuzz::Variation { tag: rustybuzz::ttf_parser::Tag::from_bytes(b"wght"), value: w }]); }
        let mut b = rustybuzz::UnicodeBuffer::new();
        b.push_str(text);
        b.guess_segment_properties();
        // Сетка терминала всегда слева направо
        b.set_direction(rustybuzz::Direction::LeftToRight);
        let k = em / f.upem;
        let g = rustybuzz::shape(&r, feats, b);
        g.glyph_infos().iter().zip(g.glyph_positions()).map(|(i, p)| Out { id: i.glyph_id, at: i.cluster as usize, adv: p.x_advance as f32 * k, x: p.x_offset as f32 * k, y: p.y_offset as f32 * k }).collect()
    }

    /// Обычный пропорциональный текст интерфейса. Возвращает глифы и ширину.
    pub fn ui(&mut self, s: &str, size: f32, bold: bool, icon: bool) -> (Vec<Shaped>, f32) {
        if icon { return (s.chars().map(|c| Shaped { key: GlyphKey { face: ICON, glyph: c as u32, size: (size * 64.0) as u32 }, x: 0.0, y: 0.0, col: 0 }).collect(), size); }
        let w = if bold { 600 } else { 400 };
        let base = self.first(SANS, fontdb::Family::SansSerif, false, w, false);
        let (mut out, mut x) = (vec![], 0.0);
        for (a, b, face) in self.map(s, base, w, false) {
            for g in self.shape(&s[a..b], face, size, &[]) {
                out.push(Shaped { key: GlyphKey { face, glyph: g.id, size: (size * 64.0) as u32 }, x: x + g.x, y: g.y, col: 0 });
                x += g.adv;
            }
        }
        (out, x)
    }

    pub fn raster(&self, k: GlyphKey) -> Option<Bitmap> {
        let white = |a: &[u8]| a.iter().flat_map(|&a| [255, 255, 255, a]).collect();
        if k.face == BUILTIN {
            let (w, h) = self.cell;
            return Some(Bitmap { x: 0, y: 0, w, h, rgba: white(&crate::boxes::draw(k.glyph, w, h, self.line_width)), color: false });
        }
        let em = k.size as f32 / 64.0;
        if k.face == ICON { let n = em.ceil().max(1.0) as usize; return Some(Bitmap { x: 0, y: -(n as i32), w: n, h: n, rgba: white(&icon(k.glyph, em, n)), color: false }); }
        let f = self.faces.get(k.face as usize)?;
        let mut ctx = self.scale.borrow_mut();
        let mut s = ctx.builder(f.font()).size(em).hint(true).variations(f.wght.map(|w| (swash::tag_from_bytes(b"wght"), w))).build();
        let mut r = Render::new(&[Source::ColorOutline(0), Source::ColorBitmap(StrikeWith::BestFit), Source::Outline]);
        r.format(Format::Alpha);
        if f.bold { r.embolden(em / 40.0); }
        if f.skew { r.transform(Some(Transform::skew(Angle::from_degrees(12.0), Angle::from_degrees(0.0)))); }
        let i = r.render(&mut s, k.glyph as u16)?;
        let (w, h) = (i.placement.width as usize, i.placement.height as usize);
        if w == 0 || h == 0 || w > 1024 || h > 1024 { return None; }
        let (x, y) = (i.placement.left, -i.placement.top);
        Some(match i.content {
            Content::Color => Bitmap { x, y, w, h, rgba: i.data.chunks_exact(4).flat_map(|p| { let m = |v: u8| (v as u32 * p[3] as u32 / 255) as u8; [m(p[0]), m(p[1]), m(p[2]), p[3]] }).collect(), color: true },
            _ => Bitmap { x, y, w, h, rgba: white(&i.data), color: false },
        })
    }
}
struct Out { id: u32, at: usize, adv: f32, x: f32, y: f32 }

/// "ss01, zero, -calt, cv02=2"
fn features(s: &str, lig: bool) -> Vec<rustybuzz::Feature> {
    let one = |t: &[u8; 4], v| rustybuzz::Feature::new(rustybuzz::ttf_parser::Tag::from_bytes(t), v, ..);
    let mut v: Vec<_> = s.split([',', ' ']).filter_map(|f| {
        let (f, off) = f.trim().strip_prefix('-').map_or((f.trim(), false), |x| (x, true));
        let (name, v) = f.split_once('=').unwrap_or((f, "1"));
        Some(one(name.as_bytes().try_into().ok()?, if off { 0 } else { v.parse().ok()? }))
    }).collect();
    if !lig { v.extend([b"calt", b"liga", b"clig"].map(|t| one(t, 0))); }
    v
}

/// Значки по кодам Segoe Fluent Icons: отрезки и дуги в квадрате 16x16.
fn icon(c: u32, em: f32, n: usize) -> Vec<u8> {
    let mut l: Vec<[f32; 4]> = vec![];
    let line = |l: &mut Vec<[f32; 4]>, p: &[(f32, f32)]| for w in p.windows(2) { l.push([w[0].0, w[0].1, w[1].0, w[1].1]); };
    let arc = |x: f32, y: f32, r: f32, a: f32, b: f32| -> Vec<(f32, f32)> { (0..=24).map(|i| { let t = (a + (b - a) * i as f32 / 24.0).to_radians(); (x + r * t.cos(), y + r * t.sin()) }).collect() };
    let round = |x: f32, y: f32, s: f32, r: f32| -> Vec<(f32, f32)> {
        let e = x + s; let b = y + s;
        let mut p = [arc(x + r, y + r, r, 180.0, 270.0), arc(e - r, y + r, r, 270.0, 360.0), arc(e - r, b - r, r, 0.0, 90.0), arc(x + r, b - r, r, 90.0, 180.0)].concat();
        p.push(p[0]);
        p
    };
    match c {
        0xe70d => line(&mut l, &[(2.0, 5.0), (8.0, 11.0), (14.0, 5.0)]),
        0xe70e => line(&mut l, &[(2.0, 11.0), (8.0, 5.0), (14.0, 11.0)]),
        0xe70f => { line(&mut l, &[(1.5, 14.5), (2.5, 10.5), (11.0, 2.0), (12.5, 1.5), (14.0, 2.5), (14.5, 4.0), (14.0, 5.0), (5.5, 13.5), (1.5, 14.5)]); line(&mut l, &[(9.6, 3.4), (12.6, 6.4)]); }
        0xe710 => { line(&mut l, &[(8.0, 1.5), (8.0, 14.5)]); line(&mut l, &[(1.5, 8.0), (14.5, 8.0)]); }
        0xe711 | 0xe8bb => { line(&mut l, &[(2.0, 2.0), (14.0, 14.0)]); line(&mut l, &[(14.0, 2.0), (2.0, 14.0)]); }
        0xe721 => { line(&mut l, &arc(9.5, 6.5, 5.0, 0.0, 360.0)); line(&mut l, &[(6.0, 10.0), (1.5, 14.5)]); }
        0xe7a7 => { line(&mut l, &[(5.5, 1.5), (2.0, 5.0), (5.5, 8.5)]); line(&mut l, &[(2.0, 5.0), (9.5, 5.0)]); line(&mut l, &arc(9.5, 9.5, 4.5, -90.0, 90.0)); line(&mut l, &[(9.5, 14.0), (5.0, 14.0)]); }
        0xe921 => line(&mut l, &[(1.5, 8.0), (14.5, 8.0)]),
        0xe922 => line(&mut l, &round(2.0, 2.0, 12.0, 1.8)),
        0xe923 => { line(&mut l, &round(2.0, 4.8, 9.2, 1.6)); line(&mut l, &[(5.0, 2.6), (6.0, 2.0), (12.0, 2.0)]); line(&mut l, &arc(12.0, 4.0, 2.0, -90.0, 0.0)); line(&mut l, &[(14.0, 4.0), (14.0, 10.0), (13.4, 11.0)]); }
        _ => line(&mut l, &round(3.0, 3.0, 10.0, 1.0)),
    }
    let k = em / 16.0;
    let half = (em / 14.0).max(1.0) / 2.0;
    (0..n * n).map(|i| {
        let (x, y) = ((i % n) as f32 + 0.5, (i / n) as f32 + 0.5 - (n as f32 - em));
        let d = l.iter().map(|s| {
            let (ax, ay, dx, dy) = (s[0] * k, s[1] * k, (s[2] - s[0]) * k, (s[3] - s[1]) * k);
            let t = (((x - ax) * dx + (y - ay) * dy) / (dx * dx + dy * dy).max(1e-6)).clamp(0.0, 1.0);
            (x - ax - dx * t).hypot(y - ay - dy * t)
        }).fold(f32::MAX, f32::min);
        ((half + 0.5 - d).clamp(0.0, 1.0) * 255.0) as u8
    }).collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    fn spec() -> Spec { Spec { family: "DejaVu Sans Mono".into(), size: 20.0, weight: 400, line: 1.0, width: 1.0, ligatures: true, features: String::new() } }
    fn part(s: &str) -> Part {
        let (mut p, mut x) = (Part { text: vec![], cols: vec![], widths: vec![], bold: false, italic: false, builtin: None }, 0);
        for c in s.chars() { let w = c.width().unwrap_or(0) as u32; for u in c.encode_utf16(&mut [0; 2]) { p.text.push(*u); p.cols.push(if w == 0 { x - 1 } else { x }); p.widths.push(w.max(1) as u8); } x += w; }
        p
    }
    #[test] fn grid_and_styles() {
        let mut f = Fonts::new(spec()).unwrap();
        let mut o = vec![];
        f.part(&part("Привет, їжаку => 1"), &mut o);
        assert_eq!(o.len(), 18);
        assert!(o.iter().enumerate().all(|(i, g)| g.col == i as u32 && g.x.abs() < 1.0));
        assert!(o.iter().filter(|g| g.col != 7 && g.col != 13 && g.col != 16).all(|g| f.raster(g.key).is_some_and(|b| b.rgba.chunks(4).any(|p| p[3] > 200))));
        let ink = |f: &Fonts, k| f.raster(k).unwrap().rgba.chunks(4).map(|p| p[3] as u32).sum::<u32>();
        let plain = ink(&f, o[0].key);
        o.clear();
        f.part(&Part { bold: true, ..part("П") }, &mut o);
        assert!(ink(&f, o[0].key) > plain * 11 / 10);
    }
    #[test] fn unknown_family_and_icons() {
        let mut f = Fonts::new(Spec { family: "Нет такого".into(), ..spec() }).unwrap();
        assert!(f.cell.0 > 5 && f.cell.1 > f.cell.0);
        for c in ['\u{e70d}', '\u{e721}', '\u{e923}'] { let (g, w) = f.ui(&c.to_string(), 10.0, false, true); assert_eq!(w, 10.0); assert!(f.raster(g[0].key).unwrap().rgba.chunks(4).any(|p| p[3] > 200)); }
        assert!(f.ui("Настройки", 14.0, true, false).1 > 40.0);
    }
}
