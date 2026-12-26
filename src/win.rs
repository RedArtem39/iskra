//! Окно Win32: рамка, сообщения, клавиатура, буфер обмена, внешний вид через DWM и dwmx.
use crate::app::*;
use crate::config::{self, Config};
use crate::gfx::Gfx;
use crate::pty::wide;
use crate::ui::Hot;
use std::ffi::c_void;
use std::mem::{size_of, size_of_val, transmute};
use std::sync::atomic::{AtomicPtr, Ordering::SeqCst};
use std::time::Duration;
use windows::Win32::Foundation::*;
use windows::Win32::Graphics::Dwm::*;
use windows::Win32::Graphics::Gdi::*;
use windows::Win32::System::Com::*;
use windows::Win32::System::DataExchange::*;
use windows::Win32::System::LibraryLoader::*;
use windows::Win32::System::Memory::*;
use windows::Win32::System::Registry::*;
use windows::Win32::System::Threading::INFINITE;
use windows::Win32::UI::Controls::{MARGINS, WM_MOUSELEAVE};
use windows::Win32::UI::HiDpi::*;
use windows::Win32::UI::Input::Ime::*;
use windows::Win32::UI::Input::KeyboardAndMouse::*;
use windows::Win32::UI::Shell::*;
use windows::Win32::UI::WindowsAndMessaging::*;
use windows::core::{HRESULT, PCWSTR, s, w};
pub use windows::core::Result;

pub type Window = HWND;
const WM_OUTPUT: u32 = WM_APP + 1;
const WM_EXITED: u32 = WM_APP + 2;
/// Весть окну из потоков вкладки.
#[derive(Clone, Copy)]
pub struct Poster(isize);
impl Poster {
    pub fn new(h: Option<&Window>) -> Poster { Poster(h.map_or(0, |h| h.0 as isize)) }
    fn post(&self, m: u32, w: usize, l: isize) { if self.0 != 0 { unsafe { let _ = PostMessageW(Some(HWND(self.0 as _)), m, WPARAM(w), LPARAM(l)); } } }
    pub fn output(&self) { self.post(WM_OUTPUT, 0, 0); }
    pub fn exited(&self, uid: u64, code: u32) { self.post(WM_EXITED, uid as usize, code as isize); }
}

// ---- буфер обмена и сведения о системе

pub fn home() -> Option<String> { std::env::var("USERPROFILE").ok() }
/// Подставляет переменные среды: %USERPROFILE%\x. Незнакомые оставляет как есть.
pub fn expand(s: &str) -> String {
    let (mut out, mut rest) = (String::new(), s);
    while let Some(a) = rest.find('%') {
        out += &rest[..a];
        rest = &rest[a + 1..];
        match rest.find('%').and_then(|b| std::env::var(&rest[..b]).ok().map(|v| (b, v))) { Some((b, v)) => { out += &v; rest = &rest[b + 1..]; } None => out.push('%') }
    }
    out + rest
}
/// Аргумент из нашей командной строки для чужой.
pub fn quote(a: String) -> String { if a.contains([' ', '\t']) && !a.contains('"') { format!("\"{a}\"") } else { a } }
pub fn fatal(s: &str) { unsafe { MessageBoxW(None, PCWSTR(wide(s).as_ptr()), w!("Iskra"), Default::default()); } }
pub fn command(s: &str) -> String { expand(s) }
/// Оболочки, найденные в системе: название и команда.
pub fn shells() -> Vec<(String, String)> {
    let mut v: Vec<(String, String)> = vec![];
    let env = |k: &str| std::env::var(k).unwrap_or_default();
    let pwsh = format!("{}\\PowerShell\\7\\pwsh.exe", env("ProgramFiles"));
    if std::path::Path::new(&pwsh).exists() { v.push(("PowerShell 7".into(), format!("\"{pwsh}\" -NoLogo"))); }
    let sys = format!("{}\\System32", env("SystemRoot"));
    v.push(("PowerShell".into(), format!("{sys}\\WindowsPowerShell\\v1.0\\powershell.exe -NoLogo")));
    v.push(("Командная строка".into(), format!("{sys}\\cmd.exe")));
    let bash = format!("{}\\Git\\bin\\bash.exe", env("ProgramFiles"));
    if std::path::Path::new(&bash).exists() { v.push(("Git Bash".into(), format!("\"{bash}\" -i -l"))); }
    for d in wsl_distros() { let q = d.replace('"', ""); v.push((d, format!("{sys}\\wsl.exe -d \"{q}\" --cd ~"))); }
    v
}
pub fn scan_code(vk: u16) -> u16 { unsafe { MapVirtualKeyW(vk as u32, Default::default()) as u16 } }

pub fn set_clipboard(h: HWND, s: &str) {
    unsafe {
        let v = wide(s);
        if OpenClipboard(Some(h)).is_err() { return; }
        let _ = EmptyClipboard();
        if let Ok(m) = GlobalAlloc(GMEM_MOVEABLE, v.len() * 2) {
            let p = GlobalLock(m) as *mut u16;
            if !p.is_null() {
                std::ptr::copy_nonoverlapping(v.as_ptr(), p, v.len());
                let _ = GlobalUnlock(m);
                if SetClipboardData(13, Some(HANDLE(m.0))).is_err() { let _ = GlobalFree(Some(m)); }
            }
        }
        let _ = CloseClipboard();
    }
}
pub fn get_clipboard(h: HWND) -> Option<String> {
    unsafe {
        OpenClipboard(Some(h)).ok()?;
        let r = (|| {
            if let Ok(d) = GetClipboardData(13) {
                let m = HGLOBAL(d.0);
                let p = GlobalLock(m) as *const u16;
                if p.is_null() { return None; }
                let v = std::slice::from_raw_parts(p, GlobalSize(m) / 2);
                let s = String::from_utf16_lossy(&v[..v.iter().position(|&c| c == 0).unwrap_or(v.len())]);
                let _ = GlobalUnlock(m);
                return Some(s);
            }
            // Скопированные в проводнике файлы вставляются путями
            GetClipboardData(15).ok().map(|d| dropped(HDROP(d.0)))
        })();
        let _ = CloseClipboard();
        r
    }
}
fn dropped(d: HDROP) -> String {
    unsafe {
        (0..DragQueryFileW(d, u32::MAX, None)).map(|i| {
            let mut b = vec![0u16; DragQueryFileW(d, i, None) as usize + 1];
            let n = DragQueryFileW(d, i, Some(&mut b)) as usize;
            let s = String::from_utf16_lossy(&b[..n]);
            if s.contains([' ', '&', '(', ')', '\'']) { format!("\"{s}\"") } else { s }
        }).collect::<Vec<_>>().join(" ")
    }
}
pub fn monitor_size(h: Option<HWND>) -> Option<(f32, f32)> { let r = monitor(h?).rcMonitor; Some(((r.right - r.left) as f32, (r.bottom - r.top) as f32)) }
fn monitor(h: HWND) -> MONITORINFO {
    unsafe {
        let mut m = MONITORINFO { cbSize: size_of::<MONITORINFO>() as u32, ..Default::default() };
        let _ = GetMonitorInfoW(MonitorFromWindow(h, MONITOR_DEFAULTTONEAREST), &mut m);
        m
    }
}
fn wsl_distros() -> Vec<String> {
    let mut v = vec![];
    unsafe {
        let mut k = HKEY::default();
        if RegOpenKeyExW(HKEY_CURRENT_USER, w!("Software\\Microsoft\\Windows\\CurrentVersion\\Lxss"), None, KEY_READ, &mut k).is_err() { return v; }
        for i in 0.. {
            let (mut b, mut n) = ([0u16; 256], 256u32);
            if RegEnumKeyExW(k, i, Some(windows::core::PWSTR(b.as_mut_ptr())), &mut n, None, None, None, None).is_err() { break; }
            let (mut t, mut len) = ([0u16; 256], 512u32);
            if RegGetValueW(k, PCWSTR(b.as_ptr()), w!("DistributionName"), RRF_RT_REG_SZ, None, Some(t.as_mut_ptr() as _), Some(&mut len)).is_ok() {
                let s = String::from_utf16_lossy(&t[..(len as usize / 2).saturating_sub(1)]);
                if !s.starts_with("docker-desktop") { v.push(s); }
            }
        }
        let _ = RegCloseKey(k);
    }
    v
}

// ---- dwmx: живой dual Kawase внутри DWM

type SetAttr = unsafe extern "system" fn(HWND, u32, *const c_void, u32) -> HRESULT;
type Running = unsafe extern "system" fn(*mut u32) -> HRESULT;
#[repr(C)]
struct Backdrop { kind: u32, radius: f32, saturation: f32, tint: u32, luminosity: f32, grain: f32 }
struct Dwmx { set: SetAttr, running: Running }
fn dwmx() -> Option<&'static Dwmx> {
    static D: std::sync::OnceLock<Option<Dwmx>> = std::sync::OnceLock::new();
    D.get_or_init(|| unsafe {
        let near = std::env::current_exe().ok()?.with_file_name("dwmx.dll");
        let sys = std::path::PathBuf::from(std::env::var_os("ProgramData")?).join("dwmx").join("dwmx.dll");
        let m = [near, sys].iter().filter(|p| p.exists()).find_map(|p| LoadLibraryW(PCWSTR(wide(p.to_str()?).as_ptr())).ok())?;
        Some(Dwmx { set: transmute::<_, SetAttr>(GetProcAddress(m, s!("DwmxSetWindowAttribute"))?), running: transmute::<_, Running>(GetProcAddress(m, s!("DwmxIsEngineRunning"))?) })
    }).as_ref()
}
fn dwmx_live() -> bool { dwmx().is_some_and(|d| unsafe { (d.running)(std::ptr::null_mut()) == HRESULT(0) }) }

fn look(h: HWND, a: &mut App) {
    unsafe {
        let live = dwmx_live();
        let clear = a.cfg.opacity < 1.0 || a.cfg.opacity_inactive < 1.0;
        let kawase = clear && a.cfg.blur == "kawase";
        let glass = kawase && live;
        let acrylic = clear && a.cfg.blur == "acrylic";
        let set = |k: i32, v: i32| { let _ = DwmSetWindowAttribute(h, DWMWINDOWATTRIBUTE(k), &v as *const _ as _, 4); };
        let b = a.theme.bg;
        set(20, ((b >> 16 & 255) + (b >> 8 & 255) + (b & 255) < 384) as i32);
        let m = if glass || acrylic { -1 } else { 0 };
        let _ = DwmExtendFrameIntoClientArea(h, &MARGINS { cxLeftWidth: m, cxRightWidth: m, cyTopHeight: m, cyBottomHeight: m });
        set(38, if glass || acrylic { 3 } else { 1 });
        let border = hex(&a.cfg.border_color);
        set(34, border.map_or(-1, |c| ((c & 255) << 16 | c & 0xff00 | c >> 16) as i32));
        set(33, if a.cfg.corner_radius == 0.0 || a.fullscreen { 1 } else { 0 });
        if live && let Some(d) = dwmx() {
            let put = |k: u32, p: *const c_void, n: usize| { let _ = (d.set)(h, k, p, n as u32); };
            let v = Backdrop { kind: if glass { 2 } else { 0 }, radius: a.cfg.blur_radius, saturation: a.cfg.blur_saturation, tint: 0, luminosity: 0.0, grain: a.cfg.blur_grain };
            put(5, &v as *const _ as _, size_of_val(&v));
            let r = if a.fullscreen || a.maximized { 0.0 } else { a.cfg.corner_radius };
            put(1, &r as *const _ as _, 4);
            let c = border.map_or(0x00FF_FFFE, |c| 0xff00_0000 | c);
            put(2, &c as *const _ as _, 4);
            put(3, &c as *const _ as _, 4);
        }
        if a.live_blur != live { a.live_blur = live; let c = a.cfg.clone(); a.apply(Some(&c)); a.asks.retain(|x| *x != Ask::Look); }
        a.dirty = true;
    }
}
fn wallpaper() -> String {
    unsafe {
        let mut b = [0u16; 1024];
        let _ = SystemParametersInfoW(SPI_GETDESKWALLPAPER, 1024, Some(b.as_mut_ptr() as _), Default::default());
        String::from_utf16_lossy(&b[..b.iter().position(|&c| c == 0).unwrap_or(0)])
    }
}

// ---- окно

static APP: AtomicPtr<App> = AtomicPtr::new(std::ptr::null_mut());
fn app() -> Option<&'static mut App> { unsafe { APP.load(SeqCst).as_mut() } }
fn xy(l: LPARAM) -> (i32, i32) { ((l.0 & 0xffff) as i16 as i32, (l.0 >> 16 & 0xffff) as i16 as i32) }
fn down(k: VIRTUAL_KEY) -> bool { unsafe { GetKeyState(k.0 as i32) < 0 } }
fn mods() -> Mods {
    // AltGr приходит как Ctrl+Alt, но это обычный ввод символа
    let gr = down(VK_RMENU) && down(VK_LCONTROL);
    Mods { ctrl: down(VK_CONTROL) && !gr, shift: down(VK_SHIFT), alt: down(VK_MENU) && !gr }
}
fn key_state() -> u32 {
    let on = |k: VIRTUAL_KEY| unsafe { GetKeyState(k.0 as i32) & 1 != 0 };
    down(VK_RMENU) as u32 | (down(VK_LMENU) as u32) << 1 | (down(VK_RCONTROL) as u32) << 2 | (down(VK_LCONTROL) as u32) << 3 | (down(VK_SHIFT) as u32) << 4 | (on(VK_NUMLOCK) as u32) << 5 | (on(VK_SCROLL) as u32) << 6 | (on(VK_CAPITAL) as u32) << 7
}
static mut LAST_CHAR: [u16; 256] = [0; 256];

fn frame(h: HWND) {
    let Some(a) = app() else { return };
    if let Err(e) = a.draw().and_then(|_| a.gfx.present()) {
        // Драйвер перезапустился: собираем рендер заново
        let _ = e;
        std::thread::sleep(Duration::from_millis(50));
        if let Ok(g) = Gfx::new(Some(h), a.size.0 as u32, a.size.1 as u32) { a.replace_gfx(g); }
    }
}
fn update_place(h: HWND, a: &mut App) {
    unsafe {
        let mut p = POINT::default();
        let _ = ClientToScreen(h, &mut p);
        let m = monitor(h).rcMonitor;
        a.origin = ((p.x - m.left) as f32, (p.y - m.top) as f32);
        if a.gfx.wallpaper.is_some() { a.dirty = true; }
    }
}
fn border_size(h: HWND) -> i32 { unsafe { let d = GetDpiForWindow(h); GetSystemMetricsForDpi(SM_CYSIZEFRAME, d) + GetSystemMetricsForDpi(SM_CXPADDEDBORDER, d) } }

extern "system" fn proc(h: HWND, m: u32, wp: WPARAM, lp: LPARAM) -> LRESULT {
    unsafe {
        let Some(a) = app() else { return DefWindowProcW(h, m, wp, lp) };
        let (x, y) = xy(lp);
        let (fx, fy) = (x as f32, y as f32);
        match m {
            WM_NCCALCSIZE if wp.0 == 1 => {
                if a.fullscreen { return LRESULT(0); }
                let r = &mut (*(lp.0 as *mut NCCALCSIZE_PARAMS)).rgrc[0];
                let top = r.top;
                DefWindowProcW(h, m, wp, lp);
                // Заголовок наш, боковые и нижняя рамки остаются системными
                r.top = top + if IsZoomed(h).as_bool() { border_size(h) } else { 0 };
                return LRESULT(0);
            }
            WM_NCHITTEST => {
                let r = DefWindowProcW(h, m, wp, lp);
                // От системы берём только края для растягивания, её заголовок и кнопки нам не нужны
                if (HTLEFT..=HTBOTTOMRIGHT).contains(&(r.0 as u32)) && r.0 as u32 != HTTOP { return r; }
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                if !a.maximized && !a.fullscreen && p.y < (if a.bar_height(a.tabs.len()) > 0.0 { 6.0 } else { 3.0 } * a.dpi) as i32 {
                    let e = (10.0 * a.dpi) as i32;
                    return LRESULT(if p.x < e { HTTOPLEFT } else if p.x > a.size.0 as i32 - e { HTTOPRIGHT } else { HTTOP } as isize);
                }
                return LRESULT(match a.hot_at(p.x as f32, p.y as f32) { Some((_, Hot::Bar)) => HTCAPTION, Some((_, Hot::Maximize)) => HTMAXBUTTON, _ => HTCLIENT } as isize);
            }
            // Кнопка «развернуть» отдана системе ради меню раскладок Windows 11
            WM_NCMOUSEMOVE => {
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                a.moved(p.x as f32, p.y as f32);
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE | TME_NONCLIENT, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
            }
            WM_NCLBUTTONDOWN | WM_NCLBUTTONDBLCLK if wp.0 == HTMAXBUTTON as usize => return LRESULT(0),
            WM_NCLBUTTONUP if wp.0 == HTMAXBUTTON as usize => { a.asks.push(Ask::Maximize); return LRESULT(0); }
            WM_NCLBUTTONDOWN => { a.menu = None; a.dirty = true; }
            WM_NCMOUSELEAVE | WM_MOUSELEAVE => {
                // Переход с кнопки на заголовок тоже «уход», хотя курсор всё ещё над окном
                let mut p = POINT::default();
                let _ = GetCursorPos(&mut p);
                let here = WindowFromPoint(p) == h || std::env::var_os("ISKRA_TEST_WINDOW").is_some();
                if a.drag == Drag::None && !here { a.mouse = (-1.0, -1.0); a.dirty = true; }
            }
            WM_MOUSEMOVE => {
                a.mods = mods();
                a.moved(fx, fy);
                let mut t = TRACKMOUSEEVENT { cbSize: size_of::<TRACKMOUSEEVENT>() as u32, dwFlags: TME_LEAVE, hwndTrack: h, dwHoverTime: 0 };
                let _ = TrackMouseEvent(&mut t);
                return LRESULT(0);
            }
            WM_LBUTTONDOWN | WM_RBUTTONDOWN | WM_MBUTTONDOWN => {
                a.mods = mods();
                SetCapture(h);
                a.press(fx, fy, match m { WM_LBUTTONDOWN => Btn::Left, WM_RBUTTONDOWN => Btn::Right, _ => Btn::Middle });
                return LRESULT(0);
            }
            WM_LBUTTONUP | WM_RBUTTONUP | WM_MBUTTONUP => {
                a.mods = mods();
                a.release(fx, fy, match m { WM_LBUTTONUP => Btn::Left, WM_RBUTTONUP => Btn::Right, _ => Btn::Middle });
                let _ = ReleaseCapture();
                return LRESULT(0);
            }
            WM_CAPTURECHANGED => { a.held = false; if a.drag != Drag::None && lp.0 != h.0 as isize { a.drag = Drag::None; } }
            WM_MOUSEWHEEL => {
                a.mods = mods();
                let mut p = POINT { x, y };
                let _ = ScreenToClient(h, &mut p);
                a.wheel(p.x as f32, p.y as f32, (wp.0 >> 16) as i16 as f32 / 120.0);
                return LRESULT(0);
            }
            WM_SETCURSOR if (lp.0 & 0xffff) as u32 == HTCLIENT => {
                let hit = a.hot_at(a.mouse.0, a.mouse.1).map(|h| h.1);
                let c = match hit { None if a.mods.ctrl && down(VK_CONTROL) => IDC_HAND, None => IDC_IBEAM, Some(Hot::Text(_)) => IDC_IBEAM, _ => IDC_ARROW };
                if let Ok(c) = LoadCursorW(None, c) { SetCursor(Some(c)); }
                return LRESULT(1);
            }
            WM_CHAR => {
                static mut HIGH: u16 = 0;
                let c = wp.0 as u16;
                if (0xd800..0xdc00).contains(&c) { HIGH = c; return LRESULT(0); }
                let v = if (0xdc00..0xe000).contains(&c) { vec![HIGH, c] } else { vec![c] };
                a.text_input(&String::from_utf16_lossy(&v));
                return LRESULT(0);
            }
            WM_IME_STARTCOMPOSITION => {
                let i = ImmGetContext(h);
                if !i.is_invalid() {
                    let p = a.cursor_point();
                    let _ = ImmSetCompositionWindow(i, &COMPOSITIONFORM { dwStyle: CFS_POINT, ptCurrentPos: POINT { x: p.0 as i32, y: p.1 as i32 }, rcArea: RECT::default() });
                    let _ = ImmReleaseContext(h, i);
                }
            }
            WM_DROPFILES => { let d = HDROP(wp.0 as _); let s = dropped(d); DragFinish(d); a.paste(&s); return LRESULT(0); }
            WM_SETFOCUS => { a.focus(true); return LRESULT(0); }
            WM_KILLFOCUS => { a.focus(false); return LRESULT(0); }
            WM_SIZE => {
                if wp.0 != SIZE_MINIMIZED as usize {
                    let max = wp.0 == SIZE_MAXIMIZED as usize;
                    if a.maximized != max { a.maximized = max; a.asks.push(Ask::Look); }
                    update_place(h, a);
                    a.resize((lp.0 & 0xffff) as f32, (lp.0 >> 16 & 0xffff) as f32);
                    if IsWindowVisible(h).as_bool() { frame(h); }
                }
                return LRESULT(0);
            }
            WM_MOVE => update_place(h, a),
            WM_GETMINMAXINFO => { let i = &mut *(lp.0 as *mut MINMAXINFO); i.ptMinTrackSize = POINT { x: (360.0 * a.dpi) as i32, y: (180.0 * a.dpi) as i32 }; return LRESULT(0); }
            // Пока окно тащат, наш цикл стоит, и кадры идут по таймеру
            WM_ENTERSIZEMOVE => { SetTimer(Some(h), 2, 10, None); }
            WM_EXITSIZEMOVE => { let _ = KillTimer(Some(h), 2); }
            WM_TIMER if wp.0 == 2 => { if a.next_frame() == Some(Duration::ZERO) { frame(h); } return LRESULT(0); }
            WM_TIMER => { watch(h, a); return LRESULT(0); }
            WM_OUTPUT => { a.output(); return LRESULT(0); }
            WM_EXITED => { a.exited(wp.0 as u64, lp.0 as u32); return LRESULT(0); }
            WM_DPICHANGED => {
                a.dpi = (wp.0 & 0xffff) as f32 / 96.0;
                let c = a.cfg.clone();
                a.apply(Some(&c));
                let r = *(lp.0 as *const RECT);
                let _ = SetWindowPos(h, None, r.left, r.top, r.right - r.left, r.bottom - r.top, SWP_NOZORDER | SWP_NOACTIVATE);
                return LRESULT(0);
            }
            WM_SETTINGCHANGE | WM_DWMCOMPOSITIONCHANGED => { a.wallpaper_path = wallpaper(); a.asks.push(Ask::Look); }
            WM_ERASEBKGND => return LRESULT(1),
            WM_PAINT => { let _ = ValidateRect(Some(h), None); a.dirty = true; return LRESULT(0); }
            WM_CLOSE => { a.asks.push(Ask::Close); return LRESULT(0); }
            WM_DESTROY => { PostQuitMessage(0); return LRESULT(0); }
            _ => {}
        }
        DefWindowProcW(h, m, wp, lp)
    }
}
/// Раз в секунду: не поменяли ли config.toml или шейдер в редакторе, не появился ли dwmx.
fn watch(h: HWND, a: &mut App) {
    static mut SEEN: Option<Vec<Option<std::time::SystemTime>>> = None;
    let time = |p: std::path::PathBuf| std::fs::metadata(p).and_then(|m| m.modified()).ok();
    // Правка файла меняет его время, а новый файл время папки: берём самое свежее
    let themes = std::fs::read_dir(config::dir().join("themes")).into_iter().flatten().flatten().filter_map(|e| e.metadata().ok()?.modified().ok()).max().max(time(config::dir().join("themes")));
    let mut now = vec![time(config::path()), themes];
    now.extend(a.cfg.shaders.iter().map(|s| time(config::dir().join("shaders").join(s))));
    unsafe {
        let old = (*&raw mut SEEN).replace(now.clone());
        if let Some(old) = old {
            if old[..2.min(old.len())] != now[..2] && a.save_at.is_none() { a.reload(); }
            if old.len() == now.len() && old[2..] != now[2..] { a.load_shaders(); }
        }
    }
    a.refresh_shaders();
    if dwmx_live() != a.live_blur { look(h, a); }
}
/// Клавиша вместе с символами, которые дала раскладка: ConPTY нужны они в одном событии.
unsafe fn key(m: &MSG) -> bool {
    unsafe {
        let Some(a) = app() else { return false };
        let vk = m.wParam.0 as u16;
        let scan = (m.lParam.0 >> 16 & 0xff) as u16;
        let ext = m.lParam.0 >> 24 & 1 == 1;
        let up = matches!(m.message, WM_KEYUP | WM_SYSKEYUP);
        a.mods = mods();
        if a.mods.alt && vk == 0x73 { if !up { a.asks.push(Ask::Close); } return true; }
        if a.mods.alt && vk == 0x20 || vk == VK_PROCESSKEY.0 { let _ = TranslateMessage(m); return false; }
        if up {
            a.key_up(vk, scan, LAST_CHAR[(vk & 255) as usize], ext, key_state());
            return true;
        }
        let _ = TranslateMessage(m);
        let (mut chars, mut dead) = (vec![], false);
        let mut c = MSG::default();
        for (lo, hi) in [(WM_CHAR, WM_DEADCHAR), (WM_SYSCHAR, WM_SYSDEADCHAR)] {
            while PeekMessageW(&mut c, Some(m.hwnd), lo, hi, PM_REMOVE).as_bool() { if matches!(c.message, WM_DEADCHAR | WM_SYSDEADCHAR) { dead = true; } else { chars.push(c.wParam.0 as u16); } }
        }
        if dead && chars.is_empty() { return true; }
        if vk == VK_PACKET.0 { a.text_input(&String::from_utf16_lossy(&chars)); return true; }
        LAST_CHAR[(vk & 255) as usize] = chars.first().copied().unwrap_or(0);
        a.key(vk, scan, &chars, ext, (m.lParam.0 & 0xffff) as u16, key_state())
    }
}
fn asks(h: HWND, a: &mut App, bar: &Option<ITaskbarList3>) {
    static mut BEFORE: Option<(WINDOWPLACEMENT, i32)> = None;
    for q in std::mem::take(&mut a.asks) {
        unsafe {
            match q {
                Ask::Close => { a.finish_edit(); a.flush(); let _ = DestroyWindow(h); }
                Ask::Minimize => { let _ = ShowWindow(h, SW_MINIMIZE); }
                Ask::Maximize => { let _ = ShowWindow(h, if IsZoomed(h).as_bool() { SW_RESTORE } else { SW_MAXIMIZE }); }
                Ask::Fullscreen => {
                    let before = &mut *&raw mut BEFORE;
                    if let Some((p, style)) = before.take() {
                        a.fullscreen = false;
                        SetWindowLongW(h, GWL_STYLE, style);
                        let _ = SetWindowPlacement(h, &p);
                        let _ = SetWindowPos(h, None, 0, 0, 0, 0, SWP_NOMOVE | SWP_NOSIZE | SWP_NOZORDER | SWP_FRAMECHANGED);
                    } else {
                        let mut p = WINDOWPLACEMENT { length: size_of::<WINDOWPLACEMENT>() as u32, ..Default::default() };
                        let _ = GetWindowPlacement(h, &mut p);
                        let style = GetWindowLongW(h, GWL_STYLE);
                        *before = Some((p, style));
                        a.fullscreen = true;
                        SetWindowLongW(h, GWL_STYLE, style & !(WS_OVERLAPPEDWINDOW.0 as i32));
                        let m = monitor(h).rcMonitor;
                        let _ = SetWindowPos(h, None, m.left, m.top, m.right - m.left, m.bottom - m.top, SWP_NOZORDER | SWP_FRAMECHANGED);
                    }
                    a.layout();
                    look(h, a);
                }
                Ask::NewWindow => { if let Ok(e) = std::env::current_exe() { let _ = std::process::Command::new(e).spawn(); } }
                Ask::Look => look(h, a),
                Ask::Beep => { let _ = windows::Win32::System::Diagnostics::Debug::MessageBeep(MB_OK); }
                Ask::Open(u) => { ShellExecuteW(None, w!("open"), PCWSTR(wide(&u).as_ptr()), None, None, SW_SHOWNORMAL); }
                Ask::Progress(s, v) => if let Some(b) = bar {
                    let _ = b.SetProgressState(h, match s { 1 => TBPF_NORMAL, 2 => TBPF_ERROR, 3 => TBPF_INDETERMINATE, 4 => TBPF_PAUSED, _ => TBPF_NOPROGRESS });
                    if matches!(s, 1 | 2 | 4) { let _ = b.SetProgressValue(h, v as u64, 100); }
                },
            }
        }
    }
}

pub fn run(cfg: Config, bad: Vec<String>, command: Option<String>, dir: Option<String>) -> Result<()> {
    unsafe {
        let _ = SetProcessDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
        let _ = CoInitializeEx(None, COINIT_APARTMENTTHREADED);
        let inst = GetModuleHandleW(None)?;
        let icon = LoadIconW(Some(inst.into()), PCWSTR(1 as _)).unwrap_or_default();
        let c = WNDCLASSW { lpfnWndProc: Some(proc), hInstance: inst.into(), lpszClassName: w!("Iskra"), hIcon: icon, hCursor: LoadCursorW(None, IDC_ARROW)?, ..Default::default() };
        RegisterClassW(&c);
        // Для проверок: за краем экрана, без фокуса, мышь проходит насквозь
        let test = std::env::var_os("ISKRA_TEST_WINDOW").is_some();
        let ex = if test { WS_EX_NOACTIVATE | WS_EX_TRANSPARENT } else { WS_EX_ACCEPTFILES };
        // Без WS_SYSMENU: иначе DWM рисует под нашим прозрачным окном свои кнопки
        let h = CreateWindowExW(WS_EX_NOREDIRECTIONBITMAP | ex, w!("Iskra"), w!("Iskra"), WS_OVERLAPPEDWINDOW & !WS_SYSMENU, CW_USEDEFAULT, CW_USEDEFAULT, 1100, 700, None, None, Some(inst.into()), None)?;
        let dpi = GetDpiForWindow(h) as f32 / 96.0;
        let (cols, rows) = (cfg.start_cols, cfg.start_rows);
        let mut a = Box::new(App::new(Some(h), cfg, 1100, 700, dpi)?);
        a.wallpaper_path = wallpaper();
        for b in bad { a.note(b); }
        // Размер окна из числа клеток, но не больше монитора
        let work = monitor(h).rcWork;
        let side = border_size(h);
        let cw = (cols * a.fonts.cell.0 as f32 + 2.0 * a.px(a.cfg.padding_x)) as i32;
        let ch = (rows * a.fonts.cell.1 as f32 + 2.0 * a.px(a.cfg.padding_y) + a.bar_height(1)) as i32;
        let (cw, ch) = (cw.min(work.right - work.left - 2 * side), ch.min(work.bottom - work.top - side));
        a.resize(cw as f32, ch as f32);
        APP.store(&mut *a, SeqCst);
        let mut r = RECT::default();
        let _ = GetWindowRect(h, &mut r);
        let (ww, wh) = (cw + 2 * side, ch + side);
        let at = if test { (-9000, -9000) } else { (r.left.min(work.right - ww).max(work.left - side), r.top.min(work.bottom - wh).max(work.top)) };
        let _ = SetWindowPos(h, None, at.0, at.1, ww, wh, SWP_NOZORDER | SWP_FRAMECHANGED | SWP_NOACTIVATE);
        match command {
            Some(c) => a.open(crate::config::Profile { name: c.clone(), command: c, dir: String::new() }, dir),
            None if dir.is_some() => { let p = a.profiles.iter().find(|p| p.name == a.cfg.profile).or(a.profiles.first()).cloned(); if let Some(p) = p { a.open(p, dir); } }
            None => a.open_default(),
        }
        look(h, &mut a);
        frame(h);
        let _ = ShowWindow(h, if test { SW_SHOWNOACTIVATE } else { SW_SHOW });
        if !test { let _ = SetForegroundWindow(h); }
        SetTimer(Some(h), 1, 1000, None);
        let bar: Option<ITaskbarList3> = CoCreateInstance(&TaskbarList, None, CLSCTX_INPROC_SERVER).ok();
        let mut title = String::new();
        let mut m = MSG::default();
        'main: loop {
            while PeekMessageW(&mut m, None, 0, 0, PM_REMOVE).as_bool() {
                if m.message == WM_QUIT { break 'main; }
                if matches!(m.message, WM_KEYDOWN | WM_SYSKEYDOWN | WM_KEYUP | WM_SYSKEYUP) && key(&m) { continue; }
                DispatchMessageW(&m);
                if !a.asks.is_empty() { asks(h, &mut a, &bar); }
            }
            asks(h, &mut a, &bar);
            if let Some(t) = a.tabs.get(a.active) { if t.title != title { title = t.title.clone(); let _ = SetWindowTextW(h, PCWSTR(wide(&title).as_ptr())); } }
            let hidden = IsIconic(h).as_bool() || a.tabs.is_empty();
            let wait = |hs: Option<&[HANDLE]>, ms: u32| MsgWaitForMultipleObjectsEx(hs, ms, QS_ALLINPUT, MWMO_INPUTAVAILABLE);
            match a.next_frame() {
                _ if hidden => { wait(None, INFINITE); }
                // Программа просила не показывать недорисованное (режим 2026)
                Some(Duration::ZERO) if a.synced() => { wait(None, 5); }
                Some(Duration::ZERO) => { if wait(Some(&[a.gfx.wait]), 200) != WAIT_EVENT(1) { frame(h); } }
                Some(d) => { if wait(None, d.as_millis() as u32 + 1) == WAIT_TIMEOUT { a.dirty = true; } }
                None => { wait(None, INFINITE); }
            }
        }
        APP.store(std::ptr::null_mut(), SeqCst);
        a.tabs.clear();
        std::thread::sleep(Duration::from_millis(60)); // даём ConPTY закрыть процессы
    }
    Ok(())
}
