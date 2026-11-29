# Validation sur Epson ELPDC07

Statut initial : compatibilité ELPDC07 à établir sur le périphérique physique.

1. Brancher l’ELPDC07 directement au poste avec le câble USB. Vérifier sa présence dans le Gestionnaire de périphériques et relever la version et l’architecture du pilote installé. Fermer les autres logiciels de capture.
2. Ouvrir MandaLens x64 avec `--diagnostic`, cliquer sur **Actualiser** et relever le nom exact de l’Epson dans Media Foundation. Exporter le journal technique.
3. Si aucune entrée Media Foundation correspondante n’apparaît, tester l’inventaire DirectShow dans les paramètres. Comparer les résultats avec le Gestionnaire de périphériques et Easy Interactive Tools. Un filtre DirectShow instancié ou un scanner visible via TWAIN ne prouve pas la disponibilité d’un flux Media Foundation continu.
4. Si la caméra apparaît, relever les modes proposés (résolution, i/s et format). Tester le mode maximum, puis un mode inférieur. Confirmer visuellement l’ordre des lignes, les couleurs, la qualité du flux et la présence d’une vraie première trame. Exporter une capture non sensible de chaque mode testé.
5. Vérifier la reconnexion en retirant puis rebranchant le câble. Vérifier une deuxième fois lorsque la caméra a d’abord été ouverte dans un autre logiciel. Relever le délai et la cause affichée.
6. Filmer une feuille de test sans données personnelles, avec crayon, stylo bleu, texte imprimé, ombre, petit exposant et figure géométrique. Comparer Original, Copie d’élève, Crayon à papier et Noir et blanc sur la même trame.
7. Projeter sur le second écran en mode étendu. Tester le gel indépendant, les rideaux, les annotations et la déconnexion de l’écran. Si les moniteurs utilisent des échelles Windows différentes, vérifier le placement de la fenêtre de projection.
8. Répéter sur Windows 10 et 11 x64 si ces deux systèmes sont visés. Consigner la durée des essais continus, les images remplacées, les temps affichés, le mode graphique et la version du pilote vidéo. Utiliser un document de référence non sensible.

Epson fournit Easy Interactive Tools et un pilote TWAIN pour cette caméra. Il faut vérifier sur la machine que le pilote et l’API choisis exposent la fonction attendue. [Téléchargements officiels Epson](https://www.epson.co.uk/en_GB/support/sc/epson-elpdc07/s/s1465) · [Logiciels Epson pour l’ELPDC07](https://support.epson.net/terms/vp/?LG2=FR&MKN=ELPDC07&PINF=swlist)


