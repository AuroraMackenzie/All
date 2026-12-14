# All 1.1.0

[English](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/en.md) · [Español](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/es.md) · [简体中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hans.md) · [繁體中文](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/zh-Hant.md) · [Italiano](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/it.md) · [Français](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/fr.md) · [Deutsch](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/de.md) · [Português (Brasil)](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/pt-BR.md) · [日本語](https://github.com/AuroraMackenzie/All/blob/main/docs/guides/ja.md) · **한국어**

macOS 13 이상 · [All-1.1.0.dmg 다운로드](https://github.com/AuroraMackenzie/All/releases/download/v1.1.0/All-1.1.0.dmg)

디스크 이미지를 열고 **All**을 응용 프로그램 폴더로 드래그한 다음 그곳에서 실행하세요. 처음에는 영어로 표시됩니다. **All → Language**에서 한국어를 선택하면 다음 실행 때도 설정이 유지됩니다. 이 버전은 로컬에서 서명했으며 Apple의 공증을 받지 않았습니다.

## 검색 위치 선택

기본적으로 이 Mac을 검색합니다. 외장 드라이브를 연결하면 마운트된 로컬 볼륨도 자동으로 검색 대상에 추가됩니다. 파일 내용의 색인을 만드는 중에도 이름 색인이 준비되는 대로 검색할 수 있습니다. **도구 → 색인 상태 보기**에서 진행 상황을 확인하세요. 보호된 폴더가 보이지 않으면 시스템 설정에서 접근 권한을 확인하세요.

- **⌘L**로 폴더를 선택하면 지정한 위치만 색인합니다. 드라이브를 분리해도 설정은 유지됩니다. 기본 설정으로 돌아가려면 **도구 → 이 Mac 및 외장 드라이브 자동 검색**을 선택하세요.
- **⇧⌘L**로 현재 윈도우의 검색 범위만 좁힐 수 있습니다. **검색 → 폴더 제한 해제**에서 필터를 해제하세요.
- 항상 제외할 폴더는 **도구 → 폴더 제외…**에서 지정하세요.

## 검색 예시

**⌘1 · 이름**에서는 파일 이름의 일부, 따옴표로 묶은 문구와 필터를 조합할 수 있습니다. **⌘2 · 유사**에서는 `mian`으로 `main.rs`를 찾을 수 있습니다. **⌘3 · 내용**에서는 색인에 포함된 본문을 검색합니다.

| 검색어 | 검색 결과 |
|---|---|
| `보고서 ext:pdf;docx !초안` | 이름에 ‘초안’이 없는 PDF 또는 Word 보고서 |
| `folder: size:>1gb` | 전체 내용이 1GB를 넘는 폴더 |
| `fsi:>0` | 자동 모드의 외장 드라이브 항목 |
| `ext:rs content:main` | 본문에 main이 들어 있는 Rust 파일 |
| `file: hashdupe:` | SHA-256 값이 같은 파일. 먼저 검색 범위를 좁히세요. |

## 결과 확인

‘크기’ 열은 색인에 저장된 논리적 크기를 표시합니다. 같은 파일에 여러 하드 링크가 있어도 각 폴더와 공통 상위 폴더 안에서는 한 번씩만 계산합니다. 겹치는 검색 범위는 하나로 합치며 폴더로 연결되는 심볼릭 링크는 따라가지 않습니다. **≥**는 확인된 최소 크기입니다. `partial:`로 집계가 끝나지 않은 항목을 찾고, **보기 → 크기를 바이트로 표시**에서 정확한 바이트 수를 확인하세요.

**스페이스 바**로 미리 보고 **⌘R**로 Finder에서 표시하며 **⌥⌘C**로 경로를 복사합니다. **⌘D**로 검색을 저장하고 **⌘E**로 결과를 내보내며 **⇧⌘O**로 저장한 목록을 열 수 있습니다. ‘기록’에서 기록을 일시 정지하거나 지울 수 있습니다.

계정을 만들거나 별도 서비스를 설치할 필요가 없습니다. 색인, 기록 및 내보낸 목록에 개인 경로가 포함될 수 있으므로 안전하게 보관하세요.

[GitHub](https://github.com/AuroraMackenzie/All) · [AGPL-3.0-only](https://github.com/AuroraMackenzie/All/blob/main/LICENSE)
