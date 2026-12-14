# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · **Deutsch** · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 oder neuer · [All-1.1.0.dmg laden](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

Öffne das Festplattenimage, ziehe **All** in den Ordner „Programme“ und starte die App dort. Die Oberfläche ist anfangs auf Englisch. Wähle unter **All → Language** Deutsch aus. All merkt sich diese Einstellung. Die App ist lokal signiert und wurde noch nicht von Apple notarisiert.

## Suchbereich festlegen

All durchsucht deinen Mac und bezieht angeschlossene lokale Laufwerke automatisch ein. Du kannst bereits nach Namen suchen, während die Inhalte noch indiziert werden. Den Fortschritt siehst du unter **Werkzeuge → Indexstatus anzeigen**. Fehlen geschützte Ordner, prüfe die Zugriffsrechte in den Systemeinstellungen.

- Drücke **⌘L**, um nur bestimmte Ordner zu indizieren. Wenn du ein Laufwerk trennst, bleibt die Auswahl erhalten. Mit **Werkzeuge → Diesen Mac und externe Laufwerke automatisch durchsuchen** stellst du die automatische Suche wieder her.
- **⇧⌘L** beschränkt die Suche nur im aktuellen Fenster. Über **Suchen → Ordnerfilter entfernen** hebst du die Einschränkung auf.
- Wähle **Werkzeuge → Ordner ausschließen…**, um Ordner dauerhaft auszuschließen.

## Suchen

Mit **⌘1 · Name** suchst du nach Teilen eines Dateinamens, Wortgruppen in Anführungszeichen oder bestimmten Eigenschaften. Mit **⌘2 · Ähnlich** findest du `main.rs` auch über `mian`. **⌘3 · Inhalt** durchsucht bereits indizierte Texte.

| Eingabe | Ergebnis |
|---|---|
| `Bericht ext:pdf;docx !Entwurf` | PDF- und Word-Berichte ohne „Entwurf“ im Namen |
| `folder: size:>1gb` | Ordner mit mehr als 1 GB Inhalt |
| `fsi:>0` | Externe Laufwerke im automatischen Modus |
| `ext:rs content:main` | Rust-Dateien, die „main“ enthalten |
| `file: hashdupe:` | Dateien mit demselben SHA-256-Prüfwert. Grenze den Suchbereich vorher ein. |

## Ergebnisse verwenden

In der Spalte **Größe** steht die logische Größe aus dem Index. Mehrere harte Links auf dieselbe Datei zählen pro Ordner nur einmal, auch in gemeinsamen übergeordneten Ordnern. All fasst überlappende Bereiche zusammen und folgt keinen symbolischen Links auf Ordner. **≥** kennzeichnet eine Untergrenze. Mit `partial:` findest du unvollständige Summen. Für genaue Bytewerte wähle **Darstellung → Größen in Byte anzeigen**.

Die **Leertaste** öffnet die Vorschau. Mit **⌘R** zeigst du das Objekt im Finder an, mit **⌥⌘C** kopierst du den Pfad. **⌘D** sichert die Suche, **⌘E** exportiert die Ergebnisse und **⇧⌘O** öffnet eine gespeicherte Liste. Unter **Verlauf** kannst du die Aufzeichnung anhalten oder den Verlauf löschen.

Du brauchst weder ein Konto noch einen zusätzlichen Dienst. Index, Verlauf und exportierte Listen können persönliche Pfade enthalten. Bewahre sie geschützt auf.

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
