# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · **Français** · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 ou version ultérieure · [Télécharger All-1.1.0.dmg](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

Ouvrez l’image disque, faites glisser **All** dans Applications et lancez-le depuis ce dossier. Au premier lancement, l’interface est en anglais. Dans **All → Language**, choisissez Français. All mémorise votre choix. Cette version est signée localement et n’a pas été notariée par Apple.

## Choisir les emplacements

All recherche les fichiers sur ce Mac et inclut les disques externes locaux dès leur connexion. Vous pouvez chercher un nom pendant que l’indexation du contenu se poursuit. Pour suivre l’avancement, choisissez **Outils → Afficher l’état de l’index**. Si un dossier protégé n’apparaît pas, vérifiez les autorisations dans Réglages Système.

- **⌘L** limite l’indexation aux dossiers de votre choix. La sélection est conservée si vous débranchez un disque. Pour rétablir la recherche automatique, choisissez **Outils → Rechercher automatiquement sur ce Mac et les disques externes**.
- **⇧⌘L** restreint la recherche dans cette fenêtre uniquement. Pour annuler, choisissez **Rechercher → Retirer le filtre de dossier**.
- Pour toujours ignorer un dossier, utilisez **Outils → Exclure des dossiers…**.

## Lancer une recherche

**⌘1 · Nom** accepte une partie du nom, une expression entre guillemets ou des filtres. Avec **⌘2 · Approché**, `mian` permet de retrouver `main.rs`. **⌘3 · Contenu** recherche dans le texte indexé.

| Requête | Résultat |
|---|---|
| `rapport ext:pdf;docx !brouillon` | Rapports PDF ou Word sans « brouillon » dans le nom |
| `folder: size:>1gb` | Dossiers dont le contenu dépasse 1 Go |
| `fsi:>0` | Disques externes en mode automatique |
| `ext:rs content:main` | Fichiers Rust contenant « main » |
| `file: hashdupe:` | Fichiers de même empreinte SHA-256. Limitez d’abord la recherche. |

## Consulter les résultats

La colonne **Taille** affiche la taille logique enregistrée dans l’index. Un fichier possédant plusieurs liens physiques ne compte qu’une fois par dossier, y compris dans les dossiers parents communs. All regroupe les emplacements qui se recoupent et ne suit pas les liens symboliques vers des dossiers. **≥** indique une valeur minimale. La requête `partial:` affiche les totaux incomplets. Pour lire le nombre d’octets, choisissez **Présentation → Afficher les tailles en octets**.

Appuyez sur **Espace** pour un aperçu, **⌘R** pour afficher l’élément dans le Finder et **⌥⌘C** pour copier son chemin. **⌘D** enregistre la recherche, **⌘E** exporte les résultats et **⇧⌘O** ouvre une liste. Dans **Historique**, vous pouvez suspendre l’enregistrement ou effacer l’historique.

Aucun compte ni service supplémentaire à installer. Les index, l’historique et les listes exportées peuvent contenir des chemins personnels. Gardez-les confidentiels.

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
