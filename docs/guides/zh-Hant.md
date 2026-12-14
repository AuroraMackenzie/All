# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · **繁體中文** · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 或以上版本 · [下載 All-1.1.0.dmg](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

打開磁碟映像檔，把 **All** 拖到「應用程式」後再開啟。首次開啟時介面為英文。在 **All → Language** 選擇繁體中文，之後會沿用這項設定。此版本採用本機簽署，尚未經 Apple 公證。

## 選擇搜尋範圍

預設會搜尋這台 Mac。接上外接磁碟時，All 會自動將已掛載且可瀏覽的本機卷宗納入搜尋，退出後便移除。檔名索引建好後即可搜尋，內容索引會在背景繼續建立。請在 **工具 → 顯示索引狀態** 查看進度。如果找不到受保護的檔案，請到「系統設定」檢查存取權限。

- 按 **⌘L** 選擇要建立索引的檔案夾，之後只會搜尋選取的位置。磁碟離線時仍會保留設定。要恢復預設範圍，請選擇 **工具 → 自動搜尋這台 Mac 和外接磁碟**。
- **⇧⌘L** 只限縮目前視窗的範圍。選擇 **搜尋 → 取消資料夾限制** 即可還原。
- 要持續略過特定檔案夾，請選擇 **工具 → 排除資料夾…**。

## 試試看

**⌘1 · 名稱** 可輸入部分檔名、加上引號的詞組或篩選條件。**⌘2 · 模糊** 能用 `mian` 找出 `main.rs`。**⌘3 · 內容** 會搜尋已建立索引的文字。

| 搜尋式 | 結果 |
|---|---|
| `報告 ext:pdf;docx !草稿` | 不含草稿的 PDF 或 Word 報告 |
| `folder: size:>1gb` | 內容總計超過 1 GB 的檔案夾 |
| `fsi:>0` | 自動模式下的外接磁碟 |
| `ext:rs content:main` | 含有 main 的 Rust 檔案 |
| `file: hashdupe:` | SHA-256 相同的檔案。建議先縮小範圍。 |

## 讀取結果

「大小」欄直接顯示索引中的邏輯大小。同一個檔案就算有多個硬式連結，在各檔案夾及共同上層檔案夾內也只會計算一次。範圍重疊時會合併，不會沿著符號連結進入其他檔案夾。**≥** 表示已知下限。輸入 `partial:` 可找出尚未統計完整的項目。選擇 **顯示方式 → 以位元組顯示大小** 可查看確切的位元組數。

按 **空白鍵** 快速查看，**⌘R** 在 Finder 中顯示，**⌥⌘C** 拷貝路徑。**⌘D** 將搜尋加入書籤，**⌘E** 輸出結果，**⇧⌘O** 開啟離線列表。可在「歷史記錄」暫停或清除紀錄。

無須帳號或另行安裝背景服務。索引、歷史紀錄和匯出的列表可能包含私人路徑，請妥善保管。

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
