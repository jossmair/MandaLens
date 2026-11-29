# Architecture et périmètre

MandaLens utilise eframe/egui pour l’interface native, WGPU pour le rendu, windows-rs pour Media Foundation et l’inventaire DirectShow, image pour les tampons et les exports, Rayon pour les filtres CPU et Serde pour la persistance JSON.

## Acquisition et traitement

Media Foundation énumère les périphériques vidéo par lien symbolique et interroge leurs types natifs. Les modes sont triés par nombre de pixels puis par cadence. La négociation de sortie demande du RGB32. Media Foundation prend en charge le décodage et la conversion selon les types et composants disponibles sur le poste. Le logiciel vérifie la taille, le pitch et l’orientation des lignes avant de copier les pixels dans un tampon RGBA. L’interface indique le flux actif à partir de la première trame décodée.

Un thread de capture possède les objets COM. Une case mémoire remplace la trame non traitée la plus ancienne. Un deuxième thread traite les pixels et livre une paire originale et améliorée. Le fil de l’interface ne réalise aucun appel bloquant au pilote. L’ouverture et la lecture Media Foundation sont synchrones sur leur propre thread. Un pilote qui bloque indéfiniment peut retenir ce thread même après la demande d’arrêt.

L’ordre de traitement est la réduction du bruit, la correction du fond, la correction des tons, le CLAHE, l’accentuation, le seuillage, puis la géométrie. L’ordre est fixe. Le GPU peut exécuter la correction des tons et des couleurs en WGSL. La LUT est calculée côté CPU à partir des réglages et de l’analyse. Le moteur conserve les buffers de même taille, avec un aller-retour par trame pour enchaîner les opérations CPU. En cas d’échec du calcul GPU, la correction des tons utilise le CPU. L’affichage reste géré par WGPU.

## Points ouverts

- L’inventaire DirectShow peut instancier les filtres et détecter la présence d’interfaces matérielles. L’acquisition continue passe par Media Foundation. Un périphérique exposé seulement à DirectShow ou TWAIN requiert un backend supplémentaire.
- Les contrôles matériels détaillés, le mode test vidéo, les raccourcis personnalisables, le texte annoté, l’édition de l’ordre des filtres, les mesures par filtre, la réduction temporelle du bruit, l’adaptation automatique de la qualité et l’inférence neuronale restent à ajouter.
- Le diagnostic de scène comprend l’histogramme, la stabilité de sa distribution et l’estimation d’une dominante. La détection de document est une commande ponctuelle. Le recadrage manuel passe par le zoom centré et les quatre coins du redressement.
- L’enregistrement vidéo est hors de cette version. Le shader accélère les tons et les couleurs. Les filtres spatiaux, la perspective et les interpolations sont sur CPU.
- Les tests physiques de projection sur deux moniteurs, de caméra, de fonctionnement prolongé et de compatibilité Windows 10 et 11 sur plusieurs machines restent nécessaires.

## Références

- [Acquisition vidéo avec Media Foundation](https://learn.microsoft.com/en-us/windows/win32/medfound/audio-video-capture-in-media-foundation)
- [Conversion RGB32 avec le Source Reader](https://learn.microsoft.com/en-us/windows/win32/medfound/mf-source-reader-enable-video-processing)
- [Énumération des filtres DirectShow](https://learn.microsoft.com/en-us/windows/win32/directshow/using-the-system-device-enumerator)



