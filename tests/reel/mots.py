"""Essai des mots difficiles : l'accord, la page, l'effacement, puis (avec --clavier) la vraie frappe.

Usage : python mots.py <declic.exe compilé avec --features essai> <dossier temporaire> [--clavier]
Sans --clavier, rien ne prend le premier plan ni le clavier. Avec --clavier, prévenir la personne devant le PC :
des mots sont tapés dans une fenêtre de VSCodium de test, pendant une minute.
"""
import atexit, ctypes, os, pathlib, shutil, sqlite3, subprocess, sys, time
import win32api, win32con, win32gui, win32process, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "mots"
shutil.rmtree(tmp, ignore_errors=True); data = tmp / "donnees"; data.mkdir(parents=True); (data / "applications.txt").write_text("", "utf-8")
ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)); failed = []
env = {**os.environ, "DECLIC_ESSAI": str(data)}; book = data / "mots.txt"
kept = lambda: {l.split(" | ")[0]: l.split(" | ") for l in book.read_text("utf-8").splitlines() if " | " in l and l[0] != "#"} if book.exists() else {}
on = lambda: book.exists() and "option = allumée" in book.read_text("utf-8")

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, detail, flush=True)

def shot(name):
    time.sleep(.2); l, t, r, b = win32gui.GetWindowRect(h); w, hh = r - l, b - t
    dc = win32gui.GetWindowDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); bmp = win32ui.CreateBitmap()
    bmp.CreateCompatibleBitmap(a, w, hh); m.SelectObject(bmp); ctypes.windll.user32.PrintWindow(h, m.GetSafeHdc(), 2)
    Image.frombuffer("RGB", (w, hh), bmp.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(tmp / f"{name}.png")
    win32gui.DeleteObject(bmp.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)

def click(x, y):
    _, _, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); ox, oy = (r - 1280 * s) / 2, (b - 780 * s) / 2
    win32gui.SendMessage(h, win32con.WM_LBUTTONDOWN, 1, int(oy + y * s) << 16 | int(ox + x * s)); time.sleep(.2)

def find(cls):
    end = time.time() + 6
    while time.time() < end:
        if w := win32gui.FindWindow(cls, None): return w
        time.sleep(.05)
    raise SystemExit(f"fenêtre introuvable : {cls}")

LINES = """accueil | 14 | 5 | 14 | 11 | 16200 | 10000 | 3:10
développer | 9 | 4 | 9 | 7 | 13800 | 10000 | 7:6
problème | 22 | 3 | 20 | 14 | 14100 | 10000 | 5:12
apporter | 12 | 1 | 12 | 2 | 9000 | 9000 |
connexion | 8 | 4 | 0 | 0 | 0 | 0 |
question | 31 | 2 | 30 | 18 | 12700 | 10000 | 4:17
attention | 7 | 0 | 7 | 1 | 7000 | 7000 |
application | 11 | 1 | 11 | 8 | 12900 | 10000 |
bientôt | 6 | 0 | 6 | 0 | 5000 | 5200 |
"""

if "--clavier" not in sys.argv:
    main = subprocess.Popen([exe], env=env, stderr=subprocess.DEVNULL); atexit.register(main.kill); find("Declic-essai")
    p = subprocess.Popen([exe, "--ecran"], env=env, stderr=subprocess.DEVNULL); atexit.register(p.kill); h = find("Declic-ecran-essai"); time.sleep(.6)
    check("éteint par défaut, aucun fichier", not book.exists())
    click(1214, 47); shot("reglages"); click(1000, 380); shot("accord"); check("l'accord n'allume rien", not on())
    click(407, 571); check("« Non » n'allume rien", not on())
    click(1000, 380); click(171, 571); check("« Oui » allume", on()); shot("vide")
    book.write_text(book.read_text("utf-8") + LINES + "dupont | 9 | 9 | 9 | 9 | 9 | 9 |\n", "utf-8")
    win32gui.PostMessage(h, win32con.WM_KEYDOWN, win32con.VK_ESCAPE, 0); time.sleep(.4); shot("aujourdhui"); click(926, 47); shot("mots")
    # Arrêter garde les mots, et le dit.
    win32gui.PostMessage(h, win32con.WM_KEYDOWN, win32con.VK_ESCAPE, 0); time.sleep(.4); click(1214, 47); click(1000, 380)
    check("arrêt immédiat, mots gardés", not on() and "accueil" in kept()); check("mot hors liste retiré", "dupont" not in kept(), str(len(kept()))); shot("reglages-arret")
    click(1000, 380); shot("accord-reste"); click(1144, 687); check("un clic n'efface pas", len(kept()) == 9); shot("sur"); click(1144, 687); check("deux clics effacent", not kept() and not on())
    win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0); p.wait(5); print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))

# Vraie frappe. Temps habituels inventés : 90 ms pour chaque enchaînement.
c = sqlite3.connect(data / "journal.db"); c.execute("CREATE TABLE pair_days(day INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL, count INTEGER NOT NULL, total_ms INTEGER NOT NULL, PRIMARY KEY(day, first, second)) WITHOUT ROWID")
vks = [*range(0x30, 0x5B), *range(0xBA, 0xE0)]; c.executemany("INSERT INTO pair_days VALUES(0,?,?,50,4500)", [(a, b) for a in vks for b in vks]); c.commit(); c.close()
ctypes.windll.user32.VkKeyScanW.argtypes = [ctypes.c_wchar]
vs = r"C:\Program Files\VSCodium\VSCodium.exe"

def tap(vk):
    if win32gui.GetForegroundWindow() != h: raise SystemExit("la fenêtre de test n'est plus au premier plan : arrêt")
    win32api.keybd_event(vk, 0, 0, 0); win32api.keybd_event(vk, 0, 2, 0)

def write(text):
    """`…` hésite, `<` corrige, `|` va à gauche puis à droite, `^` clique sous le texte."""
    for ch in text:
        if ch == "…": time.sleep(.35); continue
        if ch == "^":
            l, t, r, b = win32gui.GetWindowRect(h); win32api.SetCursorPos(((l + r) // 2, (t + b) // 2))
            win32api.mouse_event(2, 0, 0); win32api.mouse_event(4, 0, 0); time.sleep(.15); continue
        time.sleep(.075)
        if ch == "|": tap(0x25); time.sleep(.05); tap(0x27); continue
        tap(8 if ch == "<" else ctypes.windll.user32.VkKeyScanW(ch) & 255)

def run(mode, option):
    global h
    (data / "applications.txt").write_text(f"vscodium.exe = {mode}\n", "utf-8"); book.write_text(f"option = {option}\n", "utf-8")
    app = subprocess.Popen([exe], env=env, stderr=subprocess.DEVNULL); find("Declic-essai"); time.sleep(.8)
    write(" "); time.sleep(1.5)
    write(" acc…ueil dupont acc…ueil dupont acc…ueil dupont acx<cueil dupont toujours problème problème question ques|tion question ordi^nateur ordi^nateur ordi^nateur apporter apporter apporter ")
    time.sleep(3); out = kept(); win32gui.PostMessage(win32gui.FindWindow("Declic-essai", None), win32con.WM_CLOSE, 0, 0); app.wait(5)
    everything = b"".join(f.read_bytes() for f in data.iterdir()); return out, everything

f = tmp / "essai.txt"; f.write_text("")
code = subprocess.Popen([vs, f"--user-data-dir={tmp/'vs'}", f"--extensions-dir={tmp/'vsx'}", "--disable-workspace-trust", "--skip-welcome", str(f)], stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL)
end = time.time() + 20; h = 0
while not h and time.time() < end:
    found = []; win32gui.EnumWindows(lambda w, _: found.append(w) if win32gui.IsWindowVisible(w) and "essai.txt" in win32gui.GetWindowText(w) else None, None); h = found[0] if found else 0; time.sleep(.1)
if not h: raise SystemExit("VSCodium introuvable")
try:
    time.sleep(3.5); win32api.keybd_event(win32con.VK_MENU, 0, 0, 0); win32gui.SetForegroundWindow(h); win32api.keybd_event(win32con.VK_MENU, 0, 2, 0); time.sleep(.8)
    # Pas de suggestions : Entrée ou espace pourraient en accepter une.
    out, raw = run("complet", "allumée")
    check("mot hésitant gardé", out.get("accueil", ["", "0"])[1] == "4" and out["accueil"][2] == "1", str(out.get("accueil")))
    check("bloque après « acc »", "3:" in out.get("accueil", [""])[-1])
    check("mot tapé trois fois sans hésiter", out.get("apporter", ["", "0"])[1] == "3" and out["apporter"][4] == "0", str(out.get("apporter")))
    check("un mot ou deux dans la journée : rien", not {"toujours", "problème"} & set(out) and b"probl" not in raw)
    check("mot coupé par une flèche : pas compté", "question" not in out, str(out.get("question")))
    check("mot coupé par un clic : pas compté", "ordinateur" not in out, str(out.get("ordinateur")))
    check("mot hors liste : nulle part", b"dupont" not in raw.lower())
    out, raw = run("complet", "éteinte"); check("option éteinte : rien", not out and b"accueil" not in raw)
    out, raw = run("compteurs", "allumée"); check("sans le détail par touche : rien", not out and b"accueil" not in raw)
finally:
    win32process.TerminateProcess(win32api.OpenProcess(1, 0, win32process.GetWindowThreadProcessId(h)[1]), 0)
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
