# MandaLens 0.15 · Rapport Fusion HD

Les mesures ci-dessous décrivent la version 0.15 initiale. Pour le parcours Ultra HD de la version actuelle, voir [Super-résolution](super-resolution.md).

## Résultats sur documents photographiés

Les 237 paires de la collection OSR Control associent une photographie ombrée à une référence photographique sans ombre. Les deux images sont réduites à 384 pixels sur leur plus grand côté. Le score est le PSNR RGB calculé à partir de l’erreur cumulée par canal. Une ligne « améliorée » compte les paires dont l’erreur diminue face à la référence. [Collection OSR de Bingshu Wang](https://github.com/BingshuCV/DocumentShadowRemoval)

| Traitement | PSNR RGB | Photos améliorées |
|---|---:|---:|
| Image brute | 16,13 dB | — |
| Papier blanc à 100 % | 12,13 dB | 18 / 237 |
| Papier blanc à 75 % | 14,43 dB | 67 / 237 |
| Papier blanc à 50 % | 16,66 dB | 136 / 237 |
| Correction naturelle des ombres à 100 % | **18,83 dB** | **187 / 237** |

Le noyau de correction naturelle préserve la teinte des régions colorées et se règle sur la lumière de la page. La mesure porte sur ce noyau seul. En Automatique, son activation dépend de la stabilité et des niveaux détectés, et son effet dépend de l’intensité choisie. Copie d’élève cherche un fond plus blanc pour la projection. Les papiers colorés, photos imprimées et illustrations bénéficient davantage du rendu naturel. L’objectif de 90 % de préférence humaine reste à mesurer.

## Chiffres, quadrillage et bruit

Le banc crée 100 cartes de cahier avec 300 chiffres issus de numérisations MNIST, des barres de fraction, une marge et un quadrillage coloré. Il applique une ombre et un bruit connus à huit vues par carte. Toutes les cartes ont une référence exacte. Le comparatif 0.14 correspond au noyau de blanchiment local, sans FSENet ni réglages manuels. [Images et étiquettes MNIST](https://github.com/cvdfoundation/mnist)

| Méthode | PSNR luminance | Fond moyen sur 255 | Pixels de masque divergents | Chiffres mal reconnus / 300 |
|---|---:|---:|---:|---:|
| Brut | 11,86 dB | 187,3 | 15 984 | 11 |
| Papier seul | 29,96 dB | 250,8 | 2 011 | 10 |
| Fusion et papier | 32,62 dB | 254,4 | 1 786 | 12 |
| Référence | — | — | — | 12 |

La fusion avec correction du papier est plus proche de la référence que le papier seul sur 100 des 100 cartes selon l’erreur de luminance. Le test de reconnaissance identifie des chiffres isolés dans des cadres connus avec un classifieur à trois voisins entraîné sur d’autres chiffres. Il mesure une régression d’un chiffre sur 300 face au brut et de deux face au papier seul. La même mesure sur la référence donne 12 erreurs. La lecture OCR de pages réelles et la fidélité sémantique des expressions restent à valider.

Sur une autre série de 100 séquences synthétiques à luminosité constante, le gain de rapport signal/bruit est de **8,20 dB** et le test de masque de traits rapporte zéro divergence. Un pixel de couleur marquant un trait ajouté sur la dernière vue est repris à l’identique. Sur un bord incliné synthétique, la MTF50 passe de **0,194 à 0,193 cycle par pixel**. La fusion réduit surtout le bruit sans changement significatif de résolution sur ce banc.

## Alignement et agrandissement

Sur 24 extraits OSR avec une translation connue de 1,3 / −0,7 pixel, le PSNR passe de 16,15 dB à 23,30 dB avec la corrélation de phase, à 22,82 dB avec ECC et à 22,85 dB avec le flux de Farnebäck. Les temps CPU médians des trois méthodes sont de 0,49 ms, 5,77 ms et 3,46 ms sur des extraits de 128 × 96. Le moteur embarque sa propre recherche locale de translation sur luminance échantillonnée, avec affinage sous-pixel, rejet des variations de netteté brusques, des écarts d’exposition excessifs et des pixels localement incompatibles. Les translations fortes, rotations, changements de page ou mouvements non rigides déclenchent un repli vers la vue récente lorsque les écarts dépassent les seuils.

Ultra HD fige une série de 4, 8, 16 ou 32 vues stables. Une reconstruction ×2 peut s’activer jusqu’à 2,2 mégapixels natifs si des décalages complémentaires sont détectés. Deux itérations comparent la reconstruction aux mesures du capteur et limitent la variation locale de luminance. Une vue tenue à l’écart doit être mieux prédite d’au moins 3 % sur les contours testés. Le banc à résolution de référence connue obtient **+0,22 dB face au bicubique** et refuse huit vues identiques. Ce gain reste modeste et la reconstruction conserve la résolution native dès que le test échoue. Le résultat ×2 n’est pas annoncé comme une résolution optique doublée.

## Modèles et traitements comparés

Bench CPU sur 24 extraits de documents OSR, 128 × 96 pixels après agrandissement, avec dégradations reproductibles. Les mesures d’inférence sont des médianes de tests locaux et dépendent des runtimes utilisés. Les lignes par tâche ont leurs propres références de comparaison.

| Tâche | Méthode | PSNR avant ou bicubique → résultat | Durée médiane |
|---|---|---:|---:|
| Bruit | Moyenne de cinq vues alignées | 29,12 → 36,11 dB | 0,33 ms |
| Bruit | FastDVDnet | 29,12 → 36,70 dB | 160 ms |
| Bruit | NAFNet SIDD | 29,12 → 21,93 dB | 126 ms |
| Bruit | DRUNet | 29,12 → 35,28 dB | 575 ms |
| Bruit | SCUNet | 29,12 → 33,39 dB | 900 ms |
| Flou | Wiener, noyau connu | 19,73 → 20,15 dB | 2,59 ms |
| Flou | Richardson-Lucy, 4 itérations | 19,73 → 19,68 dB | 11,08 ms |
| Flou | NAFNet GoPro | 19,73 → 19,66 dB | 107 ms |
| Flou | Restormer Single Image Defocus | 19,73 → 20,45 dB | 2 134 ms |
| Ombre simulée | FSENet | 14,38 → 20,26 dB | 106 ms |
| Ombre réelle | DocRes | 15,63 → 18,25 dB | 1 327 ms |
| Agrandissement ×2 | SwinIR-S | 19,98 → 19,22 dB | 1 828 ms |
| Agrandissement ×2 | BSRGAN | 19,98 → 17,49 dB | 1 257 ms |
| Agrandissement ×2 | HAT | 19,98 → 19,67 dB | 3 113 ms |

Les nouveaux modèles testés restent hors du portable. Le gain et la durée mesurés favorisent la fusion classique pour le direct et motivent le contrôle de l’agrandissement en Ultra HD. Les réseaux déjà distribués restent accessibles sous Expert. Les références de comparaison DocRes utilisent la tâche deshadowing et un checkpoint de recherche répliqué. HAT utilise un export ONNX tiers. Les tests n’établissent ni la performance sur tous les usages ni le droit de redistribuer les poids. [DocRes](https://github.com/ZZZHANG-jx/DocRes) · [Restormer](https://github.com/swz30/Restormer) · [SwinIR](https://github.com/JingyunLiang/SwinIR) · [HAT](https://github.com/XPixelGroup/HAT) · [KAIR](https://github.com/cszn/KAIR) · [FSENet](https://github.com/CXH-Research/DocShadow-SD7K)

GCDRNet et SPAN restent à évaluer sur ce corpus, ainsi que les autres réseaux de la version précédente sur toutes les mêmes dégradations. Le banc utilise un flou connu et ne valide pas un diagnostic automatique de sa cause ni la déconvolution aveugle. Le traitement par zone protège les couleurs et les traits par des mesures locales. Une segmentation sémantique des objets et une correction d’orientation automatique restent à valider.

## Caméras et coût en direct

Le mode natif sélectionne d’abord les dimensions puis la fréquence les plus élevées. À égalité, l’ordre est RGB, YUY2, NV12, MJPEG, puis les autres formats. La conversion Media Foundation reste à la taille de la source. Le menu Source conserve la sélection manuelle des fréquences et formats. À l’ouverture, les contrôles automatiques de mise au point, exposition, balance des blancs, gain et secteur sont demandés lorsqu’ils sont exposés par le pilote. Leur prise en charge varie selon les appareils. [Propriété secteur de Windows](https://learn.microsoft.com/en-us/windows-hardware/drivers/stream/ksproperty-videoprocamp-powerline-frequency)

| Périphérique présent | Mode proposé | Débit observé pendant environ 3 s |
|---|---|---:|
| HP HD Camera | 1280 × 720, YUY2, 30 i/s annoncées | 18,01 i/s |
| Xiaomi 14T, caméra virtuelle | 1280 × 720, NV12, 30 i/s annoncées | 12,20 i/s |

Ces périphériques proposaient un seul format chacun. Les essais croisés MJPEG/YUY2/NV12, les Epson ELPDC07 et ELPDC13 et le scintillement secteur réel restent à vérifier sur le matériel correspondant.

Sur mire 1920 × 1080 en Release, la fusion suivie du papier et du quadrillage prend **36,2 ms médianes, 37,6 ms au maximum** sur dix mesures CPU. La fenêtre native, le pilote caméra et le transfert écran ont leur propre coût. La fusion stocke l’estimation précédente. En Ultra HD, le budget des vues conservées pour la reconstruction est de 72 Mio au maximum, hors buffers de traitement, textures et modèles. Le pic mémoire du processus complet reste à mesurer.

## Reproduction

- Placer les quatre archives Control d’OSR sous `target/qa/osr`, exécuter `python scripts/prepare-osr.py`, puis `cargo test osr_photos -- --ignored --nocapture`.
- Décompresser le fichier d’images de test MNIST en `target/qa/mnist.idx`. Lancer `cargo test handwritten_paper_benchmark -- --ignored --nocapture`. Pour le test de lecture, placer les étiquettes compressées dans `target/qa/t10k-labels.gz` et lancer `python scripts/read-digits.py`.
- `cargo test corpus_100_sequences -- --nocapture`, `cargo test complementary_views -- --nocapture` et `cargo test slanted_edge_retains -- --nocapture` couvrent séparément bruit, reconstruction et définition. `cargo test --release full_hd_budget -- --ignored --nocapture` mesure le traitement Full HD.
- Les scripts `compare-restoration.py` et `compare-candidates.py` reproduisent les essais de modèles avec leurs poids locaux. `blind-copies.py` produit la comparaison anonyme A/B des 100 cartes. Cette page recueille une préférence individuelle. Aucune campagne d’évaluateurs humains n’a encore été mesurée.

