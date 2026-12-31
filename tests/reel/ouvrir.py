"""Essai de l'ouverture de Déclic : raccourci global, second lancement, menu Démarrer. Aucune touche n'est simulée.

Usage : python ouvrir.py <declic.exe compilé avec --features essai> <dossier temporaire>
"""
import atexit, ctypes, os, pathlib, shutil, subprocess, sys, time
import win32con, win32gui, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "ouvrir"
shutil.rmtree(tmp, ignore_errors=True); data = tmp / "donnees"; data.mkdir(parents=True)
(data / "applications.txt").write_text("claude.exe = complet\n", "utf-8")
user = ctypes.windll.user32; user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)); failed, started = [], []
MAIN, SCREEN, STATE, HOTKEY, WORKS = "Declic-essai", "Declic-ecran-essai", win32con.WM_APP + 5, 8, 8
COMBO = (win32con.MOD_CONTROL | win32con.MOD_ALT | win32con.MOD_SHIFT, win32con.VK_F11)

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, "" if ok else detail, flush=True)
def run(*args):
    p = subprocess.Popen([exe, *args], env={**os.environ, "DECLIC_ESSAI": str(data), "DECLIC_ESSAI_PAGE": "1"}); started.append(p); return p
def wait(name, there=True, s=6):
    end = time.time() + s
    while bool(win32gui.FindWindow(name, None)) != there and time.time() < end: time.sleep(.05)
    time.sleep(.4); return win32gui.FindWindow(name, None)
def close(name):
    h = win32gui.FindWindow(name, None)
    if h: win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0)
    wait(name, False)
def state(cmd=0): return win32gui.SendMessage(win32gui.FindWindow(MAIN, None), STATE, cmd, 0)
def free():
    ok = bool(user.RegisterHotKey(None, 9, *COMBO))
    if ok: user.UnregisterHotKey(None, 9)
    return ok
def file(): return (data / "raccourci.txt").read_text("utf-8").strip()
def shot(h, name):
    l, t, r, b = win32gui.GetWindowRect(h); w, hh = r - l, b - t
    dc = win32gui.GetWindowDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); bmp = win32ui.CreateBitmap()
    bmp.CreateCompatibleBitmap(a, w, hh); m.SelectObject(bmp); user.PrintWindow(h, m.GetSafeHdc(), 2)
    Image.frombuffer("RGB", (w, hh), bmp.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(tmp / f"{name}.png")
@atexit.register
def end(): [p.kill() for p in started if p.poll() is None]

if win32gui.FindWindow(MAIN, None) or win32gui.FindWindow(SCREEN, None): raise SystemExit("INVALIDE : un autre essai tourne")
run(); wait(MAIN)
check("éteint au départ, combinaison libre", state() & WORKS == 0 and free())
check("allumé : Windows l'accorde", state(HOTKEY) & WORKS and not free() and file() == "allumé", state())
close(MAIN); check("quitter rend la combinaison", free()); run(); wait(MAIN)
check("retrouvé au lancement suivant", state() & WORKS and not free(), state())
win32gui.PostMessage(win32gui.FindWindow(MAIN, None), win32con.WM_HOTKEY, 1, 0)
h = wait(SCREEN); check("le raccourci ouvre l'écran", h); again = run()
check("second lancement : le même écran, pas un second", again.wait(5) == 0 and wait(SCREEN) == h)
win32gui.PostMessage(h, win32con.WM_CHAR, ord("?"), 1); time.sleep(.4); shot(h, "allume")
for _ in range(12):
    if win32gui.GetWindowText(h).endswith("Some(Act(Hotkey))"): break
    win32gui.PostMessage(h, win32con.WM_KEYDOWN, 9, 1); time.sleep(.12)
win32gui.PostMessage(h, win32con.WM_KEYDOWN, 13, 1); time.sleep(.4)
check("Tab puis Entrée l'éteignent", state() & WORKS == 0 and free() and file() == "éteint", win32gui.GetWindowText(h))
user.RegisterHotKey(None, 9, *COMBO); win32gui.PostMessage(h, win32con.WM_KEYDOWN, 13, 1); time.sleep(.4)
check("déjà pris : l'interrupteur reste éteint", state() & WORKS == 0); shot(h, "pris"); user.UnregisterHotKey(None, 9)
close(SCREEN); run(); check("second lancement sans écran : il s'ouvre", wait(SCREEN))
close(SCREEN); close(MAIN)
run("--ouvrir"); check("menu Démarrer, Déclic arrêté : mesure et écran", wait(MAIN) and wait(SCREEN))
close(SCREEN); check("fermer l'écran laisse la mesure", win32gui.FindWindow(MAIN, None)); run("--ouvrir"); check("menu Démarrer, Déclic lancé : l'écran", wait(SCREEN))
close(SCREEN); close(MAIN); check("rien ne reste ouvert", all(p.wait(5) == 0 for p in started))
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
