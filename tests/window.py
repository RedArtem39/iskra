"""Настоящее окно за краем экрана: ввод, размер, простой, закрытие. Фокус и мышь пользователя не трогает."""
import ctypes as C, ctypes.wintypes as W, os, subprocess, sys, time, tempfile, shutil
u=C.WinDLL('user32',use_last_error=True); k=C.WinDLL('kernel32')
u.SetProcessDpiAwarenessContext(C.c_void_p(-4))
u.PostMessageW.argtypes=[W.HWND,W.UINT,W.WPARAM,W.LPARAM]; u.SendMessageW.argtypes=[W.HWND,W.UINT,W.WPARAM,W.LPARAM]; u.SendMessageW.restype=C.c_ssize_t
u.VkKeyScanW.argtypes=[W.WCHAR]
exe=os.path.abspath(sys.argv[1]); tmp=tempfile.mkdtemp(); out=os.path.join(tmp,'o.txt')
if len(sys.argv)>2: open(os.path.join(tmp,'config.toml'),'w').write(sys.argv[2])
fg=u.GetForegroundWindow()
t=time.time(); p=subprocess.Popen([exe,'-d',tmp,'-e','cmd.exe','/q','/k','prompt $G'],env={**os.environ,'ISKRA_TEST_WINDOW':'1','ISKRA_CONFIG_DIR':tmp})
h=None
@C.WINFUNCTYPE(W.BOOL,W.HWND,W.LPARAM)
def cb(w,_):
    global h; pid=W.DWORD(); u.GetWindowThreadProcessId(w,C.byref(pid)); n=C.create_unicode_buffer(64); u.GetClassNameW(w,n,64)
    if pid.value==p.pid and n.value=='Iskra' and u.IsWindowVisible(w): h=w
    return True
while not h and time.time()-t<10: u.EnumWindows(cb,0); time.sleep(.005)
print(f'окно за {time.time()-t:.3f} с'); assert h
def key(vk): 
    sc=u.MapVirtualKeyW(vk,0)<<16
    u.PostMessageW(h,0x100,vk,1|sc); u.PostMessageW(h,0x101,vk,1|sc|0xC0000000)
def typ(s):
    for c in s: u.PostMessageW(h,0x102,ord(c),1)
    time.sleep(.15)
def ok(n,c): print(('ок      ' if c else 'ОШИБКА  ')+n); ok.f|=not c
ok.f=False
def wait(f,s=8):
    e=time.time()+s
    while time.time()<e:
        if f(): return True
        time.sleep(.05)
    return False
read=lambda: open(out,'rb').read().decode('cp866','replace') if os.path.exists(out) else ''
time.sleep(.8); u.PostMessageW(h,7,0,0)
typ('chcp 65001>nul'); key(13); time.sleep(.5)
typ('echo a')
for c in '1223': key(ord(c))
time.sleep(.2); typ('b >o.txt'); key(13)
wait(lambda:'a1223b' in read(),4); ok('клавиши доходят: '+repr(read()),'a1223b' in read())
typ('echo Привіт ґ>o.txt'); key(13)
ok('кириллица',wait(lambda:'Привіт ґ' in (open(out,'rb').read().decode('utf8','replace') if os.path.exists(out) else '')))
def size():
    typ('mode con>o.txt'); key(13); wait(lambda: 'CON' in read(),4); time.sleep(.3); return [int(x) for x in read().replace(':',' ').split() if x.isdigit()][:2]
a=size(); r=W.RECT(); u.GetWindowRect(h,C.byref(r))
for i in range(20): u.SetWindowPos(h,0,0,0,r.right-r.left-15*i,r.bottom-r.top-8*i,0x16); time.sleep(.01)
time.sleep(.5); b=size(); ok(f'размер {a} -> {b}',b[0]<a[0] and b[1]<a[1])
cr=W.RECT(); u.GetClientRect(h,C.byref(cr)); pt=lambda x,y:(((-9000+y)&0xffff)<<16)|((-9000+x)&0xffff)
wr=W.RECT(); u.GetWindowRect(h,C.byref(wr)); mid=(wr.right-wr.left)//2
hit=lambda x,y:u.SendMessageW(h,0x84,0,pt(x,y))
bare=len(sys.argv)>2 and 'never' in sys.argv[2]
if bare:
    g=[hit(x,18) for x in (12,20,30,60,mid,cr.right-120,cr.right-70,cr.right-20)]+[hit(mid,1),hit(1,300)]
    ok(f'без полосы первая строка вся наша {g}',g==[1]*8+[12,10])
    ok(f'поле над текстом тоже текст {hit(mid,5)}',hit(mid,5)==1)
    u.PostMessageW(h,0x200,0,(5<<16)|(cr.right-60)); time.sleep(.5)
    z=[hit(cr.right-x,20) for x in (145,110,66,25)]; ok(f'панелька у края: ручка, свернуть, развернуть, закрыть {z}',z==[2,1,9,1])
    u.PostMessageW(h,0x200,0,(200<<16)|100); time.sleep(.5); ok('панелька ушла',hit(cr.right-66,20)==1)
    ok('системных кнопок нет',not u.GetWindowLongW(h,-16)&0x80000)
else: g=[hit(mid,20),hit(cr.right+8-46-20,20),hit(mid,1),hit(mid,300),hit(1,300)]
if not bare: ok(f'зоны окна {g}',g==[2,9,12,1,10])
class FT(C.Structure): _fields_=[('l',W.DWORD),('h',W.DWORD)]
def cpu():
    v=[FT() for _ in range(4)]; k.GetProcessTimes(W.HANDLE(int(p._handle)),*[C.byref(x) for x in v]); return sum((x.h<<32|x.l)/1e7 for x in v[2:])
time.sleep(1); c=cpu(); time.sleep(4); print(f'процессор в покое {(cpu()-c)/4*100:.2f}% ядра')
class M(C.Structure): _fields_=[('cb',W.DWORD),('pf',W.DWORD)]+[(f'a{i}',C.c_size_t) for i in range(9)]
m=M(); m.cb=C.sizeof(m); C.WinDLL('psapi').GetProcessMemoryInfo(W.HANDLE(int(p._handle)),C.byref(m),m.cb); print(f'память {m.a1/2**20:.0f} МБ рабочая, {m.a8/2**20:.0f} МБ своя')
ok('фокус пользователя не тронут',u.GetForegroundWindow()!=h)
typ('exit'); key(13)
ok('exit закрывает окно',wait(lambda:p.poll() is not None)); ok(f'код выхода {p.poll()}',p.poll()==0)
if p.poll() is None: p.kill()
shutil.rmtree(tmp,ignore_errors=True); sys.exit(ok.f)
