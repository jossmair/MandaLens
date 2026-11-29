<p align="center"><img src="assets/mandalens-marque-sombre.png" width="96" alt="Emblème MandaLens"></p>

<h1 align="center">MandaLens</h1>

<p align="center"><strong>Le visualiseur de documents pour la classe</strong><br>
Projetez une copie, annotez-la en direct et capturez le résultat depuis une webcam ou un téléphone Android.</p>

<p align="center">
<a href="https://github.com/jossmair/MandaLens/releases/latest/download/MandaLens-Windows-x64.zip"><strong>Télécharger pour Windows 64 bits</strong></a>
&nbsp;·&nbsp; <a href="https://github.com/jossmair/MandaLens/releases">Versions</a>
&nbsp;·&nbsp; <a href="#compiler-depuis-les-sources">Code et compilation</a>
</p>

![MandaLens sous Windows. À gauche du séparateur, la feuille d’origine. À droite, le rendu Direct net.](docs/media/mandalens-interface.png)

### De la caméra au tableau

| En classe | Dans MandaLens |
| --- | --- |
| Montrer une copie | Webcam, visualiseur USB, téléphone Android 12+ via Scrcpy, ou image ouverte. |
| Clarifier le document | Direct net pour une lecture immédiate, mode copie pour le papier quadrillé et Ultra HD pour figer et fusionner les vues stables. |
| Expliquer et partager | Annotations, comparaison avec l’original, capture de zone, presse-papiers et enregistrement. |
| Occuper tout l’écran | **F11** affiche l’image et ses annotations en plein écran. **Échap** revient à l’interface. |

<details>
<summary>Voir le plein écran sur un document de démonstration</summary>

![MandaLens en plein écran, feuille de géométrie seule, avec proportions préservées.](docs/media/mandalens-plein-ecran.png)

</details>

### Démarrage

1. Décompressez le ZIP dans un dossier où vous pouvez écrire.
2. Lancez **MandaLens.exe** et choisissez une source vidéo. Pour un téléphone Android, branchez-le en USB et suivez le guide intégré pour autoriser le débogage.
3. Ouvrez **MandaLens A.I.** pour choisir votre rendu. Double-cliquez sur l’image pour la copier.

MandaLens traite les images localement et conserve les réglages près de l’exécutable dans un dossier accessible en écriture.

### Compiler depuis les sources

Avec Rust stable et les outils de compilation C++ Visual Studio pour Windows, exécutez depuis la racine du dépôt :

```powershell
powershell -ExecutionPolicy Bypass -File scripts/build.ps1
```

Les poids ONNX et les DLL d’inférence du portable sont distribués dans le ZIP de la version. Pour reconstruire cette archive complète, copiez le contenu de `MandaLens/neural/` dans `assets/neural/` et `MandaLens/DirectML.dll` dans `assets/neural/runtime/`, puis exécutez `scripts/package.ps1`.

Le code MandaLens est sous [licence MIT](LICENSE). Les composants et modèles tiers conservent leurs licences respectives. Consultez le dossier `licenses` du portable et les notices du dépôt.

