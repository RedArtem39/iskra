# Iskra
Терминал для Windows на Rust: свой VT-парсер, рендер D3D11/DirectWrite, ConPTY 1.25 от Microsoft вшит в exe.
- Сборка: `cargo build --release`, готовое в `target/release/iskra.exe` и `icat.exe`.
- Настройки: Ctrl+, или `%APPDATA%\Iskra\config.toml`; там же папки `shaders` (HLSL Windows Terminal, GLSL с mainImage) и `themes` (*.conf от kitty).
- Проверка без окна: `ISKRA_CONFIG_DIR=папка iskra.exe --script сценарий.txt` (команды в `src/script.rs`).

Известное: `cat` из Git Bash портит картинку, отправленную одним большим куском; через `icat`, Python и `dd bs=4096` она целая.
