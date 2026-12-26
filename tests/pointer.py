"""Мышь для tests/linux-window.sh: одна на весь прогон, как настоящая. Строки из stdin: move X Y | down N | up N | wheel N | wait МС."""
import os, socket, struct, sys, time
s = socket.socket(socket.AF_UNIX); s.connect(os.path.join(os.environ["XDG_RUNTIME_DIR"], os.environ["WAYLAND_DISPLAY"]))
def req(obj, op, body=b""): s.sendall(struct.pack("<II", obj, (len(body) + 8) << 16 | op) + body)
def text(t): b = t.encode() + b"\0"; return struct.pack("<I", len(b)) + b + b"\0" * (-len(b) % 4)
req(1, 1, struct.pack("<I", 2)); req(1, 0, struct.pack("<I", 3))  # get_registry, sync
buf, found, done = b"", {}, False
while not done:
    buf += s.recv(65536)
    while len(buf) >= 8:
        o, x = struct.unpack("<II", buf[:8]); n = x >> 16
        if len(buf) < n: break
        b, buf = buf[8:n], buf[n:]
        if o == 2 and x & 0xffff == 0: name, l = struct.unpack("<II", b[:8]); found[b[8:7 + l].decode()] = name
        elif o == 3: done = True
def bind(iface, new): req(2, 0, struct.pack("<I", found[iface]) + text(iface) + struct.pack("<II", 1, new))
bind("wl_seat", 4); bind("zwlr_virtual_pointer_manager_v1", 5)
req(5, 0, struct.pack("<II", 4, 6))
W, H = 1280, 800
t = lambda: int(time.monotonic() * 1000) & 0xffffffff
for line in sys.stdin:
    c, *a = line.split(); a = [int(v) for v in a]
    if c == "move": req(6, 1, struct.pack("<IIIII", t(), a[0], a[1], W, H))
    elif c in ("down", "up"): req(6, 2, struct.pack("<III", t(), 0x110 + a[0], c == "down"))
    elif c == "wheel": req(6, 5, struct.pack("<I", 0)); req(6, 7, struct.pack("<IIii", t(), 0, a[0] * 15 * 256, a[0]))
    elif c == "wait": time.sleep(a[0] / 1000); continue
    req(6, 4); time.sleep(.03)
