"""Ouvre l'écran sur des journaux inventés et enregistre une image de chaque cas.

Usage : python ecran.py <declic.exe compilé avec --features essai> <dossier temporaire>
"""
import calendar, ctypes, os, pathlib, random, sqlite3, subprocess, sys, time
import win32con, win32gui, win32process, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve()
ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
now = time.localtime(); midnight = int(time.time()) // 60 - now.tm_hour * 60 - now.tm_min
DAY = [(8, 120, 52), (9, 410, 60), (10, 690, 71), (11, 380, 62), (14, 460, 58), (15, 350, 55), (16, 236, 47), (17, 200, 46)]
MS = dict(A=132, Z=196, E=118, R=136, T=130, Y=171, U=128, I=126, O=139, P=188, Q=214, S=124, D=134, F=150, G=158, H=163,
          J=149, K=176, L=133, M=181, W=236, X=228, C=146, V=151, B=172, N=125)
MS.update({"2": 168, "7": 201, "9": 252, "0": 219, "4": 177}); MS["\xbc"] = 160; MS["\xc0"] = 261

def journal(name, hours, apps, before=0, keys=True, listed=True, old=False):
    """old : format d'avant la version 2, sans date ; l'écran doit le convertir en gardant une copie."""
    d = tmp / name; d.mkdir(parents=True, exist_ok=True); [f.unlink() for f in d.glob("journal*.db")]
    (d / "applications.txt").write_text("obsidian.exe = complet\n" if listed else "", "utf-8")
    c = sqlite3.connect(d / "journal.db")
    c.executescript("""CREATE TABLE minutes(minute INTEGER NOT NULL, app TEXT NOT NULL, keys INTEGER NOT NULL, words INTEGER NOT NULL,
      corrections INTEGER NOT NULL, active_ms INTEGER NOT NULL, PRIMARY KEY(minute, app)) WITHOUT ROWID;
      """ + ("""CREATE TABLE key_stats(vk INTEGER PRIMARY KEY, count INTEGER NOT NULL, total_ms INTEGER NOT NULL, corrected INTEGER NOT NULL);
      CREATE TABLE pair_stats(first INTEGER NOT NULL, second INTEGER NOT NULL, count INTEGER NOT NULL, total_ms INTEGER NOT NULL,
      PRIMARY KEY(first, second)) WITHOUT ROWID; PRAGMA user_version=1;""" if old else
      """CREATE TABLE key_days(day INTEGER NOT NULL, vk INTEGER NOT NULL, count INTEGER NOT NULL, total_ms INTEGER NOT NULL,
      corrected INTEGER NOT NULL, PRIMARY KEY(day, vk)) WITHOUT ROWID;
      CREATE TABLE pair_days(day INTEGER NOT NULL, first INTEGER NOT NULL, second INTEGER NOT NULL, count INTEGER NOT NULL,
      total_ms INTEGER NOT NULL, PRIMARY KEY(day, first, second)) WITHOUT ROWID; PRAGMA user_version=2;"""))
    today = calendar.timegm(now) // 86400
    # Même total dans les deux formats : le nouveau le répartit sur deux jours.
    def detail(table, ids, count, ms, *rest):
        for day, n, extra in [(None, count, rest)] if old else [(today - 1, count // 2, [0] * len(rest)), (today, count - count // 2, rest)]:
            row = [*([] if old else [day]), *ids, n, n * ms, *extra]
            c.execute(f"INSERT INTO {table}_{'stats' if old else 'days'} VALUES({','.join('?' * len(row))})", row)
    for h, words, speed in hours:
        for i, (app, part) in enumerate(apps):
            w = round(words * part)
            c.execute("INSERT INTO minutes VALUES(?,?,?,?,?,?)", (midnight + h * 60 + i, app, w * 5, w, w // 3, w * 60000 // speed))
    for d_ in range(1, before + 1):
        c.execute("INSERT INTO minutes VALUES(?,?,?,?,?,?)", (midnight - d_ * 1440 + 600, "obsidian.exe", 5400, 1080, 90, 1200000))
    if keys:
        for k, ms in MS.items(): detail("key", [ord(k)], 84, ms, 3)
        for a, b, ms in [("E", "Z", 264), ("A", "Q", 241), ("M", "P", 232), ("E", "S", 150), ("L", "E", 154)]:
            detail("pair", [ord(a), ord(b)], 40, ms)
    c.commit(); c.close(); return d

def past(name, count, gaps=(), detail=True):
    """Historique de `count` jours qui progresse peu à peu, avec un premier jour et des trous."""
    d = journal(name, [], [], keys=False); c = sqlite3.connect(d / "journal.db"); rnd = random.Random(4)
    for ago in range(count):
        if ago and (ago in gaps or (count > 60 and rnd.random() < .25)): continue
        local = time.localtime(time.mktime((now.tm_year, now.tm_mon, now.tm_mday - ago, 9, 0, 0, 0, 0, -1)))
        start, day = int(time.mktime(local)) // 60, calendar.timegm(local[:3] + (0, 0, 0)) // 86400
        speed = 58 - 14 * ago / max(count, 30) + rnd.uniform(-3, 3)
        for m in range(40):
            c.execute("INSERT INTO minutes VALUES(?,?,?,?,?,?)", (start + m * 9, three[m % 3][0], 250, 48, 12, int(250 * 12000 / speed)))
        if not detail: continue
        for k, ms in MS.items():
            ms *= 1 + (.3 * min(ago, 30) / 30 if k in "EYK" else .02 * rnd.random())
            c.execute("INSERT INTO key_days VALUES(?,?,?,?,?)", (day, ord(k), 40, int(40 * ms), 1))
        for a, b, ms, gain in [("E", "Z", 264, 0), ("O", "U", 171, .3), ("L", "E", 150, 0), ("E", "S", 152, 0), ("A", "N", 148, 0)]:
            c.execute("INSERT INTO pair_days VALUES(?,?,?,?,?)", (day, ord(a), ord(b), 20, int(20 * ms * (1 + gain * min(ago, 30) / 30))))
    c.commit(); c.close(); return d

def shot(h, path):
    l, t, r, b = win32gui.GetWindowRect(h); w, hh = r - l, b - t
    dc = win32gui.GetWindowDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); bmp = win32ui.CreateBitmap()
    bmp.CreateCompatibleBitmap(a, w, hh); m.SelectObject(bmp); ctypes.windll.user32.PrintWindow(h, m.GetSafeHdc(), 2)
    Image.frombuffer("RGB", (w, hh), bmp.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(path)
    win32gui.DeleteObject(bmp.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)

three = [("obsidian.exe", .5), ("firefox.exe", .27), ("vscodium.exe", .23)]
many = [(f"application-au-nom-long-{i}.exe", 1 / 7) for i in range(7)]
cases = {
    "normale": journal("normale", DAY, three, before=5),
    "premier-jour": journal("premier-jour", DAY[:2], three[:1], keys=False),
    "vide": journal("vide", [], [], keys=False, listed=False),
    "chargee": journal("chargee", [(h, 900 + h * 37, 40 + h * 3) for h in range(24)], many, before=4),
    "ancienne": journal("ancienne", DAY, three, before=5, old=True),
    "trois-jours": past("trois-jours", 3, detail=False),
    "mois": past("mois", 45, gaps=(3, 4, 11, 17, 18, 25)),
    "an": past("an", 420),
}
for name, folder in cases.items():
    t = time.perf_counter()
    p = subprocess.Popen([exe, "--ecran"], env={**os.environ, "DECLIC_ESSAI": str(folder)})
    h = 0
    while not h and time.perf_counter() - t < 5:
        h = win32gui.FindWindow("Declic-ecran-essai", None); time.sleep(.005)
    if not h: raise SystemExit(f"{name} : la fenêtre ne s'ouvre pas")
    ready = time.perf_counter() - t; time.sleep(.6)
    if name == "normale":
        x, y, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); ox, oy = (r - 1280 * s) / 2, (b - 780 * s) / 2
        shot(h, tmp / "normale.png")
        old = win32gui.GetCursorPos(); win32gui.SetWindowPos(h, win32con.HWND_TOPMOST, 0, 0, 0, 0, 3)
        ctypes.windll.user32.SetCursorPos(*win32gui.ClientToScreen(h, (int(ox + 685 * s), int(oy + 220 * s)))); time.sleep(.3)
        shot(h, tmp / "survol.png"); ctypes.windll.user32.SetCursorPos(*old)
        win32gui.SetWindowPos(h, 0, 0, 0, 820, 540, win32con.SWP_NOMOVE | win32con.SWP_NOZORDER); time.sleep(.2)
        shot(h, tmp / "petite.png")
    else:
        shot(h, tmp / f"{name}.png")
    # Historique : de vrais clics, envoyés à la seule fenêtre de test.
    def click(x, y, to):
        _, _, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); ox, oy = (r - 1280 * s) / 2, (b - 780 * s) / 2
        win32gui.PostMessage(h, win32con.WM_LBUTTONDOWN, 1, int(oy + y * s) << 16 | int(ox + x * s)); time.sleep(.25)
        shot(h, tmp / f"{name}-{to}.png")
    if name in ("premier-jour", "vide", "ancienne", "trois-jours", "mois", "an"):
        click(1141, 47, "historique")
    if name == "mois":
        click(95 + 27.5 * 37.8, 430, "jour-passe")   # avant-veille
        click(1067, 47, "retour"); click(1088, 47, "un-an"); click(95 + 50.5 * 21.8, 430, "semaine")
        win32gui.PostMessage(h, win32con.WM_KEYDOWN, win32con.VK_LEFT, 0); time.sleep(.25); shot(h, tmp / "mois-avant.png")
        win32gui.SetWindowPos(h, 0, 0, 0, 820, 540, win32con.SWP_NOMOVE | win32con.SWP_NOZORDER); click(1088, 47, "petite")
    if name == "an": click(1088, 47, "un-an")
    # Depuis l'historique, « Ta semaine » est le dernier bouton à gauche.
    if name in ("premier-jour", "vide", "trois-jours", "mois", "an"):
        if name == "mois": win32gui.SetWindowPos(h, 0, 0, 0, 1280, 820, win32con.SWP_NOMOVE | win32con.SWP_NOZORDER)
        click(921, 47, "ta-semaine")
        win32gui.PostMessage(h, win32con.WM_KEYDOWN, win32con.VK_LEFT, 0); time.sleep(.25); shot(h, tmp / f"{name}-semaine-avant.png")
    m, cpu = win32process.GetProcessMemoryInfo(p._handle), win32process.GetProcessTimes(p._handle)
    print(f"{name:13} ouverte en {ready * 1000:.0f} ms, RAM {m['WorkingSetSize'] / 1e6:.0f} Mo, privée {m['PagefileUsage'] / 1e6:.0f} Mo, "
          f"CPU total {(cpu['KernelTime'] + cpu['UserTime']) / 1e4:.0f} ms")
    # Un pas pour revenir au jour même, un autre pour fermer.
    for _ in range(3):
        if win32gui.IsWindow(h): win32gui.PostMessage(h, win32con.WM_KEYDOWN, win32con.VK_ESCAPE, 0); time.sleep(.3)
    if p.wait(5): raise SystemExit(f"{name} : code de sortie {p.returncode}")
    copies = len(list(folder.glob("journal.ancien*.db")))
    # Ces journaux sont d'un ancien format : une copie, et une seule.
    if copies != 1: raise SystemExit(f"{name} : {copies} copie(s) de l'ancien journal")
