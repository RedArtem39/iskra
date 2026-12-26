"""Посредник между Iskra и композитором: добавляет ext_background_effect_manager_v1 и записывает, что у него просят.
blur_proxy.py СОКЕТ_КОМПОЗИТОРА НОВЫЙ_СОКЕТ ЖУРНАЛ"""
import array, os, select, socket, struct, sys
real, mine, log = sys.argv[1:]
NAME, IFACE = 9999, b"ext_background_effect_manager_v1"
out = open(log, "w", buffering=1)
srv = socket.socket(socket.AF_UNIX); srv.bind(mine); srv.listen(4)
def pad(b): return struct.pack("<I", len(b) + 1) + b + b"\0" * (4 - len(b) % 4)
def msg(o, op, body): return struct.pack("<II", o, (len(body) + 8) << 16 | op) + body
def recv(s):
    d, anc, *_ = s.recvmsg(65536, socket.CMSG_SPACE(64 * 4)); f = array.array("i")
    for l, t, b in anc: f.frombytes(b[:len(b) - len(b) % 4])
    return d, list(f)
def send(s, d, f):
    if d: s.sendmsg([d], [(socket.SOL_SOCKET, socket.SCM_RIGHTS, array.array("i", f))] if f else [])
    for x in f: os.close(x)
def serve(c):
    s = socket.socket(socket.AF_UNIX); s.connect(real)
    kind, told, comp, a, b = {1: "display"}, set(), None, b"", b""
    while True:
        for r in select.select([c, s], [], [])[0]:
            d, f = recv(r)
            if not d: return
            if r is c:
                a += d; res = b""; extra = b""
                while len(a) >= 8:
                    o, x = struct.unpack("<II", a[:8]); n, op = x >> 16, x & 0xffff
                    if len(a) < n: break
                    m, a = a[:n], a[n:]; body = m[8:]; k = kind.get(o)
                    if k == "display" and op == 1: kind[struct.unpack("<I", body)[0]] = "registry"
                    elif k == "registry":
                        name, l = struct.unpack("<II", body[:8]); i = body[8:7 + l]; new = struct.unpack("<I", body[-4:])[0]
                        out.write(f"bind {i.decode()}\n")
                        if i == b"wl_compositor": comp = new; kind[new] = "comp"
                        if name == NAME:
                            # Композитору вместо нашего объекта достаётся пустая область: номера должны идти подряд
                            kind[new] = "manager"; m = msg(comp, 1, struct.pack("<I", new)); extra += msg(new, 0, struct.pack("<I", 1))
                    elif k == "comp" and op == 1: kind[struct.unpack("<I", body)[0]] = "region"
                    elif k == "region" and op == 1: out.write("add %d %d %d %d\n" % struct.unpack("<iiii", body))
                    elif k == "manager" and op == 1: new, surf = struct.unpack("<II", body); kind[new] = "effect"; out.write("effect\n"); m = msg(comp, 1, struct.pack("<I", new))
                    elif k == "effect" and op == 1: out.write("set %s\n" % ("region" if struct.unpack("<I", body)[0] else "none")); m = b""
                    elif k in ("effect", "manager") and op == 0: out.write(f"destroy {k}\n")
                    res += m
                send(s, res, f)
                if extra: c.sendall(extra)
            else:
                b += d; res = b""
                while len(b) >= 8:
                    o, x = struct.unpack("<II", b[:8]); n, op = x >> 16, x & 0xffff
                    if len(b) < n: break
                    m, b = b[:n], b[n:]
                    if kind.get(o) == "registry" and op == 0 and o not in told: told.add(o); res += msg(o, 0, struct.pack("<I", NAME) + pad(IFACE) + struct.pack("<I", 1))
                    if o == 1 and op == 1: kind.pop(struct.unpack("<I", m[8:12])[0], None)
                    res += m
                send(c, res, f)
while True:
    c, _ = srv.accept()
    if os.fork() == 0:
        try: serve(c)
        except OSError: pass
        os._exit(0)
    c.close()
