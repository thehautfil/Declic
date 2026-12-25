"""Essai du widget de vitesse en direct, sans simuler de touches (quelques secondes).

Usage : python widget.py <declic.exe compilé avec --features essai> <dossier temporaire>
La frappe réelle est vérifiée par direct.py.
"""
import ctypes, os, pathlib, subprocess, sys, time
import win32api, win32con, win32gui, win32process, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve()
data = tmp / "widget"; data.mkdir(parents=True, exist_ok=True); setting = data / "widget.txt"
(data / "applications.txt").write_text("", "utf-8")
ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
MAIN, WIDGET, FACE = "Declic-essai", "Declic-widget-essai", win32con.WM_APP + 9
failed = []

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, detail, flush=True)

def wait(f, limit=5):
    end = time.time() + limit
    while time.time() < end:
        if r := f(): return r
        time.sleep(.02)

def start():
    p = subprocess.Popen([exe], env={**os.environ, "DECLIC_ESSAI": str(data)}, stderr=subprocess.DEVNULL)
    wait(lambda: win32gui.FindWindow(MAIN, None)); time.sleep(.4); return p, win32gui.FindWindow(WIDGET, None)

def stop(p):
    win32gui.PostMessage(win32gui.FindWindow(MAIN, None), win32con.WM_CLOSE, 0, 0); return p.wait(5)

def shot(h):
    _, _, w, hh = win32gui.GetClientRect(h)
    dc = win32gui.GetDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); b = win32ui.CreateBitmap()
    b.CreateCompatibleBitmap(a, w, hh); m.SelectObject(b); ctypes.windll.user32.PrintWindow(h, m.GetSafeHdc(), 3)
    i = Image.frombuffer("RGB", (w, hh), b.GetBitmapBits(True), "raw", "BGRX", 0, 1).copy()
    win32gui.DeleteObject(b.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc); return i

def drag(h, dx, dy):
    # Saisi en (20, 20), puis lâché : les positions sont relatives à la fenêtre.
    win32gui.PostMessage(h, win32con.WM_LBUTTONDOWN, 1, 20 << 16 | 20)
    win32gui.PostMessage(h, win32con.WM_MOUSEMOVE, 1, (20 + dy & 0xFFFF) << 16 | (20 + dx & 0xFFFF))
    win32gui.PostMessage(h, win32con.WM_LBUTTONUP, 0, 20 << 16 | 20); time.sleep(.3)

setting.unlink(missing_ok=True)
p, h = start(); check("éteint par défaut", not h)
q = win32process.GetProcessMemoryInfo(win32api.OpenProcess(0x1010, 0, p.pid)); bare = q["PagefileUsage"]; stop(p)

setting.write_text("visible\n"); front = win32gui.GetForegroundWindow()
p, h = start(); check("rouvert s'il était affiché", bool(h))
try:
    style = win32gui.GetWindowLong(h, win32con.GWL_EXSTYLE)
    check("toujours au premier plan", bool(style & win32con.WS_EX_TOPMOST))
    check("n'a pas pris le focus", win32gui.GetForegroundWindow() == front)
    images = []
    for w, l in [(0, 64), (1, 64), (2, 0), (3, 0), (4, 0), (0, 128)]:
        win32gui.SendMessage(h, FACE, w, l); time.sleep(.1); images.append(shot(h))
    W, H = images[0].size; sheet = Image.new("RGB", (len(images) * (W + 12) + 12, H + 24), "#8899aa")
    for i, im in enumerate(images): sheet.paste(im, (12 + i * (W + 12), 12))
    sheet.save(tmp / "widget.png"); check("affichages distincts", len({i.tobytes() for i in images}) == 6)

    x, y, _, _ = win32gui.GetWindowRect(h); drag(h, -300, -200)
    a, b, _, _ = win32gui.GetWindowRect(h); check("se déplace", (a, b) == (x - 300, y - 200), f"({a - x}, {b - y})")
    check("le déplacement ne prend pas le focus", win32gui.GetForegroundWindow() == front)
    check("position enregistrée", setting.read_text().split() == ["visible", str(a), str(b)])

    proc = win32api.OpenProcess(0x1010, 0, p.pid)
    cpu = lambda: sum(win32process.GetProcessTimes(proc)[k] for k in ("KernelTime", "UserTime")) / 1e4
    c = cpu()
    for i in range(200): win32gui.SendMessage(h, FACE, 0, 40 + i % 60); win32gui.UpdateWindow(h)
    draw = (cpu() - c) / 200; c = cpu(); time.sleep(4); idle = cpu() - c
    print(f"      dessin : {draw:.2f} ms ; au repos : {idle:.0f} ms de calcul en 4 s ; mémoire privée "
          f"{bare / 2**20:.1f} Mo sans widget, {win32process.GetProcessMemoryInfo(proc)['PagefileUsage'] / 2**20:.1f} avec ; "
          f"objets GDI {ctypes.windll.user32.GetGuiResources(int(proc), 0)}")
    g = ctypes.windll.user32.GetGuiResources(int(proc), 0)
    for i in range(200): win32gui.SendMessage(h, FACE, 0, 40 + i % 60); win32gui.UpdateWindow(h)
    # Windows en garde quelques-uns en réserve ; une fuite en ajouterait au moins un par dessin.
    check("aucune fuite de dessin", ctypes.windll.user32.GetGuiResources(int(proc), 0) < g + 20)
finally:
    check("se ferme proprement", stop(p) == 0)
p, h = start(); check("retrouve sa place", win32gui.GetWindowRect(h)[:2] == (a, b)); stop(p)
setting.write_text("visible 99999 99999\n")
p, h = start(); r = win32gui.GetWindowRect(h); m = win32api.GetMonitorInfo(win32api.MonitorFromRect(r))["Work"]
check("revient à l'écran si le sien a disparu", m[0] <= r[0] and m[1] <= r[1] and r[2] <= m[2] and r[3] <= m[3]); stop(p)
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
