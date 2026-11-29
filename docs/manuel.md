# Manuel utilisateur

## Choisir la source

Ouvrez **Source** via l’icône d’écran. Choisissez la caméra, la résolution, la fréquence et le format parmi les modes annoncés par le pilote. **Automatique** privilégie la plus grande résolution compatible. En direct, changer de mode redémarre l’acquisition sur la caméra courante. Pour changer de caméra, arrêtez la capture d’abord.

Les panneaux se replient via leur icône, la croix ou **Échap**. L’aperçu occupe alors l’espace disponible et garde les proportions de l’image.

## Améliorer les écritures

Cliquez sur l’icône **Réglages d’image** dans la barre du haut, puis sur **Profils**. Trois profils sont visibles à l’ouverture. Les autres profils sont accessibles dans les rubriques repliables. Les réglages changent sur l’image affichée au fil du flux. **Crayon à papier** combine correction du fond, filtre bilatéral, CLAHE et accentuation. **Noir et blanc** applique le seuil de Sauvola. Pour contrôler les petites écritures, comparez avec le profil **Original** ou ouvrez un mode de comparaison. La correction logicielle ne peut récupérer un texte masqué ou saturé.

L’onglet **Image** du panneau **Réglages** contient les curseurs et les réglages experts. Le CLAHE agit localement sur la luminance. Réduisez son intensité s’il amplifie le grain du papier. Les réglages experts donnent accès au seuil et au rayon de l’accentuation, aux méthodes de seuillage, aux contrôles des couleurs et aux interpolations bicubique ou Lanczos. Un agrandissement interpole les pixels existants. Le programme limite la taille des images agrandies à environ 32 mégapixels.

Les corrections automatiques utilisent l’histogramme et les pixels clairs proches du gris. Le verrouillage conserve les paramètres estimés pour cette source. Dans **Perspective**, vous pouvez tenter une détection d’une feuille claire sur un fond sombre. Après la détection, les coins restent fixes. Vous pouvez saisir leurs coordonnées normalisées ou rétablir la géométrie d’origine.

## Afficher et projeter

Dans **Paramètres → Projection**, choisissez l’écran avant d’activer **Projection**. En classe, utilisez le mode **Étendre** de Windows. La fenêtre de projection affiche l’image sans commandes. Le gel et le zoom de projection sont indépendants de ceux de la fenêtre principale. Les rideaux noir et blanc masquent momentanément l’image. La commande **Actualiser les écrans** permet de relancer l’inventaire.

## Annoter et capturer

Activez **Annotations**, sélectionnez l’outil puis dessinez sur l’image améliorée. Le laser est temporaire. La gomme retire les marques touchées. Les marques se superposent à l’image de sortie et peuvent être annulées ou rétablies. Effacez ou ajustez les annotations si vous modifiez ensuite la géométrie de l’image.

L’icône d’appareil photo ou **F8** enregistre l’image. Ouvrez **Options de prise de photo** avec l’icône d’appareil photo avec une roue dentée pour choisir le type d’image, le format, le dossier ou la copie dans le presse-papiers.

Pour photographier une partie de l’image, cliquez sur l’icône de recadrage, tracez un rectangle sur l’aperçu, puis relâchez la souris. Au relâchement de la souris, les pixels de la zone sélectionnée sont copiés dans le presse-papiers à leur résolution de sortie. Le cadre disparaît après la copie. Un double-clic dans l’aperçu copie l’image entière dans le presse-papiers. **F8** enregistre une photo selon les options choisies.

## Clavier

| Raccourci | Action |
| --- | --- |
| F2 | Ouvrir ou replier Source |
| F3 | Ouvrir ou replier Prise de photo |
| F4 | Sélectionner une zone |
| F5 | Profil automatique |
| F6 | Activer ou désactiver le séparateur |
| F7 | Ouvrir ou fermer la projection |
| F8 | Enregistrer une capture |
| F11 | Plein écran |
| Échap | Quitter le plein écran ou fermer la projection |
| Espace | Geler ou reprendre le flux principal |
| Ctrl + molette, Ctrl + 0 | Zoom et retour au cadrage initial |
| Ctrl + Z, Ctrl + Y | Annuler et rétablir une annotation |

Le mode vidéo, le profil, la comparaison, le type et le format de photo, le dossier de destination et les réglages de projection sont conservés après fermeture. Les réglages sont stockés dans `config/mandalens.json`. Si le support est en lecture seule, Visualisator tente d’utiliser `%LOCALAPPDATA%\MandaLens`. Avec `--portable`, les écritures restent à côté de l’exécutable. Les profils personnels peuvent être exportés en JSON.









Pour reprendre des préférences de Visualisator, placez le dossier config de la version précédente à côté de MandaLens.exe. Le fichier visualisator.json est lu en l’absence du nouveau fichier.

Pour déplacer la fenêtre, faites glisser le titre ou une zone libre de la barre du haut. Survolez une icône pour afficher sa vignette avec le nom de l’action et son raccourci, si disponible.

Sur une image délavée par une lumière forte, essayez le profil **Éclairage difficile**, puis ajustez **Hautes lumières** dans l’onglet **Image**. La correction fonctionne localement et préserve les nuances encore visibles. Une zone entièrement blanche au niveau du capteur ne contient plus de texture exploitable.
