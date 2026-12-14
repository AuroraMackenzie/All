# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · **Español** · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 o posterior · [Descargar All-1.1.0.dmg](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

Abre la imagen de disco, arrastra **All** a Aplicaciones y ábrelo desde allí. La primera vez verás la interfaz en inglés. En **All → Language**, elige Español. All recordará tu elección. Esta versión tiene firma local y aún no cuenta con la notarización de Apple.

## Dónde buscar

All busca en el Mac e incorpora las unidades locales externas al conectarlas. Puedes buscar por nombre mientras termina de indexar el contenido. Consulta el progreso en **Herramientas → Ver estado del índice**. Si falta alguna carpeta protegida, revisa los permisos en Ajustes del Sistema.

- **⌘L** limita la indexación a las carpetas que elijas. Si desconectas una unidad, la selección se conserva. Para volver al modo automático, elige **Herramientas → Buscar automáticamente en el Mac y las unidades externas**.
- **⇧⌘L** acota solo la búsqueda de esta ventana. Para quitar el filtro, usa **Buscar → Quitar filtro de carpeta**.
- Para omitir siempre una carpeta, elige **Herramientas → Excluir carpetas…**.

## Cómo buscar

**⌘1 · Nombre** admite fragmentos, frases entre comillas y filtros. Con **⌘2 · Aprox.**, escribe `mian` para encontrar `main.rs`. **⌘3 · Contenido** busca en el texto indexado.

| Consulta | Resultado |
|---|---|
| `informe ext:pdf;docx !borrador` | Informes en PDF o Word sin «borrador» en el nombre |
| `folder: size:>1gb` | Carpetas con más de 1 GB de contenido |
| `fsi:>0` | Unidades externas en modo automático |
| `ext:rs content:main` | Archivos de Rust que contienen «main» |
| `file: hashdupe:` | Archivos con la misma huella SHA-256. Conviene acotar antes la búsqueda. |

## Cómo leer los resultados

La columna **Tamaño** muestra el tamaño lógico guardado en el índice. Los enlaces físicos a un mismo archivo cuentan una sola vez por carpeta, incluidas las carpetas superiores comunes. All unifica las rutas de indexación solapadas y no sigue enlaces simbólicos a carpetas. **≥** indica un mínimo conocido. Usa `partial:` para ver totales incompletos y **Visualización → Mostrar tamaños en bytes** para consultar los bytes.

Pulsa **Espacio** para previsualizar, **⌘R** para mostrar el elemento en el Finder y **⌥⌘C** para copiar su ruta. **⌘D** guarda la búsqueda, **⌘E** exporta los resultados y **⇧⌘O** abre una lista guardada. En **Historial** puedes pausar el registro o borrarlo.

No hace falta una cuenta ni instalar un servicio aparte. Los índices, el historial y las listas exportadas pueden contener rutas personales. Guárdalos en un lugar privado.

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
