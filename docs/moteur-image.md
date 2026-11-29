# Moteur d’image local

Ouvrir **Moteur avancé** avec F9. Les modes Éco, Équilibré, Qualité et Fidélité pédagogique ajustent certains filtres à partir de la luminance, de la dynamique, du gradient et d’une estimation de bruit. Le mode Manuel laisse la main aux réglages. Le panneau affiche ces mesures ainsi que le temps de traitement de la dernière image.

**MandaPaper** applique un profil de lecture de documents. Les filtres Bradley–Roth et Niblack sont disponibles dans les réglages d’image. La fusion temporelle mélange les pixels stables de deux images consécutives pendant le direct. Les pixels dont la luminance a changé d’au moins 12 niveaux restent issus de l’image courante. Les sorties 1080p, 1440p et UHD préservent les proportions dans la limite de 3 840 pixels de large.

Pour **FSRCNN ×2**, choisir la sortie native, désactiver le seuillage et l’agrandissement classique, puis figer le flux ou ouvrir une image de test. Le modèle traite la luminance sur le CPU jusqu’à 300 000 pixels d’entrée. MandaLens limite sa correction à 11 niveaux par canal autour du résultat bicubique. Le mode Fidélité pédagogique désactive le réseau. Les préférences sont enregistrées par le mécanisme de configuration portable existant.

## Dépôts étudiés

| Projet | Approche examinée | Licence du dépôt |
| --- | --- | --- |
| [Veyra-NRVideo](https://github.com/Likely7/Veyra-NRVideo) | Pipeline C++ et DirectX 12, effets et choix de moteur selon le matériel | GPL-3.0 |
| [Magpie](https://github.com/Blinue/Magpie) | Chaînes d’effets de mise à l’échelle et profils utilisateur | GPL-3.0 |
| [OBS ShaderFilter](https://github.com/exeldro/obs-shaderfilter) | Filtres paramétrables et métadonnées des contrôles dans les shaders | GPL-2.0 |

Le code de ces trois dépôts reste distinct de cette livraison.

## Modèles et provenance (0.9.0)

Pour la version actuelle, voir [Super-résolution et restauration](super-resolution.md).

| Modèle | Usage envisagé | État |
| --- | --- | --- |
| FSRCNN ×2 | Agrandissement de luminance | Embarqué, CPU Rust, poids convertis de 33,2 Kio |
| ESPCN | Agrandissement léger | Candidat ONNX |
| SPAN | Agrandissement | Candidat |
| GCDRNet | Restauration de documents | Candidat |
| FSENet / DocShadow-SD7K | Ombres de documents | Candidat |
| NAFNet | Restauration et débruitage | Candidat |
| Real-ESRGAN | Agrandissement perceptuel | Candidat |
| FastDVDnet | Débruitage temporel | Candidat |
| TSRN | Super-résolution de texte | Candidat |
| Text Gestalt | Super-résolution de texte | Candidat |

Les candidats ne sont pas distribués. Leur qualité, leur latence et leurs licences de poids restent à valider avant intégration. Cette version utilise le pipeline graphique existant et une inférence dédiée à FSRCNN. L’inférence ONNX/GPU, le recalage temporel, la fusion sur rafale, l’entraînement MandaSR et le comparatif multi-modèles restent à développer.

Poids amont [Saafke/FSRCNN_Tensorflow](https://github.com/Saafke/FSRCNN_Tensorflow), licence Apache-2.0 fournie dans le ZIP. Le checkpoint CPU réordonne les tenseurs de huit couches du graphe TensorFlow pour exécuter les convolutions, PReLU et pixel shuffle. SHA-256 du graphe amont : 366b33f0084c7b3f2bf6724f0a2c77bca94fcec9d7b6d72389d330073b380d5c.
