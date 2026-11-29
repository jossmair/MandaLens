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

## Téléphone Android

Dans **Téléphone Android → Définition des photos**, sélectionne **Vidéo** pour prendre ou figer une image du flux. Sélectionne **Photo max** pour demander un JPEG à l’appareil photo. MandaLens suspend brièvement le direct et essaie les meilleures tailles JPEG exposées par le pilote pour l’objectif choisi. La résolution est limitée à 64 mégapixels et le transfert à 48 Mio. Le pilote décide des modes accessibles et peut proposer des tailles différentes de l’application photo du constructeur.

**Photo** sauvegarde le résultat dans le format choisi puis rétablit le flux. **Pause** garde l’image à la définition de prise de vue jusqu’à la reprise du direct. **Photo max** applique le réglage manuel du flux ou bloque l’objectif à la dernière distance communiquée par l’autofocus vidéo. Sans distance exploitable, la photo utilise l’autofocus du téléphone. Si Camera2 refuse la prise ou ne répond pas à temps, la dernière image vidéo est utilisée avec un message visible. Ce choix de définition est mémorisé par le portable.

## Vérification

Le test OCR de bout en bout lit du texte français imprimé avec les mots « équation » et « géométrie ». Le test de formule retrouve `\frac{3}{8}+\sqrt{x^{2}+1}` à partir de l’image.

Le téléphone Android de test a fourni un aperçu de 1 920 × 1 440 à 30,1 images/s et un JPEG Camera2 de 4 096 × 3 072, soit 4,55 fois plus de pixels par image. L’appel complet depuis MandaLens a pris 4,0 s après arrêt du flux. Une mesure isolée de la prise de vue et du transfert a donné 2,27 s. Le JPEG de test est resté en mémoire sur le PC. Le fichier intermédiaire sur le téléphone a été supprimé.

Avec MandaLens 0.17.4, Camera2 a confirmé la distance vidéo de 6,503195 sur le JPEG, à la même définition photo. Le second essai a confirmé 4,0 avec le curseur manuel réglé à 40 %.

Avec MandaLens 0.17.5, le recadrage initial d’une zone de 1 886 × 984 sur une image de 4 096 × 3 072 a pris 3,2 ms dans le test de l’interface. L’écran réutilise immédiatement la texture de la page, puis charge un aperçu de la zone à partir des pixels d’origine. Cette mesure couvre l’action de recadrer. Le rafraîchissement de l’écran et les traitements IA ont leur propre délai.
