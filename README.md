# Iskra

Терминал для Windows и Linux на Rust: свой VT-парсер, рендер на видеокарте, картинки, шейдеры, прозрачность и блюр.
Один файл, ставить ничего не нужно.

![Северное сияние](docs/aurora.png)

## Что умеет

- Windows: PowerShell, cmd, WSL, Git Bash и всё остальное, что работает через ConPTY; рендер на D3D11 и DirectWrite
- Linux: любая оболочка, Wayland и X11; рендер на OpenGL 3.3 или ES 3.1
- Вкладки в четырёх стилях, поиск, ссылки по Ctrl+клик, выделение с прокруткой
- Лигатуры, цветные эмодзи, CJK, своя отрисовка рамок и блоков
- Картинки: Sixel и протокол Kitty, `icat` в комплекте
- Свои шейдеры: формат Windows Terminal (HLSL), Ghostty и Shadertoy (GLSL с `mainImage`)
- Прозрачность, dual Kawase, плавные курсор и прокрутка
- Настройки в окне, применяются сразу; то же самое лежит в `config.toml`

![Настройки](docs/settings.png)

## Сборка

```
cargo build --release
```

Готовое: `iskra` и `icat` в `target/release`. В Windows кроме Rust нужен MSVC, в Linux компилятор C (`gcc`).

Чтобы Iskra появилась в меню Linux:

```
install -Dm755 -t ~/.local/bin target/release/iskra target/release/icat
install -Dm644 -t ~/.local/share/applications assets/linux/iskra.desktop
install -Dm644 -t ~/.local/share/icons/hicolor/256x256/apps assets/linux/iskra.png
```

## Linux

- Для работы нужны `libEGL`, `libwayland-client`, `libwayland-egl`, `libxkbcommon` (под X11 ещё `libxkbcommon-x11`) и любой моноширинный шрифт. Они есть в любой системе с рабочим столом.
- Настройки в `~/.config/iskra`, шрифты можно класть в `~/.config/iskra/fonts`.
- Выделенное мышью вставляется средней кнопкой. Новая вкладка открывается в папке текущей.
- Команду запускает `sh`, запуск программы: `iskra -e htop -d 5`, запуск в папке: `iskra -d папка`.
- Блюр под окном делает композитор. Iskra просит о нём через `ext-background-effect-v1`, общий протокол Wayland; если композитор его не знает, остаются его собственные правила для окон или просто прозрачность.
- Шейдеры HLSL переводятся в GLSL на лету, поэтому один файл работает в обеих системах.
- Перетаскивание файлов в окно работает только под X11.

## Клавиши

| Клавиши | Действие |
|---|---|
| Ctrl+, | настройки |
| Ctrl+Shift+T / Ctrl+Shift+W | новая вкладка / закрыть |
| Ctrl+Tab, Ctrl+Alt+1…9 | переключение вкладок |
| Ctrl+Shift+F | поиск |
| Ctrl+C / Ctrl+V | копировать выделенное / вставить |
| Ctrl + / − / 0 | размер шрифта |
| F11 | полный экран |

Меняются в разделе `[keys]` файла `%APPDATA%\Iskra\config.toml`, в Linux `~/.config/iskra/config.toml`. Дальше пути для Windows, в Linux всё лежит так же.
Если полоса вкладок скрыта, кнопки окна выезжают у правого верхнего края.

## Темы

Настройки, раздел «Цвета»: выбрать готовую, создать свою на основе текущей (карандаш на карточке открывает правку всех 20 цветов) или вставить из буфера.
Вставка понимает `.conf` от kitty и схему Windows Terminal в JSON. Свои темы лежат в `%APPDATA%\Iskra\themes` в формате kitty, туда можно просто положить файл.

## Профили

Настройки, раздел «Профили»: добавить свой, изменить, проверить кнопкой «Запустить», удалить, выбрать основной. PowerShell, cmd, Git Bash и дистрибутивы WSL находятся сами; карандаш у найденного делает его копию для правки.
В Linux сами находятся оболочки из `/etc/shells`, первой идёт ваша.
В команде и папке работают переменные вида `%USERPROFILE%`, в Linux `~` и `$HOME`. В файле это таблицы `[[profile]]` с полями `name`, `command`, `dir`.

## Шейдеры

Лежат в `%APPDATA%\Iskra\shaders`. Включённый шейдер перечитывается после сохранения.
В комплекте: `crt`, `bloom`, `grain`, `cursor-spark`, `cursor-comet`, `cursor-ripple`, `mouse-trail`, `mouse-click`, `snow`, `rain-glass`, `aurora` (и `aurora-maple`, `-amber`, `-rose`, `-ice`), `vhs`, `phosphor`.

![Хвост за мышью](docs/mouse-trail.png)

Кроме обычных `iTime`, `iResolution`, `iChannel0`, в GLSL доступны:

- `iCurrentCursor`, `iPreviousCursor`, `iTimeCursorChange`, `iCurrentCursorColor`: текстовый курсор, как в Ghostty
- `iMouse`: как в Shadertoy, но ось Y идёт вниз, как у `fragCoord`
- `iMouseClicks[4]`: последние клики ЛКМ (x, y, время)
- `iMouseTrail[32]`: путь указателя (x, y, время, соединена ли с предыдущей точкой), последняя точка самая свежая

Текстуры, звук и несколько буферов из Shadertoy не поддерживаются.

## Блюр

В Windows живой блюр того, что под окном, даёт [dwmx](https://github.com/RedArtem39/dwmx). Без него Iskra размывает обои сама.

## Известное

- `cat` из Git Bash портит картинку, отправленную одним большим куском. Через `icat`, Python и `dd bs=4096` она целая.
- Программы Git Bash выводят большой текст медленно, около 0,5 МБ/с. Python в том же терминале даёт 53 МБ/с.

## Проверка

- `cargo test --bin iskra`
- Без окна: `ISKRA_CONFIG_DIR=папка iskra.exe --script tests/s/mouse.txt`, команды описаны в `src/script.rs`. В части сценариев зашиты пути моей машины.
- Linux: `tests/linux.sh` (тесты и сценарии), `tests/linux-window.sh` (окно в Sway без экрана), `tests/linux-x11.sh` (Xvfb)
- Windows, настоящее окно за краем экрана: `python tests/window.py target/release/iskra.exe`

## Чужое

`third_party/conpty`: Microsoft ConPTY 1.25, MIT, © Microsoft Corporation, вшит в exe.
`third_party/winit`: winit 0.30.13, Apache-2.0, без протоколов KDE. Правки описаны в `ISKRA.md` рядом.

## Лицензия

GPL-2.0-or-later: GNU GPL версии 2 или, по вашему выбору, любой более поздней. Текст в [LICENSE](LICENSE). © 2026 RedArtem39.
На `third_party/conpty` действует MIT, на `third_party/winit` Apache-2.0.
