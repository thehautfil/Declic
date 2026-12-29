"""Essai des exercices et de l'objectif, sans prendre le clavier : les touches sont envoyées à la seule fenêtre de test.

Ne pas toucher au clavier pendant l'essai : une touche Ctrl ou Maj réelle se mêlerait aux touches envoyées.

Usage : python exercice.py <declic.exe compilé avec --features essai> <dossier temporaire> [--clavier | --mots | --anglais | --texte | --series]

--clavier : court essai à part, avec de vraies touches simulées et la mesure en marche (prévenir avant).
--series : essai à part des manches et de leur durée, raccourcies à 12 secondes (70 secondes).
--mots : essai à part des mots difficiles, avec des hésitations simulées (80 secondes).
--texte : essai à part de son propre texte, choisi dans la vraie fenêtre de Windows (50 secondes).
Il vérifie que l'exercice n'entre pas dans la frappe normale, même si Déclic est autorisé par erreur.
"""
import atexit, ctypes, os, pathlib, shutil, sqlite3, subprocess, sys, time
import win32con, win32gui, win32process, win32ui
from PIL import Image

exe, tmp = os.path.abspath(sys.argv[1]), pathlib.Path(sys.argv[2]).resolve() / "exercice"
shutil.rmtree(tmp, ignore_errors=True); data = tmp / "donnees"; data.mkdir(parents=True); (data / "applications.txt").write_text("", "utf-8")
user = ctypes.windll.user32; user.SetProcessDpiAwarenessContext(ctypes.c_void_p(-4)); failed = []

def check(label, ok, detail=""):
    if not ok: failed.append(label)
    print("OK   " if ok else "ECHEC", label, detail, flush=True)

def shot(name):
    l, t, r, b = win32gui.GetWindowRect(h); w, hh = r - l, b - t
    dc = win32gui.GetWindowDC(h); a = win32ui.CreateDCFromHandle(dc); m = a.CreateCompatibleDC(); bmp = win32ui.CreateBitmap()
    bmp.CreateCompatibleBitmap(a, w, hh); m.SelectObject(bmp); user.PrintWindow(h, m.GetSafeHdc(), 2)
    Image.frombuffer("RGB", (w, hh), bmp.GetBitmapBits(True), "raw", "BGRX", 0, 1).save(tmp / f"{name}.png")
    win32gui.DeleteObject(bmp.GetHandle()); m.DeleteDC(); a.DeleteDC(); win32gui.ReleaseDC(h, dc)

def click(x, y):
    if win32gui.IsIconic(h): raise SystemExit("INVALIDE : la fenêtre de test a été réduite, relancer")
    _, _, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); ox, oy = (r - 1280 * s) / 2, (b - 780 * s) / 2
    win32gui.SendMessage(h, win32con.WM_LBUTTONDOWN, 1, int(oy + y * s) << 16 | int(ox + x * s)); time.sleep(.15)

def start():
    global h
    p = subprocess.Popen([exe, "--ecran"], env={**os.environ, "DECLIC_ESSAI": str(data)}, stderr=open(tmp / "fautes.txt", "w"))
    end = time.time() + 5; h = 0
    while not h and time.time() < end: h = win32gui.FindWindow("Declic-ecran-essai", None); time.sleep(.02)
    time.sleep(.5); return p

def press(vk, held=False):
    win32gui.PostMessage(h, win32con.WM_KEYDOWN, vk, user.MapVirtualKeyW(vk, 0) << 16 | 1 | (1 << 30 if held else 0))

def rows(sql):
    if not (data / "journal.db").exists(): return [(0,)]
    c = sqlite3.connect(data / "journal.db"); r = c.execute(sql).fetchall(); c.close(); return r

# Un identifiant de disposition tient sur 64 bits : sans ces types, certains sont tronqués et aucune touche n'est trouvée.
user.GetKeyboardLayout.restype = ctypes.c_void_p; user.VkKeyScanExW.argtypes = [ctypes.c_wchar, ctypes.c_void_p]
user.ToUnicodeEx.argtypes = [ctypes.c_uint, ctypes.c_uint, ctypes.c_char_p, ctypes.c_wchar_p, ctypes.c_int, ctypes.c_uint, ctypes.c_void_p]
LAYOUT = user.GetKeyboardLayout(0); DEAD = {"â": "a", "ê": "e", "î": "i", "ô": "o", "û": "u"}
def dead(c):
    """Touche morte, avec 256 en plus s'il faut Maj."""
    for code in range(1, 0x57):
        vk = user.MapVirtualKeyExW(code, 1, ctypes.c_void_p(LAYOUT)); b = ctypes.create_unicode_buffer(5)
        for shift in (0, 1):
            keys_ = bytearray(256); keys_[16] = 128 * shift
            if vk and user.ToUnicodeEx(vk, code, bytes(keys_), b, 4, 4, LAYOUT) < 0 and b.value[:1] == c: return vk | shift << 8
    raise SystemExit(f"INVALIDE : pas de touche morte {c} sur ce clavier")
def keys(c):
    if c in DEAD: return [dead("^") & 255, user.VkKeyScanExW(DEAD[c], LAYOUT) & 255]
    if c == "ë" or c == "ï": return None          # demande Maj, impossible à envoyer à une seule fenêtre
    return [user.VkKeyScanExW(c, LAYOUT) & 255]
def state():
    """Version d'essai : le titre donne la position (-2 pendant une pause) et ce qui reste à taper."""
    at, bar, rest = win32gui.GetWindowText(h).partition("|"); return (int(at), rest) if bar else (-1, "")
text = lambda: state()[1]

def moved(at, again=None):
    """Attend que la fenêtre ait vraiment traité la touche : lire trop tôt décalerait tout d'une lettre."""
    end = time.time() + 3; late = time.time() + 1
    while (now := state()[0]) == at and time.time() < end:
        time.sleep(.003)
        # Une touche réelle (Ctrl, Maj) tenue au même moment dans une autre fenêtre peut en faire perdre une.
        if again and time.time() > late: print("      touche perdue, renvoyée", again, "à", at); [press(vk) for vk in again]; again = None
    if now not in (at + 1, -1, -2):
        held = [k for k in (16, 17, 18, 20, 91) if user.GetAsyncKeyState(k) & 0x8000]
        raise SystemExit(f"INVALIDE : position {now} après {at}, reste {state()[1][:12]!r}, touches de contrôle {held}, au premier plan : {win32gui.GetForegroundWindow() == h}")

def write(seconds, step=.085, slow=(), wrong=0, words=False):
    """Recopie le texte demandé ; les touches de `slow` prennent plus de temps, une faute toutes les `wrong` lettres."""
    end, n, faults, missed = time.time() + seconds, 0, 0, -1
    while time.time() < end:
        at, rest = state()
        if not rest or at == -2: break
        c = rest[0]; k = keys(c); n += 1
        if k is None: k = [32]; faults += 1        # faute assumée
        time.sleep(step + (.13 if c in slow else 0))
        if wrong and n % wrong == 0 and k != [32] and at != missed:
            press(ord("W") if c != "w" else ord("X")); faults += 1
            if words: time.sleep(.15); missed = at
            else: moved(at)
            continue
        for vk in k: press(vk); time.sleep(.02)
        moved(at, k)
    return n, faults

if "--clavier" in sys.argv:
    (data / "applications.txt").write_text("declic.exe = complet\n", "utf-8")
    main = subprocess.Popen([exe], env={**os.environ, "DECLIC_ESSAI": str(data)}, stderr=subprocess.DEVNULL); atexit.register(main.kill)
    time.sleep(1); p = start(); atexit.register(p.kill); user.keybd_event(win32con.VK_MENU, 0, 0, 0); win32gui.SetForegroundWindow(h)
    user.keybd_event(win32con.VK_MENU, 0, 2, 0); time.sleep(.5); click(1094, 475)
    def real(code):
        vk, shift = code & 255, code >> 8 & 1
        if shift: user.keybd_event(16, 0, 0, 0)
        user.keybd_event(vk, user.MapVirtualKeyW(vk, 0), 0, 0); user.keybd_event(vk, user.MapVirtualKeyW(vk, 0), 2, 0)
        if shift: user.keybd_event(16, 0, 2, 0)
    def write_real(seconds):
        end, n = time.time() + seconds, 0
        while time.time() < end and (rest := text()):
            if win32gui.GetForegroundWindow() != h: raise SystemExit("fenêtre de test plus au premier plan : essai arrêté")
            at = state()[0]; c = rest[0]; two = {**{k: "^" + v for k, v in DEAD.items()}, "ë": "¨e", "ï": "¨i"}.get(c, c); n += 1
            for k in two: real(dead(k) if k in "^¨" else user.VkKeyScanExW(k, LAYOUT)); time.sleep(.05)
            moved(at)
        return n
    def finish():
        press(win32con.VK_ESCAPE); time.sleep(1); return rows("SELECT chars, missed FROM exercises ORDER BY id DESC LIMIT 1")
    n = write_real(33)
    r = finish()
    # Une citation : majuscules et ponctuation, donc la touche Maj.
    click(367, 663); click(960, 481); shift = write_real(33); q = finish()
    check("citation avec Maj, sans faute", q == [(shift, 0)], f"{q} pour {shift}")
    win32gui.PostMessage(win32gui.FindWindow("Declic-essai", None), win32con.WM_CLOSE, 0, 0); main.wait(5)
    check("vraies touches, accents compris, sans faute", r == [(n, 0)], f"{r} pour {n}")
    check("la mesure n'a rien compté", all(rows(f"SELECT count(*) FROM {t}")[0][0] == 0 for t in ("minutes", "layout_keys", "layout_pairs")))
    print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))

if "--anglais" in sys.argv:
    words = set(pathlib.Path(__file__).parents[2].joinpath("assets/mots-en.txt").read_text("utf-8").split())
    lang = lambda: (data / "exercices.txt").read_text("utf-8").strip() if (data / "exercices.txt").exists() else ""
    p = start(); atexit.register(p.kill); click(1069, 47); check("français au départ", lang() == ""); shot("choix-francais")
    click(356, 156); check("anglais gardé", lang() == "langue = anglais", lang()); click(151, 481)
    shown = text().split(" ")[:-1]; check("mots anglais", shown and set(shown) <= words, " ".join(shown)[:60]); shot("mots-anglais")
    n, _ = write(33); press(win32con.VK_ESCAPE); time.sleep(.6); shot("resultat-anglais")
    check("gardé à part du français", rows("SELECT kind, missed FROM exercises") == [(11, 0)], rows("SELECT kind, missed, active_ms FROM exercises"))
    p.kill(); p.wait()
    # Un objectif sur le « é » : absent des textes anglais.
    c = sqlite3.connect(data / "journal.db"); c.execute("DELETE FROM goals"); c.execute("INSERT INTO goals(day, exercise, first, second, space, daily, start_ms, target_ms, state) VALUES(1, 0, ?, 0, 0, 0, 260, 230, 0)", (keys("é")[0],)); c.commit(); c.close()
    p = start(); shot("objectif-anglais"); click(1069, 47); shot("choix-anglais"); click(960, 481)
    check("langue retrouvée, citation anglaise", text().isascii(), text()); press(win32con.VK_ESCAPE); time.sleep(.3)
    click(256, 156); check("retour au français", lang() == "langue = français", lang()); shot("choix-retour"); p.kill()
    print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))

if "--texte" in sys.argv:
    mine = tmp / "Mes notes d'été.md"; secret = "zirconium"
    mine.write_text("---\ntags: prive\n---\n# Réunion du 12\n\nLe **zirconium** coûte 35 € : c’est « cher », dit Zoé. École, œuvre et [lien](http://x.fr).\n\n"
                    + "Une phrase simple pour continuer, avec le zirconium et des mots de tous les jours. " * 12, "utf-8")
    config = lambda: (data / "exercices.txt").read_text("utf-8") if (data / "exercices.txt").exists() else ""
    def pick(path, ok=True):
        """Choisit un fichier dans la fenêtre de Windows, par messages envoyés à elle seule."""
        _, _, r, b = win32gui.GetClientRect(h); s = min(r / 1280, b / 780); x, y = (760 if "texte = " not in config() else 936, 699)
        win32gui.PostMessage(h, win32con.WM_LBUTTONDOWN, 1, int((b - 780 * s) / 2 + y * s) << 16 | int((r - 1280 * s) / 2 + x * s))
        d, end = 0, time.time() + 10
        while not d and time.time() < end: d = win32gui.FindWindow("#32770", "Choisis ton texte"); time.sleep(.05)
        if not d: raise SystemExit("ECHEC : la fenêtre de choix ne s'ouvre pas")
        time.sleep(1.2); found = []
        win32gui.EnumChildWindows(d, lambda c, _: found.append(c) if win32gui.GetClassName(c) == "Edit" and win32gui.GetDlgCtrlID(c) == 1148 else None, None)
        win32gui.SendMessage(found[0], win32con.WM_SETTEXT, 0, str(path)); time.sleep(.2)
        win32gui.PostMessage(d, win32con.WM_COMMAND, 1 if ok else 2, 0); end = time.time() + 5
        while win32gui.IsWindow(d) and time.time() < end: time.sleep(.05)
        time.sleep(.4)
    p = start(); atexit.register(p.kill); click(1031, 47); shot("texte-sans"); pick(mine, ok=False); check("annuler ne change rien", config() == "", config())
    pick(mine); check("emplacement gardé", config().splitlines() == ["langue = français", f"texte = {mine}"], config()); shot("texte-choisi")
    click(356, 156); check("changer de langue garde le fichier", f"texte = {mine}" in config() and "anglais" in config())
    click(760, 699); time.sleep(.2); check("titre d'abord, sans l'en-tête", text().startswith("Réunion du 12 Le zirconium coûte 35 €"), text()); shot("texte-debut")
    typed, n, end = "", 0, time.time() + 34
    while time.time() < end and (rest := text()):
        at, c = state()[0], rest[0]; typed += c; n += 1; k = keys(c) if c.islower() and c not in "ëï" or c == " " else None
        time.sleep(.05)
        if k: [press(vk) for vk in k]
        # Majuscules, chiffres et signes : la lettre envoyée directement, après une touche pour l'heure.
        else: press(16); win32gui.PostMessage(h, win32con.WM_CHAR, ord(c), 0)
        moved(at)
        if n == 40: shot("texte-pendant")
    check("typographie adaptée au clavier", ": c'est \"cher\", dit Zoé. " in typed and ", oeuvre et lien." in typed and "http" not in typed, typed[30:130])
    press(win32con.VK_ESCAPE); time.sleep(.6); shot("texte-resultat")
    check("gardé à part, sans faute", rows("SELECT kind, chars, missed FROM exercises") == [(4, n, 0)], f"{rows('SELECT kind, chars, missed FROM exercises')} pour {n}")
    digits = {user.VkKeyScanExW(c, LAYOUT) & 255 for c in "0123456789"} - {keys(c)[0] for c in "éèàùç'-,;:!?."}
    noted = {r[0] for r in rows("SELECT first FROM exercise_spots")} if rows("SELECT count(*) FROM sqlite_master WHERE name='exercise_spots'")[0][0] else set()
    check("chiffres non mesurés", not digits & noted, digits & noted)
    left = [f.name for f in data.iterdir() if any(w in f.read_bytes() for w in (secret.encode(), "Réunion".encode(), secret.encode("utf-16-le")))]
    check("aucun mot du fichier dans le dossier de Déclic", not left, left)
    check("rien dans la frappe normale", all(rows(f"SELECT count(*) FROM {t}")[0][0] == 0 for t in ("minutes", "layout_keys", "layout_pairs")))
    press(win32con.VK_ESCAPE); time.sleep(.3); click(1031, 47); shot("texte-apres")
    bad = tmp / "faux.txt"; bad.write_bytes(b"PK\0\0" * 90); pick(bad); shot("texte-refuse"); check("fichier refusé : le précédent reste", f"texte = {mine}" in config())
    mine.unlink(); click(760, 699); shot("texte-disparu"); check("fichier disparu : pas d'exercice", text() == "")
    click(1072, 699); check("oublié", config().splitlines() == ["langue = anglais"], config()); shot("texte-oublie"); p.kill()
    print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))

if "--series" in sys.argv:
    os.environ["DECLIC_ESSAI_MANCHE"] = "12000"
    config = lambda: (data / "exercices.txt").read_text("utf-8") if (data / "exercices.txt").exists() else ""
    count = lambda: rows("SELECT count(*) FROM exercises")[0][0]
    esc = lambda: (press(win32con.VK_ESCAPE), time.sleep(.4))
    p = start(); atexit.register(p.kill); click(1214, 47); shot("reglage-duree")
    click(1202, 411); check("durée gardée", "durée = 1 × 3" in config(), config()); click(1082, 411); check("3 × 1 par défaut, non écrit", "durée" not in config(), config())
    esc(); click(1031, 47); shot("choix"); click(555, 481); n, faults = write(20, .04); check("pause après la première manche", state()[0] == -2)
    was = text(); [(press(vk), time.sleep(.09)) for vk in map(ord, "ESTAR ")]; time.sleep(.2); check("les doigts qui continuent ne lancent rien", state() == (-2, was)); shot("pause-1")
    time.sleep(1); press(32); time.sleep(.2); check("Espace ouvre la manche, sans faute", state()[0] > 0 and text() == was, state()); shot("manche-2")
    n2, f2 = write(20, .09); check("deuxième pause", state()[0] == -2); time.sleep(.9); shot("pause-2"); at = text()
    n3, _ = write(0) if state()[0] != -2 else (0, 0); [press(vk) for vk in keys(at[0])]; time.sleep(.2); check("la bonne lettre lance et compte", text() == at[1:] + text()[-1], text())
    n3, f3 = write(20, .06); time.sleep(.3); check("fini après trois manches", text() == ""); [(press(vk), time.sleep(.09)) for vk in map(ord, "ESTAR ")]; time.sleep(.3); shot("resultat")
    r = rows("SELECT chars, missed, active_ms FROM exercises"); check("un seul exercice gardé, espaces passés non comptés", len(r) == 1 and r[0][0] == n + n2 + n3 + 1 - faults - f2 - f3 and r[0][2] < 40000, f"{r} pour {n + n2 + n3 + 1}")
    esc(); click(1031, 47); click(960, 481); write(20, .05); shot("pause-citation"); time.sleep(.9); press(13); time.sleep(.2); check("Entrée lance aussi", state()[0] > 0); shot("citation-2"); esc()
    check("deux manches trop courtes : pas gardées", count() == 1); p.kill()
    print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))

if "--mots" in sys.argv:
    # Trois mots sur lesquels on bloque après la troisième lettre, à chaque passage ; un autre est raté à chaque fois.
    (data / "exercices.txt").write_text("durée = 1 × 3\n", "utf-8")    # d'une traite
    p = start(); atexit.register(p.kill); click(1031, 47); click(150, 481); end = time.time() + 75; done = ""; hard, bad, passes = [], None, {}
    def tap(c):
        # ë et ï demandent Maj : envoyer directement le caractère.
        if keys(c) is None: win32gui.PostMessage(h, win32con.WM_CHAR, ord(c), 0)
        for vk in keys(c) or []: press(vk); time.sleep(.012)
    while time.time() < end and (rest := text()):
        c = rest[0]; at = state()[0]; so_far = done.split(" ")[-1]; word = (so_far + rest).split(" ")[0]
        if not so_far and c != " ":
            if done.count(" ") > 25 and len(word) >= 7 and word not in passes:
                if len(hard) < 3 and word != bad: hard.append(word)
                elif not bad: bad = word
            passes[word] = passes.get(word, 0) + 1
        time.sleep(.045 + (.4 if word in hard and len(so_far) == 3 else 0))
        if word == bad and len(so_far) == 2: press(ord("W") if c != "w" else ord("X")); time.sleep(.1)
        tap(c); moved(at); done += c
    press(win32con.VK_ESCAPE); time.sleep(.6); shot("resultat-mots")
    print("      attendus :", hard, "et raté :", bad, {w: passes[w] for w in [*hard, bad] if w})
    said = (tmp / "fautes.txt").read_text("utf-8")
    check("mots hésitants revenus", all(passes[w] >= 2 for w in hard if not (done + " ").endswith(w + " ")), "")
    found = [l.split(" ")[1] for l in said.splitlines() if l.startswith("difficile ")]
    check("mots difficiles trouvés", all(w in found for w in [*hard, bad] if passes[w] >= 2), str(found))
    check("rien d'autre", not set(found) - {*hard, bad}, str(set(found) - {*hard, bad}))
    check("aucun mot dans le journal", not any(w.encode("utf-8") in f.read_bytes() for f in data.iterdir() for w in [*hard, bad]))
    print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))

p = start(); atexit.register(p.kill); shot("sans-donnees")
check("aucun titre hors exercice", text() == "")
click(1094, 475); check("le bilan démarre depuis l'objectif", len(text()) == 40, repr(text())); shot("bilan-debut")
write(4); shot("bilan"); press(win32con.VK_ESCAPE); time.sleep(.4)
check("arrêté trop tôt : rien n'est gardé", text() == "" and not rows("SELECT count(*) FROM exercises")[0][0])
shot("choix-vide"); click(151, 699)
proc = win32process.GetProcessTimes; c0 = proc(p._handle); t0 = time.time(); n, faults = write(36, .05, slow="ép", wrong=25); c1 = proc(p._handle)
cost = sum(c1[k] - c0[k] for k in ("KernelTime", "UserTime")) / 1e4
print(f"      {n} touches : {cost / n:.1f} ms de calcul par touche, {cost / 10 / (time.time() - t0):.1f} % d'un cœur")
press(win32con.VK_ESCAPE); time.sleep(.6); shot("resultat")
r = rows("SELECT kind, chars, missed, active_ms FROM exercises"); check("bilan gardé", len(r) == 1 and r[0][0] == 0, str(r)); check("fautes comptées juste", r[0][2] == faults, f"{r[0][2]} pour {faults}")
check("rien dans la frappe normale", all(rows(f"SELECT count(*) FROM {t}")[0][0] == 0 for t in ("minutes", "layout_keys", "layout_pairs")))
g = rows("SELECT first, second, start_ms, target_ms, daily FROM goals"); check("un seul objectif, sur une touche ralentie", len(g) == 1 and g[0][4] == 0, str(g))
press(win32con.VK_ESCAPE); time.sleep(.4); shot("objectif"); click(1031, 47); shot("choix")

click(150, 481); first = text(); word = first.split()[0]; press(ord("W") if word[0] != "w" else ord("X")); time.sleep(.2)
check("mots : une faute n'avance pas", text().split()[0] == word); shot("mots-faute"); write(3, wrong=6, words=True); shot("mots")
was = text(); [press(ord("K"), held=True) for _ in range(5)]; time.sleep(.2); check("touche maintenue ignorée", text() == was)
time.sleep(1); press(win32con.VK_ESCAPE); time.sleep(.3)
click(555, 481); write(3, wrong=9); shot("enchainements"); press(win32con.VK_ESCAPE); time.sleep(.3)
click(960, 481); first = text(); shot("citation-debut"); press(ord("W")); time.sleep(.2); check("citation : une faute avance", text() != first)
spent = lambda: sum(proc(p._handle)[k] for k in ("KernelTime", "UserTime")) / 1e4
time.sleep(2.5); c = spent(); time.sleep(4); idle = spent() - c; check("exercice laissé en plan : presque rien", idle < 40, f"{idle:.0f} ms de calcul en 4 s")
press(win32con.VK_BACK); time.sleep(.2); check("citation : on peut corriger", text() == first)
press(ord("W")); time.sleep(.2)
write(5); shot("citation")
win32gui.SetWindowPos(h, 0, 0, 0, 820, 540, win32con.SWP_NOMOVE | win32con.SWP_NOZORDER); time.sleep(.3); shot("citation-petite")
press(win32con.VK_ESCAPE); time.sleep(.3)
[press(win32con.VK_ESCAPE) or time.sleep(.3) for _ in range(2)]
check("Échap revient puis ferme", p.wait(5) == 0)
print("ECHECS :", failed or "aucun"); sys.exit(bool(failed))
