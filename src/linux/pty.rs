//! Псевдотерминал Linux: openpty, свой сеанс, управляющий терминал.
use std::fs::File;
use std::io::{Read, Write};
use std::os::fd::{AsRawFd, FromRawFd, OwnedFd};
use std::os::unix::process::{CommandExt, ExitStatusExt};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering::SeqCst};
use std::sync::{Arc, Mutex};

pub struct Error(String);
impl Error { pub fn message(&self) -> &str { &self.0 } }
impl From<std::io::Error> for Error { fn from(e: std::io::Error) -> Error { Error(e.to_string()) } }

/// Одна и та же ручка служит и процессом, и выводом: снаружи они только передаются дальше.
#[derive(Clone)]
pub struct Handle { file: Arc<File>, child: Arc<Mutex<Option<Child>>>, gone: Arc<AtomicBool> }

pub struct Pty {
    pub process: Handle,
    pub output: Handle,
    pub writer: std::sync::mpsc::Sender<Vec<u8>>,
    pid: i32,
    size: (u16, u16),
}

fn winsize(cols: u16, rows: u16) -> libc::winsize { libc::winsize { ws_row: rows.max(1), ws_col: cols.max(1), ws_xpixel: cols.max(1).saturating_mul(10), ws_ypixel: rows.max(1).saturating_mul(20) } }

impl Pty {
    pub fn spawn(cmd: &str, cwd: Option<&str>, cols: u16, rows: u16) -> Result<Pty, Error> {
        let (mut m, mut s) = (0, 0);
        let mut size = winsize(cols, rows);
        if unsafe { libc::openpty(&mut m, &mut s, std::ptr::null_mut(), std::ptr::null_mut(), &mut size) } != 0 { return Err(std::io::Error::last_os_error().into()); }
        let (master, slave) = unsafe { (OwnedFd::from_raw_fd(m), OwnedFd::from_raw_fd(s)) };
        unsafe {
            libc::fcntl(m, libc::F_SETFD, libc::FD_CLOEXEC);
            libc::fcntl(s, libc::F_SETFD, libc::FD_CLOEXEC);
            // Стирание в строке ввода по целой букве, а не по байту
            let mut t: libc::termios = std::mem::zeroed();
            if libc::tcgetattr(s, &mut t) == 0 { t.c_iflag |= libc::IUTF8; libc::tcsetattr(s, libc::TCSANOW, &t); }
        }
        let mut c = Command::new("/bin/sh");
        // Без лишнего sh между нами и программой
        let plain = !cmd.contains(|c: char| ";&|<>()$`\n{}=".contains(c));
        c.arg("-c").arg(if plain { format!("exec {cmd}") } else { cmd.into() });
        for v in ["TERM_PROGRAM", "TERM_PROGRAM_VERSION", "WT_SESSION", "WT_PROFILE_ID", "VTE_VERSION", "KITTY_WINDOW_ID", "KITTY_PID", "WINDOWID", "COLUMNS", "LINES"] { c.env_remove(v); }
        c.env("TERM", "xterm-256color").env("COLORTERM", "truecolor").env("TERM_PROGRAM", "iskra").env("TERM_PROGRAM_VERSION", env!("CARGO_PKG_VERSION"));
        if let Some(d) = cwd.filter(|d| std::path::Path::new(d).is_dir()) { c.current_dir(d).env("PWD", d); }
        c.stdin(Stdio::from(slave.try_clone()?)).stdout(Stdio::from(slave.try_clone()?)).stderr(Stdio::from(slave));
        unsafe {
            c.pre_exec(|| {
                if libc::setsid() < 0 || libc::ioctl(0, libc::TIOCSCTTY as _, 0) < 0 { return Err(std::io::Error::last_os_error()); }
                for s in [libc::SIGCHLD, libc::SIGHUP, libc::SIGINT, libc::SIGQUIT, libc::SIGTERM, libc::SIGALRM, libc::SIGPIPE] { libc::signal(s, libc::SIG_DFL); }
                Ok(())
            });
        }
        let child = c.spawn()?;
        drop(c); // закрывает наши копии ведомой стороны, иначе конец вывода не наступит
        let pid = child.id() as i32;
        let file = Arc::new(File::from(master));
        let h = Handle { file: file.clone(), child: Arc::new(Mutex::new(Some(child))), gone: Default::default() };
        // Запись отдельным потоком: большая вставка не должна подвешивать окно.
        let (writer, rx) = std::sync::mpsc::channel::<Vec<u8>>();
        std::thread::spawn(move || for b in rx { if (&*file).write_all(&b).is_err() { break; } });
        Ok(Pty { process: h.clone(), output: h, writer, pid, size: (cols, rows) })
    }
    pub fn write(&self, b: &[u8]) { if !b.is_empty() { let _ = self.writer.send(b.to_vec()); } }
    pub fn resize(&mut self, cols: u16, rows: u16) {
        if (cols, rows) == self.size { return; }
        self.size = (cols, rows);
        unsafe { libc::ioctl(self.process.file.as_raw_fd(), libc::TIOCSWINSZ as _, &winsize(cols, rows)); }
    }
    /// Папка программы на переднем плане, а если её не прочитать, то самой оболочки.
    pub fn cwd(&self) -> Option<String> {
        let front = unsafe { libc::tcgetpgrp(self.process.file.as_raw_fd()) };
        [front, self.pid].iter().filter(|p| **p > 0).find_map(|p| std::fs::read_link(format!("/proc/{p}/cwd")).ok()?.into_os_string().into_string().ok()).filter(|d| std::path::Path::new(d).is_dir())
    }
}
impl Drop for Pty {
    fn drop(&mut self) {
        // Как при обрыве связи: и передний план, и оболочка. Дождались процесса, значит его номер уже может быть чужим.
        let front = unsafe { libc::tcgetpgrp(self.process.file.as_raw_fd()) };
        if front > 1 && front != self.pid { unsafe { libc::killpg(front, libc::SIGHUP); } }
        if !self.process.gone.load(SeqCst) { unsafe { libc::killpg(self.pid, libc::SIGHUP); } }
    }
}
/// Ожидание конца процесса; код как у оболочек: 128 + сигнал.
pub fn end(p: Handle) -> Option<impl FnOnce() -> u32 + Send> {
    let mut c = p.child.lock().unwrap().take()?;
    let gone = p.gone;
    Some(move || { let r = c.wait(); gone.store(true, SeqCst); r.map_or(1, |s| s.code().unwrap_or_else(|| 128 + s.signal().unwrap_or(0)) as u32) })
}
pub fn close(_: Handle) {}
pub fn read(h: &Handle, buf: &mut [u8]) -> Option<usize> {
    loop {
        match (&*h.file).read(buf) {
            Ok(0) => return None,
            Ok(n) => return Some(n),
            Err(e) if e.kind() == std::io::ErrorKind::Interrupted => {}
            Err(_) => return None, // EIO: ведомую сторону закрыли все
        }
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    fn all(p: &Pty) -> String {
        let (mut b, mut v) = ([0; 4096], vec![]);
        while let Some(n) = read(&p.output, &mut b) { v.extend_from_slice(&b[..n]); }
        String::from_utf8_lossy(&v).into_owned()
    }
    #[test] fn runs_in_a_terminal() {
        let p = Pty::spawn("stty size; pwd; echo $TERM_PROGRAM; tty -s && echo TTY; ps -o stat= -p $$ | grep -q '+' && echo FRONT; exit 7", Some("/usr"), 91, 17).ok().unwrap();
        let w = end(p.process.clone()).unwrap();
        assert_eq!(all(&p), "17 91\r\n/usr\r\niskra\r\nTTY\r\nFRONT\r\n");
        assert_eq!(w(), 7);
    }
    #[test] fn cwd_and_hangup() {
        let mut p = Pty::spawn("cd /tmp; cat", Some("/usr"), 80, 24).ok().unwrap();
        let w = end(p.process.clone()).unwrap();
        p.resize(100, 30);
        for _ in 0..100 { if p.cwd().as_deref() == Some("/tmp") { break; } std::thread::sleep(std::time::Duration::from_millis(20)); }
        assert_eq!(p.cwd().as_deref(), Some("/tmp"));
        drop(p);
        assert_eq!(w(), 128 + 1);
    }
}
