# Déclic

Journal de frappe automatique pour Windows : combien tu écris, à quelle vitesse, et quelles touches te ralentissent.

![L'écran « Aujourd'hui », avec des données d'exemple](assets/ecran.png)

Un seul programme d'environ 660 Ko, sans dépendance, avec une icône « D » près de l'horloge. Elle est **bleue** quand le clavier est écouté, **grise** sinon. Seuls des totaux sont enregistrés, sur ton PC : jamais le texte tapé.

## Installation

```powershell
powershell -ExecutionPolicy Bypass -File installer.ps1
```

Le script copie le programme dans `%LOCALAPPDATA%\Programs\Declic`, le lance, et le fait démarrer avec Windows. Le relancer après une compilation met la version installée à jour. S'il trouve WinWPM, l'ancien nom de Déclic, il reprend son journal et ses applications autorisées, puis le remplace.

- **Sur un autre PC** : copier seulement `declic.exe` et `installer.ps1` dans un même dossier, puis lancer la commande. Ni Rust ni Python ne sont nécessaires.
- **Suspendre le démarrage** : Gestionnaire des tâches → *Applications de démarrage* → Déclic → Désactiver.
- **Désinstaller** : même commande avec `-Desinstaller` à la fin. Le journal est conservé.

## Utilisation

1. L'icône « D » apparaît près de l'horloge, éventuellement sous la flèche `^`.
2. Aller dans une application où tu écris, puis clic droit sur l'icône → **Mesurer dans …**.
3. La mesure démarre et s'arrête seule. **Clic gauche** sur l'icône : l'écran « Aujourd'hui ».

## L'écran « Aujourd'hui »

Il montre ta vitesse, ta journée heure par heure, tes applications, et surtout ton clavier : plus une touche est rouge, plus elle est lente **par rapport à ta touche médiane**. Survole une touche pour ses chiffres. L'icône dossier, en haut à droite, ouvre l'emplacement des données. `Échap` ferme la fenêtre.

- La comparaison avec « d'habitude » apparaît après 3 jours d'écriture, sur les 14 derniers jours.
- Une touche se colore à partir de 20 frappes. Les hésitations de plus de 0,7 s ne comptent pas dans le détail par touche.
- Un mot par minute vaut 5 frappes ; « mots écrits » compte les vrais mots.
- Tant qu'il est affiché, il suit ta frappe en direct, environ une fois par seconde. Un mot compte une fois terminé (espace ou entrée).
- L'écran est un processus à part : fermé, il ne consomme rien.

## L'historique

![L'historique sur 30 jours, avec des données d'exemple](assets/historique.png)

Le bouton **Historique** montre ta vitesse jour par jour sur 30 jours, ou semaine par semaine sur un an. Clique sur un jour pour le revoir en entier, sur une semaine pour voir ses jours. Les flèches `‹` `›`, à l'écran ou au clavier, passent d'un jour écrit ou d'une période à l'autre.

- **Ce qui progresse, ce qui résiste** : les 7 derniers jours de la période, comparés aux 4 semaines d'avant. Une touche ou un enchaînement compte à partir de 20 frappes de chaque côté, et un progrès à partir de 5 % et 5 ms.
- « Ce qui résiste » réunit les touches lentes qui ne bougent pas et celles qui ralentissent.
- Un jour de moins d'une minute d'écriture reste consultable, mais n'a pas de point sur la courbe.
- Sur un jour passé, le clavier montre les temps de ce jour-là. Aujourd'hui, il montre les temps depuis le début.

Au départ, **aucune application n'est mesurée**. Les données sont dans `%LOCALAPPDATA%\Declic` : `applications.txt` (liste modifiable à la main) et `journal.db` (SQLite). Chaque PC a son propre journal. Si le format du journal change, Déclic garde d'abord une copie de l'ancien à côté (`journal.ancien.db`).

## Ce qui est protégé

- **Application non autorisée** (jeux compris) : le clavier n'est pas écouté du tout.
- **Toujours refusés, même autorisés par erreur** : Bitwarden et les autres gestionnaires de mots de passe, les pages et fenêtres dont le titre contient « Bitwarden », les jeux des dossiers Steam, Epic, Riot, GOG, Xbox, etc.
- **Champs de mot de passe** : contrôlés avant et après la frappe. Dans le doute, rien n'est compté. Un mot de passe affiché en clair reste refusé.
- **Touches simulées** (saisie automatique de Bitwarden, Espanso) : ignorées.
- **Navigateurs et terminaux** : vitesse et volume seulement, jamais le détail par touche.
- **Sur le disque** : des totaux par minute, par touche et par paire de touches, jamais le texte. Le détail par touche et par paire est daté du jour, sans l'heure. Une paire tapée moins de 10 fois dans la journée (ou depuis le lancement, s'il est plus récent) n'est pas écrite.

## Limites connues

- Un site qui affiche un mot de passe en clair dès le départ, dans un champ sans nom parlant, n'est pas reconnaissable. Même chose pour un mot de passe tapé dans un terminal. Seuls le nombre de touches et la vitesse seraient alors comptés, sauf dans un terminal intégré à un éditeur mesuré avec le détail par touche.
- Une application qui ne déclare pas ses champs à Windows n'est pas mesurée, même si l'icône est bleue.
- Lire le champ actif active les fonctions d'accessibilité de l'application mesurée. Relevé unique dans Firefox pendant la frappe : environ 4 points de CPU (d'un cœur) et 170 Mo de plus. Rien de net dans VSCodium.
- Dans Firefox, le premier champ actif après l'ouverture peut ne pas être mesuré avant un changement de champ.

## Compiler et tester

Rust suffit (`winget install Rustlang.Rustup`, variante `x86_64-pc-windows-gnu`), sans les outils C++ de Microsoft.

```powershell
cargo build --release   # produit target\release\declic.exe
cargo test --lib        # règles de protection et calculs
cargo test --release --lib un_an -- --ignored --nocapture   # taille du journal après un an
```

L'essai réel simule des touches dans Firefox et VSCodium avec des profils temporaires (ne pas toucher au clavier pendant environ une minute, `pywin32` requis) :

```powershell
cargo build --features essai
python tests\reel\essai.py target\debug\declic.exe $env:TEMP\declic-essai
```

`tests\reel\ecran.py`, avec les mêmes arguments, ouvre l'écran sur des journées inventées et en enregistre des images.

`tests\reel\direct.py` vérifie que l'écran suit la frappe en direct et mesure ce que cela coûte.

La version `essai` accepte les touches simulées : ne jamais l'utiliser au quotidien.

| Fichier | Rôle |
|---|---|
| `src/policy.rs` | Où la mesure est permise |
| `src/capture.rs` | Attente des touches jusqu'à confirmation du champ |
| `src/field.rs` | Lecture du champ actif auprès de Windows |
| `src/stats.rs`, `src/store.rs` | Totaux et journal |
| `src/day.rs`, `src/history.rs` | Contenu d'une journée et de l'historique |
| `src/screen.rs` | Dessin de l'écran et navigation |
| `src/main.rs` | Écoute du clavier, icône et menu |

## Licence

Déclic est distribué sous [licence MIT](LICENSE). La police Rethink Sans, incluse dans le programme, reste sous sa propre licence, la [SIL Open Font License](assets/RethinkSans-OFL.txt).
