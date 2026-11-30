# Mesures de performance

## Direct net dans MandaLens 0.16.4

Les 237 photographies ombrées du corpus OSR Control sont comparées à leur référence sans ombre, à 384 px sur le plus grand côté. Les deux modes sont appliqués à 75 % sur les mêmes images. La référence Automatique reprend les réglages de MandaLens 0.16.3 sur image stable, sans fusion de vues sur ce corpus d’images fixes. Le PSNR RGB résume l’erreur cumulée sur les trois canaux. Une valeur plus élevée indique une image plus proche de la référence photographique. [Corpus OSR de Wang et Chen](https://github.com/BingshuCV/DocumentShadowRemoval)

| Traitement | PSNR RGB | Meilleur que le brut | Meilleur que l’ancien mode |
| --- | ---: | ---: | ---: |
| Brut | 16,13 dB | — | — |
| Automatique 0.16.3 | 19,55 dB | — | — |
| Direct net 0.16.4 | **21,06 dB** | **218 / 237** | **202 / 237** |

Les mesures Windows en Release portent sur 40 traitements CPU par définition après échauffement. Elles comprennent la copie et le traitement de l’image. La capture, le transfert d’affichage et la projection interviennent en plus.

| Définition | Médiane | P95 |
| --- | ---: | ---: |
| 1280 × 720 | 3,88 ms | 4,57 ms |
| 1920 × 1080 | 8,99 ms | 10,00 ms |
| 1920 × 1440 | 14,46 ms | 39,11 ms |

Le noyau a aussi été vérifié sur un bord doux, un fond bruité et un changement complet de trame. Il renforce les transitions existantes, atténue le bruit sur les fonds et traite chaque image séparément. Les résultats du corpus mesurent la correction des ombres. La lisibilité humaine et la cadence de caméra dépendent également du capteur et de la scène.

Pour reproduire les mesures avec les paires dans `target/qa/osr` :

```powershell
cargo test --release --locked direct::tests:: -- --ignored --nocapture --test-threads=1
```

## Choix du mode direct dans MandaLens 0.17.14

Le test prend une paire sur cinq parmi les 237 paires OSR triées par nom, soit 48 paires. Les images sont ramenées à 384 px sur le grand côté et le réglage est à 75 %. L’essai compare le rendu Direct net et ce même rendu suivi de la correction de détails FSRCNN ou ESPCN, dans leur budget de calcul CPU.

| Mode | PSNR RGB |
|---|---:|
| Direct net | 20,694 dB |
| Direct IA rapide avec FSRCNN | 20,673 dB |
| Direct IA détail avec ESPCN | 20,683 dB |

Les écarts de 0,011 à 0,021 dB sont très faibles. Sur ces documents ombrés, le raffinement neuronal ne rapproche pas les images de la référence. Direct net est le seul préréglage direct affiché. Cet essai ne mesure ni la netteté perçue ni la cadence sur une caméra réelle. Reproduction avec le corpus OSR installé : cargo test --locked osr_compare_live_presets -- --ignored --nocapture.

## Mesures historiques de Visualisator 0.1.0

Mesures réalisées le 24 novembre 2026 sur Windows 11 x64 (build 26200), Intel Core i7-1165G7, 8 processeurs logiques et Intel Iris Xe Graphics. Les essais Release ci-dessous ont été effectués hors compilation concurrente. Les objectifs du cahier des charges sont 30 images/s en Full HD et moins de 50 ms de latence logicielle.

## Acquisition réelle avec Media Foundation

| Périphérique | Format et mode annoncé | Première trame | Cadence mesurée |
| --- | --- | ---: | ---: |
| HP HD Camera | YUY2, 1280 × 720 à 30 i/s | 449 ms | 9,94 i/s, 30 intervalles en 3,02 s |
| Xiaomi 14T (Caméra virtuelle Windows) | NV12, 1280 × 720 à 30 i/s | 113 ms | 30,00 i/s, 90 intervalles en 3,00 s |

Les deux sources ont livré des trames décodées de 1280 × 720. La cadence et le temps de première trame incluent la lecture et la conversion en RGBA. Ces essais ne décrivent pas la performance d’un pipeline complet ni la stabilité en utilisation prolongée. L’Epson ELPDC07 était absent de l’inventaire.

## Pipeline CPU sur mire Full HD

| Profil | Médiane | Maximum |
| --- | ---: | ---: |
| Original | 7,63 ms | 8,95 ms |
| Automatique | 105,69 ms | 110,06 ms |
| Copie d’élève | 144,90 ms | 169,06 ms |
| Crayon à papier | 233,27 ms | 262,59 ms |
| Document imprimé | 110,42 ms | 120,31 ms |
| Noir et blanc | 95,88 ms | 149,43 ms |

Le test traite une mire synthétique de 1920 × 1080, avec douze trames mesurées par profil après une trame d’échauffement. Il inclut la copie d’image mais exclut le pilote, l’affichage, la projection et l’enregistrement. Le pipeline CPU des profils d’amélioration dépasse 50 ms dans cette configuration. L’objectif de 30 i/s Full HD avec ces profils n’est donc pas atteint par le traitement CPU mesuré.

Le premier passage avait relevé environ 593 ms pour Crayon à papier. Le flou gaussien séparable et l’interpolation du fond calculée directement pendant la correction ont ramené cette médiane à 233 ms sur la même machine.

## GPU et interface

Sur le GPU Intel Iris Xe (Vulkan), la correction colorimétrique a donné un écart maximal CPU/GPU de **0 sur 255** sur la mire RGBA de 193 × 121 utilisée dans le test. Ce contrôle couvre les tons et les couleurs.

Une mire de géométrie de 1280 × 720 a été chargée via `--image-test`. Le raccourci F6 a affiché le séparateur et F8 a enregistré un PNG vérifié à 1280 × 720. La fenêtre Release a ensuite été contrôlée avec la mire, le thème sombre et les commandes visibles.

## Reproduction

```powershell
cargo test --release --locked -- --ignored --nocapture --test-threads=1
```

L’exécution ci-dessus ouvre brièvement les périphériques vidéo détectés, sans enregistrement d’image. Pour isoler la mesure du pipeline, ajoutez `mesure_full_hd` avant le séparateur `--`.

En utilisation réelle, le temps « Réception → résultat » indiqué dans les paramètres commence après la lecture et la copie de la trame par le module de capture et s’arrête à la fin du traitement. Il exclut la latence du capteur et l’affichage sur le projecteur.


