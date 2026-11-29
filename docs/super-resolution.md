# Super-résolution et restauration

Pour les nouveaux modèles ONNX, voir [Restauration neuronale locale](restauration-neuronale.md).

Dans **Améliorer l’image** (F9), ouvrir **Plus d’options** pour sélectionner **FSRCNN ×2**, **ESPCN ×3** ou **Real-ESRGAN ×4**. Choisir la sortie native et désactiver le seuillage et l’agrandissement classique. Le mode Fidélité pédagogique suspend ces modèles. FSRCNN et ESPCN ajustent la luminance avec les poids entraînés. MandaLens limite la correction à 11 niveaux autour d’une référence bicubique et conserve la couleur et l’alpha.

**Essayer en direct** autorise FSRCNN et ESPCN sur les petites images. Si le premier calcul dépasse 35 ms, MandaLens conserve les dimensions de sortie via le bicubique pour cette session et ce format. Pour relancer l’essai, désactiver puis réactiver le direct neuronal ou changer de source. Le direct est limité à 49 152 pixels pour FSRCNN et 12 288 pour ESPCN sur CPU. Le GPU monte respectivement à 300 000 et 65 536 pixels d’entrée.

## Direct net

Dans **MandaLens A.I.** (F9), **Direct net** améliore l’éclairage et les contours à la taille native de l’image. L’ancien mode Direct haute résolution a été remplacé par ce traitement. Pour demander un agrandissement ou appliquer un modèle précis, utilisez le panneau **Expert** ou **Ultra HD**.

## Ultra HD

Ouvrez **F9 → Ultra HD**. En direct, une rafale de 4 à 32 vues s’achève entre 3,6 et 7,8 secondes au plus pour la collecte. Le moteur se sert des vues disponibles et garde la résolution et la fréquence de caméra choisies. Si aucune image n’arrive, le panneau signale l’arrêt de l’acquisition. Sur une photo déjà ouverte ou figée, le traitement démarre sur cette vue. **Nouvelle série** relance la caméra depuis un résultat figé.

Ultra HD essaie d’abord la reconstruction multi-vues avec contrôle indépendant. Si nécessaire, il utilise FSRCNN sur GPU ou sur les petites images en CPU. En CPU sur les autres formats, il double la taille avec un renforcement local des contours existants. Le moteur conserve la définition native si la sortie dépasse 10 mégapixels. Le panneau affiche la définition, le nombre de vues et le traitement retenu. Le gain optique dépend des détails capturés par le capteur.

## Real-ESRGAN Vulkan

Sur image figée ou locale, MandaLens peut utiliser le [pack Windows officiel v0.2.5.0](https://github.com/xinntao/Real-ESRGAN/releases/tag/v0.2.5.0). Décompresser ce pack dans **models/realesrgan** à côté de MandaLens.exe. Le dossier doit contenir **realesrgan-ncnn-vulkan.exe** et le sous-dossier **models** avec **realesrgan-x4plus.bin** et **realesrgan-x4plus.param**. Un pilote Vulkan est nécessaire. Le pack est distribué par ses auteurs. MandaLens transmet les images au programme local via un dossier temporaire et efface ce dossier après le traitement normal. La taille d’entrée est limitée à 1 000 000 de pixels.

## Provenance et état en 0.11.0

| Modèle | Usage | État |
| --- | --- | --- |
| [ESPCN](https://github.com/onnx/models/tree/main/validated/vision/super_resolution/sub_pixel_cnn_2016) | Agrandissement CPU ou GPU | Embarqué, licence Apache-2.0 |
| [FSRCNN](https://github.com/Saafke/FSRCNN_Tensorflow) | Agrandissement CPU ou GPU | Embarqué, licence Apache-2.0 |
| [SPAN](https://github.com/hongyuanyu/SPAN) | Agrandissement sur GPU | À intégrer |
| [GCDRNet](https://github.com/ZZZHANG-jx/GCDRNet) | Restauration de documents | À intégrer |
| [FSENet / DocShadow-SD7K](https://github.com/CXH-Research/DocShadow-SD7K) | Ombres de papier | À intégrer. SD7K désigne les données et FSENet le réseau |
| [NAFNet](https://github.com/megvii-research/NAFNet) | Débruitage et défloutage sur image figée | À intégrer |
| [Real-ESRGAN](https://github.com/xinntao/Real-ESRGAN) | Restauration sur image figée | Extension locale Vulkan prise en charge |
| [FastDVDnet](https://github.com/m-tassano/fastdvdnet) | Débruitage vidéo | À intégrer |
| [TSRN](https://arxiv.org/abs/2005.03341) | Restauration expérimentale de texte | À intégrer |
| [Text Gestalt](https://github.com/FudanVI/FudanOCR/tree/main/text-gestalt) | Contours du texte en expérimentation | À intégrer |

Le fichier ESPCN fourni provient du graphe ONNX SHA-256 **85F36FF88CC504A24AF5E0602148BC56A8AA09A58ECA8C0DA2756F3E8186035E**. Le script **scripts/convert-espcn.ps1** réordonne les tenseurs de convolution pour le moteur local. Le moteur est spécialisé dans ces deux graphes de super-résolution.
