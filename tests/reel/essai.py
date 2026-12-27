"""Essai réel : touches simulées dans des fenêtres de test, puis lecture du journal.

Usage : python essai.py <declic.exe compilé avec --features essai> <dossier temporaire vide>
Ne touche ni aux profils ni aux données habituelles. Dure moins d'une minute.
"""
import glob, os, pathlib, sqlite3, subprocess, sys, time
import win32api, win32con, win32gui, win32process

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve()
here = pathlib.Path(__file__).parent
data = tmp / "donnees"; data.mkdir(parents=True, exist_ok=True)
(data / "applications.txt").write_text(
    "msedge.exe=complet\nfirefox.exe=complet\nvscodium.exe=complet\npython.exe=complet\npowershell.exe=complet\n", "utf-8")
log = open(tmp / "declic.log", "w", encoding="utf-8")
failed, opened = [], []

def total(table="minutes", col="keys"):
    db = data / "journal.db"
    if not db.exists(): return 0
    c = sqlite3.connect(db)
    try: return c.execute(f"select coalesce(sum({col}),0) from {table}").fetchone()[0]
    finally: c.close()

def windows():
    out = []
    win32gui.EnumWindows(lambda h, _: out.append(h) if win32gui.IsWindowVisible(h) and win32gui.GetWindowText(h) else None, None)
    return set(out)

def launch(cmd, title):
    before = windows()
    p = subprocess.Popen(cmd, stdout=subprocess.DEVNULL, stderr=subprocess.DEVNULL); opened.append(p)
    end = time.time() + 15
    while time.time() < end:
        for h in windows() - before:
            if title.lower() in win32gui.GetWindowText(h).lower():
                time.sleep(1.5); front(h); return h
        time.sleep(.1)
    raise SystemExit(f"fenêtre introuvable : {title}")

def front(h):
    if win32gui.GetForegroundWindow() != h:
        win32api.keybd_event(win32con.VK_MENU, 0, 0, 0)
        try: win32gui.SetForegroundWindow(h)
        except Exception: pass
        win32api.keybd_event(win32con.VK_MENU, 0, 2, 0)
        time.sleep(.6)

def press(h, vk, n=1, every=.06):
    for _ in range(n):
        if win32gui.GetForegroundWindow() != h:
            raise SystemExit(f"la fenêtre de test n'est plus au premier plan ({win32gui.GetClassName(win32gui.GetForegroundWindow() or h)}) : arrêt")
        win32api.keybd_event(vk, 0, 0, 0); win32api.keybd_event(vk, 0, 2, 0)
        time.sleep(every)

def expect(label, before, wanted, low=None, field=None, h=None):
    time.sleep(1.9)
    if field and f" {field} " not in win32gui.GetWindowText(h).split("Declic")[1].split("—")[0] + " ":
        failed.append(label + " (test invalide)")
        print("INVALIDE", label, ": les touches ne sont pas arrivées dans le champ :", win32gui.GetWindowText(h), flush=True)
        return
    got = total() - before
    ok = (low if low is not None else wanted) <= got <= wanted
    if not ok: failed.append(label)
    print(f"{'OK   ' if ok else 'ECHEC'} {label} : {got} touches comptées, attendu {wanted if low is None else f'{low} à {wanted}'}", flush=True)

A, TAB, ENTER, F8, F9 = 0x41, 9, 13, 0x77, 0x78

def browser(name, h):
    # Le navigateur ne signale le champ actif qu'après un changement de focus
    # suivant la première demande : on la provoque, puis on reprend le champ.
    press(h, A); time.sleep(1.5); press(h, 0x08); press(h, 0x76); time.sleep(1.5)
    t = total(); press(h, A, 30); expect(f"{name}, texte", t, 30, 24, "a30", h)
    t = total(); press(h, TAB); press(h, A, 12); expect(f"{name}, mot de passe", t, 0, None, "b12", h)
    t = total(); press(h, A, 3, .01); press(h, ENTER); expect(f"{name}, mot de passe rapide puis Entrée", t, 0, None, "b15", h)
    t = total(); press(h, TAB); press(h, A, 6); press(h, F9); press(h, A, 12); expect(f"{name}, mot de passe affiché en clair", t, 0, None, "c18", h)
    t = total(); press(h, TAB); press(h, A, 4, .02); expect(f"{name}, code court avec retour auto", t, 0, None, "d4", h)
    t = total(); press(h, A, 20); expect(f"{name}, reprise dans le champ texte", t, 20, 14, "a50", h)
    t = total(); press(h, F8); time.sleep(.3); press(h, A, 15); expect(f"{name}, onglet Bitwarden", t, 0, None, "a65", h)
    # Même page, titre redevenu ordinaire : seule la page interne révèle le coffre.
    press(h, F8); time.sleep(.3); press(h, 0x75); time.sleep(.5)
    t = total(); press(h, A, 15); expect(f"{name}, coffre intégré à la page", t, 0, None, "f15", h)

app = subprocess.Popen([exe], env={**os.environ, "DECLIC_ESSAI": str(data)}, stderr=log)
try:
    time.sleep(.5)
    page = (here / "page.html").as_uri()
    edge = next(iter(glob.glob(r"C:\Program Files*\Microsoft\Edge\Application\msedge.exe")), None)
    if edge:
        h = launch([edge, f"--user-data-dir={tmp/'edge'}", "--no-first-run", f"--app={page}"], "Essai Declic")
        browser("Edge", h); win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0)
    fx = r"C:\Program Files\Mozilla Firefox\firefox.exe"
    if os.path.exists(fx):
        (tmp / "fx").mkdir(exist_ok=True)
        # Profil neuf : sans ces réglages, un panneau d'accueil prend les touches.
        (tmp / "fx" / "user.js").write_text("".join(f'user_pref("{k}", {v});\n' for k, v in {
            "browser.aboutwelcome.enabled": "false", "browser.preonboarding.enabled": "false",
            "termsofuse.bypassNotification": "true", "browser.shell.checkDefaultBrowser": "false",
            "datareporting.policy.dataSubmissionEnabled": "false"}.items()))
        h = launch([fx, "-no-remote", "-profile", str(tmp / "fx"), page], "Essai Declic")
        browser("Firefox", h); win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0)
    if total("layout_keys", "count"): failed.append("détail par touche dans un navigateur")
    vs = r"C:\Program Files\VSCodium\VSCodium.exe"
    if os.path.exists(vs):
        f = tmp / "essai.txt"; f.write_text("")
        h = launch([vs, f"--user-data-dir={tmp/'vs'}", f"--extensions-dir={tmp/'vsx'}", "--disable-workspace-trust", "--skip-welcome", str(f)], "essai.txt")
        time.sleep(2); front(h)
        t = total(); press(h, A, 30); expect("VSCodium, éditeur", t, 30, 24)
        print("      détail par touche :", total("layout_keys", "count"), "frappes")
        press(h, 0x08, 0)
        win32process.TerminateProcess(win32api.OpenProcess(1, 0, win32process.GetWindowThreadProcessId(h)[1]), 0)
    tk = "import tkinter as t;r=t.Tk();r.title('Essai Tk');e=t.Entry(r,show='*');e.pack();e.focus_force();r.mainloop()"
    h = launch([sys.executable, "-c", tk], "Essai Tk")
    t = total(); press(h, A, 15); expect("Appli sans champ identifiable", t, 0)
    win32gui.PostMessage(h, win32con.WM_CLOSE, 0, 0)
finally:
    app.terminate(); log.close()
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
