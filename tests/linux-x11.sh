#!/bin/bash
# То же окно под X11: Xvfb и xdotool из системы или из ~/iskra-test/root.
cd "$(dirname "$0")/.."
R=$HOME/iskra-test/root; B=${BIN:-${CARGO_TARGET_DIR:-$HOME/iskra-target}/debug/iskra}
d=$(mktemp -d); mkdir -p $d/cfg out; [ -d ~/iskra-test/fonts ] && ln -s ~/iskra-test/fonts $d/cfg/fonts
if [ -d $R ]; then export PATH=$R/usr/bin:$PATH LD_LIBRARY_PATH=$R/usr/lib/x86_64-linux-gnu; fi
unset WAYLAND_DISPLAY WAYLAND_SOCKET; export LIBGL_ALWAYS_SOFTWARE=1 ISKRA_CONFIG_DIR=$d/cfg PS1='> ' DISPLAY=:97
# Xvfb ищет xkbcomp только в /usr/bin: распакованный подкладываем в своём пространстве имён
xs=(); [ -x /usr/bin/xkbcomp ] || xs=(unshare -Urm sh -c 'mount -t overlay overlay -o lowerdir=$0:/usr/bin /usr/bin && exec "$@"' $R/usr/bin)
"${xs[@]}" Xvfb :97 -screen 0 1280x800x24 -nolisten tcp > $d/x.log 2>&1 & x=$!
trap 'kill $app $x 2>/dev/null; wait 2>/dev/null; rm -r $d' EXIT
sleep 1.5; kill -0 $x || { cat $d/x.log; exit 1; }
bad=0; ok() { if [ "$2" = "$3" ]; then echo "да  $1"; else echo "НЕТ $1: ждали «$3», получили «$2»"; bad=1; fi; }
$B -d /usr -e "/bin/sh -i" 2> $d/err & app=$!
for i in $(seq 100); do w=$(xdotool search --name '/bin/sh' 2>/dev/null | head -1); [ -n "$w" ] && break; sleep .05; done
[ -n "$w" ] || { cat $d/err; exit 1; }
xdotool windowfocus $w; sleep .4
xdotool type "pwd > $d/a"; xdotool key Return; sleep .4; ok "ввод и папка" "$(cat $d/a)" /usr
xdotool type "echo COPYME"; xdotool key Return; sleep .3; xdotool key ctrl+shift+a; xdotool key ctrl+shift+c; sleep .2
xdotool type "cat > $d/b"; xdotool key Return; xdotool key ctrl+shift+v; sleep .3; xdotool key Return; xdotool key Return; xdotool key ctrl+d; sleep .4
ok "копия и вставка" "$(grep -c '^COPYME$' $d/b)" 1
xdotool windowsize $w 700 400; sleep .5; xdotool type "stty size > $d/c"; xdotool key Return; sleep .4; ok "размер" "$(cat $d/c)" "18 75"
xdotool type exit; xdotool key Return; sleep 1.5; kill -0 $app 2>/dev/null; ok "закрывается" $? 1
wait $app; ok "код выхода" $? 0
grep -v 'libEGL warn' $d/err | head; exit $bad
