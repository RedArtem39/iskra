#!/bin/bash
# Настоящее окно в композиторе без экрана. Нужны sway, grim, wtype, wl-clipboard, python3: из системы или распакованные в ~/iskra-test/root.
cd "$(dirname "$0")/.."
R=$HOME/iskra-test/root; B=${BIN:-${CARGO_TARGET_DIR:-$HOME/iskra-target}/debug/iskra}
d=$(mktemp -d); mkdir -p $d/run $d/cfg out; chmod 700 $d/run
[ -d ~/iskra-test/fonts ] && ln -s ~/iskra-test/fonts $d/cfg/fonts
if [ -d $R ]; then export PATH=$R/usr/bin:$PATH LD_LIBRARY_PATH=$R/usr/lib/x86_64-linux-gnu:$R/usr/lib/x86_64-linux-gnu/libproxy; fi
unset DISPLAY WAYLAND_DISPLAY
export XDG_RUNTIME_DIR=$d/run WLR_BACKENDS=headless WLR_RENDERER=${WLR_RENDERER:-pixman} WLR_LIBINPUT_NO_DEVICES=1 LIBGL_ALWAYS_SOFTWARE=1 ISKRA_CONFIG_DIR=$d/cfg PS1='> '
cat > $d/sway <<C
xwayland disable
output HEADLESS-1 resolution 1280x800
output HEADLESS-1 bg #3050a0 solid_color
default_border none
focus_follows_mouse no
C
sway -c $d/sway > $d/sway.log 2>&1 & sw=$!
trap 'kill $app $kb $px $sw 2>/dev/null; wait 2>/dev/null; rm -r $d' EXIT
for i in $(seq 50); do s=$(ls $d/run/wayland-? 2>/dev/null | head -1); [ -n "$s" ] && break; sleep .1; done
[ -n "$s" ] || { tail -20 $d/sway.log; exit 1; }
export WAYLAND_DISPLAY=$(basename $s) SWAYSOCK=$(ls $d/run/sway-ipc* | head -1)
bad=0; ok() { if [ "$2" = "$3" ]; then echo "да  $1"; else echo "НЕТ $1: ждали «$3», получили «$2»"; bad=1; fi; }
has() { for i in $(seq 40); do grep -qF -- "$1" $d/$2 2>/dev/null && { echo да; return; }; sleep .1; done; echo нет; }
# Клавиатура у wtype каждый раз новая: композитору нужно время её представить
keys() { wtype -s 120 "$@"; }
shot() { grim out/w-$1.png; }
t0=$(date +%s%N)
python3 tests/blur_proxy.py $s $d/run/proxy $d/blur & px=$!
for i in $(seq 50); do [ -S $d/run/proxy ] && break; sleep .05; done
WAYLAND_DISPLAY=proxy $B -e "/bin/sh -i" 2> $d/err & app=$!
for i in $(seq 300); do swaymsg -t get_tree | grep -q '"app_id": "iskra"' && break; sleep .05; done
echo "окно за $((($(date +%s%N) - t0) / 1000000)) мс"
# Одна клавиатура есть всегда, как в жизни: без неё композитор снимает фокус и не отдаёт буфер
wtype -s 600000 -k Shift_L & kb=$!
sleep 1; shot start
keys "stty size > $d/size; pwd > $d/a"; keys -k Return
ok "ввод доходит до оболочки" "$(has / a)" да
echo "сетка: $(cat $d/size)"
keys "echo привіт-ґ > $d/b"; keys -k Return; ok "кириллица" "$(has привіт-ґ b)" да
keys "sleep 50"; keys -k Return; sleep .3; keys -M ctrl c -m ctrl; sleep .2; keys "echo жив > $d/c"; keys -k Return; ok "Ctrl+C" "$(has жив c)" да
printf 'echo из-буфера > %s' $d/e | wl-copy; sleep .5; keys -M ctrl -M shift v -m shift -m ctrl; sleep .3; keys -k Return; ok "вставка" "$(has из-буфера e)" да
keys "echo COPYME"; keys -k Return; sleep .3
keys -M ctrl -M shift a -m shift -m ctrl; keys -M ctrl -M shift c -m shift -m ctrl -s 300
ok "копирование" "$(wl-paste -n | grep -c '^COPYME$')" 1
keys -M ctrl , -m ctrl; sleep .7; shot settings; keys -k Escape; sleep .4
swaymsg output HEADLESS-1 scale 1.5 > /dev/null; sleep .6; shot scale
keys "stty size > $d/size2"; keys -k Return; sleep .4; echo "сетка при 1.5: $(cat $d/size2)"
swaymsg output HEADLESS-1 scale 1 > /dev/null
swaymsg '[app_id="iskra"] floating enable' > /dev/null; sleep .5
for z in "900 500" "400 300" "700 400"; do swaymsg "[app_id=\"iskra\"] resize set $z, move position 100 100" > /dev/null; sleep .4; ok "размер $z" "$(swaymsg -t get_tree | grep -B40 '"app_id": "iskra"' | tr -d ' \n' | grep -oE '"rect":\{"x":100,"y":100,"width":[0-9]+,"height":[0-9]+' | tail -1 | grep -oE '[0-9]+,"height":[0-9]+' | sed 's/,"height":/ /')" "$z"; done
shot float
keys "stty size > $d/size3"; keys -k Return; sleep .4; ok "сетка 700x400" "$(cat $d/size3)" "18 75"
# Мышь: двойной щелчок по слову, средняя вставляет, протяжка выделяет, двойной по полосе разворачивает
mkfifo $d/m; python3 tests/pointer.py < $d/m 2> $d/m.err & exec 9> $d/m
m() { printf '%s\n' "$@" >&9; }
m "move 130 290" "wait 200"; sleep .3
m "down 0" "up 0" "down 0" "up 0"; sleep .5; shot select; ok "второй буфер" "$(wl-paste -p -n)" COPYME
keys "echo "; m "move 300 420" "down 2" "up 2"; sleep .5; keys " > $d/f"; keys -k Return; ok "средняя кнопка" "$(has COPYME f)" да
m "move 129 271" "down 0" "move 160 271" "move 200 271" "up 0"; sleep .5; ok "протяжка" "$(wl-paste -p -n)" "echo COP"
keys -M ctrl u -m ctrl; m "move 550 120" "down 0" "up 0" "down 0" "up 0"; sleep .6
swaymsg '[app_id="iskra"] floating enable, resize set 700 400, move position 100 100' > /dev/null; sleep .4
m "move 350 120" "down 0" "up 0"; sleep .7; shot tabs; m "move 430 120" "down 2" "up 2"; sleep .5
cat $d/m.err
sed -i 's/^corner_radius.*//; 1i corner_radius = 24\nborder_color = "#89b4fa"\nshaders = ["aurora.hlsl", "cursor-comet.glsl"]' $d/cfg/config.toml 2>/dev/null || printf 'corner_radius = 24\nborder_color = "#89b4fa"\nshaders = ["aurora.hlsl", "cursor-comet.glsl"]\n' > $d/cfg/config.toml
sleep 2.5; shot shaders; ok "блюр по форме окна" "$(tail -50 $d/blur | grep -cE "^(add 0 24 700 352|add [0-9]+ 0 [0-9]+ 1|set region)$")" 3
printf 'corner_radius = -1\nblur = "off"\n' > $d/cfg/config.toml; sleep 2
ok "блюр выключается" "$(tail -1 $d/blur)" "set none"
a=($(awk '{print $14+$15}' /proc/$app/stat)); sleep 3; b=$(awk '{print $14+$15}' /proc/$app/stat); echo "процессор в покое: $(((b - a) / 3))%, память $(($(awk '/VmRSS/{print $2}' /proc/$app/status) / 1024)) МБ"
keys "exit"; keys -k Return; exec 9>&-
for i in $(seq 30); do kill -0 $app 2>/dev/null || break; sleep .1; done
kill -0 $app 2>/dev/null; ok "закрывается вместе с оболочкой" $? 1
wait $app; ok "код выхода" $? 0
ok "протоколов KDE нет" "$(grep -ciE 'kde|kwin' $d/blur)$(grep -aciE 'org_kde|kwin_' $B)" 00
grep -v 'libEGL warn' $d/err | head -20
exit $bad
