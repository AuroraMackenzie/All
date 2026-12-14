# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · **日本語** · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 以降 · [All-1.1.0.dmg をダウンロード](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

ディスクイメージを開き、**All** を「アプリケーション」フォルダにドラッグして、そこから起動します。初回の表示言語は英語です。**All → Language** で日本語を選ぶと、次回からも日本語で表示されます。この版はローカル署名済みですが、Apple の公証は受けていません。

## 検索する場所を選ぶ

標準ではこの Mac を検索します。外付けドライブを接続すると、マウントされたローカルボリュームも自動的に検索対象に加わります。内容の索引を作成中でも、ファイル名の索引ができ次第、名前で検索できます。進捗は **ツール → インデックスの状況を表示** で確認できます。保護されたフォルダが表示されない場合は、システム設定でアクセス権を確認してください。

- **⌘L** でフォルダを選ぶと、選択した場所だけに索引を作成します。ドライブを取り外しても設定は保持されます。標準に戻すには **ツール → この Mac と外付けドライブを自動検索** を選びます。
- **⇧⌘L** は現在のウインドウだけを絞り込みます。解除するには **検索 → フォルダの絞り込みを解除** を選びます。
- 常に除外するフォルダは **ツール → フォルダを除外…** で指定します。

## 検索の例

**⌘1 · 名前** では名前の一部、引用符で囲んだ語句、条件を組み合わせられます。**⌘2 · あいまい** なら `mian` から `main.rs` を探せます。**⌘3 · 内容** では索引に登録された本文を検索します。

| 入力 | 検索結果 |
|---|---|
| `報告書 ext:pdf;docx !下書き` | 名前に「下書き」を含まない PDF または Word の報告書 |
| `folder: size:>1gb` | 内容の合計が 1 GB を超えるフォルダ |
| `fsi:>0` | 自動モードでの外付けドライブ内の項目 |
| `ext:rs content:main` | 本文に main を含む Rust ファイル |
| `file: hashdupe:` | SHA-256 が一致するファイル。先に範囲を絞ってください。 |

## 結果を確認する

「サイズ」列には索引に記録した論理サイズを表示します。同じファイルへのハードリンクが複数あっても、各フォルダと共通の親フォルダではそれぞれ 1 回だけ数えます。重複する検索範囲は統合し、フォルダへのシンボリックリンクはたどりません。**≥** は確認できた下限です。`partial:` で集計が不完全な項目を検索できます。バイト数は **表示 → サイズをバイト単位で表示** で確認できます。

**スペース** でプレビュー、**⌘R** で Finder に表示、**⌥⌘C** でパスをコピーします。**⌘D** で検索を保存し、**⌘E** で結果を書き出し、**⇧⌘O** で保存済みのリストを開きます。「履歴」で記録の一時停止や消去ができます。

アカウントの作成や別のサービスのインストールは不要です。索引、履歴、書き出したリストには個人のパスが含まれることがあります。取り扱いにご注意ください。

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
