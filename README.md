<p align="center"><img src="assets/mandalens-marque-sombre.png" width="96" alt="Emblème MandaLens"></p>

<h1 align="center">MandaLens</h1>
<p align="center"><strong>Version stable 0.17.17</strong> · Interface en français, anglais, espagnol, italien et allemand · Hors ligne</p>

<p align="center"><strong>Le visualiseur de documents pour la classe</strong><br>
Projetez une copie, annotez-la en direct et capturez le résultat depuis une webcam ou un téléphone Android.</p>

<p align="center">
<a href="https://github.com/jossmair/MandaLens/releases/latest/download/MandaLens-Windows-x64.zip"><strong>Télécharger pour Windows 64 bits</strong></a>
&nbsp;·&nbsp; <a href="https://github.com/jossmair/MandaLens/releases">Versions</a>
&nbsp;·&nbsp; <a href="#compiler-depuis-les-sources">Code et compilation</a>
</p>

![Le détail d’une formule agrandi immédiatement dans la palette de l’image figée.](docs/media/mandalens-zoom-0175.png)

<sub>Après Pause, tracez un rectangle pour afficher aussitôt le détail sélectionné.</sub>

### De la caméra au tableau

| En classe | Dans MandaLens |
| --- | --- |
| Montrer une copie | Webcam, visualiseur USB, téléphone Android 12+ via Scrcpy, ou image ouverte. |
| Clarifier le document | **Direct net** pour le flux vidéo, **Cahier HD** pour retrouver des blancs clairs et des carreaux visibles, **Ultra HD** pour fusionner les vues stables. |
| Restaurer une page | Traitement local des ombres, mise à plat des pages courbées avec le complément UVDoc, défloutage HurrDeBlur et agrandissement neuronal. |
| Récupérer un passage | OCR d’une page ou d’une zone sélectionnée, transcription en LaTeX d’une formule isolée avec le complément, agrandissement ou défloutage neuronal d’un détail. |
| Expliquer et partager | Loupe, annotations, cache progressif, capture de zone, carrousel des captures et PDF multipage. |
| Occuper tout l’écran | **F11** affiche l’image et ses annotations en plein écran. **Échap** revient à l’interface. |

<details>
<summary>Voir le redressement, la comparaison et le plein écran</summary>

![Le bouton Power et la nouvelle icône du téléphone dans les commandes Android.](docs/media/mandalens-icones-0176.png)

![Les outils de l’image figée repliés, avec le chevron disponible.](docs/media/mandalens-palette-0174-repliee.png)

![Transcription d’une formule en LaTeX.](docs/media/mandalens-ocr-0173.png)

![Les quatre poignées du redressement manuel encadrent la feuille.](docs/media/mandalens-redressement-0172.png)

![Rendu Direct net comparé à la feuille d’origine, capture MandaLens 0.16.5.](docs/media/mandalens-interface.png)

![MandaLens en plein écran, feuille de géométrie seule, avec proportions préservées.](docs/media/mandalens-plein-ecran.png)

</details>

### Démarrage

1. Décompressez le ZIP dans un dossier où vous pouvez écrire.
2. Lancez **MandaLens.exe** et choisissez une source vidéo. Pour un téléphone Android, branchez-le en USB et suivez le guide intégré pour autoriser le débogage.
3. Ouvrez **MandaLens A.I.** et choisissez **Cahier HD** pour une copie ou un cahier. Double-cliquez sur l’image pour la copier.
4. Dans **Options photo**, retrouvez les captures de la session et exportez-les dans un PDF.

Dans la barre de gauche, **Isoler un rectangle** laisse une zone visible sur du blanc. Les quatre poignées permettent de retoucher la sélection. Le **Cache progressif** ou **F10** affiche un rideau blanc à déplacer pour dévoiler progressivement la correction. [Aperçu du masque rectangulaire](docs/media/mandalens-pause-0.17.13.png).

Tournez la **molette** sur l’image pour zoomer autour du pointeur. Maintenez le **bouton du milieu** et bougez la souris pour déplacer l’image zoomée, en direct, en pause ou en plein écran.

**Espace** fige l’image. Dans la palette à droite de Pause, **Redresser la feuille** propose les quatre coins sur l’image entière. Ajustez-les avec les poignées et cliquez sur **Appliquer**. **Lire et copier** extrait le texte. Avec le complément OCR des formules, cliquez sur **Lire une formule** et encadrez l’expression seule. Le résultat LaTeX se modifie avant de le copier.

Dans **Téléphone Android → Définition des photos**, choisissez **Vidéo** ou **Photo max**. En définition maximale, MandaLens reprend le réglage manuel ou la distance communiquée par l’autofocus du direct. Le téléphone de test a fourni un JPEG de 4 096 × 3 072 et conservé la distance mesurée en vidéo. [Fonctionnement et mesures de la photo Android et de l’OCR](docs/ocr-et-photo-android.md).

[Voir les mesures et les limites des traitements sur 237 documents](docs/essais-documents-0.17.md).

Le **complément OCR manuscrit** ajoute la transcription des lignes écrites à la main. Fusionnez son dossier **MandaLens** avec celui du portable, figez l’image, puis sélectionnez la zone avec **Lire l’écriture manuscrite**. Le volet OCR permet de corriger et copier le résultat. [Essais RIMES et documentation](docs/ocr-et-photo-android.md).

Le portable léger inclut l’OCR du texte, HurrDeBlur et SPAN. Pour ajouter l’OCR des formules et UVDoc, téléchargez le complément depuis la version GitHub et fusionnez son dossier MandaLens avec celui du portable.

MandaLens traite les images localement et conserve les réglages près de l’exécutable dans un dossier accessible en écriture. La roue dentée ouvre une fenêtre qui rassemble les réglages. Dans **Barres d’outils**, glissez les icônes pour les réordonner ou les déplacer, puis utilisez l’œil pour les afficher ou les masquer. MandaLens mémorise la disposition.

![Fenêtre Paramètres et ses quatre barres personnalisables](docs/media/mandalens-parametres-0178.png)

Le menu Système propose un thème clair avec son propre fond et un accès aux réglages de projection et de traitement. [Voir le thème clair](docs/media/mandalens-light-0179.png) · [Voir le menu Système](docs/media/mandalens-system-0.17.10.png).

### Compiler depuis les sources

Avec Rust stable et les outils de compilation C++ Visual Studio pour Windows, exécutez depuis la racine du dépôt :

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build.ps1
```

Les poids ONNX et les DLL d’inférence du portable sont distribués dans le ZIP de la version. Pour reconstruire l’archive, recopie `MandaLens/neural/` dans `assets/neural/`, `MandaLens/ocr/` dans `assets/ocr/` et `MandaLens/DirectML.dll` dans `assets/neural/runtime/`. Exécute ensuite `scripts/package.ps1`.

Le code MandaLens est sous [licence MIT](LICENSE). Les composants et modèles tiers conservent leurs licences respectives. Consultez le dossier `licenses` du portable et les notices du dépôt.

### Mises à jour

La version portable permet de rechercher une version dans les réglages, de télécharger l’archive vérifiée par SHA-256 et de choisir quand l’installer. La recherche automatique au démarrage est facultative. La version Microsoft Store est mise à jour uniquement par le Store.
