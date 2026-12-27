"""Essai réel : l'écran passe en QWERTY puis revient, sans mélanger les mesures.

Usage : python disposition.py <declic.exe compilé avec --features essai> <dossier temporaire>
Sans option : aucune touche simulée. Avec --frappe, tape dans une fenêtre de test qui passe de l'AZERTY au QWERTY :
prévenir la personne devant le PC. Seule la fenêtre de test change de disposition ; l'américain est retiré à la fin s'il n'y était pas.
"""
import atexit, ctypes, os, pathlib, shutil, sqlite3, subprocess, sys, time
import win32api, win32con, win32gui, win32process, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "disposition"
shutil.rmtree(tmp, ignore_errors=True); tmp.mkdir(parents=True); failed = []
user = ctypes.windll.user32; user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
user.LoadKeyboardLayoutW.restype = user.GetKeyboardLayout.restype = ctypes.c_void_p
user.UnloadKeyboardLayout.argtypes = [ctypes.c_void_p]; user.GetKeyboardLayout.argtypes = [ctypes.c_uint]

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, detail, flush=True)

def wait(f, seconds=5):
    end = time.time() + seconds
    while time.time() < end and not f(): time.sleep(.05)
    return f()

def shot(name):
    _, _, w, hh = win32gui.GetClientRect(h); dc = win32gui.GetDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); b = win32ui.CreateBitmap()
    b.CreateCompatibleBitmap(a, w, hh); m.SelectObject(b); user.PrintWindow(h, m.GetSafeHdc(), 3)
    Image.frombuffer("RGB", (w, hh), b.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(tmp / f"{name}.png")
    win32gui.DeleteObject(b.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)

def rows(sql):
    c = sqlite3.connect(tmp / "journal.db"); r = c.execute(sql).fetchall(); c.close(); return r

def request(window, k):
    t = win32process.GetWindowThreadProcessId(window)[0]
    win32gui.PostMessage(window, win32con.WM_INPUTLANGCHANGEREQUEST, 0, k); ok = wait(lambda: user.GetKeyboardLayout(t) == k); time.sleep(.5); return ok

mine = user.GetKeyboardLayout(0); buffer = (ctypes.c_void_p * 64)(); before = list(buffer[:user.GetKeyboardLayoutList(64, buffer)])
us = user.LoadKeyboardLayoutW("00000409", 0x80)  # KLF_NOTELLSHELL
if us not in before: atexit.register(user.UnloadKeyboardLayout, us)

FIELD = """import win32gui, win32con
w = win32gui.CreateWindow("#32770", "Essai disposition", win32con.WS_OVERLAPPEDWINDOW | win32con.WS_VISIBLE, 300, 300, 500, 200, 0, 0, 0, None)
e = win32gui.CreateWindow("Edit", "", win32con.WS_CHILD | win32con.WS_VISIBLE | win32con.WS_BORDER, 20, 20, 440, 30, w, 0, 0, None)
win32gui.SetFocus(e)
while True:
    ok, m = win32gui.GetMessage(0, 0, 0)
    win32gui.TranslateMessage(m); win32gui.DispatchMessage(m)"""

if "--frappe" in sys.argv:
    name = os.path.basename(sys.executable).lower(); (tmp / "applications.txt").write_text(f"{name} = complet\npython.exe = complet\n", "utf-8")
    log = open(tmp / "mesure.txt", "w"); app = subprocess.Popen([exe], env={**os.environ, "DECLIC_ESSAI": str(tmp)}, stderr=log); atexit.register(app.kill)
    q = subprocess.Popen([sys.executable, "-c", FIELD]); atexit.register(q.kill)
    h = wait(lambda: win32gui.FindWindow(None, "Essai disposition"), 8); time.sleep(.5)
    if win32gui.GetForegroundWindow() != h:
        win32api.keybd_event(win32con.VK_MENU, 0, 0, 0); win32gui.SetForegroundWindow(h); win32api.keybd_event(win32con.VK_MENU, 0, 2, 0); time.sleep(.5)
    field = win32gui.FindWindowEx(h, 0, "Edit", None); time.sleep(.5)
    def write(times):
        for _ in range(times):
            for vk in b"ES":
                if win32gui.GetForegroundWindow() != h: raise SystemExit("INVALIDE : la fenêtre de test n'est plus au premier plan")
                win32api.keybd_event(vk, 0, 0, 0); win32api.keybd_event(vk, 0, 2, 0); time.sleep(.09)
        time.sleep(1.5)
    start = user.GetKeyboardLayout(win32process.GetWindowThreadProcessId(h)[0])
    write(15); check("la fenêtre passe en QWERTY", request(field, us)); write(20); check("et revient", request(field, start)); write(5)
    win32gui.PostMessage(win32gui.FindWindow("Declic-essai", None), win32con.WM_CLOSE, 0, 0); app.wait(5); q.kill()
    keys = dict(rows("SELECT layout, sum(count) FROM layout_keys GROUP BY 1")); pairs = rows("SELECT layout, first, second, count FROM layout_pairs ORDER BY 4")
    # Comme dans essai.py, les premières touches se perdent le temps de reconnaître le champ ; le changement, lui, n'en perd pas.
    n = sorted(keys.values()); check("deux dispositions, chacune ses touches", len(n) == 2 and 0 not in keys and 30 <= n[0] and 38 <= n[1] <= 40, n)
    check("la vitesse réunit les deux", 68 <= rows("SELECT sum(keys) FROM minutes")[0][0] <= 80, rows("SELECT sum(keys) FROM minutes")[0][0])
    check("enchaînements séparés aussi", len(pairs) == 4 and all(c <= 20 for *_, c in pairs), [c for *_, c in pairs])
    check("les autres fenêtres gardent leur disposition", user.GetKeyboardLayout(0) == mine)
    print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))

(tmp / "applications.txt").write_text("obsidian.exe = complet\n", "utf-8")
now = int(time.time()) // 60; day = int(time.time() - time.timezone) // 86400
c = sqlite3.connect(tmp / "journal.db")
c.executescript("""CREATE TABLE minutes(minute INTEGER NOT NULL, app TEXT NOT NULL, keys INTEGER NOT NULL, words INTEGER NOT NULL, corrections INTEGER NOT NULL,
  active_ms INTEGER NOT NULL, PRIMARY KEY(minute, app)) WITHOUT ROWID;
  CREATE TABLE key_days(day INTEGER NOT NULL, vk INTEGER NOT NULL, count INTEGER NOT NULL, total_ms INTEGER NOT NULL, corrected INTEGER NOT NULL, PRIMARY KEY(day, vk)) WITHOUT ROWID;
  CREATE TABLE pair_days(day INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL, count INTEGER NOT NULL, total_ms INTEGER NOT NULL, PRIMARY KEY(day, first, second)) WITHOUT ROWID;
  PRAGMA user_version=2;""")
for i in range(8): c.execute("INSERT INTO minutes VALUES(?,?,250,48,12,50000)", (now - i, "obsidian.exe"))
for i, k in enumerate("AZERTYUIOPQSDFGHJKLMWXCVBN"): c.execute("INSERT INTO key_days VALUES(?,?,60,?,2)", (day, ord(k), 60 * (100 + 6 * i)))
c.commit(); c.close()

p = subprocess.Popen([exe, "--ecran"], env={**os.environ, "DECLIC_ESSAI": str(tmp)}); atexit.register(p.kill)
h = wait(lambda: win32gui.FindWindow("Declic-ecran-essai", None)); time.sleep(.6)
thread = win32process.GetWindowThreadProcessId(h)[0]; start = user.GetKeyboardLayout(thread)
switch = lambda k: request(h, k)

shot("azerty"); first = rows("SELECT layout, count(*) FROM layout_keys GROUP BY 1")
check("l'ancien détail va à la disposition en cours", len(first) == 1 and first[0][0] > 0 and first[0][1] == 26, first)
check("passe en QWERTY", switch(us)); shot("qwerty")
check("rien de déplacé", rows("SELECT layout, count(*) FROM layout_keys GROUP BY 1") == first)
check("revient", switch(start)); shot("retour")
same = lambda a, b: Image.open(tmp / f"{a}.png").tobytes() == Image.open(tmp / f"{b}.png").tobytes()
check("l'écran change, puis redevient identique", not same("azerty", "qwerty") and same("azerty", "retour"))
check("les autres fenêtres gardent leur disposition", user.GetKeyboardLayout(0) == mine)
win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0); p.wait(5); print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
