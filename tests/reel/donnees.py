"""Essai réel : exporter, effacer et voir les versions depuis les réglages, sur un journal inventé.

Usage : python donnees.py <declic.exe compilé avec --features essai> <dossier temporaire>
Aucune touche simulée ; les clics ne vont qu'aux fenêtres de test. La page des versions n'est pas ouverte.
"""
import atexit, csv, ctypes, os, pathlib, shutil, sqlite3, subprocess, sys, time
import win32con, win32gui, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "donnees"
shutil.rmtree(tmp, ignore_errors=True); data = tmp / "declic"; data.mkdir(parents=True); out = tmp / "sortie"; out.mkdir()
user = ctypes.windll.user32; user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)); failed = []; log = tmp / "ecran.txt"
env = {**os.environ, "DECLIC_ESSAI": str(data)}; (data / "applications.txt").write_text("obsidian.exe = complet\n", "utf-8")

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, detail, flush=True)

def wait(f, seconds=8):
    end = time.time() + seconds
    while time.time() < end and not f(): time.sleep(.05)
    return f()

def shot(name):
    _, _, w, hh = win32gui.GetClientRect(h); dc = win32gui.GetDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); b = win32ui.CreateBitmap()
    b.CreateCompatibleBitmap(a, w, hh); m.SelectObject(b); user.PrintWindow(h, m.GetSafeHdc(), 3)
    Image.frombuffer("RGB", (w, hh), b.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(tmp / f"{name}.png")
    win32gui.DeleteObject(b.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)

def click(x, y):
    _, _, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); ox, oy = (r - 1280 * s) / 2, (b - 780 * s) / 2
    win32gui.PostMessage(h, win32con.WM_LBUTTONDOWN, 1, int(oy + y * s) << 16 | int(ox + x * s)); time.sleep(.3)

def pick(path, ok=True):
    click(1017, 661); d = wait(lambda: win32gui.FindWindow("#32770", "Où exporter tes données ?"))
    if not d: shot("bloque"); raise SystemExit(f"ECHEC : la fenêtre de choix ne s'ouvre pas, active : {win32gui.IsWindowEnabled(h)}")
    time.sleep(1.2); found = []
    win32gui.EnumChildWindows(d, lambda c, _: found.append(c) if win32gui.GetClassName(c) == "Edit" and win32gui.GetDlgCtrlID(c) in (1148, 1152) else None, None)
    win32gui.SendMessage(found[0], win32con.WM_SETTEXT, 0, str(path)); time.sleep(.2)
    # Selon l'endroit où s'ouvre la fenêtre, le premier « OK » peut seulement entrer dans le dossier.
    for _ in range(3):
        win32gui.PostMessage(d, win32con.WM_COMMAND, 1 if ok else 2, 0)
        if wait(lambda: not win32gui.IsWindow(d) or not win32gui.IsWindowVisible(d), 2): break
        print("      nouvel essai", [win32gui.GetWindowText(c) for c in found])
    time.sleep(.8)

def count(table):
    c = sqlite3.connect(data / "journal.db"); n = c.execute(f"SELECT count(*) FROM {table}").fetchone()[0]; c.close(); return n

# La mesure crée le journal à son format ; on le remplit d'exemples.
main = subprocess.Popen([exe], env=env, stderr=subprocess.DEVNULL); atexit.register(main.kill); time.sleep(1)
def screen():
    global h
    p = subprocess.Popen([exe, "--ecran"], env=env, stderr=open(log, "a")); atexit.register(p.kill)
    h = wait(lambda: win32gui.FindWindow("Declic-ecran-essai", None)); time.sleep(.6); click(1214, 47); return p
now = int(time.time()) // 60; day = int(time.time() - time.timezone) // 86400
seed = sqlite3.connect(data / "journal.db")
seed.executescript("""CREATE TABLE minutes(minute INTEGER NOT NULL, app TEXT NOT NULL, keys INTEGER NOT NULL, words INTEGER NOT NULL, corrections INTEGER NOT NULL,
  active_ms INTEGER NOT NULL, PRIMARY KEY(minute, app)) WITHOUT ROWID; CREATE TABLE key_stats(vk INTEGER PRIMARY KEY, count INTEGER NOT NULL, total_ms INTEGER NOT NULL, corrected INTEGER NOT NULL);
  CREATE TABLE pair_stats(first INTEGER NOT NULL, second INTEGER NOT NULL, count INTEGER NOT NULL, total_ms INTEGER NOT NULL, PRIMARY KEY(first, second)) WITHOUT ROWID; PRAGMA user_version=1;""")
for i in range(5): seed.execute("INSERT INTO minutes VALUES(?,?,250,48,12,50000)", (now - i, "obsidian.exe"))
seed.execute("INSERT INTO key_stats VALUES(69, 100, 13000, 4)"); seed.execute("INSERT INTO pair_stats VALUES(69, 83, 10, 1505)"); seed.commit(); seed.close()
(data / "mots.txt").write_text("option = allumée\nmaison | 5 | 1 | 4 | 2 | 900 | 600 |\n", "utf-8")
p = screen(); shot("reglages"); check("le journal converti a sa copie", (data / "journal.ancien.db").exists())

click(1154, 729); check("versions : la bonne page", "versions : https://github.com/thehautfil/Declic/releases" in log.read_text("utf-8"))
pick(out, ok=False); check("annuler n'exporte rien", not list(out.iterdir()))
pick(out); made = list(out.iterdir()); check("un dossier d'export", len(made) == 1 and made[0].name == time.strftime("Déclic %Y-%m-%d"), [m.name for m in made]); shot("exporte")
read = lambda f: list(csv.reader(open(made[0] / f, encoding="utf-8-sig", newline=""), delimiter=";"))
speed = read("vitesse.csv"); check("vitesse : heure locale", len(speed) == 6 and speed[-1][:3] == [time.strftime("%Y-%m-%d", time.localtime(now * 60)), time.strftime("%H:%M", time.localtime(now * 60)), "obsidian.exe"], speed[-1])
check("touches et enchaînements", read("touches.csv")[1] == ["sans date", "AZERTY", "E", "100", "130", "4"] and read("enchainements.csv")[1] == ["sans date", "AZERTY", "E", "S", "10", "150"])
check("mots", (made[0] / "mots.csv").exists() and read("mots.csv")[1][:2] == ["maison", "5"])
pick(out); check("un second export ne remplace pas le premier", len(list(out.iterdir())) == 2)

click(1166, 661); shot("sur"); check("un clic ne suffit pas", count("minutes") == 5)
click(1007, 661); click(1166, 661); check("annuler, puis redemander", count("minutes") == 5)
click(855, 661); time.sleep(.6); shot("efface")
check("journal vidé", all(count(t) == 0 for t in ("minutes", "layout_keys", "layout_pairs", "exercises", "goals")))
left = sorted(f.name for f in data.iterdir()); check("copies parties, réglages gardés", left == ["applications.txt", "journal.db", "mots.txt"], left)
book = (data / "mots.txt").read_text("utf-8"); check("mots effacés, option gardée", "maison" not in book and "option = allumée" in book)
check("la mesure tourne toujours", main.poll() is None and p.poll() is None)
check("l'export n'est pas touché", len(list(out.iterdir())) == 2)
win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0); p.wait(5); print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
