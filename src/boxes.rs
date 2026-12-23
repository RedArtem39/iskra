//! Рамки, блоки, брайль и Powerline рисуем сами: так они стыкуются без щелей при любом шрифте и высоте строки.

const LINES: &[u8] = b"1100220000110022--------\
0101020101020202100120011002200201100210012002201010201010202020\
011102110121011201220221021202221011201110211012102220212012202211012101120122011102210212022202\
1110211012102210112021201220222011112111121122111121111211222121122121121212222122122122122222221122".as_slice();

/// Стороны: слева, справа, сверху, снизу. 0 нет, 1 тонкая, 2 толстая, 3 двойная.
fn arms(c: u32) -> Option<[u8; 4]> {
    let at = |s: &[u8], i: usize| { let q = &s[i * 4..i * 4 + 4]; [q[0] - b'0', q[1] - b'0', q[2] - b'0', q[3] - b'0'] };
    Some(match c {
        0x2500..=0x2503 => at(LINES, (c - 0x2500) as usize),
        0x250c..=0x254b => at(&LINES[24..], (c - 0x250c) as usize),
        0x2550..=0x256c => at(b"33000033030101030303300110033003031001300330301010303030031101330333301110333033330111033303331011303330331111333333", (c - 0x2550) as usize),
        0x2574..=0x257f => at(b"100000100100000120000020020000021200001221000021", (c - 0x2574) as usize),
        _ => return None,
    })
}

struct Mask { w: usize, h: usize, a: Vec<u8> }
impl Mask {
    /// Прямоугольник по целым пикселям.
    fn rect(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, v: u8) {
        for y in y0.clamp(0, self.h as i32)..y1.clamp(0, self.h as i32) {
            for x in x0.clamp(0, self.w as i32)..x1.clamp(0, self.w as i32) { self.a[y as usize * self.w + x as usize] = v; }
        }
    }
    /// Покрытие по функции расстояния до края (отрицательное внутри).
    fn shape(&mut self, f: impl Fn(f32, f32) -> f32) {
        for y in 0..self.h { for x in 0..self.w {
            let v = ((0.5 - f(x as f32 + 0.5, y as f32 + 0.5)).clamp(0.0, 1.0) * 255.0) as u8;
            let p = &mut self.a[y * self.w + x];
            *p = (*p).max(v);
        } }
    }
}
fn segment(px: f32, py: f32, a: (f32, f32), b: (f32, f32)) -> f32 {
    let (dx, dy) = (b.0 - a.0, b.1 - a.1);
    let t = (((px - a.0) * dx + (py - a.1) * dy) / (dx * dx + dy * dy)).clamp(0.0, 1.0);
    ((px - a.0 - t * dx).powi(2) + (py - a.1 - t * dy).powi(2)).sqrt()
}

pub fn is_builtin(c: u32) -> bool {
    matches!(c, 0x2500..=0x259f | 0x2800..=0x28ff | 0xe0b0..=0xe0b7)
}

/// Маска клетки w x h; t это толщина тонкой линии.
pub fn draw(c: u32, w: usize, h: usize, t: i32) -> Vec<u8> {
    let mut m = Mask { w, h, a: vec![0; w * h] };
    let (wi, hi) = (w as i32, h as i32);
    let (wf, hf, tf) = (w as f32, h as f32, t as f32);
    let (cx, cy) = ((wi - t) / 2, (hi - t) / 2); // левый верхний угол перекрестия
    let (fx, fy) = (cx as f32 + tf / 2.0, cy as f32 + tf / 2.0);
    if let Some([l, r, u, d]) = arms(c) {
        // Насколько рука шириной k выступает от перекрестия: тонкая 0, толстая до 2t, двойная на t с каждой стороны
        let side = |k: u8| match k { 2 => (t / 2, t - t / 2), 3 => (t, t), _ => (0, 0) };
        let (hz, vt) = (l.max(r), u.max(d));
        let (up, down) = side(hz);
        let (left, right) = side(vt);
        let arm = |m: &mut Mask, which: usize, k: u8, v: u8, w: (i32, i32), inner: (i32, i32)| {
            if k == 0 { return; }
            match which {
                0 => m.rect(0, cy - w.0, cx + inner.1, cy + t + w.1, v),
                1 => m.rect(cx + t - inner.0, cy - w.0, wi, cy + t + w.1, v),
                2 => m.rect(cx - w.0, 0, cx + t + w.1, cy + inner.1, v),
                _ => m.rect(cx - w.0, cy + t - inner.0, cx + t + w.1, hi, v),
            }
        };
        for (i, k) in [l, r, u, d].into_iter().enumerate() {
            let inner = if i < 2 { (t + left, t + right) } else { (t + up, t + down) };
            arm(&mut m, i, k, 255, side(k), inner);
        }
        // Вырезаем середину двойных; сквозь одиночную линию не режем
        for (i, k) in [l, r, u, d].into_iter().enumerate() {
            if k != 3 { continue; }
            let cross = if i < 2 { vt } else { hz };
            let inner = if cross == 3 { (t, t) } else { (0, 0) };
            arm(&mut m, i, k, 0, (0, 0), inner);
        }
        return m.a;
    }
    match c {
        0x2504..=0x250b | 0x254c..=0x254f => {
            let (n, k) = if c < 0x254c { (if c < 0x2508 { 3 } else { 4 }, (c - 0x2504) % 4) } else { (2, c - 0x254c) };
            let heavy = if k & 1 == 1 { t } else { 0 };
            let vertical = k & 2 != 0;
            let len = if vertical { hi } else { wi };
            for i in 0..n {
                let (a, b) = (len * i / n, len * (i + 1) / n);
                let gap = ((b - a) / 4).max(1);
                let (a, b) = (a + gap / 2, b - (gap - gap / 2));
                if vertical { m.rect(cx - heavy / 2, a, cx + t + heavy - heavy / 2, b, 255) } else { m.rect(a, cy - heavy / 2, b, cy + t + heavy - heavy / 2, 255) }
            }
        }
        0x256d..=0x2570 => {
            let rad = (wf.min(hf) / 2.0).floor();
            let (sx, sy) = match c { 0x256d => (1.0, 1.0), 0x256e => (-1.0, 1.0), 0x256f => (-1.0, -1.0), _ => (1.0, -1.0) };
            m.shape(|x, y| {
                let (px, py) = ((x - fx) * sx, (y - fy) * sy); // угол всегда вправо вниз
                let d = if px < rad && py < rad { (((px - rad).powi(2) + (py - rad).powi(2)).sqrt() - rad).abs() }
                    else if py >= rad && px < rad { px.abs() } else if px >= rad && py < rad { py.abs() } else { 99.0 };
                d - tf / 2.0
            });
        }
        0x2571..=0x2573 => m.shape(|x, y| {
            let a = segment(x, y, (wf, 0.0), (0.0, hf));
            let b = segment(x, y, (0.0, 0.0), (wf, hf));
            (match c { 0x2571 => a, 0x2572 => b, _ => a.min(b) }) - tf / 2.0
        }),
        0x2580 => m.rect(0, 0, wi, hi / 2, 255),
        0x2581..=0x2588 => m.rect(0, hi - (hi * (c as i32 - 0x2580) + 4) / 8, wi, hi, 255),
        0x2589..=0x258f => m.rect(0, 0, (wi * (0x2590 - c as i32) + 4) / 8, hi, 255),
        0x2590 => m.rect(wi / 2, 0, wi, hi, 255),
        0x2591..=0x2593 => m.rect(0, 0, wi, hi, ((c - 0x2590) * 64) as u8),
        0x2594 => m.rect(0, 0, wi, (hi + 4) / 8, 255),
        0x2595 => m.rect(wi - (wi + 4) / 8, 0, wi, hi, 255),
        0x2596..=0x259f => {
            let q = [4, 8, 1, 13, 9, 7, 11, 2, 6, 14][(c - 0x2596) as usize]; // 1 лв, 2 пв, 4 лн, 8 пн
            let (x, y) = (wi / 2, hi / 2);
            if q & 1 != 0 { m.rect(0, 0, x, y, 255); }
            if q & 2 != 0 { m.rect(x, 0, wi, y, 255); }
            if q & 4 != 0 { m.rect(0, y, x, hi, 255); }
            if q & 8 != 0 { m.rect(x, y, wi, hi, 255); }
        }
        0x2800..=0x28ff => {
            let s = ((wi / 4).min(hi / 8)).max(1);
            for (i, (x, y)) in [(0, 0), (0, 1), (0, 2), (1, 0), (1, 1), (1, 2), (0, 3), (1, 3)].into_iter().enumerate() {
                if c >> i & 1 == 0 { continue; }
                let (x, y) = (wi * (2 * x + 1) / 4 - s / 2, hi * (2 * y + 1) / 8 - s / 2);
                m.rect(x, y, x + s, y + s, 255);
            }
        }
        0xe0b0..=0xe0b7 => {
            let flip = c & 2 != 0;
            let line = c & 1 != 0;
            m.shape(|x, y| {
                let x = if flip { wf - x } else { x };
                if c < 0xe0b4 {
                    let n = (wf * wf + hf * hf / 4.0).sqrt();
                    let edge = (x * hf / 2.0 + (y - hf / 2.0).abs() * wf - wf * hf / 2.0) / n; // < 0 внутри треугольника
                    if line { (edge + tf / 2.0).abs() - tf / 2.0 } else { edge }
                } else {
                    let k = ((x / wf).powi(2) + ((y - hf / 2.0) / (hf / 2.0)).powi(2)).sqrt();
                    let edge = (k - 1.0) * wf.min(hf / 2.0);
                    if line { (edge + tf / 2.0).abs() - tf / 2.0 } else { edge }
                }
            });
        }
        _ => {}
    }
    m.a
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn tables() {
        assert_eq!(arms('┌' as u32), Some([0, 1, 0, 1]));
        assert_eq!(arms('╋' as u32), Some([2, 2, 2, 2]));
        assert_eq!(arms('┤' as u32), Some([1, 0, 1, 1]));
        assert_eq!(arms('┼' as u32), Some([1, 1, 1, 1]));
        assert_eq!(arms('┴' as u32), Some([1, 1, 1, 0]));
        assert_eq!(arms('╬' as u32), Some([3, 3, 3, 3]));
        assert_eq!(arms('╝' as u32), Some([3, 0, 3, 0]));
        assert_eq!(arms('╿' as u32), Some([0, 0, 2, 1]));
        for c in (0x2500..0x25a0).chain(0x2801..0x2900).chain(0xe0b0..0xe0b8) { assert!(draw(c, 11, 23, 1).iter().any(|&a| a > 0), "{c:x}"); }
    }
    #[test] fn edges_join() {
        // Что касается края в одной клетке, должно касаться его в соседней
        for (a, b) in [('─', '┼'), ('═', '╬'), ('━', '┫'), ('─', '╯'), ('═', '╗')] {
            let (a, b) = (draw(a as u32, 11, 23, 1), draw(b as u32, 11, 23, 1));
            for y in 0..23 { assert_eq!(a[y * 11 + 10] > 128, b[y * 11] > 128, "строка {y}"); }
        }
    }
}
