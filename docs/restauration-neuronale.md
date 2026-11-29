# Restauration neuronale locale

Ouvre **Améliorer l’image (F9)**. Choisis une restauration et une résolution ou utilise **Restaurer et agrandir** pour lancer NAFNet et FSRCNN ×2 lorsque les deux commandes sont au repos. Les confirmations apparaissent après le calcul. Le bouton **Voir l’original** affiche la source.

| Modèle | Utilisation dans MandaLens |
| --- | --- |
| FSENet SD7K | Ouvre ou fige la photo du document. Le réseau corrige les ombres du papier. |
| NAFNet SIDD | Ouvre ou fige l’image pour le débruitage. |
| NAFNet GoPro | Ouvre ou fige l’image pour le défloutage. |
| FastDVDnet | Sélectionne une petite résolution dans Source et démarre la caméra. Le moteur traite la troisième de cinq trames. La limite d’entrée est 76 800 pixels et le moteur suspend cette restauration au-delà de 100 ms par traitement. |
| Text Gestalt | Choisis **Rendre un mot plus lisible** et trace un cadre serré autour d’un mot horizontal. Le résultat s’affiche à côté de sa référence via la comparaison. **Retour au document** rétablit la source entière. |
| TSRN | Même sélection de texte avec un graphe ONNX local. Copier **tsrn.onnx** dans **neural** à côté de MandaLens.exe. Le lot distribué laisse ce graphe facultatif en l’absence de licence de redistribution identifiée pour le checkpoint communautaire. |

Les deux modèles de texte sont expérimentaux. Compare le rendu avec l’original pour confirmer les caractères. Le mode **Fidélité pédagogique** suspend cette restauration. Le runtime et les modèles intégrés fonctionnent hors ligne. FastDVDnet ajoute deux trames de retard lorsque la restauration est active.

## Provenance

- [FSENet SD7K](https://github.com/CXH-Research/DocShadow-SD7K/releases/tag/Weights), conversion directe de **SD7K.pth**, licence du dépôt fournie.
- [NAFNet](https://github.com/megvii-research/NAFNet), export [SIDD-width32](https://github.com/rock1110/nafnet-onnx/releases/tag/v1.0.0) et conversion locale du checkpoint GoPro-width32, licence fournie.
- [FastDVDnet](https://github.com/m-tassano/fastdvdnet), export [npuscale sigma 25](https://github.com/ikeno-web/npuscale/releases/tag/v1.3), notice MIT fournie.
- [Text Gestalt](https://www.paddleocr.ai/latest/en/version2.x/algorithm/super_resolution/algorithm_sr_gestalt.html), transposition des poids du checkpoint PaddleOCR vers le réseau d’inférence TSRN entraîné avec la méthode Text Gestalt, puis export ONNX. Comparaison effectuée avec le réseau transposé avant export.
- [TSRN / TextZoom](https://github.com/WenjiaWang0312/TextZoom), conversion expérimentale du checkpoint [partagé publiquement](https://github.com/WenjiaWang0312/TextZoom/issues/8).
- [ONNX Runtime DirectML 1.22](https://www.nuget.org/packages/Microsoft.ML.OnnxRuntime.DirectML/1.22.0) et [DirectML 1.15.4](https://www.nuget.org/packages/Microsoft.AI.DirectML/1.15.4), licences et notices dans **neural/runtime**.

Les scripts d’export du projet pérennisent la conversion de FSENet, NAFNet GoPro et des modèles de texte. Si Windows signale une bibliothèque Visual C++ manquante lors de l’inférence, le runtime ONNX peut nécessiter le [Redistributable x64 Microsoft](https://learn.microsoft.com/fr-fr/cpp/windows/latest-supported-vc-redist).

## Mesures locales

Sur une mire de 128 × 64, trois exécutions après préchauffage ont donné environ 16 ms pour FastDVDnet, 73 ms pour NAFNet GoPro et 215 ms pour FSENet, avec DirectML activé. Text Gestalt a pris environ 25 ms sur une entrée 64 × 16. Il s’agit du temps du graphe avec une session déjà ouverte. La capture, la préparation des pixels, les transferts d’affichage et le délai de deux trames de FastDVDnet s’ajoutent à ces mesures.

## Copie d’élève

Dans **F9**, **Copie d’élève** estime la couleur et l’éclairage du papier par zones, rapproche le fond du blanc et renforce le contraste des traits sans passer la feuille en noir et blanc. Les carreaux colorés gardent leurs couleurs. Sur une copie réelle, la lisibilité dépend encore de la mise au point, du mouvement et des zones surexposées.
