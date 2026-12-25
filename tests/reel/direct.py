"""Essai réel : l'écran et le widget suivent-ils la frappe en direct, et à quel coût ?

Usage : python direct.py <declic.exe compilé avec --features essai> <dossier temporaire> [journal.db de départ]
Tape dans un VSCodium de test, avec l'écran ouvert, réduit puis fermé. Environ une minute.
"""
import ctypes, os, pathlib, re, shutil, sqlite3, subprocess, sys, time
import win32api, win32con, win32gui, win32process, win32ui

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve()
data = tmp / "donnees"; data.mkdir(parents=True, exist_ok=True)
(data / "applications.txt").write_text("vscodium.exe=complet\n", "utf-8")
(data / "widget.txt").write_text("visible\n")
if len(sys.argv) > 3: shutil.copy(sys.argv[3], data / "journal.db")
env = {**os.environ, "DECLIC_ESSAI": str(data)}
ctypes.windll.user32.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
failed = []

def find(ok, wait=15):
    end = time.time() + wait
    while time.time() < end:
        r = []; win32gui.EnumWindows(lambda h, _: r.append(h) if win32gui.IsWindowVisible(h) and ok(h) else None, None)
        if r: return r[0]
        time.sleep(.05)
    raise SystemExit("fenêtre introuvable")

def front(h):
    win32api.keybd_event(win32con.VK_MENU, 0, 0, 0)
    try: win32gui.SetForegroundWindow(h)
    except Exception: pass
    win32api.keybd_event(win32con.VK_MENU, 0, 2, 0); time.sleep(.6)

def picture(h, save=None):
    _, _, w, hh = win32gui.GetClientRect(h)
    dc = win32gui.GetDC(h); a = win32ui.CreateDCFromHandle(dc); b = a.CreateCompatibleDC()
    m = win32ui.CreateBitmap(); m.CreateCompatibleBitmap(a, w, hh); b.SelectObject(m)
    ctypes.windll.user32.PrintWindow(h, b.GetSafeHdc(), 3); bits = m.GetBitmapBits(True)
    if save:
        from PIL import Image
        Image.frombuffer("RGB", (w, hh), bits, "raw", "BGRX", 0, 1).save(save)
    win32gui.DeleteObject(m.GetHandle()); b.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)
    return hash(bits)

def cpu(pid):
    p = win32api.OpenProcess(0x1000, 0, pid); t = win32process.GetProcessTimes(p)
    return (t["KernelTime"] + t["UserTime"]) / 1e4

def ram(pid):
    return win32process.GetProcessMemoryInfo(win32api.OpenProcess(0x1010, 0, pid))["WorkingSetSize"] / 2**20

def keys():
    c = sqlite3.connect(data / "journal.db")
    try: return c.execute("select coalesce(sum(keys),0) from minutes").fetchone()[0]
    except sqlite3.Error: return 0
    finally: c.close()

def write(h, seconds, watch=None):
    """Tape des mots de quatre lettres ; renvoie les instants où l'écran a changé."""
    start, n, seen, look = time.time(), 0, [], 0
    last = picture(watch) if watch else None
    while time.time() - start < seconds:
        if win32gui.GetForegroundWindow() != h: raise SystemExit("la fenêtre de test n'est plus au premier plan : arrêt")
        vk = 0x20 if n % 5 == 4 else 0x41 + n % 5
        win32api.keybd_event(vk, 0, 0, 0); win32api.keybd_event(vk, 0, 2, 0); n += 1
        if watch and time.time() - look > .15:
            look = time.time(); now = picture(watch)
            if now != last: seen.append(look - start); last = now
        time.sleep(.08)
    return n, seen

def check(label, ok, detail):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, ":", detail, flush=True)

app = subprocess.Popen([exe], env=env, stderr=subprocess.DEVNULL); ed = None
try:
    f = tmp / "direct.txt"; f.write_text("")
    subprocess.Popen([r"C:\Program Files\VSCodium\VSCodium.exe", f"--user-data-dir={tmp/'vs'}", f"--extensions-dir={tmp/'vsx'}",
                      "--disable-workspace-trust", "--skip-welcome", str(f)], stdout=-3, stderr=-3)
    ed = find(lambda h: "direct.txt" in win32gui.GetWindowText(h)); time.sleep(3); front(ed); write(ed, 2); time.sleep(1.5)

    c = cpu(app.pid); write(ed, 10); print(f"      écran fermé : mesure {(cpu(app.pid)-c)/100:.2f} % d'un cœur")
    wid = win32gui.FindWindow("Declic-widget-essai", None); face = lambda: win32gui.GetWindowText(wid)
    time.sleep(3); rest = face(); check("widget éteint sans frappe", rest.startswith("Idle"), rest)
    start = time.time(); faces, n = [], 0
    while time.time() - start < 10:
        t = time.time(); k, _ = write(ed, .4); n += k; faces.append(face())
    real = n * 12 / (time.time() - start); shown = [int(m[1]) for f in faces if (m := re.match(r"Writing\(Some\((\d+)", f))]
    check("widget allumé pendant la frappe", len(shown) > len(faces) * .6, f"{len(shown)} relevés sur {len(faces)}")
    check("widget juste", bool(shown) and abs(shown[-1] - real) <= real * .1, f"affiche {shown[-1:]}, frappe réelle {real:.0f} mots/min")
    check("le widget ne prend pas le focus", win32gui.GetForegroundWindow() == ed, "oui"); picture(wid, tmp / "widget-direct.png")
    subprocess.Popen([exe, "--ecran"], env=env, stderr=-3)
    scr = find(lambda h: win32gui.GetClassName(h) == "Declic-ecran-essai"); pid = win32process.GetWindowThreadProcessId(scr)[1]
    time.sleep(1); front(ed); time.sleep(.8)
    before, r = keys(), ram(pid); picture(scr, tmp / "avant.png")
    n, seen = write(ed, 12, scr); time.sleep(1.6); picture(scr, tmp / "apres.png")
    gaps = [b - a for a, b in zip([0] + seen, seen)]
    check("l'écran suit la frappe", bool(gaps) and max(gaps) < 2, f"{len(seen)} mises à jour en 12 s, plus long écart {max(gaps or [99]):.1f} s")
    check("toutes les touches y sont", n - 6 <= keys() - before <= n, f"{keys()-before} sur {n}")
    c, d = cpu(app.pid), cpu(pid); write(ed, 10)
    print(f"      écran ouvert : mesure {(cpu(app.pid)-c)/100:.2f} %, écran {(cpu(pid)-d)/100:.2f} % d'un cœur, RAM écran {r:.0f} puis {ram(pid):.0f} Mo")
    time.sleep(1.5); d = cpu(pid); time.sleep(4); print(f"      écran ouvert sans frappe : {cpu(pid)-d:.0f} ms de calcul en 4 s")
    win32gui.ShowWindow(scr, win32con.SW_SHOWMINNOACTIVE); time.sleep(.5); front(ed); d = cpu(pid); write(ed, 4)
    print(f"      écran réduit pendant la frappe : {cpu(pid)-d:.0f} ms de calcul")
    time.sleep(1.2); win32gui.PostMessage(scr, win32con.WM_CLOSE, 0, 0); time.sleep(.5)
    check("l'écran fermé, la mesure continue", app.poll() is None and not win32gui.IsWindow(scr), "oui")
finally:
    app.terminate()
    if ed: win32process.TerminateProcess(win32api.OpenProcess(1, 0, win32process.GetWindowThreadProcessId(ed)[1]), 0)
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
