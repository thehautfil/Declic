"""Essai de l'accueil du premier lancement, sans prendre le clavier ni la souris.

Usage : python accueil.py <declic.exe compilé avec --features essai> <dossier temporaire>
Les captures montrent le nom des applications ouvertes sur ce PC : ne pas les publier.
"""
import atexit, ctypes, os, pathlib, shutil, subprocess, sys, time
import win32con, win32gui, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "accueil"
shutil.rmtree(tmp, ignore_errors=True); data = tmp / "donnees"; data.mkdir(parents=True)
ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)); failed = []
env = {**os.environ, "DECLIC_ESSAI": str(data)}; apps = data / "applications.txt"
listed = lambda: [l for l in apps.read_text("utf-8").splitlines() if "=" in l and l[0] != "#"] if apps.exists() else None

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, detail, flush=True)

def shot(name):
    time.sleep(.2); l, t, r, b = win32gui.GetWindowRect(h); w, hh = r - l, b - t
    dc = win32gui.GetWindowDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); bmp = win32ui.CreateBitmap()
    bmp.CreateCompatibleBitmap(a, w, hh); m.SelectObject(bmp); ctypes.windll.user32.PrintWindow(h, m.GetSafeHdc(), 2)
    im = Image.frombuffer("RGB", (w, hh), bmp.GetBitmapBits(True), "raw", "BGRX", 0, 1); im.save(tmp / f"{name}.png")
    win32gui.DeleteObject(bmp.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc); return im

def click(x, y):
    _, _, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); ox, oy = (r - 1280 * s) / 2, (b - 780 * s) / 2
    win32gui.SendMessage(h, win32con.WM_LBUTTONDOWN, 1, int(oy + y * s) << 16 | int(ox + x * s)); time.sleep(.3)

def start():
    global h
    p = subprocess.Popen([exe, "--ecran"], env=env, stderr=subprocess.DEVNULL); atexit.register(p.kill); end = time.time() + 6; h = 0
    while not h and time.time() < end: h = win32gui.FindWindow("Declic-ecran-essai", None); time.sleep(.05)
    time.sleep(.6); return p
escape = lambda: (win32gui.PostMessage(h, win32con.WM_KEYDOWN, win32con.VK_ESCAPE, 0), time.sleep(.4))

main = subprocess.Popen([exe], env=env, stderr=subprocess.DEVNULL); atexit.register(main.kill); time.sleep(1)
check("la mesure ne crée pas la liste", listed() is None, sorted(f.name for f in data.iterdir()))
fake = subprocess.Popen([sys.executable, "-c", "import tkinter as t; r=t.Tk(); r.title('Notes de test'); r.geometry('200x80+50+50'); r.mainloop()"]); atexit.register(fake.kill); time.sleep(1)
p = start(); one = shot("etape-1"); escape(); p.wait(5); check("quitter à l'étape 1 : l'accueil reviendra", listed() is None)
p = start(); check("l'accueil revient", shot("retour").tobytes() == one.tobytes()); click(171, 623); shot("etape-2")
click(300, 230); click(300, 230); shot("rien"); check("rien d'écrit avant « Continuer »", listed() is None)
click(300, 230); shot("choisie"); click(181, 623); one = listed(); check("une application choisie", one and len(one) == 1, one); shot("etape-3")
escape(); click(300, 230); click(181, 623); check("revenir et l'éteindre la retire", listed() == [], listed())
click(391, 623); shot("aujourdhui"); win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0); p.wait(5)
p = start(); check("l'accueil ne revient plus", shot("apres").tobytes() == Image.open(tmp / "aujourdhui.png").tobytes()); p.kill(); p.wait()
apps.unlink(); p = start(); click(171, 623); click(181, 623); click(171, 623); time.sleep(.3)
check("le bilan démarre", "|" in win32gui.GetWindowText(h), win32gui.GetWindowText(h)[:30])
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
