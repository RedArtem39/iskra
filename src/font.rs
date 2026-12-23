//! DirectWrite: подбор шрифтов, лигатуры, фолбэк, растеризация глифов в маски.
use crate::pty::wide;
use std::collections::HashMap;
use std::mem::ManuallyDrop;
use windows::Win32::Foundation::{E_NOTIMPL, RECT};
use windows::Win32::Graphics::DirectWrite::*;
use windows::core::{BOOL, Interface, PCWSTR, Result, implement};

#[implement(IDWriteTextAnalysisSource, IDWriteTextAnalysisSink)]
struct Analysis { text: Vec<u16>, locale: Vec<u16>, runs: std::rc::Rc<std::cell::RefCell<Vec<(u32, u32, DWRITE_SCRIPT_ANALYSIS)>>> }
#[allow(non_snake_case)]
impl IDWriteTextAnalysisSource_Impl for Analysis_Impl {
    fn GetTextAtPosition(&self, pos: u32, text: *mut *mut u16, len: *mut u32) -> Result<()> {
        unsafe {
            if (pos as usize) < self.text.len() { *text = self.text.as_ptr().add(pos as usize) as *mut u16; *len = self.text.len() as u32 - pos; }
            else { *text = std::ptr::null_mut(); *len = 0; }
        }
        Ok(())
    }
    fn GetTextBeforePosition(&self, pos: u32, text: *mut *mut u16, len: *mut u32) -> Result<()> {
        unsafe {
            if pos > 0 && pos as usize <= self.text.len() { *text = self.text.as_ptr() as *mut u16; *len = pos; } else { *text = std::ptr::null_mut(); *len = 0; }
        }
        Ok(())
    }
    fn GetParagraphReadingDirection(&self) -> DWRITE_READING_DIRECTION { DWRITE_READING_DIRECTION_LEFT_TO_RIGHT }
    fn GetLocaleName(&self, pos: u32, len: *mut u32, name: *mut *mut u16) -> Result<()> {
        unsafe { *len = self.text.len() as u32 - pos; *name = self.locale.as_ptr() as *mut u16; }
        Ok(())
    }
    fn GetNumberSubstitution(&self, pos: u32, len: *mut u32, sub: windows::core::OutRef<IDWriteNumberSubstitution>) -> Result<()> {
        unsafe { *len = self.text.len() as u32 - pos; }
        sub.write(None)
    }
}
#[allow(non_snake_case)]
impl IDWriteTextAnalysisSink_Impl for Analysis_Impl {
    fn SetScriptAnalysis(&self, pos: u32, len: u32, a: *const DWRITE_SCRIPT_ANALYSIS) -> Result<()> {
        self.runs.borrow_mut().push((pos, len, unsafe { *a }));
        Ok(())
    }
    fn SetLineBreakpoints(&self, _: u32, _: u32, _: *const DWRITE_LINE_BREAKPOINT) -> Result<()> { Err(E_NOTIMPL.into()) }
    fn SetBidiLevel(&self, _: u32, _: u32, _: u8, _: u8) -> Result<()> { Err(E_NOTIMPL.into()) }
    fn SetNumberSubstitution(&self, _: u32, _: u32, _: windows::core::Ref<IDWriteNumberSubstitution>) -> Result<()> { Err(E_NOTIMPL.into()) }
}

#[derive(Clone, Copy, PartialEq, Eq, Hash, Debug)]
pub struct GlyphKey { pub face: u16, pub glyph: u32, pub size: u32 } // size в 1/64 пикселя; face == BUILTIN: своя рамка
pub const BUILTIN: u16 = u16::MAX;

#[derive(Clone, Copy, Debug)]
pub struct Shaped { pub key: GlyphKey, pub x: f32, pub y: f32, pub col: u32 }

pub struct Bitmap { pub x: i32, pub y: i32, pub w: usize, pub h: usize, pub rgba: Vec<u8>, pub color: bool }

struct Face { face: IDWriteFontFace, upem: f32, ptr: usize }
#[derive(Clone, PartialEq, Debug)]
pub struct Spec { pub family: String, pub size: f32, pub weight: i32, pub line: f32, pub width: f32, pub ligatures: bool, pub features: String }

pub struct Fonts {
    dw: IDWriteFactory4,
    sys: IDWriteFontCollection,
    fallback: IDWriteFontFallback,
    analyzer: IDWriteTextAnalyzer,
    faces: Vec<Face>,
    named: HashMap<(String, i32, bool), Option<u16>>,
    pub spec: Spec,
    pub cell: (usize, usize),
    pub baseline: f32,
    pub line_width: i32,
    pub underline: f32,
    natural: f32,
    rows: [HashMap<u64, std::rc::Rc<Vec<Shaped>>>; 2],
}

impl Fonts {
    pub fn new(spec: Spec) -> Result<Fonts> {
        unsafe {
            let dw: IDWriteFactory4 = DWriteCreateFactory(DWRITE_FACTORY_TYPE_SHARED)?;
            let mut sys = None;
            dw.cast::<IDWriteFactory>()?.GetSystemFontCollection(&mut sys, false)?;
            let fallback = dw.GetSystemFontFallback()?;
            let analyzer = dw.CreateTextAnalyzer()?;
            let mut f = Fonts { dw, sys: sys.unwrap(), fallback, analyzer, faces: vec![], named: HashMap::new(), spec: spec.clone(), cell: (1, 1), baseline: 0.0, line_width: 1, underline: 0.0, natural: 1.0, rows: Default::default() };
            f.set(spec);
            Ok(f)
        }
    }
    pub fn set(&mut self, spec: Spec) {
        self.spec = spec;
        self.rows = Default::default();
        let size = self.spec.size;
        let id = self.styled(false, false);
        let f = &self.faces[id as usize];
        unsafe {
            let mut m = DWRITE_FONT_METRICS::default();
            f.face.GetMetrics(&mut m);
            let g = self.advance_units(id, '0');
            let f = &self.faces[id as usize];
            let k = size / f.upem;
            self.natural = g * k;
            let (asc, desc, gap) = (m.ascent as f32 * k, m.descent as f32 * k, m.lineGap as f32 * k);
            let h = ((asc + desc + gap) * self.spec.line).round().max(2.0);
            self.cell = ((self.natural * self.spec.width).round().max(2.0) as usize, h as usize);
            self.baseline = (asc + (h - asc - desc) / 2.0).round();
            self.line_width = (m.underlineThickness as f32 * k).round().max(1.0) as i32;
            self.underline = (self.baseline - m.underlinePosition as f32 * k).round().min(h - self.line_width as f32);
        }
    }
    fn advance_units(&self, id: u16, c: char) -> f32 {
        let f = &self.faces[id as usize];
        unsafe {
            let (cp, mut gi) = (c as u32, 0u16);
            let mut gm = DWRITE_GLYPH_METRICS::default();
            if f.face.GetGlyphIndices(&cp, 1, &mut gi).is_ok() && f.face.GetDesignGlyphMetrics(&gi, 1, &mut gm, false).is_ok() && gm.advanceWidth > 0 { gm.advanceWidth as f32 } else { f.upem * 0.6 }
        }
    }
    pub fn families(&self) -> Vec<(String, bool)> {
        let mut v = vec![];
        unsafe {
            for i in 0..self.sys.GetFontFamilyCount() {
                let Ok(f) = self.sys.GetFontFamily(i) else { continue };
                let Ok(n) = f.GetFamilyNames() else { continue };
                let (mut at, mut ok) = (0, BOOL(0));
                let _ = n.FindLocaleName(PCWSTR(wide("en-us").as_ptr()), &mut at, &mut ok);
                if !ok.as_bool() { at = 0; }
                let Ok(len) = n.GetStringLength(at) else { continue };
                let mut b = vec![0u16; len as usize + 1];
                if n.GetString(at, &mut b).is_err() { continue; }
                let mono = f.GetFont(0).and_then(|x| x.cast::<IDWriteFont1>()).is_ok_and(|x| x.IsMonospacedFont().as_bool());
                v.push((String::from_utf16_lossy(&b[..len as usize]), mono));
            }
        }
        v.sort();
        v
    }
    fn add(&mut self, face: IDWriteFontFace) -> u16 {
        let ptr = face.as_raw() as usize;
        if let Some(i) = self.faces.iter().position(|f| f.ptr == ptr) { return i as u16; }
        let mut m = DWRITE_FONT_METRICS::default();
        unsafe { face.GetMetrics(&mut m); }
        self.faces.push(Face { face, upem: m.designUnitsPerEm as f32, ptr });
        self.faces.len() as u16 - 1
    }
    fn find(&mut self, family: &str, weight: i32, italic: bool) -> Option<u16> {
        let k = (family.to_string(), weight, italic);
        if let Some(r) = self.named.get(&k) { return *r; }
        let r = unsafe {
            (|| {
                let (mut at, mut ok) = (0, BOOL(0));
                self.sys.FindFamilyName(PCWSTR(wide(family).as_ptr()), &mut at, &mut ok).ok()?;
                if !ok.as_bool() { return None; }
                let style = if italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
                self.sys.GetFontFamily(at).ok()?.GetFirstMatchingFont(DWRITE_FONT_WEIGHT(weight), DWRITE_FONT_STRETCH_NORMAL, style).ok()?.CreateFontFace().ok()
            })()
        }.map(|f| self.add(f));
        self.named.insert(k, r);
        r
    }
    fn styled(&mut self, bold: bool, italic: bool) -> u16 {
        let w = if bold { (self.spec.weight + 300).min(900) } else { self.spec.weight };
        let family = self.spec.family.clone();
        [family.as_str(), "Cascadia Mono", "Consolas", "Courier New", "Segoe UI"].iter().find_map(|n| self.find(n, w, italic)).expect("в системе нет шрифтов")
    }

    /// Строка терминала. text: символы, для каждого UTF-16 знака столбец; widths: ширина клетки в столбцах.
    pub fn row(&mut self, hash: u64, parts: impl FnOnce() -> Vec<Part>) -> std::rc::Rc<Vec<Shaped>> {
        if let Some(r) = self.rows[0].get(&hash) { return r.clone(); }
        let r = if let Some(r) = self.rows[1].get(&hash) { r.clone() } else {
            let mut out = vec![];
            for p in parts() { self.part(&p, &mut out); }
            std::rc::Rc::new(out)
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
        let lig = self.spec.ligatures;
        let feats = parse_features(&self.spec.features);
        let (cw, natural) = (self.cell.0 as f32, self.natural);
        let mut spans = vec![];
        self.map(&p.text, base, p.bold, p.italic, &mut spans);
        for (a, b, face, scale) in spans {
            let primary = face == base;
            self.shape(&p.text[a..b], face, size * scale, lig, &feats, |clusters, glyphs, adv, offs| {
                // Кластер: от знака i до следующего с другим номером глифа
                let n = clusters.len();
                let mut i = 0;
                while i < n {
                    let mut j = i + 1;
                    while j < n && clusters[j] == clusters[i] { j += 1; }
                    let g0 = clusters[i] as usize;
                    let g1 = if j < n { clusters[j] as usize } else { glyphs.len() };
                    let col = p.cols[a + i];
                    let span = (p.cols[a + j - 1] + p.widths[a + j - 1] as u32 - col) as f32 * cw;
                    let total: f32 = adv[g0..g1.max(g0)].iter().sum();
                    let mut em = size * scale;
                    let (mut x, mut k) = (0.0, 1.0);
                    if !primary {
                        if total > span + 0.5 { k = span / total; em *= k; } else { x = (span - total) / 2.0; }
                    }
                    for g in g0..g1 {
                        out.push(Shaped { key: GlyphKey { face, glyph: glyphs[g] as u32, size: (em * 64.0) as u32 }, x: x + offs[g].advanceOffset * k, y: offs[g].ascenderOffset * k, col });
                        x += if primary { (adv[g] / natural).round() * cw } else { adv[g] * k };
                    }
                    i = j;
                }
            });
        }
    }
    /// Разбивает текст по шрифтам: наш, пока в нём есть знаки, иначе системный фолбэк.
    fn map(&mut self, text: &[u16], base: u16, bold: bool, italic: bool, out: &mut Vec<(usize, usize, u16, f32)>) {
        unsafe {
            if text.iter().all(|&c| c < 0x250) || !text.iter().any(|&c| c >= 0xd800 || c == 0xfe0f) && {
                let cps: Vec<u32> = text.iter().map(|&c| c as u32).collect();
                let mut gi = vec![0u16; cps.len()];
                self.faces[base as usize].face.GetGlyphIndices(cps.as_ptr(), cps.len() as u32, gi.as_mut_ptr()).is_ok() && gi.iter().all(|&g| g != 0)
            } {
                out.push((0, text.len(), base, 1.0));
                return;
            }
            let src: IDWriteTextAnalysisSource = Analysis { text: text.to_vec(), locale: wide("ru-RU"), runs: Default::default() }.into();
            let family = wide(&self.spec.family);
            let w = if bold { (self.spec.weight + 300).min(900) } else { self.spec.weight };
            let style = if italic { DWRITE_FONT_STYLE_ITALIC } else { DWRITE_FONT_STYLE_NORMAL };
            let mut at = 0;
            while at < text.len() {
                let (mut len, mut font, mut scale) = (0u32, None, 1.0f32);
                let ok = self.fallback.MapCharacters(&src, at as u32, (text.len() - at) as u32, &self.sys, PCWSTR(family.as_ptr()), DWRITE_FONT_WEIGHT(w), style, DWRITE_FONT_STRETCH_NORMAL, &mut len, &mut font, &mut scale);
                let len = if ok.is_err() || len == 0 { text.len() - at } else { len as usize };
                let face = match font.and_then(|f| f.CreateFontFace().ok()) { Some(f) => self.add(f), None => base };
                out.push((at, at + len, face, if scale > 0.0 { scale } else { 1.0 }));
                at += len;
            }
        }
    }
    fn shape(&self, text: &[u16], face: u16, em: f32, lig: bool, feats: &[DWRITE_FONT_FEATURE], mut f: impl FnMut(&[u16], &[u16], &[f32], &[DWRITE_GLYPH_OFFSET])) {
        unsafe {
            let runs: std::rc::Rc<std::cell::RefCell<Vec<_>>> = Default::default();
            let a: IDWriteTextAnalysisSource = Analysis { text: text.to_vec(), locale: wide("en-US"), runs: runs.clone() }.into();
            let sink: IDWriteTextAnalysisSink = a.cast().unwrap();
            let _ = self.analyzer.AnalyzeScript(&a, 0, text.len() as u32, &sink);
            let fc = &self.faces[face as usize].face;
            let mut list = feats.to_vec();
            if !lig { for t in [DWRITE_FONT_FEATURE_TAG_CONTEXTUAL_ALTERNATES, DWRITE_FONT_FEATURE_TAG_STANDARD_LIGATURES, DWRITE_FONT_FEATURE_TAG_CONTEXTUAL_LIGATURES] { list.push(DWRITE_FONT_FEATURE { nameTag: t, parameter: 0 }); } }
            let tf = DWRITE_TYPOGRAPHIC_FEATURES { features: list.as_mut_ptr(), featureCount: list.len() as u32 };
            let ptf: *const DWRITE_TYPOGRAPHIC_FEATURES = &tf;
            let runs = runs.borrow().clone();
            let (mut clusters, mut glyphs, mut advs, mut offs) = (vec![], vec![], vec![], vec![]);
            for (pos, len, sa) in runs {
                let t = &text[pos as usize..(pos + len) as usize];
                let max = t.len() * 3 + 16;
                let (mut cm, mut tp) = (vec![0u16; t.len()], vec![DWRITE_SHAPING_TEXT_PROPERTIES::default(); t.len()]);
                let (mut gi, mut gp) = (vec![0u16; max], vec![DWRITE_SHAPING_GLYPH_PROPERTIES::default(); max]);
                let mut n = 0;
                let rl = [len];
                let (fp, rp, rc) = if list.is_empty() { (None, None, 0) } else { (Some(&ptf as *const _), Some(rl.as_ptr()), 1) };
                if self.analyzer.GetGlyphs(PCWSTR(t.as_ptr()), len, fc, false, false, &sa, None, None, fp, rp, rc, max as u32, cm.as_mut_ptr(), tp.as_mut_ptr(), gi.as_mut_ptr(), gp.as_mut_ptr(), &mut n).is_err() { continue; }
                let (mut ad, mut of) = (vec![0f32; n as usize], vec![DWRITE_GLYPH_OFFSET::default(); n as usize]);
                let _ = self.analyzer.GetGlyphPlacements(PCWSTR(t.as_ptr()), cm.as_ptr(), tp.as_mut_ptr(), len, gi.as_ptr(), gp.as_ptr(), n, fc, em, false, false, &sa, None, fp, rp, rc, ad.as_mut_ptr(), of.as_mut_ptr());
                let shift = glyphs.len() as u16;
                clusters.extend(cm.iter().map(|c| c + shift));
                glyphs.extend_from_slice(&gi[..n as usize]);
                advs.extend(ad);
                offs.extend(of);
            }
            if clusters.len() == text.len() { f(&clusters, &glyphs, &advs, &offs); }
        }
    }

    /// Обычный пропорциональный текст интерфейса. Возвращает глифы и ширину.
    pub fn ui(&mut self, s: &str, size: f32, bold: bool, icon: bool) -> (Vec<Shaped>, f32) {
        let names: &[&str] = if icon { &["Segoe Fluent Icons", "Segoe MDL2 Assets"] } else { &["Segoe UI Variable Text", "Segoe UI"] };
        let w = if bold { 600 } else { 400 };
        let Some(base) = names.iter().find_map(|n| self.find(n, w, false)) else { return (vec![], 0.0) };
        let text: Vec<u16> = s.encode_utf16().collect();
        let mut spans = vec![];
        if !text.is_empty() { self.map(&text, base, bold, false, &mut spans); }
        let (mut out, mut x) = (vec![], 0.0);
        for (a, b, face, _) in spans {
            self.shape(&text[a..b], face, size, true, &[], |_, g, adv, off| {
                for i in 0..g.len() {
                    out.push(Shaped { key: GlyphKey { face, glyph: g[i] as u32, size: (size * 64.0) as u32 }, x: x + off[i].advanceOffset, y: off[i].ascenderOffset, col: 0 });
                    x += adv[i];
                }
            });
        }
        (out, x)
    }

    pub fn raster(&self, k: GlyphKey) -> Option<Bitmap> {
        if k.face == BUILTIN {
            let (w, h) = self.cell;
            let a = crate::boxes::draw(k.glyph, w, h, self.line_width);
            return Some(Bitmap { x: 0, y: 0, w, h, rgba: a.iter().flat_map(|&a| [255, 255, 255, a]).collect(), color: false });
        }
        let f = self.faces.get(k.face as usize)?;
        let gi = k.glyph as u16;
        let off = DWRITE_GLYPH_OFFSET::default();
        let adv = 0f32;
        let run = DWRITE_GLYPH_RUN { fontFace: ManuallyDrop::new(Some(f.face.clone())), fontEmSize: k.size as f32 / 64.0, glyphCount: 1, glyphIndices: &gi, glyphAdvances: &adv, glyphOffsets: &off, isSideways: BOOL(0), bidiLevel: 0 };
        let r = unsafe { self.color(&run).or_else(|| self.mask(&run).map(|(r, a)| {
            let (w, h) = ((r.right - r.left) as usize, (r.bottom - r.top) as usize);
            Bitmap { x: r.left, y: r.top, w, h, rgba: a.iter().flat_map(|&a| [255, 255, 255, a]).collect(), color: false }
        })) };
        drop(ManuallyDrop::into_inner(run.fontFace));
        r
    }
    unsafe fn mask(&self, run: &DWRITE_GLYPH_RUN) -> Option<(RECT, Vec<u8>)> {
        unsafe {
            let a = self.dw.cast::<IDWriteFactory3>().ok()?.CreateGlyphRunAnalysis(run, None, DWRITE_RENDERING_MODE1_NATURAL_SYMMETRIC, DWRITE_MEASURING_MODE_NATURAL, DWRITE_GRID_FIT_MODE_DEFAULT, DWRITE_TEXT_ANTIALIAS_MODE_GRAYSCALE, 0.0, 0.0).ok()?;
            let r = a.GetAlphaTextureBounds(DWRITE_TEXTURE_ALIASED_1x1).ok()?;
            if r.right <= r.left || r.bottom <= r.top || r.right - r.left > 1024 || r.bottom - r.top > 1024 { return None; }
            let mut v = vec![0u8; ((r.right - r.left) * (r.bottom - r.top)) as usize];
            a.CreateAlphaTexture(DWRITE_TEXTURE_ALIASED_1x1, &r, &mut v).ok()?;
            Some((r, v))
        }
    }
    unsafe fn color(&self, run: &DWRITE_GLYPH_RUN) -> Option<Bitmap> {
        unsafe {
            if !run.fontFace.as_ref()?.cast::<IDWriteFontFace2>().ok()?.IsColorFont().as_bool() { return None; }
            let e = self.dw.TranslateColorGlyphRun(windows_numerics::Vector2 { X: 0.0, Y: 0.0 }, run, None, DWRITE_GLYPH_IMAGE_FORMATS_COLR | DWRITE_GLYPH_IMAGE_FORMATS_TRUETYPE | DWRITE_GLYPH_IMAGE_FORMATS_CFF, DWRITE_MEASURING_MODE_NATURAL, None, 0).ok()?;
            let mut layers = vec![];
            while e.MoveNext().ok()?.as_bool() {
                let l = &(*e.GetCurrentRun().ok()?).Base;
                let c = l.runColor;
                if let Some((mut r, a)) = self.mask(&l.glyphRun) {
                    let (dx, dy) = (l.baselineOriginX.round() as i32, l.baselineOriginY.round() as i32);
                    r = RECT { left: r.left + dx, right: r.right + dx, top: r.top + dy, bottom: r.bottom + dy };
                    layers.push((r, a, if l.paletteIndex == 0xffff { [1.0, 1.0, 1.0, 1.0] } else { [c.r, c.g, c.b, c.a] }));
                }
            }
            if layers.is_empty() { return None; }
            let u = layers.iter().map(|l| l.0).reduce(|a, b| RECT { left: a.left.min(b.left), top: a.top.min(b.top), right: a.right.max(b.right), bottom: a.bottom.max(b.bottom) })?;
            let (w, h) = ((u.right - u.left) as usize, (u.bottom - u.top) as usize);
            let mut px = vec![0f32; w * h * 4]; // умножено на альфу
            for (r, a, c) in &layers {
                let lw = (r.right - r.left) as usize;
                for (i, &m) in a.iter().enumerate() {
                    let (x, y) = (i % lw + (r.left - u.left) as usize, i / lw + (r.top - u.top) as usize);
                    let k = m as f32 / 255.0 * c[3];
                    let p = &mut px[(y * w + x) * 4..][..4];
                    for n in 0..3 { p[n] = c[n] * k + p[n] * (1.0 - k); }
                    p[3] = k + p[3] * (1.0 - k);
                }
            }
            Some(Bitmap { x: u.left, y: u.top, w, h, rgba: px.iter().map(|v| (v * 255.0).round() as u8).collect(), color: true })
        }
    }
}
/// Кусок строки с одним начертанием.
pub struct Part { pub text: Vec<u16>, pub cols: Vec<u32>, pub widths: Vec<u8>, pub bold: bool, pub italic: bool, pub builtin: Option<u32> }

/// "ss01, zero, -calt, cv02=2"
fn parse_features(s: &str) -> Vec<DWRITE_FONT_FEATURE> {
    s.split([',', ' ']).filter_map(|f| {
        let (f, off) = f.trim().strip_prefix('-').map_or((f.trim(), false), |x| (x, true));
        let (name, v) = f.split_once('=').unwrap_or((f, "1"));
        let b: [u8; 4] = name.as_bytes().try_into().ok()?;
        Some(DWRITE_FONT_FEATURE { nameTag: DWRITE_FONT_FEATURE_TAG(u32::from_le_bytes(b)), parameter: if off { 0 } else { v.parse().ok()? } })
    }).collect()
}
#[cfg(test)]
mod tests {
    use super::*;
    fn fonts() -> Fonts { Fonts::new(Spec { family: "Cascadia Code".into(), size: 20.0, weight: 400, line: 1.0, width: 1.0, ligatures: true, features: String::new() }).unwrap() }
    fn part(s: &str) -> Part { let t: Vec<u16> = s.encode_utf16().collect(); let n = t.len(); Part { text: t, cols: (0..n as u32).collect(), widths: vec![1; n], bold: false, italic: false, builtin: None } }
    #[test] fn ligatures_and_grid() {
        let mut f = fonts();
        let mut lig = vec![]; f.part(&part("a -> b"), &mut lig);
        f.spec.ligatures = false;
        let mut plain = vec![]; f.part(&part("a -> b"), &mut plain);
        assert_eq!((lig.len(), plain.len()), (6, 6));
        assert_ne!(lig[3].key, plain[3].key);
        assert_eq!(lig[0].key, plain[0].key);
        for (i, g) in lig.iter().enumerate() { assert_eq!(g.col as f32 * f.cell.0 as f32 + g.x, i as f32 * f.cell.0 as f32); }
    }
    #[test] fn emoji_is_color() {
        let mut f = fonts();
        let mut o = vec![]; f.part(&Part { text: "👩‍🚀".encode_utf16().collect(), cols: vec![0; 5], widths: vec![2; 5], bold: false, italic: false, builtin: None }, &mut o);
        assert_eq!(o.len(), 1);
        let b = f.raster(o[0].key).unwrap();
        assert!(b.color && b.w <= f.cell.0 * 2 + 2, "{} {:?}", b.w, f.cell);
        assert!(f.families().iter().any(|(n, m)| n == "Consolas" && *m));
    }
}
