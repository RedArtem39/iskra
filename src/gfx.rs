//! Рендер на D3D11: список прямоугольников, атлас глифов, dual Kawase, пользовательские шейдеры, вывод через DirectComposition.
use crate::font::{Fonts, GlyphKey, Shaped};
use crate::image::Image;
use std::collections::HashMap;
use std::mem::{offset_of, size_of};
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Direct3D::Fxc::*;
use windows::Win32::Graphics::Direct3D::*;
use windows::Win32::Graphics::Direct3D11::*;
use windows::Win32::Graphics::DirectComposition::*;
use windows::Win32::Graphics::Dxgi::Common::*;
use windows::Win32::Graphics::Dxgi::*;
use windows::core::{Interface, PCSTR, Result, s};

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
struct Inst { rect: [f32; 4], uv: [f32; 4], color: Rgba, extra: [f32; 4], kind: u32 }
#[derive(Clone, Copy, PartialEq)]
pub enum Tex { None, Image(u64), Background, Wallpaper }
struct Batch { start: usize, clip: Option<Rect>, tex: Tex }

/// Список рисования одного кадра.
#[derive(Default)]
pub struct List { inst: Vec<Inst>, batches: Vec<Batch>, clips: Vec<Rect>, pub alpha: f32 }
impl List {
    pub fn new() -> List { List { alpha: 1.0, ..Default::default() } }
    fn push(&mut self, r: Rect, uv: [f32; 4], mut color: Rgba, extra: [f32; 4], kind: u32, tex: Tex) {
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

struct Target { srv: ID3D11ShaderResourceView, rtv: ID3D11RenderTargetView, w: u32, h: u32 }
struct Slot { x: u16, y: u16, w: u16, h: u16, ox: i16, oy: i16, color: bool }
pub struct Post { ps: ID3D11PixelShader }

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

pub struct Gfx {
    dev: ID3D11Device,
    ctx: ID3D11DeviceContext,
    swap: Option<IDXGISwapChain2>,
    _dcomp: Option<(IDCompositionDevice, IDCompositionTarget, IDCompositionVisual)>,
    pub wait: HANDLE,
    back: Option<Target>,
    size: (u32, u32),
    vs: ID3D11VertexShader, ps: ID3D11PixelShader, full: ID3D11VertexShader, down: ID3D11PixelShader, up: ID3D11PixelShader,
    layout: ID3D11InputLayout,
    frame_cb: ID3D11Buffer, blur_cb: ID3D11Buffer, post_cb: ID3D11Buffer,
    inst: Option<(ID3D11Buffer, usize)>,
    blend: ID3D11BlendState, raster: ID3D11RasterizerState,
    linear: ID3D11SamplerState,
    atlas: ID3D11Texture2D, atlas_srv: ID3D11ShaderResourceView,
    slots: HashMap<GlyphKey, Option<Slot>>,
    shelf: Vec<(u32, u32, u32)>, // y, высота, занято по x
    images: HashMap<u64, (ID3D11ShaderResourceView, u64)>,
    frame: u64,
    layers: [Option<Target>; 2],
    pub background: Option<(ID3D11ShaderResourceView, u32, u32)>,
    pub wallpaper: Option<(ID3D11ShaderResourceView, u32, u32)>,
    pub contrast: f32,
}
const ATLAS: u32 = 2048;

pub fn compile(src: &str, entry: PCSTR, target: PCSTR) -> std::result::Result<Vec<u8>, String> {
    unsafe {
        let (mut code, mut err) = (None, None);
        let r = D3DCompile(src.as_ptr() as _, src.len(), None, None, None, entry, target, D3DCOMPILE_OPTIMIZATION_LEVEL3 | D3DCOMPILE_ENABLE_BACKWARDS_COMPATIBILITY, 0, &mut code, Some(&mut err));
        let bytes = |b: ID3DBlob| std::slice::from_raw_parts(b.GetBufferPointer() as *const u8, b.GetBufferSize()).to_vec();
        match (r, code) {
            (Ok(()), Some(c)) => Ok(bytes(c)),
            (e, _) => Err(err.map(|b| String::from_utf8_lossy(&bytes(b)).trim_end_matches(['\0', '\n']).to_string()).unwrap_or_else(|| format!("{e:?}"))),
        }
    }
}
/// Компиляция встроенных шейдеров занимает десятки миллисекунд, поэтому результат лежит на диске.
fn cached(entry: &str, target: &str) -> Vec<u8> {
    use std::hash::{Hash, Hasher};
    let src = include_str!("shaders.hlsl");
    let mut h = std::hash::DefaultHasher::new();
    (src, entry, target).hash(&mut h);
    let p = std::env::var_os("LOCALAPPDATA").map(|d| std::path::PathBuf::from(d).join("Iskra").join("shaders").join(format!("{:016x}.cso", h.finish())));
    if let Some(b) = p.as_ref().and_then(|p| std::fs::read(p).ok()).filter(|b| b.starts_with(b"DXBC") && b.len() >= 28 && u32::from_le_bytes(b[24..28].try_into().unwrap()) as usize == b.len()) { return b; }
    let (e, t) = (format!("{entry}\0"), format!("{target}\0"));
    let b = compile(src, PCSTR(e.as_ptr()), PCSTR(t.as_ptr())).expect("встроенный шейдер");
    if let Some(p) = p { let _ = std::fs::create_dir_all(p.parent().unwrap()); let _ = std::fs::write(p, &b); }
    b
}

/// GLSL в стиле Shadertoy и Ghostty (mainImage) переводится в HLSL через naga.
fn glsl(src: &str) -> std::result::Result<String, String> {
    let body: String = src.lines().filter(|l| !l.trim_start().starts_with("#version")).map(|l| format!("{l}\n")).collect();
    let text = format!("#version 450
layout(set=0,binding=0) uniform texture2D _t0;
layout(set=0,binding=1) uniform sampler _s0;
layout(set=0,binding=2) uniform Globals {{ vec4 g_res; vec4 g_bg; vec4 g_cur; vec4 g_prev; vec4 g_curcol; vec4 g_misc; vec4 g_mouse; vec4 g_clicks[4]; vec4 g_trail[32]; }};
layout(location=0) out vec4 _out;
#define iChannel0 sampler2D(_t0, _s0)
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
{body}
void main() {{ vec4 c = vec4(0.0); mainImage(c, gl_FragCoord.xy); _out = c; }}
");
    let head = text[..text.find(&body).unwrap_or(0)].lines().count();
    let mut f = naga::front::glsl::Frontend::default();
    let m = f.parse(&naga::front::glsl::Options::from(naga::ShaderStage::Fragment), &text).map_err(|e| {
        e.errors.iter().map(|e| { let l = e.meta.to_range().map_or(0, |r| text[..r.start.min(text.len())].matches('\n').count() + 1); format!("строка {}: {}", l.saturating_sub(head), e.kind) }).collect::<Vec<_>>().join("\n")
    })?;
    let info = naga::valid::Validator::new(naga::valid::ValidationFlags::all(), naga::valid::Capabilities::all()).validate(&m).map_err(|e| format!("{e:?}"))?;
    let mut out = String::new();
    let opt = naga::back::hlsl::Options { shader_model: naga::back::hlsl::ShaderModel::V5_0, fake_missing_bindings: true, ..Default::default() };
    naga::back::hlsl::Writer::new(&mut out, &opt).write(&m, &info, None).map_err(|e| e.to_string())?;
    Ok(out)
}

impl Gfx {
    /// hwnd: None рисует в текстуру (проверки и снимки).
    pub fn new(hwnd: Option<HWND>, w: u32, h: u32) -> Result<Gfx> {
        unsafe {
            let (mut dev, mut ctx) = (None, None);
            let mut r = Ok(());
            for t in [D3D_DRIVER_TYPE_HARDWARE, D3D_DRIVER_TYPE_WARP] {
                r = D3D11CreateDevice(None, t, HMODULE::default(), D3D11_CREATE_DEVICE_BGRA_SUPPORT | D3D11_CREATE_DEVICE_SINGLETHREADED, Some(&[D3D_FEATURE_LEVEL_11_0]), D3D11_SDK_VERSION, Some(&mut dev), None, Some(&mut ctx));
                if r.is_ok() { break; }
            }
            r?;
            let (dev, ctx) = (dev.unwrap(), ctx.unwrap());
            let vs_code = cached("vs", "vs_5_0");
            let mut vs = None; dev.CreateVertexShader(&vs_code, None, Some(&mut vs))?;
            let mut full = None; dev.CreateVertexShader(&cached("full", "vs_5_0"), None, Some(&mut full))?;
            let pixel = |e: &str| -> Result<ID3D11PixelShader> { let mut p = None; dev.CreatePixelShader(&cached(e, "ps_5_0"), None, Some(&mut p))?; Ok(p.unwrap()) };
            let (ps, down, up) = (pixel("ps")?, pixel("down")?, pixel("up")?);
            let el = |name, f, at: usize| D3D11_INPUT_ELEMENT_DESC { SemanticName: name, SemanticIndex: 0, Format: f, InputSlot: 0, AlignedByteOffset: at as u32, InputSlotClass: D3D11_INPUT_PER_INSTANCE_DATA, InstanceDataStepRate: 1 };
            let f4 = DXGI_FORMAT_R32G32B32A32_FLOAT;
            let mut layout = None;
            dev.CreateInputLayout(&[el(s!("RECT"), f4, offset_of!(Inst, rect)), el(s!("UV"), f4, offset_of!(Inst, uv)), el(s!("COLOR"), f4, offset_of!(Inst, color)), el(s!("EXTRA"), f4, offset_of!(Inst, extra)), el(s!("KIND"), DXGI_FORMAT_R32_UINT, offset_of!(Inst, kind))], &vs_code, Some(&mut layout))?;
            let cb = |n: usize| -> Result<ID3D11Buffer> {
                let mut b = None;
                dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: n as u32, Usage: D3D11_USAGE_DEFAULT, BindFlags: D3D11_BIND_CONSTANT_BUFFER.0 as u32, ..Default::default() }, None, Some(&mut b))?;
                Ok(b.unwrap())
            };
            let mut bd = D3D11_BLEND_DESC::default();
            bd.RenderTarget[0] = D3D11_RENDER_TARGET_BLEND_DESC { BlendEnable: true.into(), SrcBlend: D3D11_BLEND_ONE, DestBlend: D3D11_BLEND_INV_SRC_ALPHA, BlendOp: D3D11_BLEND_OP_ADD, SrcBlendAlpha: D3D11_BLEND_ONE, DestBlendAlpha: D3D11_BLEND_INV_SRC_ALPHA, BlendOpAlpha: D3D11_BLEND_OP_ADD, RenderTargetWriteMask: 15 };
            let mut blend = None; dev.CreateBlendState(&bd, Some(&mut blend))?;
            let mut raster = None;
            dev.CreateRasterizerState(&D3D11_RASTERIZER_DESC { FillMode: D3D11_FILL_SOLID, CullMode: D3D11_CULL_NONE, ScissorEnable: true.into(), DepthClipEnable: true.into(), ..Default::default() }, Some(&mut raster))?;
            let c = D3D11_TEXTURE_ADDRESS_CLAMP;
            let mut linear = None;
            dev.CreateSamplerState(&D3D11_SAMPLER_DESC { Filter: D3D11_FILTER_MIN_MAG_MIP_LINEAR, AddressU: c, AddressV: c, AddressW: c, MaxLOD: f32::MAX, ComparisonFunc: D3D11_COMPARISON_NEVER, ..Default::default() }, Some(&mut linear))?;
            let (atlas, atlas_srv) = texture(&dev, ATLAS, ATLAS, DXGI_FORMAT_R8G8B8A8_UNORM, None, false)?;
            let mut g = Gfx {
                frame_cb: cb(32)?, blur_cb: cb(16)?, post_cb: cb(size_of::<PostParams>())?, dev, ctx, swap: None, _dcomp: None, wait: HANDLE::default(), back: None, size: (0, 0),
                vs: vs.unwrap(), ps, full: full.unwrap(), down, up, layout: layout.unwrap(), inst: None, blend: blend.unwrap(), raster: raster.unwrap(), linear: linear.unwrap(),
                atlas, atlas_srv, slots: HashMap::new(), shelf: vec![], images: HashMap::new(), frame: 0, layers: [None, None], background: None, wallpaper: None, contrast: 1.0,
            };
            if let Some(h_) = hwnd {
                let dx: IDXGIDevice = g.dev.cast()?;
                let f: IDXGIFactory2 = dx.GetAdapter()?.GetParent()?;
                let d = DXGI_SWAP_CHAIN_DESC1 { Width: w.max(1), Height: h.max(1), Format: DXGI_FORMAT_B8G8R8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, BufferUsage: DXGI_USAGE_RENDER_TARGET_OUTPUT, BufferCount: 2, Scaling: DXGI_SCALING_STRETCH, SwapEffect: DXGI_SWAP_EFFECT_FLIP_SEQUENTIAL, AlphaMode: DXGI_ALPHA_MODE_PREMULTIPLIED, Flags: DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT.0 as u32, ..Default::default() };
                let sc: IDXGISwapChain2 = f.CreateSwapChainForComposition(&g.dev, &d, None)?.cast()?;
                sc.SetMaximumFrameLatency(1)?;
                g.wait = sc.GetFrameLatencyWaitableObject();
                let dc: IDCompositionDevice = DCompositionCreateDevice(&dx)?;
                let (t, v) = (dc.CreateTargetForHwnd(h_, true)?, dc.CreateVisual()?);
                v.SetContent(&sc)?;
                t.SetRoot(&v)?;
                dc.Commit()?;
                g.swap = Some(sc);
                g._dcomp = Some((dc, t, v));
            }
            g.resize(w, h)?;
            Ok(g)
        }
    }
    pub fn resize(&mut self, w: u32, h: u32) -> Result<()> {
        let (w, h) = (w.max(1), h.max(1));
        if self.size == (w, h) && self.back.is_some() { return Ok(()); }
        unsafe {
            self.ctx.OMSetRenderTargets(None, None);
            self.back = None;
            if let Some(sc) = &self.swap {
                sc.ResizeBuffers(0, w, h, DXGI_FORMAT_UNKNOWN, DXGI_SWAP_CHAIN_FLAG_FRAME_LATENCY_WAITABLE_OBJECT)?;
                let t: ID3D11Texture2D = sc.GetBuffer(0)?;
                let mut rtv = None;
                self.dev.CreateRenderTargetView(&t, None, Some(&mut rtv))?;
                // srv заднего буфера не нужен, подставляем атлас
                self.back = Some(Target { srv: self.atlas_srv.clone(), rtv: rtv.unwrap(), w, h });
            } else { self.back = Some(self.target(w, h)?); }
        }
        self.size = (w, h);
        Ok(())
    }
    fn target(&self, w: u32, h: u32) -> Result<Target> {
        let (t, srv) = texture(&self.dev, w.max(1), h.max(1), DXGI_FORMAT_B8G8R8A8_UNORM, None, true)?;
        let mut rtv = None;
        unsafe { self.dev.CreateRenderTargetView(&t, None, Some(&mut rtv))?; }
        Ok(Target { srv, rtv: rtv.unwrap(), w: w.max(1), h: h.max(1) })
    }
    /// Файл .hlsl в формате Windows Terminal или GLSL с mainImage.
    pub fn post(&self, src: &str) -> std::result::Result<Post, String> {
        let hlsl = if src.contains("mainImage") { glsl(src)? } else { src.to_string() };
        let code = compile(&hlsl, s!("main"), s!("ps_5_0"))?;
        let mut ps = None;
        unsafe { self.dev.CreatePixelShader(&code, None, Some(&mut ps)).map_err(|e| e.message())?; }
        Ok(Post { ps: ps.unwrap() })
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
                if y + h > ATLAS { return None; } // place() освободит атлас перед следующим кадром
                self.shelf.push((y, h, w));
                (0, y)
            }
        };
        unsafe {
            let r = D3D11_BOX { left: at.0, top: at.1, front: 0, right: at.0 + b.w as u32, bottom: at.1 + b.h as u32, back: 1 };
            self.ctx.UpdateSubresource(&self.atlas, 0, Some(&r), b.rgba.as_ptr() as _, b.w as u32 * 4, 0);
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
    fn upload_image(&self, i: &Image) -> Result<ID3D11ShaderResourceView> {
        unsafe {
            // С мипами: уменьшенные фотографии иначе рябят
            let d = D3D11_TEXTURE2D_DESC { Width: i.w, Height: i.h, MipLevels: 0, ArraySize: 1, Format: DXGI_FORMAT_R8G8B8A8_UNORM, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | D3D11_BIND_RENDER_TARGET.0) as u32, MiscFlags: D3D11_RESOURCE_MISC_GENERATE_MIPS.0 as u32, ..Default::default() };
            let mut t = None;
            self.dev.CreateTexture2D(&d, None, Some(&mut t))?;
            let t = t.unwrap();
            self.ctx.UpdateSubresource(&t, 0, None, i.rgba.as_ptr() as _, i.w * 4, 0);
            let mut s = None;
            self.dev.CreateShaderResourceView(&t, None, Some(&mut s))?;
            let s = s.unwrap();
            self.ctx.GenerateMips(&s);
            Ok(s)
        }
    }

    /// Dual Kawase: вниз по половинкам и обратно вверх. radius в пикселях картинки.
    pub fn kawase(&self, i: &Image, radius: f32) -> Result<(ID3D11ShaderResourceView, u32, u32)> {
        let src = self.upload_image(i)?;
        if radius < 1.0 { return Ok((src, i.w, i.h)); }
        // Каждый уровень удваивает радиус; дробная часть уходит в шаг выборки, поэтому ползунок идёт без ступенек
        let steps = (radius / 2.0).max(1.0).log2().floor().clamp(1.0, 8.0);
        let spread = (radius / 2.0 / 2f32.powf(steps)).clamp(0.5, 2.0);
        let mut chain = vec![];
        for n in 1..=steps as u32 { chain.push(self.target(i.w >> n, i.h >> n)?); }
        let out = self.target(i.w, i.h)?;
        for n in 0..chain.len() { self.pass(if n == 0 { &src } else { &chain[n - 1].srv }, &chain[n], &self.down, spread); }
        for n in (0..chain.len()).rev() { self.pass(&chain[n].srv, if n == 0 { &out } else { &chain[n - 1] }, &self.up, spread); }
        Ok((out.srv, i.w, i.h))
    }
    fn pass(&self, src: &ID3D11ShaderResourceView, dst: &Target, ps: &ID3D11PixelShader, spread: f32) {
        unsafe {
            // Полпикселя берём от меньшей из двух текстур
            let small = if std::ptr::eq(ps, &self.up) { let mut d = D3D11_TEXTURE2D_DESC::default(); if let Ok(t) = src.GetResource().and_then(|r| r.cast::<ID3D11Texture2D>()) { t.GetDesc(&mut d); } (d.Width, d.Height) } else { (dst.w, dst.h) };
            let v = [0.5 * spread / small.0.max(1) as f32, 0.5 * spread / small.1.max(1) as f32, 0.0, 0.0];
            self.ctx.UpdateSubresource(&self.blur_cb, 0, None, v.as_ptr() as _, 0, 0);
            self.ctx.PSSetConstantBuffers(1, Some(&[Some(self.blur_cb.clone())]));
            self.fullscreen(src, dst, ps);
        }
    }
    unsafe fn fullscreen(&self, src: &ID3D11ShaderResourceView, dst: &Target, ps: &ID3D11PixelShader) {
        unsafe {
            let c = &self.ctx;
            c.PSSetShaderResources(0, Some(&[None, None]));
            c.OMSetRenderTargets(Some(&[Some(dst.rtv.clone())]), None);
            c.OMSetBlendState(None, None, u32::MAX);
            c.RSSetState(None);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: dst.w as f32, Height: dst.h as f32, MaxDepth: 1.0, ..Default::default() }]));
            c.IASetInputLayout(None);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLELIST);
            c.VSSetShader(&self.full, None);
            c.PSSetShader(ps, None);
            c.PSSetShaderResources(0, Some(&[Some(src.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.linear.clone()), Some(self.linear.clone())]));
            c.Draw(3, 0);
            c.PSSetShaderResources(0, Some(&[None, None]));
        }
    }
    fn draw(&mut self, l: &List, rtv: &ID3D11RenderTargetView, w: u32, h: u32) -> Result<()> {
        if l.inst.is_empty() { return Ok(()); }
        unsafe {
            if self.inst.as_ref().is_none_or(|b| b.1 < l.inst.len()) {
                let n = l.inst.len().next_power_of_two().max(4096);
                let mut b = None;
                self.dev.CreateBuffer(&D3D11_BUFFER_DESC { ByteWidth: (n * size_of::<Inst>()) as u32, Usage: D3D11_USAGE_DYNAMIC, BindFlags: D3D11_BIND_VERTEX_BUFFER.0 as u32, CPUAccessFlags: D3D11_CPU_ACCESS_WRITE.0 as u32, ..Default::default() }, None, Some(&mut b))?;
                self.inst = Some((b.unwrap(), n));
            }
            let buf = &self.inst.as_ref().unwrap().0;
            let c = &self.ctx;
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            c.Map(buf, 0, D3D11_MAP_WRITE_DISCARD, 0, Some(&mut m))?;
            std::ptr::copy_nonoverlapping(l.inst.as_ptr(), m.pData as *mut Inst, l.inst.len());
            c.Unmap(buf, 0);
            // Гамма 1.8 и контраст 0.5: значения DirectWrite по умолчанию
            let k = self.contrast;
            let cb = [w as f32, h as f32, 0.5 * k, 0.0, 0.1469, -0.8911, 1.4644, -0.3234];
            c.UpdateSubresource(&self.frame_cb, 0, None, cb.as_ptr() as _, 0, 0);
            c.OMSetRenderTargets(Some(&[Some(rtv.clone())]), None);
            c.OMSetBlendState(&self.blend, None, u32::MAX);
            c.RSSetState(&self.raster);
            c.RSSetViewports(Some(&[D3D11_VIEWPORT { Width: w as f32, Height: h as f32, MaxDepth: 1.0, ..Default::default() }]));
            c.IASetInputLayout(&self.layout);
            c.IASetPrimitiveTopology(D3D_PRIMITIVE_TOPOLOGY_TRIANGLESTRIP);
            let (stride, off) = (size_of::<Inst>() as u32, 0);
            c.IASetVertexBuffers(0, 1, Some(&Some(buf.clone())), Some(&stride), Some(&off));
            c.VSSetShader(&self.vs, None);
            c.PSSetShader(&self.ps, None);
            c.VSSetConstantBuffers(0, Some(&[Some(self.frame_cb.clone())]));
            c.PSSetConstantBuffers(0, Some(&[Some(self.frame_cb.clone())]));
            c.PSSetSamplers(0, Some(&[Some(self.linear.clone())]));
            for (i, b) in l.batches.iter().enumerate() {
                let end = l.batches.get(i + 1).map_or(l.inst.len(), |n| n.start);
                let r = b.clip.unwrap_or(Rect::new(0.0, 0.0, w as f32, h as f32));
                c.RSSetScissorRects(Some(&[RECT { left: r.x.round() as i32, top: r.y.round() as i32, right: (r.x + r.w).round() as i32, bottom: (r.y + r.h).round() as i32 }]));
                let t = match b.tex { Tex::Image(k) => self.images.get(&k).map(|i| i.0.clone()), Tex::Background => self.background.as_ref().map(|i| i.0.clone()), Tex::Wallpaper => self.wallpaper.as_ref().map(|i| i.0.clone()), Tex::None => None };
                c.PSSetShaderResources(0, Some(&[Some(self.atlas_srv.clone()), t]));
                c.DrawInstanced(4, (end - b.start) as u32, 0, b.start as u32);
            }
            c.PSSetShaderResources(0, Some(&[None, None]));
        }
        Ok(())
    }
    /// term проходит через шейдеры, ui ложится сверху нетронутым.
    pub fn render(&mut self, term: &List, ui: &List, posts: &[Post], p: &PostParams) -> Result<()> {
        let (w, h) = self.size;
        let back = self.back.take().ok_or(E_FAIL)?;
        let r = (|| unsafe {
            self.ctx.ClearRenderTargetView(&back.rtv, &[0.0; 4]);
            if posts.is_empty() { self.layers = [None, None]; self.draw(term, &back.rtv, w, h)?; } else {
                for i in 0..2 { if self.layers[i].as_ref().is_none_or(|t| (t.w, t.h) != (w, h)) { self.layers[i] = Some(self.target(w, h)?); } }
                let first = self.layers[0].as_ref().unwrap().rtv.clone();
                self.ctx.ClearRenderTargetView(&first, &[0.0; 4]);
                self.draw(term, &first, w, h)?;
                self.ctx.UpdateSubresource(&self.post_cb, 0, None, p as *const _ as _, 0, 0);
                for (n, s) in posts.iter().enumerate() {
                    let b = Some(self.post_cb.clone());
                    self.ctx.PSSetConstantBuffers(0, Some(&[b.clone(), None, b]));
                    let src = self.layers[n % 2].as_ref().unwrap();
                    self.fullscreen(&src.srv, if n + 1 == posts.len() { &back } else { self.layers[(n + 1) % 2].as_ref().unwrap() }, &s.ps);
                }
            }
            self.draw(ui, &back.rtv, w, h)
        })();
        self.back = Some(back);
        r
    }
    pub fn present(&self) -> Result<()> {
        if let Some(s) = &self.swap { unsafe { s.Present(1, DXGI_PRESENT(0)).ok()?; } }
        Ok(())
    }
    /// Содержимое кадра без окна, BGRA.
    pub fn pixels(&self) -> Result<(u32, u32, Vec<u8>)> {
        unsafe {
            let t: ID3D11Texture2D = self.back.as_ref().ok_or(E_FAIL)?.srv.GetResource()?.cast()?;
            let mut d = D3D11_TEXTURE2D_DESC::default();
            t.GetDesc(&mut d);
            (d.Usage, d.BindFlags, d.CPUAccessFlags) = (D3D11_USAGE_STAGING, 0, D3D11_CPU_ACCESS_READ.0 as u32);
            let mut s = None;
            self.dev.CreateTexture2D(&d, None, Some(&mut s))?;
            let s = s.unwrap();
            self.ctx.CopyResource(&s, &t);
            let mut m = D3D11_MAPPED_SUBRESOURCE::default();
            self.ctx.Map(&s, 0, D3D11_MAP_READ, 0, Some(&mut m))?;
            let mut v = Vec::with_capacity((d.Width * d.Height * 4) as usize);
            for y in 0..d.Height { v.extend_from_slice(std::slice::from_raw_parts((m.pData as *const u8).add((y * m.RowPitch) as usize), d.Width as usize * 4)); }
            self.ctx.Unmap(&s, 0);
            Ok((d.Width, d.Height, v))
        }
    }
}
fn texture(dev: &ID3D11Device, w: u32, h: u32, f: DXGI_FORMAT, data: Option<&[u8]>, rt: bool) -> Result<(ID3D11Texture2D, ID3D11ShaderResourceView)> {
    unsafe {
        let d = D3D11_TEXTURE2D_DESC { Width: w, Height: h, MipLevels: 1, ArraySize: 1, Format: f, SampleDesc: DXGI_SAMPLE_DESC { Count: 1, Quality: 0 }, Usage: D3D11_USAGE_DEFAULT, BindFlags: (D3D11_BIND_SHADER_RESOURCE.0 | if rt { D3D11_BIND_RENDER_TARGET.0 } else { 0 }) as u32, ..Default::default() };
        let init = data.map(|p| D3D11_SUBRESOURCE_DATA { pSysMem: p.as_ptr() as _, SysMemPitch: w * 4, SysMemSlicePitch: 0 });
        let mut t = None;
        dev.CreateTexture2D(&d, init.as_ref().map(|i| i as *const _), Some(&mut t))?;
        let t = t.unwrap();
        let mut s = None;
        dev.CreateShaderResourceView(&t, None, Some(&mut s))?;
        Ok((t, s.unwrap()))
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
        assert!(g.post("float4 main():SV_TARGET{return x;}").is_err());
    }
}
