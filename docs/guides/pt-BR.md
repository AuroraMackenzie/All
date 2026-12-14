# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · **Português (Brasil)** · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 ou posterior · [Baixar All-1.1.0.dmg](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

Abra a imagem de disco, arraste o **All** para a pasta Aplicativos e abra o app por lá. A interface começa em inglês. Em **All → Language**, escolha Português (Brasil). O app salva a seleção. Esta versão tem assinatura local e ainda não passou pela autenticação da Apple.

## Onde buscar

O All busca no Mac e inclui as unidades externas locais assim que são conectadas. Você já pode buscar pelo nome enquanto o conteúdo é indexado. Para acompanhar o progresso, abra **Ferramentas → Mostrar Estado do Índice**. Se uma pasta protegida não aparecer, confira as permissões nos Ajustes do Sistema.

- Pressione **⌘L** para indexar apenas as pastas que você escolher. A seleção é mantida mesmo que a unidade seja desconectada. Para voltar ao modo automático, escolha **Ferramentas → Buscar Automaticamente neste Mac e nos Discos Externos**.
- **⇧⌘L** limita a busca só na janela atual. Para desfazer, escolha **Buscar → Remover Filtro de Pasta**.
- Para ignorar uma pasta em todas as buscas, escolha **Ferramentas → Excluir Pastas do Índice…**.

## Exemplos de busca

**⌘1 · Nome** aceita partes de nomes, expressões entre aspas e filtros. Com **⌘2 · Aprox.**, você encontra `main.rs` mesmo digitando `mian`. **⌘3 · Conteúdo** busca no texto indexado.

| Busca | Resultado |
|---|---|
| `relatório ext:pdf;docx !rascunho` | Relatórios em PDF ou Word sem “rascunho” no nome |
| `folder: size:>1gb` | Pastas com mais de 1 GB de conteúdo |
| `fsi:>0` | Unidades externas no modo automático |
| `ext:rs content:main` | Arquivos Rust que contêm “main” |
| `file: hashdupe:` | Arquivos com o mesmo hash SHA-256. Restrinja a busca antes de comparar. |

## Como ler os resultados

A coluna **Tamanho** mostra o tamanho lógico salvo no índice. Se houver vários links físicos para o mesmo arquivo, ele conta uma vez por pasta, inclusive nas pastas superiores em comum. O All unifica locais sobrepostos e não segue links simbólicos para pastas. **≥** indica um valor mínimo. Use `partial:` para ver os totais incompletos e **Visualizar → Mostrar Tamanhos em Bytes** para ver o valor em bytes.

Pressione **Espaço** para pré-visualizar, **⌘R** para mostrar no Finder e **⌥⌘C** para copiar o caminho. **⌘D** salva a busca, **⌘E** exporta os resultados e **⇧⌘O** abre uma lista salva. Em **Histórico**, você pode pausar o registro ou apagar o histórico.

Não é preciso criar uma conta nem instalar um serviço separado. O índice, o histórico e as listas exportadas podem conter caminhos pessoais. Mantenha esses dados em local privado.

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
