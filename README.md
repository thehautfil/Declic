# Déclic

Journal de frappe automatique pour Windows : combien tu écris, à quelle vitesse, et quelles touches te ralentissent. Jour par jour, tu vois si tu progresses. Des exercices en trois fois une minute travaillent ce qui te freine.

![L'écran « Aujourd'hui », avec des données d'exemple](assets/ecran.png)

Un seul programme d'environ 1 Mo, sans dépendance, avec une icône « D » près de l'horloge. Elle est **bleue** quand le clavier est écouté, **grise** sinon. Seuls des totaux sont enregistrés, sur ton PC : jamais tes phrases, et aucun mot sauf si tu allumes [une option](#tes-mots-difficiles) limitée à des mots courants.

## Installation

**Déclic est en bêta.** Il faut Windows 10 (version 1809 ou plus récente) ou Windows 11, en 64 bits. Il n'a été essayé que sur Windows 11.

1. Télécharge le fichier `Declic-….zip` de la [dernière version](https://github.com/thehautfil/Declic/releases).
2. Clic droit sur le fichier → **Extraire tout**.
3. Double-clique sur **Installer.cmd**.

**Windows affichera un avertissement**, car Déclic n'est pas signé : la signature coûte plusieurs centaines d'euros par an. Si tu choisis de lui faire confiance : **Informations complémentaires**, puis **Exécuter quand même**. Le code est ici, et tu peux le [compiler toi-même](#compiler-et-tester). Si le « Contrôle intelligent des applications » de Windows est actif, il bloque Déclic sans exception possible : mieux vaut attendre une version signée que de le couper.

Un problème, une idée : [ouvre une demande](https://github.com/thehautfil/Declic/issues), avec la version affichée dans les réglages. Ces pages sont publiques : n'y joins pas ton journal.

Depuis le code, après `cargo build --release` :

```powershell
powershell -ExecutionPolicy Bypass -File installer.ps1
```

Le script copie le programme dans `%LOCALAPPDATA%\Programs\Declic`, le lance, et le fait démarrer avec Windows. Le relancer après une compilation met la version installée à jour. S'il trouve WinWPM, l'ancien nom de Déclic, il reprend son journal et ses applications autorisées, puis le remplace.

- **Mettre à jour** : télécharger la nouvelle version et relancer `Installer.cmd`. Le journal et les réglages sont gardés.
- **Suspendre le démarrage** : roue des réglages → **Démarrer avec Windows**. C'est le même interrupteur que dans le Gestionnaire des tâches, et une mise à jour ne le change pas.
- **Désinstaller** : `Desinstaller.cmd`, ou la commande avec `-Desinstaller` à la fin. Le journal est conservé ; pour l'effacer aussi, supprimer `%LOCALAPPDATA%\Declic`.

## Utilisation

1. L'icône « D » apparaît près de l'horloge, éventuellement sous la flèche `^`.
2. Au premier lancement, un accueil en trois étapes explique ce qui est gardé, puis liste tes applications ouvertes : allume celles où tu veux mesurer ta frappe. Au départ, **aucune n'est mesurée**. Cette liste n'est lue qu'en mémoire ; seules celles que tu allumes sont enregistrées.
3. Ensuite, utilise tes applications : Déclic te proposera de mesurer les autres. Pour ne pas attendre, va dans une application où tu écris, puis clic droit sur l'icône → **Mesurer dans …**.
4. Le détail par touche, qui remplit le clavier coloré et les progrès, est activé d'office. Décoche **Avec le détail par touche** dans le même menu, ou coupe-le dans les réglages, pour ne garder que la vitesse. Les navigateurs et les terminaux n'ont jamais ce détail.
5. La mesure démarre et s'arrête seule. **Clic gauche** sur l'icône : l'écran « Aujourd'hui ».
6. Pour ouvrir Déclic sans chercher l'icône : tape son nom dans le menu Démarrer. Là, un clic droit permet aussi de l'épingler.

## L'écran « Aujourd'hui »

Il montre ta vitesse, ta journée heure par heure, tes applications, et surtout ton clavier : plus une touche est rouge, plus elle est lente **par rapport à ta touche médiane**. Survole une touche pour ses chiffres. Tout se fait aussi [au clavier](#au-clavier).

- La comparaison avec « d'habitude » apparaît après 3 jours d'écriture, sur les 14 derniers jours.
- Une touche se colore à partir de 20 frappes. Les hésitations de plus de 0,7 s ne comptent pas dans le détail par touche.
- Un mot par minute vaut 5 frappes ; « mots écrits » compte les vrais mots.
- Tant qu'il est affiché, il suit ta frappe en direct, environ une fois par seconde. Un mot compte une fois terminé (espace ou entrée).
- L'écran est un processus à part : fermé, il ne consomme rien.

## La vitesse en direct

![Le widget pendant l'écriture, au repos, puis dans une application non mesurée](assets/widget.png)

Clic droit sur le « D » → **Afficher ma vitesse en direct** : une petite touche reste au-dessus des autres fenêtres et montre tes mots par minute pendant que tu écris. Glisse-la où tu veux, elle retrouve sa place au prochain lancement. Double-clic : l'écran « Aujourd'hui ». Clic droit : le menu.

- Elle est **allumée** quand tu écris, **éteinte** sinon, avec ta dernière vitesse. « Non mesuré » : cette application n'est pas autorisée.
- Le calcul suit la vitesse « raw » de [Monkeytype](https://github.com/monkeytypegame/monkeytype) : toutes les frappes, divisées par 5, par minute, une mise à jour par seconde. Il porte sur tes 15 dernières secondes d'écriture. Les pauses de plus de 2 s ne comptent pas, et une pause de plus de 5 s remet le compteur à zéro.
- Elle ne reçoit que les frappes déjà contrôlées : un mot de passe ne la fait pas bouger.
- Elle ne prend jamais le focus, et coûte environ 0,3 Mo de mémoire.

## S'entraîner

![L'exercice « Mots difficiles » : une grande touche par lettre](assets/exercice.png)

Le bouton **S'entraîner** propose des exercices en 3 manches d'une minute. Le temps s'arrête quand tu t'arrêtes, et `Échap` termine l'exercice.

![Entre deux manches : la vitesse de chacune, et le texte de la suivante](assets/manches.png)

- Entre deux manches, tu vois ta vitesse, ta justesse et l'écart avec la précédente. La pause dure autant que tu veux : tape la suite, ou `Espace`. Les touches qui t'échappent juste après la fin d'une manche sont ignorées.
- Les manches forment un seul exercice dans le journal. Une minute est courte : l'écart entre deux manches doit beaucoup au hasard. C'est l'ensemble qui sert à suivre tes progrès.
- **Durée d'un exercice**, dans les réglages : 1 × 1, 3 × 1, 5 × 1 ou 1 × 3 minutes. Le bilan garde toujours ses 3 × 1 minute.

Les exercices :

- **Mots difficiles** : un mot à la fois, choisi pour tes touches lentes ou souvent ratées. Un mot raté ou hésitant revient un peu plus loin.
- **Enchaînements** : des suites de mots qui répètent tes enchaînements lents, y compris d'un mot au suivant. Le clavier montre la prochaine touche.
- **Citations** : de grands auteurs du domaine public, à recopier librement.
- **Ton texte** : un fichier `.txt` ou `.md` de ton PC, 2 Mo au plus. Déclic le lit à chaque exercice, sans le copier : ni dans le journal, ni ailleurs. Un texte long commence à un endroit au hasard, un texte court recommence. Les signes que ton clavier ne fait pas sont remplacés (`œ` devient `oe`, `’` devient `'`), les mots impossibles à taper sont retirés, et la mise en forme Markdown disparaît. Les chiffres et les signes comme `€` se tapent, mais n'entrent pas dans le détail par touche.

**Les mots qui t'ont résisté** apparaissent à la fin de l'exercice. Déclic connaît ton temps habituel pour chaque enchaînement de lettres, donc le temps qu'un mot devrait te prendre. S'il est nettement plus long, ce ne sont pas tes doigts qui bloquent, c'est le mot. Un mot n'est cité que si la lenteur ou la faute se répète, et la pause avant le mot n'est jamais comptée. Cette liste n'est pas enregistrée.

**L'objectif**, sur l'écran « Aujourd'hui », porte sur une seule touche ou un seul enchaînement à la fois : « Le ù sous 230 ms ». Un **bilan** de 3 × 1 minute, qui passe toutes les lettres en revue, choisit le premier. Une fois l'objectif atteint, Déclic propose le suivant.

- L'objectif vient de ta frappe de tous les jours si elle a assez de détail, sinon de tes exercices. Les deux mesures ne sont jamais mélangées : on ne tape pas un texte imposé comme on écrit.
- Quand l'objectif vient d'un exercice, Déclic montre aussi si le progrès se retrouve dans ta frappe de tous les jours.
- Les exercices sont gardés à part. Ils ne changent ni ta vitesse du jour, ni ton historique. Un exercice de moins de 30 secondes n'est pas gardé.
- Le passage d'un mot au suivant n'est mesuré que pendant les exercices.
- **Langue des textes**, en haut de la page : français ou anglais. Le reste de l'écran est en français. Les vitesses de chaque langue sont comparées à part ; les temps par touche servent aux deux.
- Les textes s'adaptent à la disposition choisie dans Windows (AZERTY, QWERTY, QWERTZ...) : ce qu'elle ne permet pas de taper est écarté. Sur un QWERTY américain ou britannique sans accents, il reste environ trois mots français sur quatre, et 8 citations sur 38. Les textes anglais, eux, se tapent en entier.
- Chaque disposition a ses propres mesures, exercices et objectif : une même lettre n'y demande pas le même doigt. L'écran montre celles du clavier en cours ; la vitesse et les mots écrits, eux, restent communs. Le détail déjà mesuré avant cette séparation va à la première disposition utilisée ensuite. Les totaux des mots difficiles ne sont pas séparés.

## Tes mots difficiles

![La page « Tes mots », avec des données d'exemple](assets/tes-mots.png)

Roue des réglages → **Repérer mes mots difficiles**. L'option est **éteinte par défaut**. Une fois allumée, le bouton **Tes mots** montre les mots courants que tu écris nettement plus lentement que tes doigts ne l'expliquent, ou que tu corriges souvent, avec la lettre où tu bloques et ce que ces mots ont en commun.

- **Une liste fixe** d'environ 1 600 mots courants et neutres ([la voici](assets/mots-neutres.txt)). Santé, argent, religion, politique, famille : ces mots n'y sont pas. Tout autre mot est oublié aussitôt, jamais écrit ni compté.
- **À partir de 3 fois dans la même journée.** Un mot tapé une ou deux fois dans la journée n'est jamais écrit sur le disque.
- **Des totaux seulement** : combien de fois, en combien de temps, où ça bloque, corrigé ou non. Ni date, ni application, ni ordre.
- **Seulement où le détail par touche est allumé** : jamais dans un navigateur ni un terminal.
- Tout est dans `mots.txt`, que tu peux lire. **Effacer les mots**, sur la page, le vide. Couper l'option arrête tout de suite, et garde les totaux jusqu'à ce que tu les effaces.
- Un mot n'est jugé que si Déclic connaît déjà ton temps habituel pour ses enchaînements de lettres : compte quelques jours. Un mot interrompu par une flèche, un raccourci ou une pause de plus de 2 s ne compte pas ; un clic non plus, sauf si Windows ne le signale pas à Déclic.

## L'historique

![L'historique sur 30 jours, avec des données d'exemple](assets/historique.png)

Le bouton **Historique** montre ta vitesse jour par jour sur 30 jours, ou semaine par semaine sur un an. Clique sur un jour pour le revoir en entier, sur une semaine pour voir ses jours. Les flèches `‹` `›`, à l'écran ou au clavier, passent d'un jour écrit ou d'une période à l'autre.

- **Ce qui progresse, ce qui résiste** : les 7 derniers jours de la période, comparés aux 4 semaines d'avant. Une touche ou un enchaînement compte à partir de 20 frappes de chaque côté, et un progrès à partir de 5 % et 5 ms.
- « Ce qui résiste » réunit les touches lentes qui ne bougent pas et celles qui ralentissent.
- Un jour de moins d'une minute d'écriture reste consultable, mais n'a pas de point sur la courbe.
- Sur un jour passé, le clavier montre les temps de ce jour-là. Aujourd'hui, il montre les temps depuis le début.

## Ta semaine

Le bouton **Ta semaine** résume la semaine en une phrase : ta vitesse comparée à la semaine d'avant, tes sept jours, tes mots et ton temps d'écriture. Une semaine en cours est comparée aux mêmes jours de la précédente. Le lundi, c'est la semaine finie qui s'affiche. Les flèches `‹` `›` remontent le temps.

À côté, **un seul conseil**, avec un bouton pour le suivre : ton objectif en cours s'il y en a un, sinon la touche ou l'enchaînement qui résiste le plus. Déclic ne t'envoie pas de notification.

## Au clavier

| Touche | Effet |
| --- | --- |
| `Tab`, `Maj` + `Tab` | Bouton suivant ou précédent, entouré d'un trait |
| `Entrée`, `Espace` | Activer ce bouton |
| `←` `→` | Jour, semaine ou période d'à côté ; sur la courbe et le clavier dessiné, d'un élément à l'autre |
| `A` `H` `S` `E` `M` `R` | Aujourd'hui, Historique, Ta semaine, S'entraîner, Tes mots (si l'option est allumée), Réglages |
| `1` à `5` | Lancer un exercice depuis « S'entraîner » |
| `Entrée` | L'exercice conseillé depuis « S'entraîner » ; recommencer après un exercice |
| `Échap` | Revenir en arrière, puis fermer |
| `?` | La liste des raccourcis |

Ces touches ne marchent que dans la fenêtre de Déclic. Pendant un exercice, les lettres servent seulement à taper. Aucune n'efface tes données directement : **Tout effacer** demande toujours une confirmation.

Un seul raccourci marche partout dans Windows : `Win` + `Maj` + `D` ouvre Déclic. Il est **éteint par défaut** et s'allume dans la page des raccourcis (`?`). Déclic n'écoute pas le clavier pour ça : c'est Windows qui surveille cette combinaison et prévient Déclic. Si un autre logiciel l'utilise déjà, la page le dit.

## Les réglages

![La page Réglages, avec des données d'exemple](assets/reglages.png)

La roue, en haut à droite de l'écran « Aujourd'hui », ouvre les réglages : les applications mesurées, celles que tu as refusées, la vitesse en direct, les mots difficiles, la durée d'un exercice, le démarrage avec Windows, la pause et le dossier des données. Une application retirée passe dans les refusées et n'est plus écoutée aussitôt.

### « Mesurer dans… ? »

![La carte qui propose de mesurer une application](assets/carte.png)

Quand tu utilises une application qui n'est pas encore mesurée, une petite carte te le propose en bas à droite. Elle ne prend jamais le focus : seul un clic y répond.

- Elle vient après 5 minutes d'utilisation dans la journée. Déclic n'écoute pas le clavier dans cette application, il ne sait donc pas si tu y écris : il regarde seulement laquelle est devant, et si le PC a servi depuis moins d'une minute. Ce temps reste en mémoire, il n'est jamais enregistré.
- Une question par jour au plus. **Non** : elle ne revient plus. Sans réponse, elle disparaît après 25 secondes et revient un autre jour, trois fois au plus.
- Jamais pour un jeu connu de Windows ou installé dans un dossier de jeux, un gestionnaire de mots de passe, un programme de Windows, un installateur, ni pendant un plein écran.
- **Proposer de nouvelles applications**, dans les réglages, coupe ces questions.

## Tes données

Elles restent sur ton PC, dans `%LOCALAPPDATA%\Declic`. Pour y aller : roue des réglages → **Ouvrir le dossier**, ou clic droit sur le « D ». Chaque PC a son propre journal.

- `journal.db` : tes totaux (SQLite). Le détail par touche, les exercices et l'objectif sont séparés par disposition du clavier. Si son format change, Déclic garde d'abord une copie de l'ancien à côté (`journal.ancien.db`, puis `journal.ancien-2.db`).
- `applications.txt` : les applications autorisées, modifiable à la main.
- `propositions.txt` : les applications refusées, et celles déjà proposées sans réponse.
- `mots.txt` : l'option des mots difficiles et ses totaux. Le supprimer éteint l'option.
- `exercices.txt` : la langue des textes d'exercice et, si tu en as choisi un, l'emplacement de ton propre texte. Jamais son contenu.
- `widget.txt` : la place de la vitesse en direct.

Dans les réglages :

- **Exporter en CSV** crée un dossier « Déclic » suivi de la date, là où tu veux, avec un fichier pour la vitesse, les touches, les enchaînements, les exercices et les mots difficiles. Les mêmes totaux que le journal, à ouvrir dans Excel ou LibreOffice.
- **Tout effacer** vide le journal et les mots, et supprime les anciennes copies du journal. C'est définitif, et demande un second clic. Tes applications et tes réglages restent, tes exports aussi.
- **Voir les versions** ouvre la page des versions dans ton navigateur. Déclic ne vérifie rien de lui-même et n'envoie rien.

## Ce qui est protégé

- **Application non autorisée** (jeux compris) : le clavier n'est pas écouté du tout.
- **Toujours refusés, même autorisés par erreur** : Bitwarden et les autres gestionnaires de mots de passe, les pages et fenêtres dont le titre contient « Bitwarden », les jeux des dossiers Steam, Epic, Riot, GOG, Xbox, etc.
- **Champs de mot de passe** : contrôlés avant et après la frappe. Dans le doute, rien n'est compté. Un mot de passe affiché en clair reste refusé.
- **Touches simulées** (saisie automatique de Bitwarden, Espanso) : ignorées.
- **Navigateurs et terminaux** : vitesse et volume seulement, jamais le détail par touche.
- **Sur le disque** : des totaux par minute, par touche et par paire de touches, jamais tes phrases. Si tu allumes l'option, des totaux sur des [mots courants d'une liste fixe](#tes-mots-difficiles) s'y ajoutent. Les exercices gardent leurs propres totaux, et Déclic ne mesure jamais sa propre fenêtre. Le détail par touche et par paire est daté du jour, sans l'heure. Une paire tapée moins de 10 fois dans la journée (ou depuis le lancement, s'il est plus récent) n'est pas écrite.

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

`tests\reel\direct.py` vérifie que l'écran et le widget suivent la frappe en direct et mesure ce que cela coûte.

`tests\reel\exercice.py` vérifie les exercices et l'objectif sans prendre le clavier. Avec `--anglais`, il vérifie les textes en anglais. Avec `--texte`, il choisit un fichier dans la vraie fenêtre de Windows et vérifie que rien n'en est gardé. Avec `--series`, il vérifie les manches et leur durée. Avec `--clavier`, il simule de vraies touches et vérifie que la mesure normale n'en compte aucune.

`tests\reel\clavier.py` vérifie la navigation au clavier et les raccourcis, sur un journal d'exemple fait par `ecran.py`. `tests\reel\ouvrir.py` vérifie l'ouverture : raccourci global, second lancement et menu Démarrer.

`tests\reel\reglages.py` vérifie les réglages et la carte. Il ouvre quelques fenêtres pendant une minute, sans simuler de touches, et s'arrête si une autre passe devant.

`tests\reel\mots.py` vérifie l'accord, la page « Tes mots » et l'effacement. Avec `--clavier`, il tape des mots dans une fenêtre de VSCodium et vérifie que seuls les mots permis arrivent sur le disque.

`tests\reel\accueil.py` vérifie l'accueil du premier lancement, sans prendre le clavier.

`tests\reel\disposition.py` vérifie qu'un passage en QWERTY ne mélange pas les mesures ; avec `--frappe`, il simule des touches dans sa propre fenêtre.

`tests\reel\donnees.py` vérifie l'export, l'effacement et le bouton des versions sur un journal inventé.

`tests\reel\widget.py` vérifie la fenêtre du widget (déplacement, focus, position), sans simuler de touches.

La version `essai` accepte les touches simulées : ne jamais l'utiliser au quotidien.

`distribution\paquet.ps1` prépare le fichier zip à publier, dans `target\paquet`.

| Fichier | Rôle |
|---|---|
| `src/policy.rs` | Où la mesure est permise |
| `src/propose.rs`, `src/card.rs` | Quand proposer une application, et la carte qui pose la question |
| `src/capture.rs` | Attente des touches jusqu'à confirmation du champ |
| `src/field.rs` | Lecture du champ actif auprès de Windows |
| `src/stats.rs`, `src/store.rs` | Totaux et journal |
| `src/day.rs`, `src/history.rs` | Contenu d'une journée et de l'historique |
| `src/week.rs`, `src/weekly.rs` | Bilan de la semaine : contenu et page |
| `src/screen.rs` | Dessin de l'écran et navigation |
| `src/welcome.rs` | Accueil du premier lancement |
| `src/settings.rs`, `src/system.rs` | Page Réglages, et ce qu'elle demande à Windows |
| `src/keyboard.rs` | Navigation au clavier et page des raccourcis |
| `src/exercise.rs`, `src/training.rs` | Exercices et objectif : choix du texte et mesure, puis pages de l'écran |
| `src/keymap.rs` | Reconnaissance de la disposition du clavier |
| `src/glide.rs` | Glissement de la barre sous la lettre à taper |
| `src/export.rs` | Export des données en CSV |
| `src/own.rs` | Ton propre texte : lecture, nettoyage, passages |
| `src/pace.rs` | Mots difficiles d'un exercice : temps attendu et temps réel |
| `src/words.rs`, `src/wordbook.rs` | Mots difficiles de tous les jours : suivi et totaux, puis page et accord |
| `assets/mots-neutres.txt` | Les seuls mots que cette option peut retenir |
| `assets/mots.txt`, `assets/citations.txt` | Textes des exercices, en français |
| `assets/mots-en.txt`, `assets/citations-en.txt` | Les mêmes en anglais |
| `src/live.rs`, `src/widget.rs` | Vitesse en direct : calcul et petite fenêtre |
| `src/main.rs` | Écoute du clavier, icône et menu |
| `src/hotkey.rs` | Raccourci qui ouvre Déclic de partout |
| `build.rs` | Icône du programme |
| `distribution/` | Ce que contient le fichier à télécharger, et le script qui le prépare |

## Licence

Déclic est distribué sous [licence MIT](LICENSE). La police Rethink Sans, incluse dans le programme, reste sous sa propre licence, la [SIL Open Font License](assets/RethinkSans-OFL.txt).
