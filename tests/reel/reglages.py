"""Essai réel : la page Réglages et la carte « Mesurer dans… ? ».

Usage : python reglages.py <declic.exe compilé avec --features essai> <dossier temporaire>
Ouvre quelques fenêtres pendant une minute. Aucune touche simulée ; les clics ne vont qu'aux fenêtres de test.
"""
import ctypes, os, pathlib, shutil, subprocess, sys, time, winreg
import win32api, win32con, win32gui, win32process, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "reglages"
shutil.rmtree(tmp, ignore_errors=True); tmp.mkdir(parents=True)
user = ctypes.windll.user32; user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4))
failed, started = [], []
KEY = r"Software\Declic-essai"
FAKE = """import sys, tkinter as t
r=t.Tk(); r.title(sys.argv[1]); r.geometry('500x300+200+200')
if 'plein' in sys.argv: r.attributes('-fullscreen', True)
r.after(100, lambda: (r.lift(), r.focus_force())); r.mainloop()"""

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, detail, flush=True)

def wait(f, seconds=5):
    end = time.time() + seconds
    while time.time() < end:
        if r := f(): return r
        time.sleep(.05)
    return f()

def window(cls):
    h = win32gui.FindWindow(cls, None); return h if h and win32gui.IsWindowVisible(h) else 0

def shot(h, name):
    _, _, w, hh = win32gui.GetClientRect(h)
    dc = win32gui.GetDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); b = win32ui.CreateBitmap()
    b.CreateCompatibleBitmap(a, w, hh); m.SelectObject(b); user.PrintWindow(h, m.GetSafeHdc(), 3)
    Image.frombuffer("RGB", (w, hh), b.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(tmp / f"{name}.png")
    win32gui.DeleteObject(b.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)

def folder(name, apps="", offers=None):
    d = tmp / name; d.mkdir(); (d / "applications.txt").write_text(apps, "utf-8")
    if offers is not None: (d / "propositions.txt").write_text(offers, "utf-8")
    return d

def run(d, *args, ask=None, log=None):
    env = {**os.environ, "DECLIC_ESSAI": str(d), **({"DECLIC_ESSAI_PROPOSER": str(ask)} if ask else {})}
    p = subprocess.Popen([exe, *args], env=env, stderr=open(log, "w") if log else subprocess.DEVNULL); started.append(p); return p

def click(h, x, y):
    _, _, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); ox, oy = (r - 1280 * s) / 2, (b - 780 * s) / 2
    win32gui.PostMessage(h, win32con.WM_LBUTTONDOWN, 1, int(oy + y * s) << 16 | int(ox + x * s)); time.sleep(.3)

def settings(d):
    run(d, "--ecran"); h = wait(lambda: window("Declic-ecran-essai")); time.sleep(.4); click(h, 1214, 47); return h

def shut(h, p=None):
    win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0)
    if p: p.wait(5)
    else: wait(lambda: not win32gui.IsWindow(h))

def text(d, f): return (d / f).read_text("utf-8") if (d / f).exists() else ""

def cpu(p):
    t = win32process.GetProcessTimes(p._handle); return (t["KernelTime"] + t["UserTime"]) / 1e4

def fake(title, *args):
    """Fausse application non autorisée, mise au premier plan."""
    p = subprocess.Popen([sys.executable, "-c", FAKE, title, *args]); started.append(p)
    h = wait(lambda: win32gui.FindWindow("TkTopLevel", title)); time.sleep(.4)
    if user.GetForegroundWindow() != h: win32gui.ShowWindow(h, 6); time.sleep(.3); win32gui.ShowWindow(h, 9); time.sleep(.4)
    if user.GetForegroundWindow() != h: raise SystemExit("INVALIDE : la fausse application n'est pas au premier plan")
    return h, p

def ahead(h):
    if (f := user.GetForegroundWindow()) != h: raise SystemExit(f"INVALIDE : une autre fenêtre est passée devant ({win32gui.GetClassName(f) if f else 'aucune'})")

def card(seconds, front):
    """Attend la carte ; un mouvement de souris nul dit à Windows que quelqu'un est là."""
    end = time.time() + seconds
    while time.time() < end:
        ahead(front); user.mouse_event(1, 0, 0, 0, 0)
        if h := window("Declic-carte-essai"): return h
        time.sleep(.2)
    return 0

def answer(h, x):
    _, _, w, _ = win32gui.GetClientRect(h); at = 108 * w // 326 << 16 | x * w // 326
    win32gui.PostMessage(h, win32con.WM_LBUTTONDOWN, 1, at); win32gui.PostMessage(h, win32con.WM_LBUTTONUP, 0, at); time.sleep(.5)

try:
    # 1. L'écran seul, sans mesure en marche.
    d = folder("vide"); h = settings(d); shot(h, "vide"); shut(h)
    apps = "bitwarden.exe = complet\nchrome.exe = compteurs\nclaude.exe = complet\nfirefox.exe = compteurs\nobsidian.exe = complet\nolk.exe = complet\nwinword.exe = compteurs\n"
    d = folder("pleine", apps, "discord.exe = refusée\nspotify.exe = refusée\nzoom.exe = refusée\nslack.exe = refusée\n"); (d / "Declic.lnk").write_text("")
    h = settings(d); shot(h, "pleine")
    click(h, 641, 239 + 62); check("retirer", "chrome.exe" not in text(d, "applications.txt") and "chrome.exe = refusée" in text(d, "propositions.txt"))
    click(h, 523, 239 + 62); check("détail par touche coupé", "claude.exe = compteurs" in text(d, "applications.txt"))
    click(h, 677, 181); shot(h, "suite"); click(h, 641, 239); check("page suivante, retirer la bonne", "winword.exe" not in text(d, "applications.txt") and "obsidian.exe" in text(d, "applications.txt"))
    click(h, 641, 621); check("mesurer une refusée", "chrome.exe = compteurs" in text(d, "applications.txt") and "chrome.exe" not in text(d, "propositions.txt"))
    click(h, 1206, 320); check("ne plus proposer", "proposer = non" in text(d, "propositions.txt"))
    start = lambda: winreg.QueryValueEx(winreg.OpenKey(winreg.HKEY_CURRENT_USER, KEY), "Declic.lnk")
    click(h, 1206, 395); v, t = start(); check("démarrage coupé", v[0] == 3 and len(v) == 12 and t == 3, v.hex()); shot(h, "options")
    click(h, 1206, 395); check("démarrage remis", start()[0][0] == 2)
    win32gui.SetWindowPos(h, 0, 0, 0, 820, 540, 6); time.sleep(.3); shot(h, "petite"); shut(h)

    # 2. La carte.
    title = "Compte rendu"; d = folder("carte"); (d / "widget.txt").write_text("visible\n"); log = tmp / "mesure.txt"
    app = run(d, ask=3000, log=log); wait(lambda: win32gui.FindWindow("Declic-essai", None)); w, fp = fake(title)
    c = card(14, w); name = win32gui.GetWindowText(c) if c else ""; check("la carte apparaît", "Python" in name, name)
    if c:
        check("sans prendre le focus", user.GetForegroundWindow() == w)
        a, b = win32gui.GetWindowRect(c), win32gui.GetWindowRect(window("Declic-widget-essai"))
        check("à côté du widget", a[3] <= b[1] or a[2] <= b[0], f"{a} {b}"); check("notée une fois", "sans réponse 1" in text(d, "propositions.txt"))
        shot(c, "carte"); time.sleep(.7); answer(c, 90); check("la carte se ferme", not win32gui.IsWindow(c))
    check("oui : autorisée", "python.exe = complet" in text(d, "applications.txt"), repr(text(d, "applications.txt").splitlines()[-1:]))
    check("oui : mesurée aussitôt", log.read_text("utf-8").splitlines()[-1].endswith("Ok(Full)"), log.read_text("utf-8").splitlines()[-1])
    h = settings(d); shot(h, "en-marche")
    click(h, 1206, 245); check("widget masqué depuis les réglages", not window("Declic-widget-essai"))
    click(h, 1206, 470); shot(h, "pause"); state = lambda: user.SendMessageW(win32gui.FindWindow("Declic-essai", None), 0x8005, 0, 0)
    check("pause depuis les réglages", state() == 3, state()); click(h, 1206, 470); check("reprise", state() == 1, state())
    click(h, 641, 239); check("retirée pendant la mesure", "python.exe = refusée" in text(d, "propositions.txt")); shut(h)
    win32gui.ShowWindow(w, 6); time.sleep(.3); win32gui.ShowWindow(w, 9); time.sleep(.6); ahead(w)
    time.sleep(.3); check("n'est plus écoutée", log.read_text("utf-8").splitlines()[-1].endswith("Err(NotApproved)"), log.read_text("utf-8").splitlines()[-1])
    check("refusée : plus de question", not card(7, w))
    u = cpu(app); time.sleep(5); print(f"      au repos : {cpu(app) - u:.0f} ms de calcul en 5 s")
    shut(win32gui.FindWindow("Declic-essai", None), app); fp.kill()

    # 3. Les cas où il ne faut rien demander.
    d = folder("jamais"); app = run(d, ask=2500)
    for name, args in (("Coffre Bitwarden", ()), ("Film", ("plein",))):
        w, fp = fake(name, *args)
        if args:
            q = ctypes.c_int(); ctypes.windll.shell32.SHQueryUserNotificationState(ctypes.byref(q)); check("Windows signale le plein écran", q.value != 5, q.value)
        check(f"pas de question : {name}", not card(8, w)); fp.kill(); time.sleep(.3)
    w, fp = fake("Notes"); c = card(12, w); check("question ensuite", bool(c))
    if c: time.sleep(.8); shot(c, "carte-2"); answer(c, 237); check("non : refusée", "python.exe = refusée" in text(d, "propositions.txt") and "python.exe" not in text(d, "applications.txt"))
    shut(win32gui.FindWindow("Declic-essai", None), app); fp.kill()
finally:
    for p in started:
        if p.poll() is None: p.kill()
    try: winreg.DeleteKey(winreg.HKEY_CURRENT_USER, KEY)
    except OSError: pass
print("ECHECS :", ", ".join(failed) or "aucun"); sys.exit(bool(failed))
