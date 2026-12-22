#!/usr/bin/env bash
# Takes the pictures of hideTerm that the website, the guide and the README
# show: the app follows each scene below in a window of its own, and macOS
# hands over what that window looks like. See crates/hideterm-ui/src/pictures.rs
# for what a scene can do.
#
# Usage: scripts/pictures.sh [-o FOLDER] [SCENE...]
#   FOLDER: where they go; docs/assets when not given.
#   SCENE: only these; every one when not given.
#
# On a Mac, with nvim, tmux, python3 and cwebp. The windows show up while it
# runs: leave the mouse and the keyboard alone. Nothing of whoever runs it is
# in the pictures: the home folder, the settings and the repository in them
# are made here and removed at the end, and an open hideTerm is not touched.
set -euo pipefail

root=$(cd "$(dirname "$0")/.." && pwd)
out=$root/docs/assets
if [[ ${1:-} == -o ]]; then
    mkdir -p "$2"
    out=$(cd "$2" && pwd)
    shift 2
fi
only=" $* "

cargo build --quiet --manifest-path "$root/Cargo.toml" -p hideterm-ui --features pictures
hideterm=${CARGO_TARGET_DIR:-$root/target}/debug/hideterm

# A short path: sockets go in it.
work=$(mktemp -d /tmp/hideterm-pictures.XXXX)
home=$work/home
clean() {
    TMUX_TMPDIR=$work tmux kill-server 2>/dev/null || true
    # The last shells may still be writing their history.
    rm -rf "$work" 2>/dev/null || { sleep 2; rm -rf "$work"; }
}
trap clean EXIT

mkdir -p "$home/.config/hideterm" "$home/.config/nvim" "$home/bin" "$work/tmp"
git clone --quiet --no-hardlinks "$root" "$home/hideTerm"
git -C "$home/hideTerm" remote set-url origin https://github.com/youhide/hideTerm.git

git config --file "$home/.gitconfig" alias.lg \
    "log --graph --format='%C(yellow)%h%C(reset) %<(38,trunc)%s %C(cyan)%cs'"

cat > "$home/.zshrc" <<'RC'
PROMPT='%B%F{magenta}%1~%f%b %F{green}❯%f '
export CLICOLOR=1 EDITOR=nvim GIT_PAGER=cat
path=(~/bin $path)
unsetopt PROMPT_SP
RC
cat > "$home/.config/nvim/init.lua" <<'RC'
vim.o.termguicolors = false
vim.o.number = true
vim.o.wrap = false
vim.o.shortmess = vim.o.shortmess .. "I"
-- The theme's sixteen colors, by what they are for in Dracula.
for group, color in pairs({
    Comment = 8, SpecialComment = 8, LineNr = 8, Keyword = 5, Statement = 5, Operator = 5, Special = 5,
    Function = 2, Type = 6, Structure = 6, String = 3, Constant = 4, Number = 4,
    Identifier = 7, Delimiter = 7, StatusLine = 7,
}) do
    vim.api.nvim_set_hl(0, group, { ctermfg = color })
end
RC
cat > "$home/bin/imgcat" <<'RC'
#!/bin/sh
printf '\033]1337;File=inline=1;height=9:%s\a\n' "$(base64 < "$1")"
RC
# A wave in sixel, six rows of pixels at a time.
cat > "$home/bin/wave" <<'RC'
#!/usr/bin/env python3
import colorsys, math
width, height, colors = 1000, 180, 50
out = ["\033Pq"]
for c in range(colors):
    r, g, b = colorsys.hls_to_rgb(0.72 + c / colors * 0.6, 0.72, 0.9)
    out.append(f"#{c};2;{r * 100:.0f};{g * 100:.0f};{b * 100:.0f}")
top = [height / 2 - math.sin(x / 55) * math.sin(x / 318) * 80 for x in range(width)]
for band in range(0, height, 6):
    for c in range(colors):
        first, last = c * width // colors, (c + 1) * width // colors
        row = "".join(
            chr(63 + sum(1 << i for i in range(6) if abs(band + i - top[x]) < 4 or (band + i > top[x] and (band + i) % 4 == 0)))
            for x in range(first, last)
        )
        out.append(f"#{c}!{first}?{row}$" if first else f"#{c}{row}$")
    out.append("-")
print("".join(out) + "\033\\")
RC
cat > "$home/bin/colors" <<'RC'
#!/usr/bin/env python3
e = "\033["
print(f"{e}1mbold{e}0m  {e}2mdim{e}0m  {e}3mitalic{e}0m  {e}4munderline{e}0m  {e}4:3m{e}58:5:9mcurly{e}0m  {e}9mstrike{e}0m  {e}7m inverse {e}0m\n")
for base in (40, 100):
    print("".join(f"{e}{base + i}m        " for i in range(8)) + f"{e}0m")
print()
for row in range(3):
    print("".join(f"{e}48;5;{16 + row * 72 + i}m " for i in range(72)) + f"{e}0m")
print()
print("".join(f"{e}48;2;{255 - i * 3};{85 + i * 2};{200 + i // 2}m " for i in range(72)) + f"{e}0m\n")
print("┌──────────────┬──────────────┐\n│ box drawing  │ 日本語 テスト│\n├──────────────┼──────────────┤\n│ é ç ñ → ≠ ✓  │ 🚀 🎨 👩‍💻     │\n└──────────────┴──────────────┘")
RC
chmod +x "$home"/bin/*
cat > "$home/build.log" <<'LOG'
   Compiling hideterm-core v0.1.18
warning: unused variable: `column`
  --> crates/hideterm-core/src/grid.rs:214:13
   Compiling hideterm-mux v0.1.18
error: mismatched types
  --> crates/hideterm-mux/src/pty.rs:88:9
test wraps_long_lines ... ok
test keeps_the_cursor ... FAILED
LOG

# scene NAME [SETTINGS] < what happens; its picture is NAME.
scene() {
    local name=$1
    [[ $only == "  " || $only == *" $name "* ]] || return 0
    printf '%s\n' "${2:-theme = \"Dracula\"}" '[updates]' 'check = false' \
        '[sessions]' 'persistent = false' '[cursor]' 'blink = false' \
        > "$home/.config/hideterm/config.toml"
    rm -rf "$home/Library"
    # Everything had time to end by then, and the tab its name again.
    { cat; echo "wait 1500"; echo "shot $work/$name.png"; } > "$work/scene"
    (cd "$home" && env -i HOME="$home" TMPDIR="$work/tmp" TMUX_TMPDIR="$work" \
        PATH="$PATH" SHELL=/bin/zsh USER=hideterm LOGNAME=hideterm LANG=en_US.UTF-8 \
        CARGO_HOME="${CARGO_HOME:-$HOME/.cargo}" RUSTUP_HOME="${RUSTUP_HOME:-$HOME/.rustup}" \
        CARGO_TARGET_DIR="$work/target" HIDETERM_SCENE="$work/scene" "$hideterm")
    # Without loss: text and flat colors are smaller that way, too.
    cwebp -quiet -lossless -z 9 "$work/$name.png" -o "$out/$name.webp"
    echo "$out/$name.webp"
    # What chats show for a link to the website: some take no WebP.
    [[ $name != screenshot ]] ||
        sips --resampleWidth 1200 "$work/$name.png" --out "$out/$name.png" >/dev/null
}

window='wait 1500
size 1120 700
wait 400
run cd hideTerm
wait 300
key cmd-t
wait 1200
run python3 -m http.server --bind 127.0.0.1 --directory site 8642
wait 600
key cmd-t
wait 1200
run cd docs
wait 500
key cmd-1
wait 400
run nvim +320 crates/hideterm-core/src/grid.rs
wait 1200
key cmd-d
wait 1200
run git lg -12 v0.1.18
wait 500
key cmd-shift-d
wait 1200
run git diff --stat=60 v0.1.17 v0.1.18 crates
wait 1500
key cmd-alt-left
wait 1500'
scene screenshot <<< "$window"
scene screenshot-light 'theme = "Alucard"' <<< "$window"

scene command-blocks <<'S'
wait 1500
size 830 400
wait 400
run cd hideTerm; clear
wait 500
run git log --oneline -4 v0.1.18
wait 600
run make release
wait 2500
run ls crates
wait 800
move 300 150
wait 600
S

scene shell-integration <<'S'
wait 1500
size 830 400
wait 400
run cd hideTerm; clear
wait 500
run git status --short --branch
wait 600
run grep -c fn crates/hideterm-core/src/grid.rs
wait 500
run cat NOTES.md
wait 500
run ls assets
wait 800
S

scene command-palette <<'S'
wait 1500
size 900 560
wait 400
run cd hideTerm; clear
wait 500
run git lg -16 v0.1.18
wait 500
key cmd-shift-p
wait 300
type theme
wait 500
S

scene context-menu <<'S'
wait 1500
size 900 560
wait 400
run cd hideTerm; clear
wait 500
run git remote -v
wait 500
rightclick 200 85
wait 500
S

scene quick-select <<'S'
wait 1500
size 900 460
wait 400
run cd hideTerm; clear
wait 500
run git log --oneline -6 v0.1.18
wait 500
run git remote -v
wait 500
run grep -rn "0x1b" crates/hideterm-core/src | head -5
wait 500
key cmd-shift-space
wait 500
S

scene open-file 'theme = "Dracula"
terminal = { command_blocks = false }' <<'S'
wait 1500
size 830 400
wait 400
run cd hideTerm; clear
wait 500
run grep -rn "pub struct" crates/hideterm-mux/src | head -9
wait 600
move 200 130 cmd
wait 500
S

scene images <<'S'
wait 1500
size 830 560
wait 400
run cd hideTerm; clear
wait 500
run imgcat assets/icons/hideterm.png
wait 2500
run wave
wait 2500
S

scene colors <<'S'
wait 1500
size 830 480
wait 400
run clear
wait 400
run colors
wait 2500
S

scene triggers 'theme = "Dracula"
[[triggers]]
regex = "\\b(error|FAILED)\\b"
action = "highlight"
foreground = "#282a36"
background = "#ff5555"
[[triggers]]
regex = "\\bwarning\\b.*"
action = "highlight"
foreground = "#f1fa8c"' <<'S'
wait 1500
size 830 400
wait 400
run cd hideTerm; clear
wait 500
run cat ~/build.log
wait 800
S

scene instant-replay <<'S'
wait 1500
size 900 560
wait 400
run cd hideTerm; clear
wait 600
run git lg -9 v0.1.18
wait 1500
run ls crates
wait 1500
run git status
wait 3000
run clear
wait 1500
key cmd-alt-b
wait 500
key shift-left
wait 700
S

scene tmux <<'S'
wait 1500
size 900 560
wait 400
run cd hideTerm; clear
wait 500
run tmux -CC
wait 2500
run nvim README.md
wait 1200
key cmd-t
wait 1500
run git show --stat=48 --format=%s bd4fa73
wait 700
key cmd-d
wait 1500
run ls crates
wait 1200
S

scene settings <<'S'
wait 1500
settings
wait 1200
S

scene settings-text <<'S'
wait 1500
settings
wait 800
click 90 127
wait 1200
S
