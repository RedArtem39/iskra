//! Рендер на OpenGL 3.3 или ES 3.1: те же списки и те же шейдеры, что в версии на D3D11.
//! Все промежуточные картинки хранят верхнюю строку первой, переворачивается только последняя копия в окно.
pub use crate::draw::*;
use crate::font::{Fonts, GlyphKey, Shaped};
use crate::image::Image;
use crate::win::{self, Window};
use glow::HasContext;
use std::collections::HashMap;
use std::mem::{offset_of, size_of};
use std::rc::Rc;

pub type Result<T> = std::result::Result<T, String>;
type Gl = Rc<glow::Context>;

pub struct Texture { gl: Gl, id: glow::Texture }
impl Drop for Texture { fn drop(&mut self) { unsafe { self.gl.delete_texture(self.id); } } }
struct Target { tex: Rc<Texture>, fbo: glow::Framebuffer, w: u32, h: u32 }
impl Drop for Target { fn drop(&mut self) { unsafe { self.tex.gl.delete_framebuffer(self.fbo); } } }
struct Program { gl: Gl, id: glow::Program }
impl Drop for Program { fn drop(&mut self) { unsafe { self.gl.delete_program(self.id); } } }
struct Slot { x: u16, y: u16, w: u16, h: u16, ox: i16, oy: i16, color: bool }
pub struct Post { p: Program }
pub type Picture = (Rc<Texture>, u32, u32);

pub struct Gfx {
    gl: Gl,
    es: bool,
    back: Option<Target>,
    size: (u32, u32),
    main: Program, down: Program, up: Program,
    u_view: Option<glow::UniformLocation>, u_contrast: Option<glow::UniformLocation>,
    vao: glow::VertexArray, empty: glow::VertexArray, inst: glow::Buffer, params: glow::Buffer,
    atlas: Rc<Texture>,
    slots: HashMap<GlyphKey, Option<Slot>>,
    shelf: Vec<(u32, u32, u32)>, // y, высота, занято по x
    images: HashMap<u64, (Rc<Texture>, u64)>,
    frame: u64,
    max: u32,
    layers: [Option<Target>; 2],
    pub background: Option<Picture>,
    pub wallpaper: Option<Picture>,
    pub contrast: f32,
    /// Скругление углов окна и рамка: здесь их некому рисовать, кроме нас.
    pub corner: f32,
    pub border: Option<Rgba>,
    // Последними: пока живы текстуры, контекст нужен
    window: Option<Window>,
    _own: Option<win::Offscreen>,
}
const ATLAS: u32 = 2048;

const VS: &str = "
layout(location=0) in vec4 a_rect; layout(location=1) in vec4 a_uv; layout(location=2) in vec4 a_color; layout(location=3) in vec4 a_extra; layout(location=4) in uint a_kind;
uniform vec2 view;
out vec2 px; out vec2 uv; flat out vec4 rect; flat out vec4 color; flat out vec4 extra; flat out vec4 quad; flat out uint kind;
void main() {
    vec2 c = vec2(float(gl_VertexID & 1), float(gl_VertexID >> 1));
    vec2 p = a_rect.xy + c * a_rect.zw;
    gl_Position = vec4(p / view * 2.0 - 1.0, 0.0, 1.0);
    px = p; uv = a_uv.xy + c * a_uv.zw; rect = a_rect; color = a_color; extra = a_extra; quad = a_uv; kind = a_kind;
}";
const PS: &str = "
in vec2 px; in vec2 uv; flat in vec4 rect; flat in vec4 color; flat in vec4 extra; flat in vec4 quad; flat in uint kind;
uniform sampler2D atlas; uniform sampler2D image; uniform float contrast;
layout(location=0) out vec4 o;
float rounded(vec2 p, vec2 h, vec4 r) {
    float k = p.x < 0.0 ? (p.y < 0.0 ? r.x : r.w) : (p.y < 0.0 ? r.y : r.z);
    vec2 q = abs(p) - h + k;
    return min(max(q.x, q.y), 0.0) + length(max(q, 0.0)) - k;
}
float edge(vec2 p, vec2 a, vec2 b) { vec2 d = b - a; return dot(p - a, vec2(d.y, -d.x)) / max(length(d), 1e-3); }
float sat(float x) { return clamp(x, 0.0, 1.0); }
void main() {
    vec4 c = color;
    switch (int(kind)) {
    case 0: break;
    case 1: {
        // Гамма 1.8 и та же поправка яркости, что у DirectWrite
        const vec4 gamma = vec4(0.1469, -0.8911, 1.4644, -0.3234);
        float a = texelFetch(atlas, ivec2(uv), 0).a;
        float lum = dot(c.rgb, vec3(0.30, 0.59, 0.11));
        float k = contrast * sat(lum * -4.0 + 3.0);
        a = a * (k + 1.0) / (a * k + 1.0);
        a = sat(a + a * (1.0 - a) * ((gamma.x * lum + gamma.y) * a + (gamma.z * lum + gamma.w)));
        c.a *= a; break; }
    case 2: o = texelFetch(atlas, ivec2(uv), 0) * c.a; return;
    case 3: {
        float d = rounded(px - rect.xy - rect.zw / 2.0, rect.zw / 2.0 - extra.y, quad);
        float a = extra.y > 0.0 ? 1.0 - smoothstep(-extra.y, extra.y, d) : sat(0.5 - d);
        if (extra.x > 0.0) a *= sat(d + extra.x + 0.5);
        c.a *= a; break; }
    case 4: {
        vec2 p = px - rect.xy;
        float h = (rect.w - extra.y) / 2.0 - 0.5;
        float w = 6.2831853 / extra.x;
        float s = sin(px.x * w), g = cos(px.x * w) * w * h;
        float d = abs(p.y - rect.w / 2.0 - s * h) / sqrt(1.0 + g * g);
        c.a *= sat(extra.y / 2.0 + 0.5 - d); break; }
    case 5: c.a *= fract(px.x / extra.x) < extra.y ? 1.0 : 0.0; break;
    case 6: { vec4 t = texture(image, uv); c.a *= t.a; c.rgb *= t.rgb; break; }
    case 7: {
        float d = max(max(edge(px, quad.xy, quad.zw), edge(px, quad.zw, extra.xy)), max(edge(px, extra.xy, extra.zw), edge(px, extra.zw, quad.xy)));
        c.a *= sat(0.5 - d); break; }
    case 8: o = texture(image, uv) * c.a; return;
    case 9: {
        vec2 q = (px - rect.xy) / rect.zw;
        c.rgb = mix(vec3(1.0), c.rgb, q.x) * (1.0 - q.y); break; }
    case 10: { float h = (px.x - rect.x) / rect.z * 6.0; c.rgb = clamp(vec3(abs(h - 3.0) - 1.0, 2.0 - abs(h - 2.0), 2.0 - abs(h - 4.0)), 0.0, 1.0); break; }
    }
    o = vec4(c.rgb * c.a, c.a);
}";
const FULL: &str = "
out vec2 uv;
void main() { uv = vec2(float((gl_VertexID << 1) & 2), float(gl_VertexID & 2)); gl_Position = vec4(uv * 2.0 - 1.0, 0.0, 1.0); }";
const DOWN: &str = "
in vec2 uv; uniform sampler2D src; uniform vec2 h; layout(location=0) out vec4 o;
void main() { o = (texture(src, uv) * 4.0 + texture(src, uv - h) + texture(src, uv + h) + texture(src, uv + vec2(h.x, -h.y)) + texture(src, uv + vec2(-h.x, h.y))) / 8.0; }";
const UP: &str = "
in vec2 uv; uniform sampler2D src; uniform vec2 h; layout(location=0) out vec4 o;
void main() {
    vec4 s = texture(src, uv + vec2(-h.x * 2.0, 0.0)) + texture(src, uv + vec2(h.x * 2.0, 0.0)) + texture(src, uv + vec2(0.0, h.y * 2.0)) + texture(src, uv + vec2(0.0, -h.y * 2.0));
    o = (s + 2.0 * (texture(src, uv + vec2(-h.x, h.y)) + texture(src, uv + h) + texture(src, uv + vec2(h.x, -h.y)) + texture(src, uv - h))) / 12.0;
}";
/// Окружение для GLSL в стиле Shadertoy и Ghostty.
const TOY: &str = "
uniform sampler2D iChannel0;
layout(std140) uniform Globals { vec4 g_res; vec4 g_bg; vec4 g_cur; vec4 g_prev; vec4 g_curcol; vec4 g_misc; vec4 g_mouse; vec4 g_clicks[4]; vec4 g_trail[32]; };
layout(location=0) out vec4 h_out;
#define iResolution vec3(g_res.zw, 1.0)
#define iTime g_res.x
#define iTimeDelta g_misc.w
#define iFrame int(g_misc.z)
#define iMouse g_mouse
#define iMouseClicks g_clicks
#define iMouseTrail g_trail
#define iCurrentCursor vec4(g_cur.x, g_cur.y + g_cur.w, g_cur.zw)
#define iPreviousCursor vec4(g_prev.x, g_prev.y + g_prev.w, g_prev.zw)
#define iCurrentCursorColor g_curcol
#define iPreviousCursorColor g_curcol
#define iTimeCursorChange g_misc.x
#define iBackgroundColor g_bg.rgb
";

fn head(es: bool) -> &'static str { if es { "#version 310 es\n#extension GL_EXT_shader_implicit_conversions : enable\nprecision highp float; precision highp int; precision highp sampler2D;\n" } else { "#version 330 core\n#extension GL_ARB_shading_language_420pack : enable\n#extension GL_ARB_gpu_shader5 : enable\n" } }
fn program(gl: &Gl, es: bool, vs: &str, fs: &str) -> Result<Program> {
    unsafe {
        let p = Program { gl: gl.clone(), id: gl.create_program()? };
        for (kind, src) in [(glow::VERTEX_SHADER, vs), (glow::FRAGMENT_SHADER, fs)] {
            let s = gl.create_shader(kind)?;
            gl.shader_source(s, &format!("{}{src}", head(es)));
            gl.compile_shader(s);
            let bad = (!gl.get_shader_compile_status(s)).then(|| gl.get_shader_info_log(s));
            if bad.is_none() { gl.attach_shader(p.id, s); }
            gl.delete_shader(s);
            if let Some(e) = bad { return Err(errors(&e)); }
        }
        gl.link_program(p.id);
        if !gl.get_program_link_status(p.id) { return Err(errors(&gl.get_program_info_log(p.id))); }
        Ok(p)
    }
}
/// "0:12(5): error: ..." у Mesa и "0(12) : error" у NVIDIA -> "строка 12: ...".
fn errors(log: &str) -> String {
    log.lines().filter(|l| !l.trim().is_empty() && !l.contains("warning")).take(6).map(|l| {
        let l = l.trim().trim_end_matches('\0').trim_start_matches("ERROR: ");
        let r = l.strip_prefix("0:").or(l.strip_prefix("0(")).unwrap_or("");
        let n = r.chars().take_while(|c| c.is_ascii_digit()).count();
        if n == 0 { return l.to_string(); }
        let text = r[n..].split_once(": ").map_or(&r[n..], |x| x.1).trim_start_matches("error: ");
        format!("строка {}: {text}", &r[..n])
    }).collect::<Vec<_>>().join("\n")
}

impl Gfx {
    /// window: None рисует в текстуру (проверки и снимки).
    pub fn new(window: Option<Window>, w: u32, h: u32) -> Result<Gfx> {
        let (gl, own) = match &window { Some(w) => (w.gl(), None), None => { let o = win::Offscreen::new()?; (o.gl.clone(), Some(o)) } };
        unsafe {
            let es = gl.version().is_embedded;
            let prog = |v: &str, f: &str| program(&gl, es, v, f).map_err(|e| format!("встроенный шейдер: {e}"));
            let (main, down, up) = (prog(VS, PS)?, prog(FULL, DOWN)?, prog(FULL, UP)?);
            gl.use_program(Some(main.id));
            gl.uniform_1_i32(gl.get_uniform_location(main.id, "atlas").as_ref(), 0);
            gl.uniform_1_i32(gl.get_uniform_location(main.id, "image").as_ref(), 1);
            let (u_view, u_contrast) = (gl.get_uniform_location(main.id, "view"), gl.get_uniform_location(main.id, "contrast"));
            let (vao, empty, inst, params) = (gl.create_vertex_array()?, gl.create_vertex_array()?, gl.create_buffer()?, gl.create_buffer()?);
            gl.bind_vertex_array(Some(vao));
            for i in 0..5 { gl.enable_vertex_attrib_array(i); gl.vertex_attrib_divisor(i, 1); }
            gl.bind_buffer(glow::UNIFORM_BUFFER, Some(params));
            gl.buffer_data_size(glow::UNIFORM_BUFFER, size_of::<PostParams>() as i32, glow::DYNAMIC_DRAW);
            gl.disable(glow::DEPTH_TEST);
            gl.disable(glow::CULL_FACE);
            gl.disable(glow::DITHER);
            let max = gl.get_parameter_i32(glow::MAX_TEXTURE_SIZE) as u32;
            let atlas = texture(&gl, ATLAS, ATLAS, None, false)?;
            let mut g = Gfx { gl, window, es, back: None, size: (0, 0), main, down, up, u_view, u_contrast, vao, empty, inst, params, atlas, slots: HashMap::new(), shelf: vec![], images: HashMap::new(), frame: 0, max, layers: [None, None], background: None, wallpaper: None, contrast: 1.0, corner: 0.0, border: None, _own: own };
            g.resize(w, h)?;
            Ok(g)
        }
    }
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        let (w, h) = (w.clamp(1, self.max), h.clamp(1, self.max));
        if self.size == (w, h) && self.back.is_some() { return Ok(()); }
        if let Some(win) = &self.window { win.resize_surface(w, h); }
        self.back = Some(self.target(w, h)?);
        self.size = (w, h);
        Ok(())
    }
    fn target(&self, w: u32, h: u32) -> Result<Target> {
        let (w, h) = (w.max(1), h.max(1));
        let tex = texture(&self.gl, w, h, None, false)?;
        unsafe {
            let fbo = self.gl.create_framebuffer()?;
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(fbo));
            self.gl.framebuffer_texture_2d(glow::FRAMEBUFFER, glow::COLOR_ATTACHMENT0, glow::TEXTURE_2D, Some(tex.id), 0);
            let t = Target { tex, fbo, w, h };
            if self.gl.check_framebuffer_status(glow::FRAMEBUFFER) != glow::FRAMEBUFFER_COMPLETE { return Err("не создаётся картинка для рисования".into()); }
            Ok(t)
        }
    }
    /// Файл .hlsl в формате Windows Terminal или GLSL с mainImage.
    pub fn post(&self, src: &str) -> Result<Post> {
        let text = if src.contains("mainImage") {
            let body: String = src.lines().map(|l| if l.trim_start().starts_with("#version") { "\n".into() } else { format!("{l}\n") }).collect();
            format!("{TOY}#line 1\n{body}\nvoid main() {{ vec4 c = vec4(0.0); mainImage(c, gl_FragCoord.xy); h_out = c; }}\n")
        } else {
            let (lib, body, tail) = crate::hlsl::glsl(src)?;
            format!("layout(location=0) out vec4 h_out;\nuniform vec2 h_size;\n{lib}#line 1\n{body}{tail}")
        };
        let p = program(&self.gl, self.es, FULL, &text)?;
        unsafe {
            let gl = &self.gl;
            for i in 0..gl.get_program_parameter_i32(p.id, glow::ACTIVE_UNIFORM_BLOCKS) as u32 { gl.uniform_block_binding(p.id, i, 0); }
        }
        Ok(Post { p })
    }

    pub fn glyph(&mut self, l: &mut List, f: &Fonts, k: GlyphKey, x: f32, y: f32, c: Rgba) {
        if !self.slots.contains_key(&k) { let s = self.upload(f, k); self.slots.insert(k, s); }
        if let Some(Some(s)) = self.slots.get(&k) {
            let (w, h) = (s.w as f32, s.h as f32);
            l.push(Rect::new((x + s.ox as f32).round(), (y + s.oy as f32).round(), w, h), [s.x as f32, s.y as f32, w, h], c, [0.0; 4], if s.color { 2 } else { 1 }, Tex::None);
        }
    }
    /// Готовая строка интерфейса; y это базовая линия.
    pub fn text(&mut self, l: &mut List, f: &Fonts, g: &[Shaped], x: f32, y: f32, c: Rgba) { for s in g { self.glyph(l, f, s.key, x + s.x, y - s.y, c); } }
    fn upload(&mut self, f: &Fonts, k: GlyphKey) -> Option<Slot> {
        let b = f.raster(k)?;
        let (w, h) = (b.w as u32 + 1, b.h as u32 + 1);
        let at = match self.shelf.iter_mut().filter(|s| s.1 >= h && s.1 <= h + h / 2 + 2 && s.2 + w <= ATLAS).min_by_key(|s| s.1) {
            Some(s) => { let p = (s.2, s.0); s.2 += w; p }
            None => {
                let y = self.shelf.last().map_or(0, |s| s.0 + s.1);
                if y + h > ATLAS { return None; }
                self.shelf.push((y, h, w));
                (0, y)
            }
        };
        unsafe {
            self.gl.active_texture(glow::TEXTURE0);
            self.gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas.id));
            self.gl.tex_sub_image_2d(glow::TEXTURE_2D, 0, at.0 as i32, at.1 as i32, b.w as i32, b.h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(Some(&b.rgba)));
        }
        Some(Slot { x: at.0 as u16, y: at.1 as u16, w: b.w as u16, h: b.h as u16, ox: b.x as i16, oy: b.y as i16, color: b.color })
    }
    /// Вызывается перед сборкой кадра: чистит атлас, если он почти полон.
    pub fn begin(&mut self) {
        self.frame += 1;
        if self.shelf.last().is_some_and(|s| s.0 + s.1 > ATLAS * 7 / 8) { self.forget_glyphs(); }
        let n = self.frame;
        self.images.retain(|_, v| n - v.1 < 600);
    }
    pub fn forget_glyphs(&mut self) { self.slots.clear(); self.shelf.clear(); }
    pub fn use_image(&mut self, i: &Image) -> Tex {
        let n = self.frame;
        if let Some(e) = self.images.get_mut(&i.key) { e.1 = n; return Tex::Image(i.key); }
        match self.upload_image(i) { Ok(s) => { self.images.insert(i.key, (s, n)); Tex::Image(i.key) } Err(_) => Tex::None }
    }
    fn upload_image(&self, i: &Image) -> Result<Rc<Texture>> {
        if i.w > self.max || i.h > self.max { return Err("картинка больше, чем умеет видеокарта".into()); }
        texture(&self.gl, i.w, i.h, Some(&i.rgba), true)
    }

    /// Dual Kawase: вниз по половинкам и обратно вверх. radius в пикселях картинки.
    pub fn kawase(&self, i: &Image, radius: f32) -> Result<Picture> {
        let src = self.upload_image(i)?;
        if radius < 1.0 { return Ok((src, i.w, i.h)); }
        // Каждый уровень удваивает радиус; дробная часть уходит в шаг выборки, поэтому ползунок идёт без ступенек
        let steps = (radius / 2.0).max(1.0).log2().floor().clamp(1.0, 8.0);
        let spread = (radius / 2.0 / 2f32.powf(steps)).clamp(0.5, 2.0);
        let mut chain = vec![];
        for n in 1..=steps as u32 { chain.push(self.target(i.w >> n, i.h >> n)?); }
        let out = self.target(i.w, i.h)?;
        for n in 0..chain.len() { let d = &chain[n]; self.pass(if n == 0 { &src } else { &chain[n - 1].tex }, d, &self.down, (d.w, d.h), spread); }
        for n in (0..chain.len()).rev() { let s = &chain[n]; self.pass(&s.tex, if n == 0 { &out } else { &chain[n - 1] }, &self.up, (s.w, s.h), spread); }
        Ok((out.tex.clone(), i.w, i.h))
    }
    /// small: меньшая из двух картинок, полпикселя берём от неё.
    fn pass(&self, src: &Texture, dst: &Target, p: &Program, small: (u32, u32), spread: f32) {
        unsafe {
            self.gl.use_program(Some(p.id));
            self.gl.uniform_2_f32(self.gl.get_uniform_location(p.id, "h").as_ref(), 0.5 * spread / small.0 as f32, 0.5 * spread / small.1 as f32);
            self.fullscreen(src, dst, p);
        }
    }
    unsafe fn fullscreen(&self, src: &Texture, dst: &Target, p: &Program) {
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst.fbo));
            gl.viewport(0, 0, dst.w as i32, dst.h as i32);
            gl.disable(glow::BLEND);
            gl.disable(glow::SCISSOR_TEST);
            gl.use_program(Some(p.id));
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(src.id));
            // С мипами у исходной картинки размытие брало бы не тот уровень
            gl.bind_vertex_array(Some(self.empty));
            gl.draw_arrays(glow::TRIANGLES, 0, 3);
        }
    }
    fn draw(&self, l: &List, dst: &Target) {
        if l.inst.is_empty() { return; }
        unsafe {
            let gl = &self.gl;
            let (w, h) = (dst.w as f32, dst.h as f32);
            gl.bind_framebuffer(glow::FRAMEBUFFER, Some(dst.fbo));
            gl.viewport(0, 0, dst.w as i32, dst.h as i32);
            gl.enable(glow::BLEND);
            gl.enable(glow::SCISSOR_TEST);
            gl.use_program(Some(self.main.id));
            gl.uniform_2_f32(self.u_view.as_ref(), w, h);
            gl.uniform_1_f32(self.u_contrast.as_ref(), 0.5 * self.contrast);
            gl.bind_vertex_array(Some(self.vao));
            gl.bind_buffer(glow::ARRAY_BUFFER, Some(self.inst));
            gl.buffer_data_u8_slice(glow::ARRAY_BUFFER, std::slice::from_raw_parts(l.inst.as_ptr() as *const u8, l.inst.len() * size_of::<Inst>()), glow::STREAM_DRAW);
            gl.active_texture(glow::TEXTURE0);
            gl.bind_texture(glow::TEXTURE_2D, Some(self.atlas.id));
            gl.active_texture(glow::TEXTURE1);
            let stride = size_of::<Inst>() as i32;
            for (i, b) in l.batches.iter().enumerate() {
                let end = l.batches.get(i + 1).map_or(l.inst.len(), |n| n.start);
                let r = b.clip.unwrap_or(Rect::new(0.0, 0.0, w, h));
                let (x0, y0, x1, y1) = (r.x.round() as i32, r.y.round() as i32, (r.x + r.w).round() as i32, (r.y + r.h).round() as i32);
                gl.scissor(x0, y0, (x1 - x0).max(0), (y1 - y0).max(0));
                let t = match b.tex { Tex::Image(k) => self.images.get(&k).map(|i| &i.0), Tex::Background => self.background.as_ref().map(|i| &i.0), Tex::Wallpaper => self.wallpaper.as_ref().map(|i| &i.0), Tex::None => None };
                gl.bind_texture(glow::TEXTURE_2D, t.map(|t| t.id));
                let base = (b.start * size_of::<Inst>()) as i32;
                for (n, o) in [offset_of!(Inst, rect), offset_of!(Inst, uv), offset_of!(Inst, color), offset_of!(Inst, extra)].into_iter().enumerate() { gl.vertex_attrib_pointer_f32(n as u32, 4, glow::FLOAT, false, stride, base + o as i32); }
                gl.vertex_attrib_pointer_i32(4, 1, glow::UNSIGNED_INT, stride, base + offset_of!(Inst, kind) as i32);
                gl.draw_arrays_instanced(glow::TRIANGLE_STRIP, 0, 4, (end - b.start) as i32);
            }
            gl.disable(glow::SCISSOR_TEST);
        }
    }
    fn clear(&self, t: &Target) {
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(t.fbo));
            self.gl.disable(glow::SCISSOR_TEST);
            self.gl.clear_color(0.0, 0.0, 0.0, 0.0);
            self.gl.clear(glow::COLOR_BUFFER_BIT);
        }
    }
    /// term проходит через шейдеры, ui ложится сверху нетронутым.
    pub fn render(&mut self, term: &List, ui: &List, posts: &[Post], p: &PostParams) -> Result<()> {
        let (w, h) = self.size;
        if posts.is_empty() { self.layers = [None, None]; } else {
            for i in 0..2 { if self.layers[i].as_ref().is_none_or(|t| (t.w, t.h) != (w, h)) { self.layers[i] = Some(self.target(w, h)?); } }
        }
        let back = self.back.as_ref().ok_or("нет кадра")?;
        unsafe {
            let gl = &self.gl;
            gl.blend_func(glow::ONE, glow::ONE_MINUS_SRC_ALPHA);
            self.clear(back);
            if let [Some(a), Some(b)] = &self.layers {
                let layers = [a, b];
                self.clear(a);
                self.draw(term, a);
                gl.bind_buffer(glow::UNIFORM_BUFFER, Some(self.params));
                gl.buffer_sub_data_u8_slice(glow::UNIFORM_BUFFER, 0, std::slice::from_raw_parts(p as *const _ as *const u8, size_of::<PostParams>()));
                gl.bind_buffer_base(glow::UNIFORM_BUFFER, 0, Some(self.params));
                for (n, s) in posts.iter().enumerate() {
                    gl.use_program(Some(s.p.id));
                    gl.uniform_2_f32(gl.get_uniform_location(s.p.id, "h_size").as_ref(), w as f32, h as f32);
                    self.fullscreen(&layers[n % 2].tex, if n + 1 == posts.len() { back } else { layers[(n + 1) % 2] }, &s.p);
                }
            } else { self.draw(term, back); }
            self.draw(ui, back);
            let full = Rect::new(0.0, 0.0, w as f32, h as f32);
            if let Some(c) = self.border { let mut l = List::new(); l.corners(full, [self.corner; 4], 1.0, c); self.draw(&l, back); }
            if self.corner > 0.0 {
                let mut l = List::new();
                l.round(full, self.corner, [1.0; 4]);
                gl.blend_func(glow::ZERO, glow::SRC_ALPHA);
                self.draw(&l, back);
            }
        }
        Ok(())
    }
    pub fn present(&self) -> Result<()> {
        let (Some(win), Some(b)) = (&self.window, &self.back) else { return Ok(()) };
        unsafe {
            let gl = &self.gl;
            gl.bind_framebuffer(glow::READ_FRAMEBUFFER, Some(b.fbo));
            gl.bind_framebuffer(glow::DRAW_FRAMEBUFFER, None);
            gl.disable(glow::SCISSOR_TEST);
            let (w, h) = (b.w as i32, b.h as i32);
            gl.blit_framebuffer(0, 0, w, h, 0, h, w, 0, glow::COLOR_BUFFER_BIT, glow::NEAREST);
        }
        win.swap()
    }
    /// Содержимое кадра без окна, BGRA.
    pub fn pixels(&self) -> Result<(u32, u32, Vec<u8>)> {
        let b = self.back.as_ref().ok_or("нет кадра")?;
        let mut v = vec![0u8; (b.w * b.h * 4) as usize];
        unsafe {
            self.gl.bind_framebuffer(glow::FRAMEBUFFER, Some(b.fbo));
            self.gl.read_pixels(0, 0, b.w as i32, b.h as i32, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelPackData::Slice(Some(&mut v)));
        }
        for p in v.chunks_exact_mut(4) { p.swap(0, 2); }
        Ok((b.w, b.h, v))
    }
}
fn texture(gl: &Gl, w: u32, h: u32, data: Option<&[u8]>, mips: bool) -> Result<Rc<Texture>> {
    unsafe {
        let t = Rc::new(Texture { gl: gl.clone(), id: gl.create_texture()? });
        gl.active_texture(glow::TEXTURE0);
        gl.bind_texture(glow::TEXTURE_2D, Some(t.id));
        gl.tex_image_2d(glow::TEXTURE_2D, 0, glow::RGBA8 as i32, w as i32, h as i32, 0, glow::RGBA, glow::UNSIGNED_BYTE, glow::PixelUnpackData::Slice(data));
        let clamp = glow::CLAMP_TO_EDGE as i32;
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_S, clamp);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_WRAP_T, clamp);
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MAG_FILTER, glow::LINEAR as i32);
        // С мипами: уменьшенные фотографии иначе рябят
        gl.tex_parameter_i32(glow::TEXTURE_2D, glow::TEXTURE_MIN_FILTER, if mips { glow::LINEAR_MIPMAP_LINEAR } else { glow::LINEAR } as i32);
        if mips { gl.generate_mipmap(glow::TEXTURE_2D); }
        Ok(t)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn draws_and_blurs() {
        let mut g = Gfx::new(None, 64, 32).unwrap();
        let mut l = List::new();
        l.rect(Rect::new(0.0, 0.0, 32.0, 32.0), [1.0, 0.0, 0.0, 1.0]);
        let inv = g.post("Texture2D t:register(t0);SamplerState s:register(s0);cbuffer P:register(b0){float Time;float Scale;float2 Resolution;float4 Background;};float4 main(float4 p:SV_POSITION,float2 uv:TEXCOORD):SV_TARGET{float4 c=t.Sample(s,uv);return float4(1-c.rgb,1);}").unwrap();
        let toy = g.post("void mainImage(out vec4 c, in vec2 p){ vec2 uv = p / iResolution.xy; c = texture(iChannel0, uv); c.b = fract(iTime); if (uv.x > .5) c = vec4(0.,1.,0.,1.); }").unwrap();
        let p = PostParams { time: 2.6, resolution: [64.0, 32.0], ..Default::default() };
        let at = |g: &Gfx, x: usize| { let (w, _, v) = g.pixels().unwrap(); let i = (16 * w as usize + x) * 4; [v[i + 2], v[i + 1], v[i], v[i + 3]] };
        g.render(&l, &List::new(), &[], &p).unwrap();
        assert_eq!([at(&g, 5), at(&g, 50)], [[255, 0, 0, 255], [0, 0, 0, 0]]);
        g.render(&l, &List::new(), std::slice::from_ref(&inv), &p).unwrap();
        assert_eq!([at(&g, 5), at(&g, 50)], [[0, 255, 255, 255], [255, 255, 255, 255]]);
        g.render(&l, &List::new(), &[toy, inv], &p).unwrap();
        assert_eq!([at(&g, 50), at(&g, 5)], [[255, 0, 255, 255], [0, 255, 102, 255]]);
        // Блюр: яркость сохраняется, резкая граница расплывается, больший радиус шире
        let img = Image { key: 1, w: 256, h: 256, rgba: (0..256 * 256).flat_map(|i| { let v = if i % 256 < 128 { 255 } else { 0 }; [v, v, v, 255] }).collect() };
        let mut width = vec![];
        for r in [8.0, 16.0, 24.0, 48.0] {
            g.background = Some(g.kawase(&img, r).unwrap());
            g.resize(256, 32).unwrap();
            let mut l = List::new();
            l.image(Rect::new(0.0, 0.0, 256.0, 32.0), [0.0, 0.0, 1.0, 1.0], Tex::Background, 1.0);
            g.render(&l, &List::new(), &[], &p).unwrap();
            let row: Vec<u8> = (0..256).map(|x| at(&g, x)[0]).collect();
            assert!((row.iter().map(|&v| v as f32).sum::<f32>() / 256.0 - 127.5).abs() < 3.0);
            assert!(row.windows(2).all(|w| w[1] <= w[0].saturating_add(1)));
            width.push(row.iter().filter(|&&v| v > 25 && v < 230).count());
        }
        println!("ширина перехода {width:?}");
        assert!(width.windows(2).all(|w| w[1] > w[0]), "{width:?}");
    }
    #[test] fn samples_compile_and_stay_transparent() {
        let mut g = Gfx::new(None, 400, 300).unwrap();
        let mut l = List::new();
        l.rect(Rect::new(0.0, 0.0, 400.0, 300.0), [0.1, 0.1, 0.15, 0.4]);
        for (n, s) in crate::SHADERS {
            let post = g.post(s).unwrap_or_else(|e| panic!("{n}: {e}"));
            let p = PostParams { time: 5.0, scale: 1.0, resolution: [400.0, 300.0], cursor: [200.0, 100.0, 2.0, 20.0], prev_cursor: [50.0, 100.0, 2.0, 20.0], cursor_color: [1.0; 4], cursor_time: 1.0, ..Default::default() };
            g.render(&l, &List::new(), &[post], &p).unwrap();
            let v = g.pixels().unwrap().2;
            let a = v.chunks_exact(4).map(|p| p[3] as f32).sum::<f32>() / (400.0 * 300.0) / 255.0;
            assert!((0.3..0.62).contains(&a), "{n}: средняя альфа {a}");
        }
    }
    #[test] fn shader_errors_have_lines() {
        let g = Gfx::new(None, 8, 8).unwrap();
        let e = g.post("void mainImage(out vec4 c, in vec2 p){\n c = vec4(1.0);\n c = oops;\n}").err().unwrap();
        assert!(e.contains("строка 3"), "{e}");
        let e = g.post("float4 main(float4 p : SV_POSITION) : SV_TARGET {\n /* a\n b */ return oops;\n}").err().unwrap();
        assert!(e.contains("строка 3"), "{e}");
        assert!(g.post("float4 main():SV_TARGET{return x;}").is_err());
    }
    #[test] fn hlsl_habits() {
        let mut g = Gfx::new(None, 64, 32).unwrap();
        let mut l = List::new();
        l.rect(Rect::new(0.0, 0.0, 64.0, 32.0), [0.2, 0.4, 0.6, 1.0]);
        let s = "Texture2D<float4> shaderTexture; SamplerState smp { Filter = MIN_MAG_MIP_LINEAR; AddressU = Clamp; };
cbuffer P { float Time; float Scale; float2 Resolution; float4 Background; };
struct In { float4 pos : SV_POSITION; float2 uv : TEXCOORD0; };
#define TWO 2
static const float2 T[2] = { float2(1, 0), float2(0, 1) };
float2x2 rot(float a) { float s, c; sincos(a, s, c); return float2x2(c, -s, s, c); }
float3 grey(float3 input) { return dot(input, 0.333); }
float4 main(In i) : SV_TARGET {
    float3 c = 0; float w, h; shaderTexture.GetDimensions(w, h);
    c = shaderTexture.Sample(smp, i.uv);                 // обрезка до float3
    float2 v = mul(rot(1.5707963), T[0]);                // (0, 1)
    c.r = v.y; c.gb = v.x + (float2)0.5 * max(1, v.y);
    if (w != 64 || h != 32) c = 0;
    [loop] for (uint k = 0; k < TWO; k++) c.b *= pow(c.bb, 1).x + step(i.uv, 1).x * 0;
    c.g = fmod(5.5f, 2) - 1.5 + shaderTexture.Load(int3(i.pos.xy, 0)).g + saturate(grey(c) - 9).x;
    return float4(c, 1);
}";
        let post = g.post(s).unwrap();
        g.render(&l, &List::new(), &[post], &PostParams { resolution: [64.0, 32.0], scale: 1.0, ..Default::default() }).unwrap();
        let v = g.pixels().unwrap().2;
        let px = [v[2], v[1], v[0], v[3]];
        assert!(px.iter().zip([255u8, 102, 16, 255]).all(|(a, b)| a.abs_diff(b) <= 1), "{px:?}");
    }
}
