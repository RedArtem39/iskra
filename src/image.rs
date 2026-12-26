//! Картинки: Sixel, протокол Kitty, декодирование файлов через WIC.
use std::collections::HashMap;
use std::sync::Arc;
#[cfg(windows)]
use windows::Win32::{Graphics::Imaging::*, System::Com::*};

pub struct Image {
    pub key: u64,
    pub w: u32,
    pub h: u32,
    pub rgba: Vec<u8>, // не умножено на альфу
}
#[derive(Clone)]
pub struct Placement {
    pub image: Arc<Image>,
    pub id: u32, // номер картинки Kitty, 0 у Sixel
    pub pid: u32,
    pub line: i64, // абсолютная строка, растёт вместе с историей
    pub col: usize,
    pub cols: usize,
    pub rows: usize,
    pub src: [f32; 4],  // x, y, w, h в пикселях картинки
    pub size: [f32; 2], // размер в клетках, может быть дробным
    pub offset: [f32; 2], // сдвиг внутри первой клетки, пиксели
    pub z: i32,
    pub holes: Option<Vec<bool>>, // клетки Sixel, поверх которых уже написали
}

pub fn next_key() -> u64 {
    static N: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    N.fetch_add(1, std::sync::atomic::Ordering::Relaxed)
}
const MAX_SIDE: usize = 10_000;

pub fn sixel(aspect: u32, bg_mode: u32, d: &[u8]) -> Option<Image> {
    let mut pal = [[0u8, 0, 0]; 256];
    for (i, c) in [(0, 0, 0), (20, 20, 80), (80, 13, 13), (20, 80, 20), (80, 20, 80), (20, 80, 80), (80, 80, 20), (53, 53, 53),
        (26, 26, 26), (33, 33, 60), (60, 26, 26), (33, 60, 33), (60, 33, 60), (33, 60, 60), (60, 60, 33), (80, 80, 80)].iter().enumerate() {
        pal[i] = [pct(c.0), pct(c.1), pct(c.2)];
    }
    let (mut buf, mut cap_w, mut cap_h): (Vec<u8>, usize, usize) = (vec![], 0, 0);
    let (mut x, mut y, mut max_x, mut max_y, mut color, mut rep) = (0usize, 0usize, 0usize, 0usize, 0usize, 1usize);
    let mut want = (0usize, 0usize);
    let mut pan = match aspect { 0 | 1 | 5 | 6 => 2, 2 => 5, 3 | 4 => 3, _ => 1 };
    let mut i = 0;
    let nums = |i: &mut usize| -> Vec<u32> {
        let mut v = vec![0u32];
        while *i < d.len() {
            match d[*i] {
                c @ b'0'..=b'9' => { let l = v.last_mut().unwrap(); *l = l.saturating_mul(10).saturating_add((c - b'0') as u32); }
                b';' => v.push(0),
                _ => break,
            }
            *i += 1;
        }
        v
    };
    while i < d.len() {
        let c = d[i];
        i += 1;
        match c {
            b'"' => {
                let v = nums(&mut i);
                if v.len() >= 2 && v[1] > 0 { pan = (v[0] as f32 / v[1] as f32).round().max(1.0) as usize; }
                if v.len() >= 4 { want = ((v[2] as usize).min(MAX_SIDE), (v[3] as usize).min(MAX_SIDE)); }
            }
            b'#' => {
                let v = nums(&mut i);
                color = (v[0] & 255) as usize;
                if v.len() >= 5 {
                    pal[color] = if v[1] == 1 { hls(v[2], v[3], v[4]) } else { [pct(v[2]), pct(v[3]), pct(v[4])] };
                }
            }
            b'!' => rep = (nums(&mut i)[0] as usize).clamp(1, MAX_SIDE),
            b'$' => x = 0,
            b'-' => { x = 0; y += 6; }
            b'?'..=b'~' => {
                let bits = c - b'?';
                let end = (x + rep).min(MAX_SIDE);
                if bits != 0 && y + 6 <= MAX_SIDE && end > x {
                    if end > cap_w || y + 6 > cap_h {
                        let nw = if end > cap_w { end.max(want.0).max(cap_w * 2).min(MAX_SIDE) } else { cap_w };
                        let nh = if y + 6 > cap_h { (y + 6).max(want.1).max(cap_h * 2).min(MAX_SIDE + 6) } else { cap_h };
                        if nw * nh > 64 << 20 { return None; }
                        let mut n = vec![0u8; nw * nh * 4];
                        for r in 0..cap_h { n[r * nw * 4..][..cap_w * 4].copy_from_slice(&buf[r * cap_w * 4..][..cap_w * 4]); }
                        (buf, cap_w, cap_h) = (n, nw, nh);
                    }
                    let [r, g, b] = pal[color];
                    for k in 0..6 {
                        if bits >> k & 1 == 1 {
                            for p in buf[((y + k) * cap_w + x) * 4..((y + k) * cap_w + end) * 4].chunks_exact_mut(4) { p.copy_from_slice(&[r, g, b, 255]); }
                            max_y = max_y.max(y + k + 1);
                        }
                    }
                }
                x = end;
                max_x = max_x.max(x);
                rep = 1;
            }
            _ => {}
        }
    }
    let (w, h) = (max_x.max(want.0), max_y.max(want.1));
    if w == 0 || h == 0 || w * h * pan > 64 << 20 { return None; }
    let mut out = vec![0u8; w * h * pan * 4];
    if bg_mode != 1 {
        let [r, g, b] = pal[0];
        for p in out.chunks_exact_mut(4) { p.copy_from_slice(&[r, g, b, 255]); }
    }
    for r in 0..h.min(cap_h) {
        for k in 0..pan {
            let line = &mut out[(r * pan + k) * w * 4..][..w.min(cap_w) * 4];
            for (o, s) in line.chunks_exact_mut(4).zip(buf[r * cap_w * 4..].chunks_exact(4)) { if s[3] != 0 { o.copy_from_slice(s); } }
        }
    }
    Some(Image { key: next_key(), w: w as u32, h: (h * pan) as u32, rgba: out })
}
fn pct(v: u32) -> u8 { (v.min(100) * 255 / 100) as u8 }
fn hls(h: u32, l: u32, s: u32) -> [u8; 3] {
    // в Sixel 0 градусов это синий
    let (h, l, s) = (((h + 240) % 360) as f32 / 60.0, l.min(100) as f32 / 100.0, s.min(100) as f32 / 100.0);
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let x = c * (1.0 - (h % 2.0 - 1.0).abs());
    let (r, g, b) = match h as u32 { 0 => (c, x, 0.0), 1 => (x, c, 0.0), 2 => (0.0, c, x), 3 => (0.0, x, c), 4 => (x, 0.0, c), _ => (c, 0.0, x) };
    let m = l - c / 2.0;
    [r, g, b].map(|v| ((v + m) * 255.0).round() as u8)
}

#[cfg(unix)]
pub fn decode(bytes: &[u8]) -> Option<Image> {
    let r = image_rs::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?;
    let (w, h) = image_rs::ImageReader::new(std::io::Cursor::new(bytes)).with_guessed_format().ok()?.into_dimensions().ok()?;
    if w == 0 || h == 0 || w as u64 * h as u64 > 100 << 20 || w > 16384 || h > 16384 { return None; }
    Some(Image { key: next_key(), w, h, rgba: r.decode().ok()?.into_rgba8().into_raw() })
}
#[cfg(unix)]
pub fn save_png(path: &str, w: u32, h: u32, bgra: &[u8]) -> Result<(), String> {
    let v = bgra.chunks_exact(4).flat_map(|p| [p[2], p[1], p[0], p[3]]).collect();
    image_rs::RgbaImage::from_raw(w, h, v).ok_or("размер")?.save_with_format(path, image_rs::ImageFormat::Png).map_err(|e| e.to_string())
}
/// PNG, JPEG, GIF (первый кадр), WebP и всё, что умеет WIC.
#[cfg(windows)]
pub fn decode(bytes: &[u8]) -> Option<Image> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER).ok()?;
        let s = f.CreateStream().ok()?;
        s.InitializeFromMemory(bytes).ok()?;
        let d = f.CreateDecoderFromStream(&s, std::ptr::null(), WICDecodeMetadataCacheOnDemand).ok()?;
        let frame = d.GetFrame(0).ok()?;
        let c = f.CreateFormatConverter().ok()?;
        c.Initialize(&frame, &GUID_WICPixelFormat32bppRGBA, WICBitmapDitherTypeNone, None, 0.0, WICBitmapPaletteTypeCustom).ok()?;
        let (mut w, mut h) = (0, 0);
        c.GetSize(&mut w, &mut h).ok()?;
        if w == 0 || h == 0 || w as u64 * h as u64 > 100 << 20 || w > 16384 || h > 16384 { return None; }
        let mut rgba = vec![0u8; w as usize * h as usize * 4];
        c.CopyPixels(std::ptr::null(), w * 4, &mut rgba).ok()?;
        Some(Image { key: next_key(), w, h, rgba })
    }
}
#[cfg(windows)]
pub fn save_png(path: &str, w: u32, h: u32, bgra: &[u8]) -> windows::core::Result<()> {
    unsafe {
        let _ = CoInitializeEx(None, COINIT_MULTITHREADED);
        let f: IWICImagingFactory = CoCreateInstance(&CLSID_WICImagingFactory, None, CLSCTX_INPROC_SERVER)?;
        let s = f.CreateStream()?;
        s.InitializeFromFilename(windows::core::PCWSTR(crate::pty::wide(path).as_ptr()), 0x4000_0000)?;
        let e = f.CreateEncoder(&GUID_ContainerFormatPng, std::ptr::null())?;
        e.Initialize(&s, WICBitmapEncoderNoCache)?;
        let mut fr = None;
        e.CreateNewFrame(&mut fr, std::ptr::null_mut())?;
        let fr = fr.unwrap();
        fr.Initialize(None)?;
        fr.SetSize(w, h)?;
        let mut pf = GUID_WICPixelFormat32bppBGRA;
        fr.SetPixelFormat(&mut pf)?;
        fr.WritePixels(h, w * 4, bgra)?;
        fr.Commit()?;
        e.Commit()
    }
}

pub fn base64(d: &[u8]) -> Vec<u8> {
    let (mut out, mut acc, mut n) = (Vec::with_capacity(d.len() / 4 * 3), 0u32, 0);
    for &b in d {
        let v = match b { b'A'..=b'Z' => b - b'A', b'a'..=b'z' => b - b'a' + 26, b'0'..=b'9' => b - b'0' + 52, b'+' | b'-' => 62, b'/' | b'_' => 63, _ => continue };
        acc = acc << 6 | v as u32;
        n += 6;
        if n >= 8 { n -= 8; out.push((acc >> n) as u8); }
    }
    out
}

/// Состояние протокола Kitty: загруженные картинки и недокачанная посылка.
#[derive(Default)]
pub struct Kitty {
    pub images: HashMap<u32, Arc<Image>>,
    order: Vec<u32>,
    pending: Option<(HashMap<u8, String>, Vec<u8>)>,
    auto: u32,
}
pub enum KittyDo {
    Nothing,
    Place { image: Arc<Image>, id: u32, keys: HashMap<u8, String> },
    Delete(HashMap<u8, String>),
}
pub fn num(k: &HashMap<u8, String>, c: u8) -> Option<i64> { k.get(&c)?.parse().ok() }

impl Kitty {
    pub fn command(&mut self, s: &[u8]) -> (KittyDo, Option<String>) {
        let Some(s) = s.strip_prefix(b"G") else { return (KittyDo::Nothing, None) };
        let cut = s.iter().position(|&b| b == b';').unwrap_or(s.len());
        let mut keys: HashMap<u8, String> = String::from_utf8_lossy(&s[..cut]).split(',')
            .filter_map(|kv| { let (k, v) = kv.split_once('=')?; Some((*k.as_bytes().first()?, v.to_string())) }).collect();
        let payload = base64(s.get(cut + 1..).unwrap_or(&[]));
        let more = num(&keys, b'm') == Some(1);
        let mut data = payload;
        if let Some((k0, mut d0)) = self.pending.take() {
            d0.extend_from_slice(&data);
            data = d0;
            keys = k0;
        }
        if data.len() > 256 << 20 { return (KittyDo::Nothing, None); }
        if more { self.pending = Some((keys, data)); return (KittyDo::Nothing, None); }

        let action = keys.get(&b'a').and_then(|a| a.bytes().next()).unwrap_or(b't');
        let quiet = num(&keys, b'q').unwrap_or(0);
        let mut id = num(&keys, b'i').unwrap_or(0) as u32;
        let asked = id != 0 || keys.contains_key(&b'I');
        let mut act = KittyDo::Nothing;
        let result: Result<(), String> = match action {
            b'd' => return (KittyDo::Delete(keys), None),
            b't' | b'T' | b'q' => self.load(&keys, data).map(|img| {
                if action == b'q' { return; }
                let img = Arc::new(img);
                if id == 0 { self.auto = self.auto.wrapping_add(1); id = 0x8000_0000 | self.auto; }
                self.store(id, img.clone());
                if action == b'T' { act = KittyDo::Place { image: img, id, keys: keys.clone() }; }
            }),
            b'p' => match self.images.get(&id) {
                Some(i) => { act = KittyDo::Place { image: i.clone(), id, keys: keys.clone() }; Ok(()) }
                None => Err("ENOENT:no such image".into()),
            },
            _ => Err("EINVAL:unsupported action".into()),
        };
        let reply = match &result {
            Ok(()) if quiet >= 1 => None,
            Err(_) if quiet >= 2 => None,
            _ if !asked => None,
            r => {
                let mut head = format!("i={id}");
                if let Some(n) = keys.get(&b'I') { head += &format!(",I={n}"); }
                if let Some(p) = keys.get(&b'p') { head += &format!(",p={p}"); }
                Some(format!("\x1b_G{head};{}\x1b\\", match r { Ok(()) => "OK", Err(e) => e.as_str() }))
            }
        };
        (act, reply)
    }
    fn store(&mut self, id: u32, img: Arc<Image>) {
        self.order.retain(|&i| i != id);
        self.order.push(id);
        self.images.insert(id, img);
        let mut total: usize = self.images.values().map(|i| i.rgba.len()).sum();
        while total > 320 << 20 && self.order.len() > 1 {
            if let Some(i) = self.images.remove(&self.order.remove(0)) { total -= i.rgba.len(); }
        }
    }
    pub fn forget(&mut self, id: u32) {
        self.images.remove(&id);
        self.order.retain(|&i| i != id);
    }
    fn load(&self, k: &HashMap<u8, String>, mut data: Vec<u8>) -> Result<Image, String> {
        let medium = k.get(&b't').map_or("d", |s| s.as_str());
        if medium != "d" {
            if medium == "s" { return Err("EINVAL:shared memory is not supported".into()); }
            let path = String::from_utf8(data).map_err(|_| "EINVAL:bad path")?;
            let bytes = read_file(&path, k)?;
            if medium == "t" && path.contains("tty-graphics-protocol") && std::path::Path::new(&path).starts_with(std::env::temp_dir()) {
                let _ = std::fs::remove_file(&path);
            }
            data = bytes;
        }
        if k.get(&b'o').is_some_and(|o| o == "z") {
            data = miniz_oxide::inflate::decompress_to_vec_zlib_with_limit(&data, 400 << 20).map_err(|_| "EINVAL:bad zlib data")?;
        }
        let f = num(k, b'f').unwrap_or(32);
        if f == 100 { return decode(&data).ok_or("EBADPNG:cannot decode".into()); }
        let (w, h) = (num(k, b's').unwrap_or(0).clamp(0, 16384) as u32, num(k, b'v').unwrap_or(0).clamp(0, 16384) as u32);
        let bpp = if f == 24 { 3 } else { 4 };
        let n = w as usize * h as usize;
        if n == 0 || data.len() < n * bpp { return Err("ENODATA:not enough pixels".into()); }
        let rgba = if bpp == 4 { data.truncate(n * 4); data } else { data[..n * 3].chunks_exact(3).flat_map(|p| [p[0], p[1], p[2], 255]).collect() };
        Ok(Image { key: next_key(), w, h, rgba })
    }
}
fn read_file(path: &str, k: &HashMap<u8, String>) -> Result<Vec<u8>, String> {
    use std::io::{Read, Seek, SeekFrom};
    // Сетевой путь из вывода программы заставил бы Windows отправить чужому серверу хеш пароля.
    if path.starts_with("\\\\") || path.starts_with("//") { return Err("EPERM:network path".into()); }
    let mut f = std::fs::File::open(path).map_err(|_| "EBADF:cannot open file")?;
    if !f.metadata().is_ok_and(|m| m.is_file()) { return Err("EBADF:not a file".into()); }
    f.seek(SeekFrom::Start(num(k, b'O').unwrap_or(0).max(0) as u64)).map_err(|_| "EBADF:seek")?;
    let max = num(k, b'S').filter(|&s| s > 0).unwrap_or(256 << 20).min(256 << 20) as u64;
    let mut v = vec![];
    f.take(max).read_to_end(&mut v).map_err(|_| "EBADF:read")?;
    Ok(v)
}
