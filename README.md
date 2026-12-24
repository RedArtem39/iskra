# Iskra

Терминал для Windows на Rust: свой VT-парсер, рендер на D3D11 и DirectWrite, картинки, шейдеры, прозрачность и блюр.
Один exe, ставить ничего не нужно.

![Северное сияние](docs/aurora.png)

## Что умеет

- PowerShell, cmd, WSL, Git Bash, vim и всё остальное, что работает через ConPTY
- Вкладки в четырёх стилях, поиск, ссылки по Ctrl+клик, выделение с прокруткой
- Лигатуры, цветные эмодзи, CJK, своя отрисовка рамок и блоков
- Картинки: Sixel и протокол Kitty, `icat.exe` в комплекте
- Свои шейдеры: формат Windows Terminal (HLSL), Ghostty и Shadertoy (GLSL с `mainImage`)
- Прозрачность, dual Kawase, плавные курсор и прокрутка
- Настройки в окне, применяются сразу; то же самое лежит в `config.toml`

![Настройки](docs/settings.png)

## Сборка

Нужны Rust и MSVC.

```
cargo build --release
```

Готовое: `target/release/iskra.exe` и `icat.exe`.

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

Меняются в разделе `[keys]` файла `%APPDATA%\Iskra\config.toml`.
Если полоса вкладок скрыта, кнопки окна выезжают у правого верхнего края.

## Темы

Настройки, раздел «Цвета»: выбрать готовую, создать свою на основе текущей (карандаш на карточке открывает правку всех 20 цветов) или вставить из буфера.
Вставка понимает `.conf` от kitty и схему Windows Terminal в JSON. Свои темы лежат в `%APPDATA%\Iskra\themes` в формате kitty, туда можно просто положить файл.

## Профили

Настройки, раздел «Профили»: добавить свой, изменить, проверить кнопкой «Запустить», удалить, выбрать основной. PowerShell, cmd, Git Bash и дистрибутивы WSL находятся сами; карандаш у найденного делает его копию для правки.
В команде и папке работают переменные вида `%USERPROFILE%`. В файле это таблицы `[[profile]]` с полями `name`, `command`, `dir`.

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

Живой блюр того, что под окном, даёт [dwmx](https://github.com/RedArtem39/dwmx). Без него Iskra размывает обои сама.

## Известное

- `cat` из Git Bash портит картинку, отправленную одним большим куском. Через `icat`, Python и `dd bs=4096` она целая.
- Программы Git Bash выводят большой текст медленно, около 0,5 МБ/с. Python в том же терминале даёт 53 МБ/с.

## Проверка

- `cargo test --bin iskra`
- Без окна: `ISKRA_CONFIG_DIR=папка iskra.exe --script tests/s/mouse.txt`, команды описаны в `src/script.rs`. В части сценариев зашиты пути моей машины.
- Настоящее окно за краем экрана: `python tests/window.py target/release/iskra.exe`

## Чужое

`third_party/conpty`: Microsoft ConPTY 1.25, MIT, © Microsoft Corporation, вшит в exe.

## Лицензия

GPL-2.0-or-later: GNU GPL версии 2 или, по вашему выбору, любой более поздней. Текст в [LICENSE](LICENSE). © 2026 RedArtem39.
На `third_party/conpty` действует MIT.
