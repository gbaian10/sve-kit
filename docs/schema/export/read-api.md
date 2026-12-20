# Python 卡表快照讀取

外部專案以 Git tag 固定 `sve-carddb` 的發行版。執行前將 `carddb-v0.x.y` 換成已發布的套件 tag。

```bash
uv add 'sve-carddb @ git+https://github.com/gbaian10/sve-kit@carddb-v0.x.y#subdirectory=carddb'
```

套件在 `0.x` 期間，破壞性變更升 minor，其餘升 patch。升級時改用要採用的 tag，並提交更新後的 `uv.lock`。

基本安裝提供讀取、JSON 與 Schema 驗證所需的依賴。Pydantic 固定為 `==2.14.1`，
使用同一個 Python 環境的應用程式也須遵守此版本限制。若需要爬取、建置、匯出等 CLI
指令，將依賴名稱改成 `sve-carddb[cli]`。使用 repo 的 uv workspace 開發時，預設
群組已包含 CLI。

## 從本機讀取

```python
from pathlib import Path

from sve_carddb.export.read_api import load_published_snapshot

snapshot = load_published_snapshot(Path("/data/sve-snapshot"))
print(snapshot.manifest["data_version"], len(snapshot.tables["printing"]))
```

4.3.0 的 `snapshot.manifest["leader_portraits"][printing_id][face_id]` 提供[主戰者頭像取景](snapshot-transport.md#22-主戰者頭像取景)。
舊快照沒有這個清單欄位。讀取 4.3.0 前須將套件升級到支援 `leader-portraits-v1` 的版本，既有資料表欄序不變。

根目錄使用絕對路徑，並保留 CDN 的目錄結構。讀取器從
`snapshots/versions/index.json` 選定 `current`，查驗它指向的快照清單，再按清單讀取
原始 JSON blobs，包含有宣告時的變更摘要。傳入 `version="previous"` 可明確選擇上一版。
選定版本失敗會回報錯誤。開發桶的版本索引也能使用同一入口。

本機匯出的 preview 根使用 `load_snapshot(root)`，由
`snapshots/preview/current.json` 尋找快照，並查驗有宣告的 Brotli 表示。
`load_published_snapshot` 使用原始 JSON，即使快照清單也列出 Brotli 表示。

## 從 CDN 下載

```python
from pathlib import Path
from urllib.request import Request, urlopen

from sve_carddb.export.read_api import download_snapshot

cdn_root = "https://cdn.example.org/"

def fetch(key: str) -> bytes:
    request = Request(cdn_root + key, headers={"Cache-Control": "no-cache"})
    with urlopen(request, timeout=30) as response:
        return response.read()

snapshot = download_snapshot(Path("/data/sve-run-001"), fetch)
```

以實際的 CDN 根 URL 取代範例網址。HTTP callback 接收公開相對路徑並回傳解碼後的
回應 bytes。HTTP 客戶端由呼叫端選擇，授權標頭、逾時與重試也由呼叫端提供。
目的地必須是現有目錄下的新路徑。下載只存版本索引、選定版本的快照清單和它引用的
JSON blobs，並在驗證成功後將暫存目錄移到目的地。之後可用相同的 `version` 呼叫
`load_published_snapshot` 重新讀取。下載與讀取都會完整驗證並組合資料列，排程可依
`(snapshot.manifest["data_version"], snapshot.manifest_sha256)` 快取自己的衍生結果。

## 回傳值與錯誤

這三個讀取入口皆回傳 `Snapshot`，提供 `manifest`、`manifest_sha256`（帶
`sha256:` 前綴）、`tables`（按公開表名分組的邏輯資料列）及 `trigger_icons`。
欄位請依[卡表快照格式](snapshot-format.md)與已固定的格式版號解讀。

以下例外皆可用 `ExportError` 捕捉：

| 例外                       | 原因                                                         |
| -------------------------- | ------------------------------------------------------------ |
| `UnsupportedSnapshotError` | 版本索引格式、快照格式或必要能力不受支援                     |
| `SnapshotFileError`        | 檔案缺漏、無法存取、長度或雜湊不符，或下載 callback 發生例外 |
| `SnapshotValidationError`  | 索引、快照清單、資料結構或關聯未通過公開契約驗證             |

不相容錯誤標明索引封套、所選索引 entry 或快照清單，並提供收到的版號、支援的確切格式與拒絕原因。檔案錯誤在適用時附上公開檔案鍵。排程可依例外型別決定處理方式。

快照清單的 Schema 錯誤附上格式版、資料版及拒絕的欄位路徑。例如
`Snapshot manifest failed validation (format_version=4.2.0, data_version=preview-20261129T010203Z-0001): unexpected field min_reader_version`。
缺少或格式錯誤的版號以 `unavailable` 表示。正式版索引的 Schema 錯誤附上索引格式及欄位路徑，
例如 `Invalid public version index (index_format=2): unexpected field previous.min_reader_version`。
訊息只使用版號、欄位或路徑及拒絕類別，省略其餘欄位值與原始例外。

格式版與必要能力已通過相容判斷時，退休欄位仍按 Schema 視為額外欄位，讀取入口回報
`SnapshotValidationError`。索引、快照清單或資料列的其他契約錯誤也沿用此類別。
