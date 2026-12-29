"""Essai de la navigation au clavier : les touches sont envoyées à la seule fenêtre de test.

Usage : python clavier.py <declic.exe compilé avec --features essai> <dossier temporaire> <journal d'exemple fait par ecran.py>
"""
import atexit, ctypes, os, pathlib, shutil, sqlite3, subprocess, sys, time
import win32con, win32gui, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "clavier"
shutil.rmtree(tmp, ignore_errors=True); data = tmp / "donnees"; data.mkdir(parents=True)
shutil.copy(sys.argv[3], data / "journal.db"); (data / "applications.txt").write_text("chrome.exe = compteurs\nclaude.exe = complet\n", "utf-8")
user = ctypes.windll.user32; user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)); failed = []

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, "" if ok else detail, flush=True)

def shot(name):
    l, t, r, b = win32gui.GetWindowRect(h); w, hh = r - l, b - t
    dc = win32gui.GetWindowDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); bmp = win32ui.CreateBitmap()
    bmp.CreateCompatibleBitmap(a, w, hh); m.SelectObject(bmp); user.PrintWindow(h, m.GetSafeHdc(), 2)
    Image.frombuffer("RGB", (w, hh), bmp.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(tmp / f"{name}.png")
    win32gui.DeleteObject(bmp.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)

def key(vk, n=1, held=False):
    for _ in range(n): win32gui.PostMessage(h, win32con.WM_KEYDOWN, vk, user.MapVirtualKeyW(vk, 0) << 16 | 1 | (1 << 30 if held else 0)); time.sleep(.12)
def char(c): win32gui.PostMessage(h, win32con.WM_CHAR, ord(c), 1); time.sleep(.15)
def at(): time.sleep(.1); return win32gui.GetWindowText(h)
def to(name, most=25):
    """Tab jusqu'au bouton voulu."""
    for _ in range(most):
        if at().endswith(f" Some({name})"): return
        key(TAB)
    raise SystemExit(f"ECHEC : {name} introuvable, {at()}")
def count(t):
    c = sqlite3.connect(data / "journal.db"); n = c.execute(f"SELECT count(*) FROM {t}").fetchone()[0]; c.close(); return n
TAB, ENTER, ESC, LEFT, RIGHT, UP, DOWN = 9, 13, 27, 37, 39, 38, 40
real = lambda c: key(user.VkKeyScanW(ctypes.c_wchar(c)) & 255)

p = subprocess.Popen([exe, "--ecran"], env={**os.environ, "DECLIC_ESSAI": str(data), "DECLIC_ESSAI_PAGE": "1"}); atexit.register(p.kill); h = 0
while not h: h = win32gui.FindWindow("Declic-ecran-essai", None); time.sleep(.05)
time.sleep(.7)
check("rien d'entouré au départ", at() == "Today None", at())
key(ENTER); check("Entrée seule ne fait rien ici", at() == "Today None", at())
key(TAB); check("Tab : la flèche d'abord", "Some(Go(Day(" in at(), at()); shot("fleche")
key(ENTER); one = at(); key(ENTER); two = at(); check("Entrée deux fois : deux jours, la flèche reste visée", one.startswith("Day(") and two.startswith("Day(") and one.split()[0] != two.split()[0] and "Some(Go(Day(" in two, (one, two))
key(ESC); check("Échap revient au jour même", at().startswith("Today"), at())
for c, name in [("h", "History { year: false"), ("S", "Week(None)"), ("e", "Train"), ("r", "Settings"), ("?", "Shortcuts")]:
    char(c); check(f"lettre {c}", at().startswith(name), at())
shot("raccourcis"); key(ESC); check("Échap quitte les raccourcis vers la page d'avant", at().startswith("Settings"), at())
real("h"); check("vraie touche H", at().startswith("History"), at())
[key(TAB) for _ in range(9) if "Point(" not in at()]; day = lambda: int(at().split("Point(")[1].split(")")[0]); was = day(); key(LEFT, 2)
check("flèches sur la courbe", at().startswith("History") and was >= 27 and day() <= was - 2, at()); shot("courbe")
key(ENTER); check("Entrée ouvre ce jour", at().startswith("Day("), at())
char("a"); check("lettre a", at().startswith("Today"), at()); key(TAB)
while "Key(" not in at(): key(TAB)
was = at(); key(DOWN); check("flèches sur le clavier dessiné", "Key(" in at() and at() != was, at()); shot("touche")
key(TAB); check("un seul arrêt pour tout le clavier", "Key(" not in at(), at())
def begun():
    """Le texte se prépare en un instant, un peu plus long dans la version d'essai."""
    end = time.time() + 3
    while "|" not in at() and time.time() < end: pass
    return at()
char("e"); real("2"); begun(); check("chiffre : l'exercice démarre sans faute", at().count("|") == 1 and at().startswith("0|"), at())
char("h"); char("?"); check("en exercice, les lettres se tapent", "|" in at(), at()); key(ESC); check("trop court : retour au choix", at().startswith("Train"), at()); shot("choix")
key(ENTER); check("Entrée : l'exercice conseillé", "|" in begun(), at()); key(ESC)
char("r"); to("Act(Length(0))"); key(ENTER); check("durée au clavier", "durée = 1 × 1" in (data / "exercices.txt").read_text("utf-8")); shot("reglages")
to("Act(Erase)"); keys = count("minutes"); key(ENTER); check("effacer demande, et vise Annuler", at().endswith("Some(Act(Keep))"), at()); shot("effacer"); key(ENTER, 3); check("Entrée répétée n'efface rien", count("minutes") == keys > 0)
to("Act(Remove(0))"); key(ENTER, held=True); key(ENTER, held=True); listed = (data / "applications.txt").read_text("utf-8")
check("touche maintenue : rien", "chrome.exe" in listed, listed)
win32gui.PostMessage(h, win32con.WM_MOUSEMOVE, 0, 300 << 16 | 20); time.sleep(.2); check("la souris reprend la main", at().endswith("None"), at())
key(ESC); check("Échap", at().startswith("Today"), at()); key(ESC); check("puis ferme", p.wait(5) == 0)
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
