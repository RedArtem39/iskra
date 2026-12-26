//! Настройки: одна таблица описывает поле, его вид в окне настроек и строку в config.toml.
use std::collections::BTreeMap;
use std::path::PathBuf;

#[derive(Clone, PartialEq, Debug)]
pub enum Val { B(bool), N(f64), S(String), L(Vec<String>) }
pub trait Field: Sized { fn val(&self) -> Val; fn read(v: &Val) -> Option<Self>; }
impl Field for bool { fn val(&self) -> Val { Val::B(*self) } fn read(v: &Val) -> Option<Self> { if let Val::B(b) = v { Some(*b) } else { None } } }
impl Field for f32 { fn val(&self) -> Val { Val::N((*self as f64 * 1000.0).round() / 1000.0) } fn read(v: &Val) -> Option<Self> { if let Val::N(n) = v { Some(*n as f32) } else { None } } }
impl Field for String { fn val(&self) -> Val { Val::S(self.clone()) } fn read(v: &Val) -> Option<Self> { if let Val::S(s) = v { Some(s.clone()) } else { None } } }
impl Field for Vec<String> { fn val(&self) -> Val { Val::L(self.clone()) } fn read(v: &Val) -> Option<Self> { if let Val::L(l) = v { Some(l.clone()) } else { None } } }

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Kind {
    Toggle,
    Slider { min: f32, max: f32, step: f32, unit: &'static str },
    Choice(&'static [(&'static str, &'static str)]),
    Text(&'static str), // подсказка в пустом поле
    Color,
    Font,
    Theme,
    Shaders,
    Profile,
}
pub struct Item { pub section: &'static str, pub key: &'static str, pub label: &'static str, pub kind: Kind }

macro_rules! settings {
    ($($sec:literal { $($key:ident : $t:ty = $def:expr, $label:expr, $kind:expr;)* })*) => {
        #[derive(Clone, PartialEq, Debug)]
        pub struct Config { $($(pub $key: $t,)*)* pub keys: BTreeMap<String, String>, pub profiles: Vec<Profile> }
        impl Default for Config { fn default() -> Self { Config { $($($key: $def.into(),)*)* keys: BTreeMap::new(), profiles: vec![] } } }
        pub static ITEMS: &[Item] = &[$($(Item { section: $sec, key: stringify!($key), label: $label, kind: $kind },)*)*];
        impl Config {
            pub fn get(&self, key: &str) -> Option<Val> { match key { $($(stringify!($key) => Some(self.$key.val()),)*)* _ => None } }
            pub fn set(&mut self, key: &str, v: &Val) -> bool { match key { $($(stringify!($key) => if let Some(x) = Field::read(v) { self.$key = x; true } else { false },)*)* _ => false } }
        }
    };
}
const fn sl(min: f32, max: f32, step: f32, unit: &'static str) -> Kind { Kind::Slider { min, max, step, unit } }

/// В Linux фон под окном видит только композитор, поэтому блюр у него и просим.
const BLUR: Kind = if cfg!(windows) { Kind::Choice(&[("off", "Нет"), ("kawase", "Dual Kawase"), ("acrylic", "Акрил")]) } else { Kind::Choice(&[("off", "Нет"), ("kawase", "Композитор")]) };

settings! {
    "Текст" {
        font: String = "Cascadia Code", "Шрифт", Kind::Font;
        font_size: f32 = 12.0_f32, "Размер", sl(6.0, 40.0, 0.5, " пт");
        font_weight: f32 = 400.0_f32, "Насыщенность", sl(100.0, 900.0, 50.0, "");
        line_height: f32 = 1.0_f32, "Высота строки", sl(0.8, 2.0, 0.05, "×");
        cell_width: f32 = 1.0_f32, "Ширина клетки", sl(0.8, 1.5, 0.05, "×");
        ligatures: bool = true, "Лигатуры", Kind::Toggle;
        font_features: String = "", "Функции OpenType", Kind::Text("ss01, zero");
        text_contrast: f32 = 1.0_f32, "Контраст букв", sl(0.0, 3.0, 0.1, "");
        bold_bright: bool = false, "Жирный ярким цветом", Kind::Toggle;
    }
    "Цвета" {
        theme: String = "Catppuccin Mocha", "Тема", Kind::Theme;
        background: String = "", "Фон", Kind::Color;
        foreground: String = "", "Текст", Kind::Color;
        cursor_color: String = "", "Курсор", Kind::Color;
        selection_color: String = "", "Выделение", Kind::Color;
        accent: String = "", "Акцент интерфейса", Kind::Color;
    }
    "Окно" {
        opacity: f32 = 0.85_f32, "Непрозрачность", sl(0.0, 1.0, 0.01, "%");
        opacity_inactive: f32 = 1.0_f32, "Без фокуса умножить на", sl(0.2, 1.0, 0.01, "%");
        opaque_cells: bool = true, "Плотный фон клеток", Kind::Toggle;
        blur: String = "kawase", "Блюр под окном", BLUR;
        blur_radius: f32 = 60.0_f32, "Радиус блюра", sl(4.0, 200.0, 2.0, " px");
        blur_saturation: f32 = 1.2_f32, "Насыщенность блюра", sl(0.1, 3.0, 0.05, "×");
        blur_grain: f32 = 0.0_f32, "Зерно", sl(0.0, 0.2, 0.005, "");
        padding_x: f32 = 10.0_f32, "Отступ по бокам", sl(0.0, 80.0, 1.0, " px");
        padding_y: f32 = 8.0_f32, "Отступ сверху и снизу", sl(0.0, 80.0, 1.0, " px");
        corner_radius: f32 = -1.0_f32, if cfg!(windows) { "Скругление (dwmx)" } else { "Скругление" }, sl(-1.0, 40.0, 1.0, " px");
        border_color: String = "", "Цвет рамки", Kind::Color;
        start_cols: f32 = 120.0_f32, "Столбцов при запуске", sl(40.0, 300.0, 1.0, "");
        start_rows: f32 = 32.0_f32, "Строк при запуске", sl(10.0, 100.0, 1.0, "");
    }
    "Картинка" {
        image: String = "", "Файл фона", Kind::Text(if cfg!(windows) { "C:\\...\\wall.jpg" } else { "/home/.../wall.jpg" });
        image_opacity: f32 = 0.35_f32, "Видимость", sl(0.0, 1.0, 0.01, "%");
        image_blur: f32 = 0.0_f32, "Блюр (dual Kawase)", sl(0.0, 200.0, 2.0, " px");
        image_fit: String = "cover", "Размещение", Kind::Choice(&[("cover", "Заполнить"), ("contain", "Вписать"), ("stretch", "Растянуть")]);
    }
    "Вкладки" {
        tab_bar: String = "always", "Полоса вкладок", Kind::Choice(&[("always", "Всегда"), ("multiple", "Если > 1"), ("never", "Скрыта")]);
        tab_style: String = "card", "Вид вкладки", Kind::Choice(&[("card", "Карточка"), ("pill", "Пилюля"), ("slant", "Kitty"), ("line", "Линия")]);
        tab_height: f32 = 40.0_f32, "Высота полосы", sl(28.0, 60.0, 1.0, " px");
        tab_width: f32 = 220.0_f32, "Ширина вкладки", sl(80.0, 400.0, 5.0, " px");
        tab_radius: f32 = 8.0_f32, "Скругление", sl(0.0, 20.0, 1.0, " px");
        tab_font_size: f32 = 12.5_f32, "Размер подписи", sl(9.0, 20.0, 0.5, " px");
        window_buttons: bool = true, "Кнопки окна", Kind::Toggle;
    }
    "Курсор" {
        cursor_shape: String = "bar", "Форма", Kind::Choice(&[("block", "Блок"), ("bar", "Черта"), ("under", "Низ")]);
        cursor_width: f32 = 2.0_f32, "Толщина", sl(1.0, 8.0, 1.0, " px");
        cursor_blink: bool = true, "Мигание", Kind::Toggle;
        cursor_period: f32 = 1060.0_f32, "Период мигания", sl(200.0, 3000.0, 20.0, " мс");
        cursor_fade: bool = true, "Плавное мигание", Kind::Toggle;
    }
    "Анимации" {
        animations: bool = true, "Включить анимации", Kind::Toggle;
        cursor_move: f32 = 90.0_f32, "Движение курсора", sl(0.0, 400.0, 10.0, " мс");
        cursor_trail: f32 = 0.6_f32, "Шлейф курсора", sl(0.0, 1.0, 0.05, "%");
        scroll_time: f32 = 120.0_f32, "Плавная прокрутка", sl(0.0, 500.0, 10.0, " мс");
        ui_time: f32 = 160.0_f32, "Вкладки и панели", sl(0.0, 500.0, 10.0, " мс");
    }
    "Шейдеры" {
        shader_animate: bool = true, "Обновлять каждый кадр", Kind::Toggle;
        shader_fps: f32 = 60.0_f32, "Предел кадров", sl(10.0, 240.0, 5.0, "");
        shaders: Vec<String> = Vec::<String>::new(), "Шейдеры по порядку", Kind::Shaders;
    }
    "Профили" {
        profile: String = "", "Отмеченный открывается в новых вкладках", Kind::Profile;
    }
    "Поведение" {
        history: f32 = 10000.0_f32, "Строк истории", sl(0.0, 100000.0, 1000.0, "");
        scroll_lines: f32 = 3.0_f32, "Строк за щелчок колеса", sl(1.0, 20.0, 1.0, "");
        scrollbar: String = "auto", "Полоса прокрутки", Kind::Choice(&[("auto", "Авто"), ("always", "Всегда"), ("never", "Нет")]);
        copy_on_select: bool = false, "Копировать при выделении", Kind::Toggle;
        right_click: String = "paste", "Правая кнопка", Kind::Choice(&[("paste", "Копия/вставка"), ("off", "Ничего")]);
        warn_paste: bool = true, "Спрашивать о многострочной вставке", Kind::Toggle;
        bell: String = "flash", "Звонок", Kind::Choice(&[("flash", "Вспышка"), ("sound", "Звук"), ("off", "Нет")]);
    }
}

#[derive(Clone, PartialEq, Debug, Default)]
pub struct Profile { pub name: String, pub command: String, pub dir: String }

pub fn dir() -> PathBuf {
    if let Some(d) = std::env::var_os("ISKRA_CONFIG_DIR") { return d.into(); }
    if cfg!(windows) { return PathBuf::from(std::env::var_os("APPDATA").unwrap_or_default()).join("Iskra"); }
    let set = std::env::var_os("XDG_CONFIG_HOME").filter(|d| !d.is_empty()).map(PathBuf::from);
    set.unwrap_or_else(|| PathBuf::from(std::env::var_os("HOME").unwrap_or_default()).join(".config")).join("iskra")
}
pub fn path() -> PathBuf { dir().join("config.toml") }

fn string(s: &str) -> Option<(String, &str)> {
    let q = s.chars().next().filter(|c| matches!(c, '"' | '\''))?;
    let (mut out, mut it) = (String::new(), s[1..].char_indices());
    while let Some((i, c)) = it.next() {
        if c == q { return Some((out, &s[i + 2..])); }
        if c == '\\' && q == '"' {
            match it.next()?.1 { 'n' => out.push('\n'), 't' => out.push('\t'), 'e' => out.push('\x1b'), c => out.push(c) }
        } else { out.push(c); }
    }
    None
}
fn value(s: &str) -> Option<Val> {
    let s = s.trim();
    if let Some((v, _)) = string(s) { return Some(Val::S(v)); }
    if let Some(mut r) = s.strip_prefix('[') {
        let mut v = vec![];
        loop {
            r = r.trim_start_matches([' ', ',']);
            if r.starts_with(']') { return Some(Val::L(v)); }
            let (x, rest) = string(r)?;
            v.push(x);
            r = rest;
        }
    }
    match s.split('#').next()?.trim() { "true" => Some(Val::B(true)), "false" => Some(Val::B(false)), n => n.parse().ok().map(Val::N) }
}
fn quote(s: &str) -> String {
    if s.contains('\\') && !s.contains('\'') { format!("'{s}'") } else { format!("\"{}\"", s.replace('\\', "\\\\").replace('"', "\\\"").replace('\n', "\\n")) }
}
fn show(v: &Val) -> String {
    match v { Val::B(b) => b.to_string(), Val::N(n) => n.to_string(), Val::S(s) => quote(s), Val::L(l) => format!("[{}]", l.iter().map(|s| quote(s)).collect::<Vec<_>>().join(", ")) }
}

/// Начала и концы таблиц [[profile]]: от заголовка до последней строки с полем.
fn profile_blocks(lines: &[String]) -> Vec<(usize, usize)> {
    let (mut v, mut inside) = (vec![], false);
    for (i, l) in lines.iter().enumerate() {
        let l = l.trim();
        if l.starts_with('[') { inside = l.trim_matches(['[', ']', ' ']) == "profile"; if inside { v.push((i, i + 1)); } }
        else if inside && !l.is_empty() && !l.starts_with('#') { v.last_mut().unwrap().1 = i + 1; }
    }
    v
}
/// Правит только изменившиеся профили, остальные строки файла не трогает.
fn patch_profiles(lines: &mut Vec<String>, mut old: Vec<Profile>, new: &[Profile]) {
    while old.len() > new.len() {
        let i = old.iter().position(|p| !new.contains(p)).unwrap_or(old.len() - 1);
        let (a, mut b) = profile_blocks(lines)[i];
        if lines.get(b).is_some_and(|l| l.trim().is_empty()) { b += 1; }
        lines.drain(a..b);
        old.remove(i);
    }
    for (i, p) in new.iter().enumerate() {
        if old.get(i) == Some(p) { continue; }
        if i >= old.len() {
            if lines.last().is_some_and(|l| !l.trim().is_empty()) { lines.push(String::new()); }
            lines.push("[[profile]]".into());
        }
        let was = old.get(i).cloned().unwrap_or_default();
        for (key, v, w) in [("dir", &p.dir, &was.dir), ("command", &p.command, &was.command), ("name", &p.name, &was.name)] {
            if v == w { continue; }
            let (a, b) = profile_blocks(lines)[i];
            let new = format!("{key} = {}", quote(v));
            match (a + 1..b).rev().find(|&j| lines[j].split_once('=').is_some_and(|(k, _)| k.trim().trim_matches(['"', '\'']) == key)) { Some(j) => lines[j] = new, None => lines.insert(a + 1, new) }
        }
    }
}

impl Config {
    /// Разбирает файл. Ошибочные строки пропускаются и возвращаются, остальное применяется.
    pub fn parse(text: &str) -> (Config, Vec<String>) {
        let (mut c, mut bad, mut sec) = (Config::default(), vec![], String::new());
        for (n, l) in text.lines().enumerate() {
            let l = l.trim().trim_start_matches('\u{feff}');
            if l.is_empty() || l.starts_with('#') { continue; }
            if l.starts_with('[') {
                sec = l.trim_matches(['[', ']', ' ']).to_string();
                if sec == "profile" { c.profiles.push(Profile::default()); }
                continue;
            }
            let ok = (|| {
                let (k, rest) = if let Some((k, r)) = string(l) { (k, r.trim_start().strip_prefix('=')?) } else { let (k, r) = l.split_once('=')?; (k.trim().to_string(), r) };
                let mut v = value(rest)?;
                match (sec.as_str(), &v) {
                    ("keys", Val::S(s)) => { c.keys.insert(k.to_lowercase(), s.clone()); return Some(()); }
                    ("profile", Val::S(s)) => {
                        let p = c.profiles.last_mut()?;
                        match k.as_str() { "name" => p.name = s.clone(), "command" => p.command = s.clone(), "dir" => p.dir = s.clone(), _ => return None }
                        return Some(());
                    }
                    _ => {}
                }
                let it = ITEMS.iter().find(|i| i.key == k)?;
                match (it.kind, &mut v) {
                    (Kind::Slider { min, max, .. }, Val::N(n)) => { if !n.is_finite() { return None; } *n = n.clamp(min as f64, max as f64) }
                    (Kind::Choice(o), Val::S(s)) if !o.iter().any(|x| x.0 == s) => return None,
                    _ => {}
                }
                c.set(&k, &v).then_some(())
            })();
            if ok.is_none() { bad.push(format!("config.toml, строка {}: {l}", n + 1)); }
        }
        (c, bad)
    }
    pub fn load() -> (Config, Vec<String>) {
        match std::fs::read(path()) { Ok(b) => Self::parse(&String::from_utf8_lossy(&b)), Err(_) => (Config::default(), vec![]) }
    }
    /// Меняет в тексте только отличающиеся значения: комментарии и порядок строк остаются.
    pub fn patch(&self, text: &str) -> String {
        let old = Self::parse(text).0;
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        for sec in ITEMS.iter().map(|i| i.section).fold(vec![], |mut v: Vec<&str>, s| { if v.last() != Some(&s) { v.push(s); } v }) {
            for it in ITEMS.iter().filter(|i| i.section == sec) {
                let v = self.get(it.key).unwrap();
                let at = lines.iter().position(|l| l.split_once('=').is_some_and(|(k, _)| k.trim() == it.key));
                if at.is_some() && old.get(it.key) == Some(v.clone()) { continue; }
                let new = format!("{} = {}", it.key, show(&v));
                if let Some(i) = at { lines[i] = new; continue; }
                let head = format!("# {sec}");
                let note = match it.kind {
                    Kind::Choice(o) => format!("  # {}: {}", it.label, o.iter().map(|x| x.0).collect::<Vec<_>>().join(" | ")),
                    Kind::Slider { min, max, .. } => format!("  # {}: {min}..{max}", it.label),
                    _ => format!("  # {}", it.label),
                };
                // Поля живут до первой таблицы, иначе TOML отнёс бы их к ней
                let end = lines.iter().position(|l| l.trim_start().starts_with('[')).unwrap_or(lines.len());
                let at = match lines[..end].iter().position(|l| *l == head) {
                    Some(h) => (h + 1..end).find(|&i| lines[i].trim().is_empty()).unwrap_or(end),
                    None => { lines.splice(end..end, [head, String::new()]); end + 1 }
                };
                lines.insert(at, new + &note);
            }
        }
        if old.profiles != self.profiles { patch_profiles(&mut lines, old.profiles, &self.profiles); }
        lines.join("\n") + "\n"
    }
    pub fn save(&self) -> std::io::Result<()> {
        std::fs::create_dir_all(dir())?;
        let old = std::fs::read_to_string(path()).unwrap_or_else(|_| TEMPLATE.into());
        let tmp = path().with_extension("tmp");
        std::fs::write(&tmp, self.patch(&old))?;
        std::fs::rename(tmp, path())
    }
}
const TEMPLATE: &str = r#"# Iskra. Файл перечитывается сразу после сохранения; то же самое есть в окне настроек (Ctrl+,).

[keys]
# "ctrl+shift+t" = "new_tab"
# "f11" = "fullscreen"
# "ctrl+alt+l" = "text:ls -la\n"

# [[profile]]
# name = "Ubuntu"
# command = 'wsl.exe -d Ubuntu --cd ~'
# dir = 'C:\'
"#;

#[derive(Clone, Debug, PartialEq)]
pub struct Theme { pub name: String, pub colors: [u32; 16], pub fg: u32, pub bg: u32, pub cursor: u32, pub selection: u32, pub own: bool }
static THEMES: &[(&str, &str)] = &[
    ("Catppuccin Mocha", "45475a f38ba8 a6e3a1 f9e2af 89b4fa f5c2e7 94e2d5 bac2de 585b70 f38ba8 a6e3a1 f9e2af 89b4fa f5c2e7 94e2d5 a6adc8 cdd6f4 1e1e2e f5e0dc 585b70"),
    ("Catppuccin Latte", "5c5f77 d20f39 40a02b df8e1d 1e66f5 ea76cb 179299 acb0be 6c6f85 d20f39 40a02b df8e1d 1e66f5 ea76cb 179299 bcc0cc 4c4f69 eff1f5 dc8a78 acb0be"),
    ("Tokyo Night", "15161e f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff a9b1d6 414868 f7768e 9ece6a e0af68 7aa2f7 bb9af7 7dcfff c0caf5 c0caf5 1a1b26 c0caf5 33467c"),
    ("One Half Dark", "282c34 e06c75 98c379 e5c07b 61afef c678dd 56b6c2 dcdfe4 5a6374 e06c75 98c379 e5c07b 61afef c678dd 56b6c2 dcdfe4 dcdfe4 282c34 a3b3cc 474e5d"),
    ("Campbell", "0c0c0c c50f1f 13a10e c19c00 0037da 881798 3a96dd cccccc 767676 e74856 16c60c f9f1a5 3b78ff b4009e 61d6d6 f2f2f2 cccccc 0c0c0c ffffff 4d4d4d"),
    ("Kitty", "000000 cc0403 19cb00 cecb00 0d73cc cb1ed1 0dcdcd dddddd 767676 f2201f 23fd00 fffd00 1a8fff fd28ff 14ffff ffffff dddddd 000000 cccccc 444444"),
    ("Gruvbox Dark", "282828 cc241d 98971a d79921 458588 b16286 689d6a a89984 928374 fb4934 b8bb26 fabd2f 83a598 d3869b 8ec07c ebdbb2 ebdbb2 282828 ebdbb2 504945"),
    ("Nord", "3b4252 bf616a a3be8c ebcb8b 81a1c1 b48ead 88c0d0 e5e9f0 4c566a bf616a a3be8c ebcb8b 81a1c1 b48ead 8fbcbb eceff4 d8dee9 2e3440 d8dee9 434c5e"),
    ("Dracula", "21222c ff5555 50fa7b f1fa8c bd93f9 ff79c6 8be9fd f8f8f2 6272a4 ff6e6e 69ff94 ffffa5 d6acff ff92df a4ffff ffffff f8f8f2 282a36 f8f8f2 44475a"),
    ("Rosé Pine", "26233a eb6f92 31748f f6c177 9ccfd8 c4a7e7 ebbcba e0def4 6e6a86 eb6f92 31748f f6c177 9ccfd8 c4a7e7 ebbcba e0def4 e0def4 191724 524f67 403d52"),
    ("Kanagawa", "16161d c34043 76946a c0a36e 7e9cd8 957fb8 6a9589 c8c093 727169 e82424 98bb6c e6c384 7fb4ca 938aa9 7aa89f dcd7ba dcd7ba 1f1f28 c8c093 2d4f67"),
    ("Everforest", "475258 e67e80 a7c080 dbbc7f 7fbbb3 d699b6 83c092 d3c6aa 475258 e67e80 a7c080 dbbc7f 7fbbb3 d699b6 83c092 d3c6aa d3c6aa 2d353b d3c6aa 543a48"),
    ("Solarized Dark", "073642 dc322f 859900 b58900 268bd2 d33682 2aa198 eee8d5 002b36 cb4b16 586e75 657b83 839496 6c71c4 93a1a1 fdf6e3 839496 002b36 839496 073642"),
    ("GitHub Light", "24292f cf222e 116329 4d2d00 0969da 8250df 1b7c83 6e7781 57606a a40e26 1a7f37 633c01 218bff a475f9 3192aa 8c959f 24292f ffffff 0969da b6d7ff"),
];
/// Встроенные темы и файлы *.conf в формате kitty из папки themes.
pub fn themes() -> Vec<Theme> {
    let mut v: Vec<Theme> = THEMES.iter().map(|(n, s)| {
        let c: Vec<u32> = s.split(' ').map(|h| u32::from_str_radix(h, 16).unwrap()).collect();
        Theme { name: n.to_string(), colors: c[..16].try_into().unwrap(), fg: c[16], bg: c[17], cursor: c[18], selection: c[19], own: false }
    }).collect();
    let mut own: Vec<_> = std::fs::read_dir(dir().join("themes")).into_iter().flatten().flatten().map(|e| e.path()).filter(|p| p.extension().is_some_and(|e| e == "conf")).collect();
    own.sort();
    for p in own {
        let Ok(t) = std::fs::read_to_string(&p) else { continue };
        let mut th = Theme { name: p.file_stem().unwrap_or_default().to_string_lossy().into(), own: true, ..v[5].clone() };
        th.read(&t);
        v.retain(|x| x.name != th.name);
        v.push(th);
    }
    v
}
/// Цвета темы по порядку: шестнадцать ANSI, затем эти.
const EXTRA: [&str; 4] = ["foreground", "background", "cursor", "selection_background"];
pub fn theme_path(name: &str) -> PathBuf { dir().join("themes").join(format!("{name}.conf")) }
/// Имя темы становится именем файла.
pub fn theme_name(s: &str) -> String { s.chars().filter(|c| !c.is_control() && !r#"<>:"/\|?*"#.contains(*c)).take(60).collect::<String>().split_whitespace().collect::<Vec<_>>().join(" ").trim_matches('.').trim().into() }
impl Theme {
    pub fn color(&mut self, k: usize) -> &mut u32 { match k { 0..16 => &mut self.colors[k], 16 => &mut self.fg, 17 => &mut self.bg, 18 => &mut self.cursor, _ => &mut self.selection } }
    fn key(k: usize) -> String { if k < 16 { format!("color{k}") } else { EXTRA[k - 16].into() } }
    /// Строки в формате kitty. Возвращает, сколько цветов нашлось.
    fn read(&mut self, text: &str) -> usize {
        let mut n = 0;
        for l in text.lines() {
            let mut w = l.split_whitespace();
            let (Some(key), Some(c)) = (w.next(), w.next().and_then(crate::term::parse_color)) else { continue };
            if let Some(k) = (0..20).find(|&k| Self::key(k) == key) { *self.color(k) = c; n += 1; }
        }
        n
    }
    /// Тема из буфера обмена: .conf от kitty или схема Windows Terminal (JSON).
    pub fn from_text(text: &str, base: &Theme) -> Option<Theme> {
        let mut t = Theme { name: String::new(), own: true, ..base.clone() };
        let n = if text.contains('{') {
            const WT: [&str; 20] = ["black", "red", "green", "yellow", "blue", "purple", "cyan", "white", "brightBlack", "brightRed", "brightGreen", "brightYellow", "brightBlue", "brightPurple", "brightCyan", "brightWhite", "foreground", "background", "cursorColor", "selectionBackground"];
            let q: Vec<&str> = text.split('"').collect();
            let mut n = 0;
            for i in (1..q.len().saturating_sub(2)).step_by(2) {
                if q[i + 1].trim() != ":" { continue; }
                if q[i] == "name" { t.name = theme_name(q[i + 2]); }
                if let (Some(k), Some(c)) = (WT.iter().position(|w| *w == q[i]), crate::term::parse_color(q[i + 2])) { *t.color(k) = c; n += 1; }
            }
            n
        } else {
            if let Some(l) = text.lines().find_map(|l| l.trim_start_matches(['#', ' ']).strip_prefix("name:")) { t.name = theme_name(l); }
            t.read(text)
        };
        (n >= 8).then_some(t)
    }
    /// Меняет в файле темы только свои строки, остальное не трогает.
    fn patch(&mut self, text: &str) -> String {
        let mut lines: Vec<String> = text.lines().map(String::from).collect();
        for k in (16..20).chain(0..16) {
            let (key, c) = (Self::key(k), *self.color(k));
            let w = |l: &String| { let mut w = l.split_whitespace(); (w.next() == Some(&key)).then(|| w.next().and_then(crate::term::parse_color)) };
            match lines.iter().rposition(|l| w(l).is_some()) {
                Some(i) => if w(&lines[i]) != Some(Some(c)) { lines[i] = format!("{key} #{c:06x}"); },
                None => lines.push(format!("{key} #{c:06x}")),
            }
        }
        lines.join("\n") + "\n"
    }
    pub fn save(&mut self) -> std::io::Result<()> {
        let p = theme_path(&self.name);
        std::fs::create_dir_all(p.parent().unwrap())?;
        let old = std::fs::read_to_string(&p).unwrap_or_default();
        let tmp = p.with_extension("tmp");
        std::fs::write(&tmp, self.patch(&old))?;
        std::fs::rename(tmp, p)
    }
    /// 256 цветов, затем текст, фон, курсор.
    pub fn table(&self) -> Vec<u32> {
        let mut v = self.colors.to_vec();
        let l = |i: u32| if i == 0 { 0 } else { 55 + 40 * i };
        for i in 0..216 { v.push(l(i / 36) << 16 | l(i / 6 % 6) << 8 | l(i % 6)); }
        for i in 0..24 { v.push((8 + 10 * i) * 0x10101); }
        v.extend([self.fg, self.bg, self.cursor]);
        v
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test] fn round_trip_keeps_comments() {
        let mut c = Config::default();
        c.opacity = 0.8;
        c.image = "C:\\a b\\x.png".into();
        c.shaders = vec!["crt.hlsl".into(), "q\"x".into()];
        let t = c.patch(TEMPLATE);
        let (r, bad) = Config::parse(&t);
        assert_eq!((&r, bad.len()), (&c, 0), "{t}");
        let mine = t.replace("[keys]", "# моё\n[keys]\n\"ctrl+shift+t\" = \"new_tab\"");
        c = Config::parse(&mine).0;
        c.opacity = 0.5;
        let t2 = c.patch(&mine);
        assert!(t2.contains("# моё") && t2.contains("opacity = 0.5"));
        assert_eq!(Config::parse(&t2).0, c);
    }
    #[test] fn theme_text() {
        let base = themes()[0].clone();
        let mut t = Theme { colors: std::array::from_fn(|i| i as u32 * 0x010203), fg: 0xabcdef, bg: 1, cursor: 2, selection: 3, ..base.clone() };
        let old = "# моя\nfont_size 12\nbackground #ffffff\ncolor1 red\n";
        let s = t.patch(old);
        assert!(s.starts_with("# моя\nfont_size 12\nbackground #000001\ncolor1 #010203\n"), "{s}");
        let r = Theme::from_text(&format!("## name: A/b: c\n{s}"), &base).unwrap();
        assert_eq!((r.name.as_str(), r.colors, r.fg, r.bg, r.cursor, r.selection), ("Ab c", t.colors, t.fg, t.bg, 2, 3));
        let wt = r##"{ "name": "Мята", "background": "#101010", "black": "#000000", "red": "#ff0000", "green": "#00ff00", "yellow": "#ffff00", "blue": "#0000ff", "purple":"#ff00ff", "cyan" : "#00ffff", "brightWhite": "#fefefe", "cursorColor": "#123456" }"##;
        let r = Theme::from_text(wt, &base).unwrap();
        assert_eq!((r.name.as_str(), r.bg, r.colors[5], r.colors[15], r.cursor, r.fg), ("Мята", 0x101010, 0xff00ff, 0xfefefe, 0x123456, base.fg));
        assert!(Theme::from_text("привет { \"a\": 1 }", &base).is_none() && Theme::from_text("", &base).is_none());
    }
    #[test] fn profiles_patch() {
        let p = |n: &str, c: &str, d: &str| Profile { name: n.into(), command: c.into(), dir: d.into() };
        let mut c = Config::default();
        c.profiles = vec![p("A", "\"C:\\a b\\x.exe\" -c \"it's\"", "C:\\"), p("Б", "wsl.exe", "")];
        let t = c.patch(TEMPLATE);
        assert_eq!(Config::parse(&t).0, c, "{t}");
        // Чужие комментарии и таблица после профилей остаются на месте
        let t = t.replace("[[profile]]\nname = \"Б\"", "# про Б\n[[profile]]\n# внутри\nname = \"Б\"") + "\n[keys]\n\"f1\" = \"settings\"\n";
        c = Config::parse(&t).0;
        c.profiles[1].dir = "D:\\q".into();
        c.profiles.push(p("В", "cmd.exe", ""));
        let t2 = c.patch(&t);
        assert_eq!(Config::parse(&t2).0, c, "{t2}");
        assert!(t2.contains("# про Б") && t2.contains("# внутри"));
        c.profiles.remove(0);
        let t3 = c.patch(&t2);
        assert_eq!(Config::parse(&t3).0, c, "{t3}");
        assert!(t3.contains("# внутри") && t3.contains("\"f1\""));
        c.profiles = vec![p("Г", "x", "y")];
        assert_eq!(Config::parse(&c.patch(&t3)).0, c);
        c.profiles.clear();
        assert_eq!(Config::parse(&c.patch(&t3)).0, c);
    }
    #[test] fn bad_lines() {
        let (c, bad) = Config::parse("opacity = 7\nfont_size = \"x\"\nblur = \"zzz\"\nfoo = 1\n[[profile]]\nname = \"A\"\ncommand = 'c:\\x'\n");
        assert_eq!((c.opacity, bad.len(), c.profiles[0].command.as_str()), (1.0, 3, "c:\\x"));
        assert_eq!(themes().iter().map(|t| t.table().len()).min(), Some(259));
    }
}
