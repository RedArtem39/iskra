# Iskra
Терминал для Windows на Rust: свой VT-парсер, рендер D3D11/DirectWrite, ConPTY 1.25 от Microsoft вшит в exe.
- Сборка: `cargo build --release`, готовое в `target/release/iskra.exe` и `icat.exe`.
- Настройки: Ctrl+, или `%APPDATA%\Iskra\config.toml`; там же папки `shaders` (HLSL Windows Terminal, GLSL с mainImage) и `themes` (*.conf от kitty).
- Проверка без окна: `ISKRA_CONFIG_DIR=папка iskra.exe --script сценарий.txt` (команды в `src/script.rs`).

Известное: `cat` из Git Bash портит картинку, отправленную одним большим куском; через `icat`, Python и `dd bs=4096` она целая.

Скорость (замер 23.12.2026): разбор 108 МБ/с, через ConPTY 53 МБ/с. Программы Git Bash пишут в консоль сами медленно, около 0,5 МБ/с.
Сценарии лежат в `tests/s`, проверка настоящего окна: `python tests/window.py target/release/iskra.exe` (окно за краем экрана, фокус не трогает).

Мышь в GLSL-шейдерах: `iMouse` как в Shadertoy (но ось Y вниз, как у `fragCoord`), `iMouseClicks[4]` (x, y, время клика ЛКМ), `iMouseTrail[32]` (x, y, время, соединена ли с предыдущей точкой; последняя самая свежая). Примеры: `mouse-trail.glsl`, `mouse-click.glsl`.
