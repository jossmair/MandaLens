# OCR et photo haute définition

Fige l’image avec **Espace** ou **Pause**, puis utilise la palette à droite de l’icône Pause. Le chevron sous cette icône replie ou déplie la palette sans relancer le direct. Survole une icône grisée pour savoir quel composant manque. Les dossiers `ocr` et `neural` doivent se trouver à côté de `MandaLens.exe`.

| Outil | Résultat |
| --- | --- |
| **Lire et copier** | Reconnaît la page ou un rectangle de texte. Tu peux corriger le résultat et le copier. |
| **Lire une formule** | Sélectionne une seule expression avec ses exposants et ses dénominateurs. La transcription en LaTeX conserve la structure des fractions et des racines. Relis les nombres et les symboles avant de l’utiliser. |
| **Agrandir une zone** | Affiche le détail au relâchement de la souris. **Agrandir ×2 · IA** peut ensuite doubler sa résolution avec SPAN, dans la limite de calcul. |
| **Améliorer une zone** | Recadre le détail choisi et applique le défloutage neuronal HurrDeBlur. |
| **Annuler les retouches** | Revient à l’image entière. |

PP-OCRv5 mobile et PP-FormulaNet_plus-S tournent sur le PC avec ONNX Runtime. Les fichiers nécessaires sont inclus dans le dossier `ocr` du portable. La première lecture de formule prend quelques secondes. Le texte imprimé horizontal est le cas couvert par le test d’intégration. L’écriture manuscrite, les ombres fortes et les formules serrées peuvent produire des erreurs.


## Écriture manuscrite

Le complément **OCR manuscrit** s’extrait à côté du ZIP portable. Fusionnez les dossiers **MandaLens**, puis relancez le logiciel. Sur une image figée, choisissez **Lire l’écriture manuscrite** dans la palette de pause ou le volet OCR et sélectionnez une zone d’une seule colonne. Le résultat est éditable et copiable. Les numéros des lignes incertaines correspondent aux lignes du résultat initial. Les accents sont normalisés en Unicode NFC et la transcription conserve l’orthographe reconnue.

Le modèle Kraken PP-OCRv6 Small (Benjamin Kiessling, Inria) est exécuté sur le CPU via ONNX Runtime. Les fichiers ONNX et le dictionnaire proviennent de l’export SquiddleOCR sous Apache-2.0. Le détecteur de texte existant et un repérage des lignes par contraste préparent les zones manuscrites. [Modèle Kraken](https://zenodo.org/records/21788405) · [Export SquiddleOCR](https://huggingface.co/storytracer/squiddleocr/tree/0e05fbe9d0a2df35871ccbe881c0c3d1380fcdd5/models/squiddle_PP-OCRv6_small_rec)

Sur 24 lignes du lot de test RIMES-2011, le taux d’erreur par caractère est de **25,0 %** pour le moteur OCR texte existant pris seul et de **9,88 %** pour le modèle manuscrit Small. Le modèle Medium donne 7,82 % au prix d’un modèle de 61,2 Mio et d’une latence médiane d’inférence sur CPU de 789,3 ms, contre 12,96 Mio et 185,6 ms pour Small. La comparaison est effectuée sur des lignes déjà découpées. La version Rust Windows donne 9,88 % sur les mêmes lignes et 8,14 % sur une sélection de trois lignes recomposées. Cette petite série de lettres ne mesure pas la fiabilité sur les écritures d’élèves, les photos prises en classe ou les formules. [Corpus RIMES-2011](https://huggingface.co/datasets/Teklia/RIMES-2011-line)

Pour reconstruire le complément, exécutez `python scripts/prepare-handwriting.py`, puis ajoutez `-Handwriting` à `scripts/package.ps1`.

## Téléphone Android

Dans **Téléphone Android → Définition des photos**, sélectionne **Vidéo** pour prendre ou figer une image du flux. Sélectionne **Photo max** pour demander un JPEG à l’appareil photo. MandaLens suspend brièvement le direct et essaie les meilleures tailles JPEG exposées par le pilote pour l’objectif choisi. La résolution est limitée à 64 mégapixels et le transfert à 48 Mio. Le pilote décide des modes accessibles et peut proposer des tailles différentes de l’application photo du constructeur.

**Photo** sauvegarde le résultat dans le format choisi puis rétablit le flux. **Pause** garde l’image à la définition de prise de vue jusqu’à la reprise du direct. **Photo max** applique le réglage manuel du flux ou bloque l’objectif à la dernière distance communiquée par l’autofocus vidéo. Sans distance exploitable, la photo utilise l’autofocus du téléphone. Si Camera2 refuse la prise ou ne répond pas à temps, la dernière image vidéo est utilisée avec un message visible. Ce choix de définition est mémorisé par le portable.

## Vérification

Le test OCR de bout en bout lit du texte français imprimé avec les mots « équation » et « géométrie ». Le test de formule retrouve `\frac{3}{8}+\sqrt{x^{2}+1}` à partir de l’image.

Le téléphone Android de test a fourni un aperçu de 1 920 × 1 440 à 30,1 images/s et un JPEG Camera2 de 4 096 × 3 072, soit 4,55 fois plus de pixels par image. L’appel complet depuis MandaLens a pris 4,0 s après arrêt du flux. Une mesure isolée de la prise de vue et du transfert a donné 2,27 s. Le JPEG de test est resté en mémoire sur le PC. Le fichier intermédiaire sur le téléphone a été supprimé.

Avec MandaLens 0.17.4, Camera2 a confirmé la distance vidéo de 6,503195 sur le JPEG, à la même définition photo. Le second essai a confirmé 4,0 avec le curseur manuel réglé à 40 %.

Avec MandaLens 0.17.5, le recadrage initial d’une zone de 1 886 × 984 sur une image de 4 096 × 3 072 a pris 3,2 ms dans le test de l’interface. L’écran réutilise immédiatement la texture de la page, puis charge un aperçu de la zone à partir des pixels d’origine. Cette mesure couvre l’action de recadrer. Le rafraîchissement de l’écran et les traitements IA ont leur propre délai.
