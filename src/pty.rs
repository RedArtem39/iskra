//! ConPTY: запуск процесса в псевдоконсоли.
use std::ffi::c_void;
use std::mem::{size_of, zeroed};
use windows::Win32::Foundation::*;
use windows::Win32::Storage::FileSystem::{ReadFile, WriteFile};
use windows::Win32::System::Console::*;
use windows::Win32::System::Pipes::CreatePipe;
use windows::Win32::System::Threading::*;
use windows::Win32::System::LibraryLoader::{GetProcAddress, LoadLibraryW};
use windows::core::{HRESULT, PCWSTR, PWSTR, Result, s};

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain(Some(0)).collect()
}

/// Ожидание конца процесса на своей копии дескриптора: вкладку могут закрыть раньше, чем поток дождётся.
pub fn end(process: Handle) -> Option<impl FnOnce() -> u32 + Send> {
    unsafe {
        let (me, mut own) = (GetCurrentProcess(), HANDLE::default());
        DuplicateHandle(me, process.0, me, &mut own, 0, false, DUPLICATE_SAME_ACCESS).ok()?;
        let own = Handle(own);
        Some(move || {
            let own = own;
            WaitForSingleObject(own.0, INFINITE);
            let mut code = 0;
            let _ = GetExitCodeProcess(own.0, &mut code);
            let _ = CloseHandle(own.0);
            code
        })
    }
}
pub fn close(h: Handle) { unsafe { let _ = CloseHandle(h.0); } }

#[derive(Clone, Copy)]
pub struct Handle(pub HANDLE);
unsafe impl Send for Handle {}
unsafe impl Sync for Handle {}

pub struct Pty {
    con: HPCON,
    pub process: Handle,
    pub output: Handle,
    pub writer: std::sync::mpsc::Sender<Vec<u8>>,
    size: (i16, i16),
}

type Create = unsafe extern "system" fn(COORD, HANDLE, HANDLE, u32, *mut HPCON) -> HRESULT;
type Resize = unsafe extern "system" fn(HPCON, COORD) -> HRESULT;
type Close = unsafe extern "system" fn(HPCON);
struct Api {
    create: Create,
    resize: Resize,
    close: Close,
}
static DLL: &[u8] = include_bytes!("../third_party/conpty/conpty.dll");
static HOST: &[u8] = include_bytes!("../third_party/conpty/OpenConsole.exe");

/// Системный conhost вырезает Sixel и Kitty, поэтому берём свежий ConPTY от Microsoft, вшитый в exe.
/// Если распаковать или загрузить его нельзя, работаем через системный, только без картинок.
fn api() -> &'static Api {
    static API: std::sync::OnceLock<Api> = std::sync::OnceLock::new();
    API.get_or_init(|| bundled().unwrap_or(Api { create: sys_create, resize: sys_resize, close: sys_close }))
}
unsafe extern "system" fn sys_create(c: COORD, i: HANDLE, o: HANDLE, f: u32, out: *mut HPCON) -> HRESULT {
    unsafe {
        match CreatePseudoConsole(c, i, o, f) {
            Ok(h) => { *out = h; HRESULT(0) }
            Err(e) => e.code(),
        }
    }
}
unsafe extern "system" fn sys_resize(h: HPCON, c: COORD) -> HRESULT {
    unsafe { ResizePseudoConsole(h, c).map_or_else(|e| e.code(), |_| HRESULT(0)) }
}
unsafe extern "system" fn sys_close(h: HPCON) {
    unsafe { ClosePseudoConsole(h) }
}
fn bundled() -> Option<Api> {
    let dir = std::path::PathBuf::from(std::env::var_os("LOCALAPPDATA")?).join("Iskra").join("conpty-1.25.261218001");
    std::fs::create_dir_all(&dir).ok()?;
    for (name, data) in [("OpenConsole.exe", HOST), ("conpty.dll", DLL)] {
        let p = dir.join(name);
        // Сверяем содержимое целиком: рядом мог остаться недописанный или чужой файл.
        if std::fs::read(&p).ok().as_deref() != Some(data) {
            let tmp = dir.join(format!("{name}.{}", std::process::id()));
            std::fs::write(&tmp, data).ok()?;
            std::fs::rename(&tmp, &p).ok()?;
        }
    }
    unsafe {
        let m = LoadLibraryW(PCWSTR(wide(dir.join("conpty.dll").to_str()?).as_ptr())).ok()?;
        Some(Api {
            create: std::mem::transmute::<_, Create>(GetProcAddress(m, s!("ConptyCreatePseudoConsole"))?),
            resize: std::mem::transmute::<_, Resize>(GetProcAddress(m, s!("ConptyResizePseudoConsole"))?),
            close: std::mem::transmute::<_, Close>(GetProcAddress(m, s!("ConptyClosePseudoConsole"))?),
        })
    }
}

/// Окружение ребёнка: наше плюс переменные, по которым программы узнают возможности терминала.
fn environment() -> Vec<u16> {
    let drop = ["TERM_PROGRAM", "TERM_PROGRAM_VERSION", "COLORTERM", "WT_SESSION", "WT_PROFILE_ID", "WSLENV"];
    let mut vars: Vec<(String, String)> = std::env::vars_os()
        .map(|(k, v)| (k.to_string_lossy().into_owned(), v.to_string_lossy().into_owned()))
        .filter(|(k, _)| !drop.contains(&k.to_uppercase().as_str()))
        .collect();
    vars.push(("TERM_PROGRAM".into(), "iskra".into()));
    vars.push(("TERM_PROGRAM_VERSION".into(), env!("CARGO_PKG_VERSION").into()));
    vars.push(("COLORTERM".into(), "truecolor".into()));
    let old = std::env::var("WSLENV").unwrap_or_default();
    let mut wsl: Vec<&str> = old.split(':').filter(|s| !s.is_empty() && !s.starts_with("WT_")).collect();
    for v in ["TERM_PROGRAM", "COLORTERM"] {
        if !wsl.contains(&v) {
            wsl.push(v);
        }
    }
    vars.push(("WSLENV".into(), wsl.join(":")));
    vars.sort_by_key(|(k, _)| k.to_uppercase());
    let mut out: Vec<u16> = vars.iter().flat_map(|(k, v)| wide(&format!("{k}={v}"))).collect();
    out.push(0);
    out
}

impl Pty {
    /// Папку чужого процесса Windows не отдаёт, её сообщает сама оболочка.
    pub fn cwd(&self) -> Option<String> { None }
    pub fn spawn(cmd: &str, cwd: Option<&str>, cols: u16, rows: u16) -> Result<Pty> {
        unsafe {
            let (mut in_r, mut in_w, mut out_r, mut out_w) = (HANDLE::default(), HANDLE::default(), HANDLE::default(), HANDLE::default());
            CreatePipe(&mut in_r, &mut in_w, None, 0)?;
            CreatePipe(&mut out_r, &mut out_w, None, 1 << 17)?;
            let size = (cols.max(1) as i16, rows.max(1) as i16);
            let mut con = HPCON::default();
            let made = (api().create)(COORD { X: size.0, Y: size.1 }, in_r, out_w, 0, &mut con).ok();
            let _ = CloseHandle(in_r);
            let _ = CloseHandle(out_w);
            if let Err(e) = made {
                let _ = CloseHandle(in_w);
                let _ = CloseHandle(out_r);
                return Err(e);
            }

            let mut need = 0usize;
            let _ = InitializeProcThreadAttributeList(None, 1, None, &mut need);
            let mut store = vec![0u64; need.div_ceil(8)];
            let list = LPPROC_THREAD_ATTRIBUTE_LIST(store.as_mut_ptr() as *mut c_void);
            InitializeProcThreadAttributeList(Some(list), 1, None, &mut need)?;
            UpdateProcThreadAttribute(list, 0, PROC_THREAD_ATTRIBUTE_PSEUDOCONSOLE as usize, Some(con.0 as *const c_void), size_of::<HPCON>(), None, None)?;

            let mut si: STARTUPINFOEXW = zeroed();
            si.StartupInfo.cb = size_of::<STARTUPINFOEXW>() as u32;
            // Без этого ребёнок может унаследовать наши перенаправленные stdin/stdout вместо псевдоконсоли.
            si.StartupInfo.dwFlags = STARTF_USESTDHANDLES;
            si.lpAttributeList = list;
            let mut pi = PROCESS_INFORMATION::default();
            let mut line = wide(cmd);
            let dir = cwd.filter(|d| std::path::Path::new(d).is_dir()).map(wide);
            let env = environment();
            let r = CreateProcessW(
                None, Some(PWSTR(line.as_mut_ptr())), None, None, false,
                EXTENDED_STARTUPINFO_PRESENT | CREATE_UNICODE_ENVIRONMENT,
                Some(env.as_ptr() as *const c_void),
                dir.as_ref().map_or(PCWSTR::null(), |d| PCWSTR(d.as_ptr())),
                &si.StartupInfo, &mut pi,
            );
            DeleteProcThreadAttributeList(list);
            if let Err(e) = r {
                (api().close)(con);
                let _ = CloseHandle(in_w);
                let _ = CloseHandle(out_r);
                return Err(e);
            }
            let _ = CloseHandle(pi.hThread);
            // Запись отдельным потоком: большая вставка не должна подвешивать окно.
            let (writer, rx) = std::sync::mpsc::channel::<Vec<u8>>();
            let input = Handle(in_w);
            std::thread::spawn(move || {
                let input = input;
                'all: for buf in rx {
                    let mut rest = &buf[..];
                    while !rest.is_empty() {
                        let mut n = 0u32;
                        if WriteFile(input.0, Some(rest), Some(&mut n), None).is_err() {
                            break 'all;
                        }
                        rest = &rest[n as usize..];
                    }
                }
                let _ = CloseHandle(input.0);
            });
            Ok(Pty { con, process: Handle(pi.hProcess), output: Handle(out_r), writer, size })
        }
    }
    pub fn write(&self, data: &[u8]) {
        if !data.is_empty() {
            let _ = self.writer.send(data.to_vec());
        }
    }
    pub fn resize(&mut self, cols: u16, rows: u16) {
        let size = (cols.max(1) as i16, rows.max(1) as i16);
        if size != self.size {
            self.size = size;
            unsafe { let _ = (api().resize)(self.con, COORD { X: size.0, Y: size.1 }); }
        }
    }
}
impl Drop for Pty {
    fn drop(&mut self) {
        // ClosePseudoConsole может ждать, пока дочитают вывод, поэтому не в потоке окна.
        let (con, p) = (self.con.0, self.process);
        std::thread::spawn(move || unsafe {
            let p = p;
            (api().close)(HPCON(con));
            let _ = CloseHandle(p.0);
        });
    }
}
/// Читает до конца потока; None, когда процесс закрыт.
pub fn read(h: &Handle, buf: &mut [u8]) -> Option<usize> {
    let mut n = 0u32;
    unsafe { ReadFile(h.0, Some(buf), Some(&mut n), None).ok()?; }
    (n > 0).then_some(n as usize)
}
