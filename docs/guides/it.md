# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · **Italiano** · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 o versioni successive · [Scarica All-1.1.0.dmg](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

Apri l’immagine disco, trascina **All** nella cartella Applicazioni e avvialo da lì. Al primo avvio l’interfaccia è in inglese. Scegli Italiano da **All → Language**. La scelta viene salvata. Questa versione ha una firma locale e non è stata autenticata da Apple.

## Dove cercare

All cerca sul Mac e include i dischi locali esterni quando li colleghi. Puoi già cercare per nome mentre prosegue l’indicizzazione dei contenuti. Per controllare lo stato, scegli **Strumenti → Mostra stato dell’indice**. Se manca una cartella protetta, verifica le autorizzazioni in Impostazioni di Sistema.

- Premi **⌘L** per indicizzare solo le cartelle selezionate. Se scolleghi un disco, la scelta resta memorizzata. Per tornare alla modalità automatica, scegli **Strumenti → Cerca automaticamente su questo Mac e sui dischi esterni**.
- Con **⇧⌘L** restringi la ricerca solo nella finestra attuale. Per annullare il filtro, scegli **Cerca → Rimuovi filtro cartella**.
- Per ignorare sempre una cartella, scegli **Strumenti → Escludi cartelle…**.

## Esempi di ricerca

**⌘1 · Nome** accetta parti del nome, frasi tra virgolette e filtri. Con **⌘2 · Simili** puoi trovare `main.rs` anche digitando `mian`. **⌘3 · Contenuto** cerca nel testo già indicizzato.

| Ricerca | Risultato |
|---|---|
| `relazione ext:pdf;docx !bozza` | Relazioni PDF o Word senza «bozza» nel nome |
| `folder: size:>1gb` | Cartelle con più di 1 GB di contenuti |
| `fsi:>0` | Dischi esterni in modalità automatica |
| `ext:rs content:main` | File Rust che contengono «main» |
| `file: hashdupe:` | File con la stessa impronta SHA-256. Conviene prima restringere la ricerca. |

## Leggere i risultati

La colonna **Dimensioni** mostra le dimensioni logiche memorizzate nell’indice. Più collegamenti fisici allo stesso file contano una sola volta per cartella, anche nelle cartelle superiori comuni. All accorpa i percorsi sovrapposti e non segue i collegamenti simbolici alle cartelle. **≥** indica il limite inferiore noto. Cerca `partial:` per i totali incompleti. Per i byte scegli **Vista → Mostra dimensioni in byte**.

Premi la **barra spaziatrice** per l’anteprima, **⌘R** per mostrare il file nel Finder e **⌥⌘C** per copiarne il percorso. **⌘D** salva la ricerca, **⌘E** esporta i risultati e **⇧⌘O** apre un elenco salvato. In **Cronologia** puoi sospendere o cancellare la cronologia.

Non servono un account né un servizio separato. Indici, cronologia ed elenchi esportati possono contenere percorsi personali. Conservali in un luogo privato.

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
