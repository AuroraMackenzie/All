# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · **简体中文** · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · [한국어](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ko.md)

macOS 13 及以上 · [下载 All-1.1.0.dmg](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

打开磁盘映像，将 **All** 拖入“应用程序”，再从那里启动。首次启动默认使用英语。从 **All → Language** 切换到简体中文，重开后仍会保留选择。当前版本采用本地签名，未经 Apple 公证。

## 选择搜索位置

默认搜索本机。接上一个或多个可浏览的本地外接卷后，它们会自动加入同一份结果，推出后自动移除。名称索引就绪后即可搜索，内容索引在后台继续建立。用 **工具 → 查看索引状态** 查看进度。若受保护的目录没有出现，请检查“系统设置”里的文件访问权限。

- **⌘L** 选择要索引的文件夹，之后只在选定范围内搜索。外接盘断开时会保留选择，等它重新接入。用 **工具 → 自动搜索本机和外接盘** 恢复默认范围。
- **⇧⌘L** 只缩小当前窗口的范围。用 **搜索 → 取消文件夹限制** 恢复。
- 长期跳过某个目录，可选 **工具 → 排除文件夹…**。

## 输入关键词

**⌘1 · 名称** 支持片段、引号内的短语和组合条件。**⌘2 · 模糊** 可以用 `mian` 找到 `main.rs`。**⌘3 · 内容** 搜索已索引的正文。

| 搜索式 | 搜索结果 |
|---|---|
| `报告 ext:pdf;docx !草稿` | 去掉草稿的 PDF 和 Word 报告 |
| `folder: size:>1gb` | 递归文件大小超过 1 GB 的文件夹 |
| `fsi:>0` | 自动模式下的外接盘文件 |
| `ext:rs content:main` | 包含 main 的 Rust 文件 |
| `file: hashdupe:` | SHA-256 相同的文件。建议先缩小范围。 |

## 查看结果

“大小”直接读取索引里的逻辑字节数。同一文件的多个硬链接在各自所在目录内只算一次，共同父目录也只算一次。嵌套索引根会合并，目录符号链接不会递归展开。**≥** 表示已知下限，用 `partial:` 可列出未统计完整的项目。通过 **显示 → 以字节显示大小** 查看精确数字。

选中结果后，按 **空格** 快速查看，**⌘R** 在访达中显示，**⌥⌘C** 复制路径。**⌘D** 收藏当前搜索，**⌘E** 导出结果，**⇧⌘O** 打开离线列表。可在“历史”菜单暂停记录或清除历史。

使用 All 无需账号或单独安装后台服务。索引、搜索记录和导出的列表可能包含私人路径，请妥善保管。

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
