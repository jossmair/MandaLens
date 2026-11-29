# Cahier HD et modèles locaux — MandaLens 0.17

## Cahier HD

Le recadrage utilise le plus grand contour clair plausible, sa compacité et sa stabilité sur deux mesures en direct. La correction de perspective précède l’amélioration pour laisser le bureau hors du rendu recadré. Si les bords sont hors champ ou que la détection hésite, l’image entière reste visible et l’éclaircissement est plus doux. Une feuille claire sur un fond mat et sombre facilite la détection.

Les 237 paires OSR Control associent une photographie ombrée à sa référence sans ombre. Le test compare les valeurs RGB après réduction à 384 px sur le plus grand côté. Le recadrage et la netteté sont exclus de cette mesure photométrique. [Jeu de données OSR](https://github.com/BingshuCV/DocumentShadowRemoval)

| Rendu mesuré | PSNR RGB | Paires améliorées |
| --- | ---: | ---: |
| Acquisition brute | 16,13 dB | — |
| Blanchiment fort de la version précédente | 12,13 dB | 18 / 237 |
| Blanchiment fort après modification | 13,20 dB | 34 / 237 |
| Cahier HD avec contour incertain, réglage appliqué par défaut | 17,88 dB | 162 / 237 |
| Correction naturelle des ombres seule | 18,83 dB | 187 / 237 |

Les tests synthétiques couvrent une feuille oblique, un reflet séparé, une scène sans feuille, un quadrillage bleu et un trait de crayon pâle. Le blanchiment fort donne un rendu plus clair pour la projection quand une feuille est identifiée. Les modes conservent la comparaison avec l’acquisition d’origine.

## Restauration

Les modèles ont été comparés sur 237 extraits de références OSR. Pour le défloutage et le nettoyage, les extraits de 128 × 96 px ont reçu le même flou gaussien et le même bruit reproductible. Pour le ×2, les extraits de 64 × 48 px ont reçu le même sous-échantillonnage. La référence de comparaison de cette seconde tâche est le bicubique. Les latences sont les médianes d’inférence CPU sur ces petites entrées.

| Essai | Référence → résultat | Temps médian |
| --- | ---: | ---: |
| HurrDeBlur ×1 | 22,89 → **25,41 dB** | 15,50 ms |
| SuperScale SPAN ×1 | 22,89 → 23,44 dB | 71,23 ms |
| HurrDeBlur → BC16 protégé → SuperScale SPAN ×1 | 22,89 → 24,82 dB | 85,27 ms |
| BC16 INT8 brut | 22,89 → 20,83 dB | 3,38 ms |
| BC16 INT8 avec protection des traits | 22,89 → 22,71 dB | 3,38 ms |
| BC16 FP32 brut | 22,89 → 20,85 dB | 5,62 ms |
| SPAN ×2 brut | 19,84 → 19,22 dB | 17,77 ms |
| SPAN ×2 avec contribution bornée | 19,84 → **20,09 dB** | 17,77 ms |
| PULSE Fast ×2 | 19,84 → 19,20 dB | 5,22 ms |
| Clark Swin2SR ×2 | 19,84 → 19,22 dB | 299,23 ms |

La chaîne proposée a été évaluée dans l’ordre demandé. HurrDeBlur seul a donné un meilleur résultat et a rejoint le panneau A.I. pour les vues figées. BC16 INT8 reste facultatif. SPAN ×2 reste facultatif et limite le changement calculé par rapport à l’image agrandie classique. L’augmentation du nombre de pixels se mesure dans les dimensions affichées, tandis que la récupération de détail exige une référence photographique et dépend du flou et du capteur.

UVDoc a traité la double page de démonstration PaddleOCR à 1100 × 708 px en 247,3 ms sur CPU. Les lignes de texte sont visuellement plus droites. Le texte au bord supérieur de l’acquisition est déjà partiel. Dans MandaLens, les très grandes images sont ramenées à 1600 px sur le grand côté avant UVDoc. Le modèle reste sur commande, avec comparaison côte à côte. [UVDoc ONNX de PaddlePaddle](https://huggingface.co/PaddlePaddle/UVDoc_onnx)

### Modèles et licences

- FSRCNN ×2 et ESPCN ×2 s’exécutent via le moteur CPU ou le calcul GPU de MandaLens. Le direct dépend du budget de pixels et du temps de calcul. Le poids ESPCN ×2 est converti par `scripts/convert-espcn-x2.py`. [ESPCN officiel](https://github.com/fannymonori/TF-ESPCN/blob/master/export/ESPCN_x2.pb)
- SPAN ×2 s’exécute par tuiles sur image figée via ONNX Runtime, avec DirectML si disponible. [Code et poids SPAN](https://github.com/hongyuanyu/SPAN) · [Export ONNX utilisé](https://huggingface.co/huggingworld/onnx-image-models/blob/fd36431/2x-spanx2-ch48.onnx)
- Document Denoising utilise la variante BC16 INT8 sous licence MIT. [Modèles de Jeremías Rodríguez](https://huggingface.co/jere1882/document-image-denoising/tree/354a5cd/residual_unet_bc16)
- HurrDeBlur est converti par `scripts/export-hurr.py` depuis le poids d’origine. Un contrôle float32 a donné un écart maximal nul face à l’export ONNX du comparatif. [Poids et licence de Zarxrax](https://openmodeldb.info/models/1x-HurrDeblur-SuperUltraCompact)
- Les licences UVDoc originale et PaddleOCR sont incluses. [Code UVDoc de Tanguy Magne](https://github.com/tanguymagne/UVDoc) · [Licence PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR/blob/main/LICENSE)

Flattener Gate a donné une IoU médiane nulle sur 30 feuilles à motifs simples et de 0,29 sur 30 transformations du document de démonstration. Ces essais synthétiques et le seuil fixe de 0,5 décrivent seulement ce protocole. La détection intégrée reste géométrique.

Les exports à forme fixe ont été évalués sur 79 autres extraits du même jeu, de 112 × 112 px. L’entrée a été complétée par réflexion jusqu’à la forme requise par le graphe. QuickSRNetSmall ×4 a obtenu 18,07 dB contre 18,24 dB pour le bicubique, SESR-M5 ×4 18,01 dB contre 18,24 dB, et PAN INT8 ×2 19,10 dB contre 19,72 dB. Les latences médianes étaient respectivement de 5,81, 47,29 et 21,45 ms.

Les deux collections ONNX ont servi à localiser des modèles précis, sous les licences propres à chaque poids. DocRes avait déjà fait l’objet d’un essai dans le [rapport Fusion HD](rapport-fusion-hd.md).
[Flattener](https://github.com/deveworld/flattener) · [Versta](https://huggingface.co/Neurora/versta-glyphmatte) · [Gate Keeper](https://huggingface.co/Inceptive/document-gate-keeper-v0.5) · [QuickSRNetSmall](https://huggingface.co/qualcomm/QuickSRNetSmall) · [SESR-M5](https://huggingface.co/qualcomm/SESR-M5) · [PAN](https://huggingface.co/amd/PAN)

### Vérifications complémentaires

| Candidat | Résultat local |
| --- | --- |
| SAFMN DF2K ×2 | 19,23 dB contre 19,75 dB pour le bicubique, sur 79 extraits de 128 × 96 px. Médiane CPU de 25,90 ms. |
| Versta GlyphMatte | Les quatre sorties encre, épaisseur, premier plan et fond sont finies sur une bande de 384 × 48 px. L’exactitude du masque sur de vraies écritures reste à mesurer. |
| Document Gate Keeper v0.5 | Probabilité « lisible » de 0,71 sur la mire nette, puis 0,32, 0,27 et 0,33 après flou gaussien croissant (σ = 2, 5 et 12 px). Ce test utilise une seule page imprimée, avec la normalisation et le cadrage de la fiche du modèle. |

Ces trois modèles restent hors du portable 0.17.0. [Poids SAFMN](https://huggingface.co/Meloo/SAFMN/tree/main) · [Versta GlyphMatte](https://huggingface.co/Neurora/versta-glyphmatte) · [Document Gate Keeper](https://huggingface.co/Inceptive/document-gate-keeper-v0.5)

## Reproduire

```powershell
python scripts/prepare-osr.py
cargo test --locked osr_photos -- --ignored --nocapture
cargo test --locked runs_new_document_models_at_odd_dimensions -- --ignored --nocapture
cargo test --locked sr_gpu::tests::gpu_matches_cpu -- --ignored --nocapture
python scripts/compare-document-models.py
```

Le banc Python requiert NumPy, OpenCV et ONNX Runtime. L’essai géométrique UVDoc utilise la photo `doc_test.jpg` publique de PaddleOCR si elle est disponible dans `target/qa/uvdoc-paddle-demo.jpg`. Les candidats supplémentaires sont lus dans `target/qa` et restent hors du portable. Les résultats ne mesurent ni la préférence humaine, ni le taux d’erreur OCR sur de vraies copies manuscrites, ni les performances des Epson ELPDC07/ELPDC13.


La recherche de mise au point est disponible depuis le panneau Téléphone pour les caméras qui exposent le réglage manuel. Aucun téléphone Android autorisé n’était connecté au moment de valider cette version.
