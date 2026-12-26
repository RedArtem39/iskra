#!/bin/bash
# Проверки под Linux без root и без экрана: модульные тесты на OpenGL и на GLES.
export RUSTUP_HOME=${RUSTUP_HOME:-$HOME/.rustup} PATH=$HOME/.cargo/bin:$PATH CARGO_TARGET_DIR=${CARGO_TARGET_DIR:-$HOME/iskra-target} LIBGL_ALWAYS_SOFTWARE=1
F=${FONTS:-$HOME/iskra-test/fonts} # необязательная папка со шрифтами для эмодзи и CJK
cd "$(dirname "$0")/.."
d=$(mktemp -d)
cargo test --no-run --bin iskra > $d/build 2>&1 && cargo build >> $d/build 2>&1 || { cat $d/build; exit 1; }
grep -A5 '^warning' $d/build
T=$(sed -n 's/.*Executable.*(\(.*\))/\1/p' $d/build)
timeout 100 "$T" > $d/gl 2>&1 & a=$!
ISKRA_GLES=1 timeout 100 "$T" gfx > $d/es 2>&1 & b=$!
wait $a; r=$?; wait $b; q=$?
# Сценарии те же, что в Windows, только программы здешние
export ISKRA_USR=/usr ISKRA_CONFIG_DIR=$d/cfg PS1='>' ENV= HOME=$d/home; mkdir -p $HOME $d/usr out
one() {
    sed -E -e 's#^run C:.*cmd\.exe.*#run env PS1=\\> /bin/sh -i#' -e 's#"C:\\Program Files\\Git\\bin\\bash.exe"#/bin/bash#' -e "s#/c/Users/User/Desktop/Iskra#$PWD#g" -e 's%^type for /l .i in .1,1,([0-9]+).*%type for i in $(seq \1); do echo line$i; done%' -e 's#Consolas#DejaVu Sans Mono#' -e 's#vim -u#vim.tiny -u#; s# out/# out/l-#' "$1" > $d/$2.txt
    mkdir -p $d/cfg-$2; [ -d "$F" ] && ln -s "$F" $d/cfg-$2/fonts
    ISKRA_CONFIG_DIR=$d/cfg-$2 timeout 80 "$CARGO_TARGET_DIR/debug/iskra" --script $d/$2.txt > $d/$2.log 2>&1; echo "== $2: код $?"; tail -c 2500 $d/$2.log
}
for f in ${S:-bare input misc mouse panel paste-field profiles shaders theme vim}; do t=tests/s/linux/$f.txt; [ -f $t ] || t=tests/s/$f.txt; one $t $f > $d/$f.out & l="$l $!"; [ $(jobs -r | wc -l) -ge 6 ] && wait -n; done; wait $l
echo "== OpenGL"; grep -v '\.\.\. ok$' $d/gl; echo "== GLES"; grep -v '\.\.\. ok$' $d/es
for f in ${S:-bare input misc mouse panel paste-field profiles shaders theme vim}; do cat $d/$f.out; done
rm -r $d; exit $((r | q))
