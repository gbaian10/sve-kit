# 拍卡產物格式（`format: 1`）

拍卡用的找卡模型、辨識模型和卡片索引由 `scan/` 產生（`python -m sve_scan release`），發佈到 R2 的 `scan/`。
清單由 `scan/src/sve_scan/artifacts.py` 寫出（測試在 `scan/tests/test_artifacts.py`），`publish/src/sve_publish/scan.py` 驗證並讀取發佈檔案清單；`web` 只讀這份約定。

## 版本與身分

- **找卡模型**與**辨識模型**各有一個從 1 起的整數版本。公開代號為 `det-1`、`rec-1`、`rec-s1`。小模型的數字跟同代的教師一致。已發佈的版本內容不再變，換模型就換版本
- **卡片索引**的身分由辨識模型系列（大型或小型）、模型版本、卡面版本（`jp`／`en`）及卡表的 `data_version` 組成。模型或卡表更新時，為對應的模型重建索引
- 實驗時的內部代號不出現在產物、路徑或畫面

## 發佈位置

| 路徑                                      | 內容           | 快取                     |
| ----------------------------------------- | -------------- | ------------------------ |
| `scan/manifest.json`                      | 清單檔（下節） | 短                       |
| `scan/models/<sha256>.onnx`               | 模型           | 永久（檔名就是內容雜湊） |
| `scan/index/<sha256>.{i8,scale,hub,json}` | 索引的四個檔   | 永久                     |

卡片清單（`.json`）在發佈資料夾裡有原檔和旁邊的 `<sha256>.json.br`（Brotli 最高等級）。R2 上的 `scan/index/<sha256>.json` 存的是 `.br` 的內容，帶 `Content-Encoding: br`，瀏覽器下載時自動解壓。其他檔案原樣存放。

## 清單檔

```json
{
  "format": 1,
  "det": {
    "version": 1,
    "file": "models/<sha256>.onnx",
    "bytes": 1130099,
    "sha256": "<sha256>",
    "input": 256,
    "stride": 8,
    "grow": 1.0
  },
  "rec": {
    "version": 1,
    "file": "models/<sha256>.onnx",
    "bytes": 4707342,
    "sha256": "<sha256>",
    "input": [312, 224],
    "dim": 256,
    "scoring": { "hubWeight": 0.75, "accept": 0.5, "margin": 0.03 }
  },
  "index": {
    "jp": {
      "rec": 1,
      "data_version": "<卡表 data_version>",
      "count": 7600,
      "vectors": {
        "file": "index/<sha256>.i8",
        "bytes": 1945600,
        "sha256": "<sha256>"
      },
      "scale": {
        "file": "index/<sha256>.scale",
        "bytes": 30400,
        "sha256": "<sha256>"
      },
      "hub": {
        "file": "index/<sha256>.hub",
        "bytes": 30400,
        "sha256": "<sha256>"
      },
      "cards": {
        "file": "index/<sha256>.json",
        "bytes": 1050000,
        "sha256": "<sha256>",
        "stored_bytes": 177000
      }
    },
    "en": { "…": "同上" }
  },
  "small": {
    "rec": {
      "version": 1,
      "file": "models/<sha256>.onnx",
      "bytes": 1898248,
      "sha256": "<sha256>",
      "input": [312, 224],
      "dim": 256,
      "scoring": { "hubWeight": 0.75, "accept": 0.5, "margin": 0.03 }
    },
    "index": {
      "jp": { "…": "同上，使用小模型的索引與 hub" },
      "en": { "…": "同上，使用小模型的索引與 hub" }
    }
  }
}
```

- `format` 代表下表的約定（輸入大小、正規化、維度、int8 存法、四角的解碼與排序、卡片欄位）；現行讀取端依賴的約定一改就加 1，新增欄位或刪掉沒有讀取端使用的欄位則不升版。讀不懂的 `format` 要顯示「需要更新」，不能照猜的格式讀
- 頂層 `rec` 和 `index` 指向大型模型及其索引。選填的 `small` 包含小模型的 `rec` 和 `index`，兩欄各自沿用頂層對應欄位的格式
- 每組 `index[版次].rec` 都對應同一組的 `rec.version`。各模型與各卡面版本使用各自建出的索引和 hub 值。發佈工具驗證兩組清單所參照的檔案，先發佈雜湊命名的檔案，再發佈清單
- `bytes` 和 `sha256` 描述檔案本身（卡片清單是解壓後的 JSON），網頁下載後用它們檢查完整性
- 卡片清單的 `stored_bytes` 記錄 R2 上 Brotli 物件的大小，網頁優先用這個大小估算卡片清單下載量，缺少此欄位時使用 `bytes`。發佈工具會檢查 `.br` 的長度，並確認解壓後與原檔逐位元組相同
- 若同名卡片清單已存在，發佈工具會比對壓縮內容及 `Content-Type`、`Content-Encoding`、`Cache-Control`。相同即可沿用；有差異就停止發佈，保留原物件與現行清單
- 網頁從 ONNX 輸入形狀判斷模型可否一次處理多張圖。固定批次 1 與動態批次的找卡模型共用清單格式，且都接受單張輸入
- `grow`：找卡框的放大倍數，跟著找卡模型走
- `scoring`：辨識分數的校準值，跟著辨識模型走
  - 分數 = `dot(q_i, e) × scale[i] − hubWeight × hub[i]`
  - 第一名的原始相似度 ≥ `accept`，而且分數比第二張卡多 ≥ `margin`，才算認出
- 拍卡固定使用 ONNX Runtime 的 WebGPU 執行引擎。三個拍卡頁會先確認瀏覽器能提供 WebGPU adapter，再開放辨識及下載。執行引擎的 wasm 由前端透過公開 CDN 下載。前端建置時從 `node_modules` 讀取安裝的套件版本，計算 WebGPU wasm 的大小與 SHA-256。下載優先使用 jsDelivr，僅網路失敗時改用 unpkg。大小或雜湊不符就拒用。升版時，成功保存新版本後移除舊檔，確保引擎與 JavaScript 版本相符
- 索引依卡面版本分開，只下載使用者正在用的那一份

## 檔案內容

| 項目     | 內容                                                                                                                                                                                                                                                                     |
| -------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------ |
| 找卡模型 | 權重 int8 的 ONNX（計算仍是浮點）。輸入 `image` float32 `[N,3,256,256]`，RGB 0–1，`N` 可固定為 1 或為動態維度。輸出 `heat` `[N,1,32,32]`，以及 `corners` `[N,8,32,32]`＝四角相對格中心的偏移（單位：格，stride 8）。四角是順時針，**起點不固定**，解碼後一律排序（下節） |
| 辨識模型 | 權重 int8 的 ONNX。輸入 `image` float32 `[N,3,312,224]`，RGB 0–1（正規化在計算圖內）。輸出 `embedding` `[N,256]`，已 L2 正規化                                                                                                                                           |
| `.i8`    | int8，`count × 256`，列優先。第 i 列 × `scale[i]` ≈ 第 i 張卡的單位向量                                                                                                                                                                                                  |
| `.scale` | float32 little-endian，`count` 個，`scale[i] = max(abs(v_i)) / 127`                                                                                                                                                                                                      |
| `.hub`   | float32 little-endian，`count` 個，hub 校正值                                                                                                                                                                                                                            |
| `.json`  | 長度 `count` 的陣列，順序與向量列相同                                                                                                                                                                                                                                    |

### 找卡框的解碼與排序

heat 上大於門檻、且是 3×3 鄰域最大值的格子 `(gx, gy)` 是一張卡。它的四角（輸入的像素座標）：

```text
corner k = (corners[2k, gy, gx] + gx + 0.5, corners[2k+1, gy, gx] + gy + 0.5) × stride
```

模型訓練時不固定起點，四個角只保證順時針。用之前一律這樣排序：

1. 以四角的平均點為中心，依 `atan2(y − cy, x − cx)` 由小到大排（畫面 y 向下，所以是順時針）
2. 從 `x + y` 最小的那個角（左上）開始

排完就是畫面上的左上、右上、右下、左下。`grow` 不是 1 時，以平均點為中心放大四角。
參考實作是 `artifacts.decode_quad` 與 `artifacts.order_corners`。

`.json` 每列的欄位（固定這幾個，依序）：

| 欄位 | 內容                                                                     |
| ---- | ------------------------------------------------------------------------ |
| `no` | 卡號（照官網原樣）                                                       |
| `c`  | card_id（日英版次共用；同一張卡的不同版次分數接近，以 card_id 判定認對） |
| `n`  | 版次的永久整數編號（卡圖 `images/<size>/<n>.webp`）                      |
| `f`  | 卡面序號；0 是正面，其他面的卡圖是 `<n>-f<f>.webp`                       |
| `nm` | 卡名原文                                                                 |
| `a`  | 異圖群組（art_id）                                                       |
| `k`  | 職業代碼（中立是 `neutral`，沒有職業是空字串）                           |
