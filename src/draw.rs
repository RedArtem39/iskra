//! Список рисования и параметры шейдеров: общее для D3D11 и OpenGL.
#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub struct Rect { pub x: f32, pub y: f32, pub w: f32, pub h: f32 }
impl Rect {
    pub fn new(x: f32, y: f32, w: f32, h: f32) -> Rect { Rect { x, y, w, h } }
    pub fn has(&self, x: f32, y: f32) -> bool { x >= self.x && x < self.x + self.w && y >= self.y && y < self.y + self.h }
    pub fn inset(&self, d: f32) -> Rect { Rect::new(self.x + d, self.y + d, self.w - 2.0 * d, self.h - 2.0 * d) }
    fn and(&self, o: Rect) -> Rect {
        let (x, y) = (self.x.max(o.x), self.y.max(o.y));
        Rect::new(x, y, ((self.x + self.w).min(o.x + o.w) - x).max(0.0), ((self.y + self.h).min(o.y + o.h) - y).max(0.0))
    }
}
pub type Rgba = [f32; 4];
pub fn rgba(c: u32, a: f32) -> Rgba { [(c >> 16 & 255) as f32 / 255.0, (c >> 8 & 255) as f32 / 255.0, (c & 255) as f32 / 255.0, a] }
pub fn mix(a: Rgba, b: Rgba, t: f32) -> Rgba { std::array::from_fn(|i| a[i] + (b[i] - a[i]) * t) }

#[repr(C)]
#[derive(Clone, Copy)]
pub struct Inst { pub rect: [f32; 4], pub uv: [f32; 4], pub color: Rgba, pub extra: [f32; 4], pub kind: u32 }
#[derive(Clone, Copy, PartialEq)]
pub enum Tex { None, Image(u64), Background, Wallpaper }
pub struct Batch { pub start: usize, pub clip: Option<Rect>, pub tex: Tex }

/// Список рисования одного кадра.
#[derive(Default)]
pub struct List { pub inst: Vec<Inst>, pub batches: Vec<Batch>, clips: Vec<Rect>, pub alpha: f32 }
impl List {
    pub fn new() -> List { List { alpha: 1.0, ..Default::default() } }
    pub fn push(&mut self, r: Rect, uv: [f32; 4], mut color: Rgba, extra: [f32; 4], kind: u32, tex: Tex) {
        color[3] *= self.alpha;
        let clip = self.clips.last().copied();
        let fresh = match self.batches.last() { Some(b) => b.clip != clip || tex != Tex::None && b.tex != Tex::None && b.tex != tex, None => true };
        if fresh { self.batches.push(Batch { start: self.inst.len(), clip, tex }); }
        else if tex != Tex::None { self.batches.last_mut().unwrap().tex = tex; }
        self.inst.push(Inst { rect: [r.x, r.y, r.w, r.h], uv, color, extra, kind });
    }
    pub fn clip(&mut self, r: Rect) { let r = self.clips.last().map_or(r, |c| c.and(r)); self.clips.push(r); }
    pub fn unclip(&mut self) { self.clips.pop(); }
    pub fn rect(&mut self, r: Rect, c: Rgba) { self.push(r, [0.0; 4], c, [0.0; 4], 0, Tex::None); }
    pub fn round(&mut self, r: Rect, radius: f32, c: Rgba) { self.corners(r, [radius; 4], 0.0, c); }
    /// Радиусы: лв, пв, пн, лн. border > 0 рисует только рамку.
    pub fn corners(&mut self, r: Rect, k: [f32; 4], border: f32, c: Rgba) {
        let m = (r.w.min(r.h) / 2.0).max(0.0);
        self.push(r, k.map(|k| k.min(m)), c, [border, 0.0, 0.0, 0.0], 3, Tex::None);
    }
    pub fn shadow(&mut self, r: Rect, radius: f32, blur: f32, c: Rgba) { self.push(r.inset(-blur), [radius + blur; 4], c, [0.0, blur, 0.0, 0.0], 3, Tex::None); }
    pub fn wave(&mut self, r: Rect, period: f32, t: f32, c: Rgba) { self.push(r, [0.0; 4], c, [period, t, 0.0, 0.0], 4, Tex::None); }
    pub fn dots(&mut self, r: Rect, period: f32, fill: f32, c: Rgba) { self.push(r, [0.0; 4], c, [period, fill, 0.0, 0.0], 5, Tex::None); }
    pub fn hsv(&mut self, r: Rect, hue: Rgba) { self.push(r, [0.0; 4], hue, [0.0; 4], 9, Tex::None); }
    pub fn hue(&mut self, r: Rect) { self.push(r, [0.0; 4], [1.0; 4], [0.0; 4], 10, Tex::None); }
    pub fn image(&mut self, r: Rect, uv: [f32; 4], tex: Tex, a: f32) { self.push(r, uv, [1.0, 1.0, 1.0, a], [0.0; 4], if matches!(tex, Tex::Image(_)) { 6 } else { 8 }, tex); }
    /// Углы по часовой стрелке.
    pub fn quad(&mut self, p: [[f32; 2]; 4], c: Rgba) {
        let (x0, x1) = p.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q[0]), a.1.max(q[0])));
        let (y0, y1) = p.iter().fold((f32::MAX, f32::MIN), |a, q| (a.0.min(q[1]), a.1.max(q[1])));
        self.push(Rect::new(x0.floor() - 1.0, y0.floor() - 1.0, x1.ceil() - x0.floor() + 2.0, y1.ceil() - y0.floor() + 2.0), [p[0][0], p[0][1], p[1][0], p[1][1]], c, [p[2][0], p[2][1], p[3][0], p[3][1]], 7, Tex::None);
    }
}

/// То, что видят пользовательские шейдеры. Первые три поля в раскладке Windows Terminal.
#[repr(C)]
#[derive(Clone, Copy, Default)]
pub struct PostParams {
    pub time: f32, pub scale: f32, pub resolution: [f32; 2],
    pub background: Rgba,
    pub cursor: [f32; 4], pub prev_cursor: [f32; 4], pub cursor_color: Rgba,
    pub cursor_time: f32, pub focus: f32, pub frame: f32, pub delta: f32,
    /// Как iMouse в Shadertoy, но ось Y вниз, как у fragCoord
    pub mouse: [f32; 4],
    /// Последние клики ЛКМ: x, y, время
    pub clicks: [[f32; 4]; 4],
    /// Путь указателя, последняя точка самая свежая: x, y, время, соединена ли с предыдущей
    pub trail: [[f32; 4]; 32],
}
