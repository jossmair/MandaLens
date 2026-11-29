# OCR et photo haute définition

Fige l’image avec **Espace** ou **Pause**, puis utilise la palette à droite de l’icône Pause.

| Outil | Résultat |
| --- | --- |
| **Lire et copier** | Reconnaît la page ou un rectangle de texte. Tu peux corriger le résultat et le copier. |
| **Lire une formule** | Sélectionne une seule expression avec ses exposants et ses dénominateurs. La transcription en LaTeX conserve la structure des fractions et des racines. Relis les nombres et les symboles avant de l’utiliser. |
| **Agrandir une zone** | Recadre le détail choisi et le présente en ×2 avec SPAN lorsque le calcul reste dans le budget. |
| **Améliorer une zone** | Recadre le détail choisi et applique le défloutage neuronal HurrDeBlur. |
| **Annuler les retouches** | Revient à l’image entière. |

PP-OCRv5 mobile et PP-FormulaNet_plus-S tournent sur le PC avec ONNX Runtime. Les fichiers nécessaires sont inclus dans le dossier `ocr` du portable. La première lecture de formule prend quelques secondes. Le texte imprimé horizontal est le cas couvert par le test d’intégration. L’écriture manuscrite, les ombres fortes et les formules serrées peuvent produire des erreurs.

## Téléphone Android

Avec le flux scrcpy actif, **Photo** et **Pause** font une prise de vue avec Camera2. MandaLens suspend brièvement la vidéo pour libérer la caméra et essaie les meilleures tailles JPEG exposées par le pilote pour l’objectif avant ou arrière sélectionné. La résolution est limitée à 64 mégapixels et le transfert à 48 Mio. Le pilote décide des modes accessibles et peut proposer des tailles différentes de l’application photo du constructeur.

**Photo** sauvegarde le résultat dans le format choisi puis rétablit le flux. **Pause** garde l’image à la définition de prise de vue jusqu’à la reprise du direct. Si Camera2 refuse la prise ou ne répond pas à temps, la dernière image vidéo est utilisée avec un message visible. Le réglage **Photo haute définition** permet de garder la capture instantanée du flux et est mémorisé par le portable.

## Vérification

Le test OCR de bout en bout lit du texte français imprimé avec les mots « équation » et « géométrie ». Le test de formule retrouve `\frac{3}{8}+\sqrt{x^{2}+1}` à partir de l’image.

Le téléphone Android de test a fourni un aperçu de 1 920 × 1 440 à 30,1 images/s et un JPEG Camera2 de 4 096 × 3 072, soit 4,55 fois plus de pixels par image. L’appel complet depuis MandaLens a pris 4,0 s après arrêt du flux. Une mesure isolée de la prise de vue et du transfert a donné 2,27 s. Le JPEG de test est resté en mémoire sur le PC. Le fichier intermédiaire sur le téléphone a été supprimé.
