# 卡店價格資料契約 v1

[第三方價格維持私有](../adr/0025-third-party-prices.md)。第一期由獨立的 sve-price 產生販售價，資料存於私有 R2 桶
`svekit-prices-private`。開發站同源讀取 `/prices-private/`，正式站的成品排除價格功能。本契約只涵蓋販售價的最新報價與每日走勢。

## 身分與發布

- 從 `printing.card_id` 取 `card.home_set_id`，再以歸檔卡包的 `product_family.code` 分片。同一張卡的再錄版次仍放在同一分片。
- 分片中 `owner` 等於小寫家族碼，`printings` 的鍵是 `printing.int_id` 的十進位字串。前端也不以卡號或別區的報價補值。
- 只匯出已採用且有 `int_id` 的商品。待確認、延後、價格被隔離的商品，以及未對上版次的商品（如卡盒、周邊或序號）均排除。
- 每份檔案帶 `format`、`generation`（產製世代整數）、`generated_at`（UTC 時戳）與 `catalog_data_version`（卡表版號）。
  入口代表一個發布世代，未變動的不可變檔可以保留其原產製世代，由現行入口的 key 決定可讀範圍。卡表版號與入口不同時仍使用 `int_id` 查詢，並標明對照時使用的卡表版號。
- 先上傳並驗證分片和店家清單，最後更新入口。R2 物件以 Brotli 儲存，帶 `Content-Encoding: br`。
  Worker 直接傳送該編碼及位元組，HEAD 與 304 保留編碼標頭。檔名雜湊取未壓縮 UTF-8 JSON 位元組的完整 SHA-256，小寫十六進位。
  已存在的 key 對應的內容不可變更。上游憑證限該桶及發布所需的操作。
- 已開始使用真實資料後，升級格式時在 dev 同時提供 v1 和 v2，切版後至少保留 v1 七天，確認已無 v1 請求才停。兩版並行時都須處理撤下。

| 相對 key                                    | 內容                                            | 成功回應的 Cache-Control                |
| ------------------------------------------- | ----------------------------------------------- | --------------------------------------- |
| `v1/index.json`                             | 入口，列出家族分片、店家清單 key 與各店展示狀態 | `private, max-age=300, must-revalidate` |
| `v1/latest/<code>.<sha256>.json`            | 家族最新報價                                    | `private, max-age=86400, immutable`     |
| `v1/history/<code>/<YYYY-MM>.<sha256>.json` | 家族走勢，按日本日分月                          | `private, max-age=86400, immutable`     |
| `v1/shops.<sha256>.json`                    | 店家清單                                        | `private, max-age=86400, immutable`     |

家族碼是 `[a-z0-9][a-z0-9_-]{0,31}`，月份是 `20[0-9]{2}-(0[1-9]|1[0-2])`。
Worker 在靜態資源和 SPA 前處理價格路徑，從收到的路徑驗證 key，拒絕百分比編碼、反斜線、空段及點段。Cloudflare 轉送前的正規化須在線上另行驗收。
只接受 GET 和 HEAD，其他方法回 405；無綁定、非法拼法與合法 key 缺檔回 404。錯誤一律 `no-store`，價格回應不使用共用快取。

## 報價與走勢

- 入口的 `families` 以家族碼為鍵，`latest` 可為 `null`，`history` 為月份到 key 的對應。引用一律是上表的相對 key，不含前綴、查詢字串或網域。
- 最新報價中，`card_no` 保存官網拼法，`variant_key` 是卡表版次欄位，`offers` 每列對應一筆 `listing_id`。
  `item_id` 是店家商品 ID 字串，缺值時為 `null`。`price` 是正整數日圓或 `null`。只有售完或價格未定時可填 `null`，
  這些報價仍列在表格，顯示「售完」或「價格未定」，從最低價排除。
  `available` 是當時有貨的布林值。庫存狀態未知的商品不匯出，預約商品的 `available` 為 `false`。
  `stock` 是數量或 `null`。匯出時，內部精度 `exact`、`exact_inferred` 轉成 `exact`，`lower_bound` 維持原值，
  `purchase_limit`、`unknown` 轉成 `none`。沒有可靠的數量或下界時，`stock` 填 `null`。
  `confirmed_at` 是單筆商品最後一次在已驗收輪次中被確認的 UTC 時間。
- 報價和走勢都使用比較分組 `condition_group`。一般品相有 `a`、`a-`、`b`、`c`、`d`，
  鑑定品用 `graded:<公司小寫>:<分數>`（如 `graded:psa:10`、`graded:bgs:9.5`），其餘用 `unknown`。
  `condition_native` 保存店家原文，供顯示。無品相標示的一般商品由上游歸入 A。
- `variant` 是商品型態。一般商品明示為 `""`，其他型態可用 `sealed`、`opened`、`damaged` 或其他限定詞。
  多個限定詞用 `+` 串接，例如 `sealed+damaged`。前端分別翻譯已知限定詞，保留其他限定詞原文，並以介面語言的分隔符連接。
  最低價、一般表格與前端走勢只使用明示的空字串。其他型態另列。報價缺少型態時不參與比較。
- 走勢的每個版次含序列陣列，每個 `(shop, condition_group, variant)` 組合各一個序列。
  `unknown` 再以 `condition_native` 區分序列；該欄位在 `unknown` 序列必填，其他分組可省略。
- 每條序列有 `first_day`（`YYYY-MM-DD`），以及等長的 `open`、`high`、`low`、`close`、`covered_hours`、`in_stock_hours`、`low_in_stock` 七個陣列。
  索引 0 對應 `first_day`，後續索引每日加一。所有日期皆是分片月份內的日本日（UTC+09:00）。
- 只輸出當月至少一天有有效價格觀測的序列。序列從當月第一個有有效價的日本日起算，止於最後一個有有效價的日本日。
  中間沒有有效價但有覆蓋的日期，價格欄填 `null`，`covered_hours`、`in_stock_hours` 填實值。完全缺資料的日期七個值都填 `null`。
  `low_in_stock` 取當日有貨的有效觀測最低價，沒有有貨觀測時填 `null`。
- 同店同序列有多件商品時，OHLC 的開、低、收取各件最小值，高取最大值。覆蓋時數 `covered_hours`、有貨時數 `in_stock_hours` 各取最大值，
  以小時為單位，可為整數或一位小數。單筆有效觀測即使覆蓋時數為零仍有價格。
- 圖表以今天起含首尾 30、90 或 180 個日本日選取交集月檔，最多各 3、4、7 檔，放大時補讀本入口尚未載入的 key。
  每天的粗線取可見店家的 `low_in_stock` 最小值，缺日或當天全部為 null 時斷線。店家被設定關閉或在圖例上隱藏後會重算粗線。

## 店家清單與連結

`shops` 物件以穩定的 shop ID 為鍵，含店名、首頁、商品及搜尋模板、幣別、發布分類、無標示的對應與依據、庫存顯示。
店家 ID 是不透明、區分大小寫的字串，長度為 1 至 128 個 UTF-16 碼元，禁止 Unicode 控制字元（`Cc`）、正斜線與反斜線。
`shops`、`shop_status`、報價與走勢均使用同一語法，查找時只讀物件自身的鍵。
幣別為 `JPY`。`publication` 是 `public` 或 `dev_only`。`unlabelled_condition` 為 `a`，`unlabelled_basis` 可為 `shop_guide`
（指南明訂無標示即為 A）、`mapped`（指南有描述，由上游換算為 A）或 `assumed`（上游推定）。`stock_note` 可為 `exact`、`lower_bound` 或 `none`。
店家或單筆報價將數量標為下界時，顯示為「N+」，其中 N 是下界數量。任一層級沒有數量時只顯示有貨或售完。確認時間以日本時間顯示。

每個連結使用同一筆店家資料的 `home_url` 驗證目的地。網址須為 HTTPS，origin 與首頁相同，且拒絕帳密、片段、控制字元和反斜線。
模板只允許一個對應的佔位符，其餘部分禁止大括號。商品模板的 `{item_id}` 須佔整個路徑段，商品 ID 只收數字。
商品模板或 ID 無效時改試搜尋模板，其 `{card_no}` 須佔某個 query 參數的完整值。兩處都以 `encodeURIComponent` 編碼。
沒有可用模板時省略連結。外開連結帶 `target="_blank" rel="noopener noreferrer"`。

## 更新、陳舊與撤下

- `shop_status` 由入口逐店提供 `status`（`ok`、`paused`、`stale`、`withdrawn`）與 `stale_after_hours`（正數，第一期各店均填 13 小時）。
  缺少或無法解析 `confirmed_at` 時視為陳舊。停止更新或店家層級的陳舊提示與每筆報價的陳舊判斷分開。
  陳舊報價保留在表格，排除於即時最低價。當下門檻不套用到歷史觀測。
  面板在可見報價的下一個陳舊截止時間重算。
- 第一次顯示前，以 `cache: "no-cache"` 在網路重驗入口。區塊開始讀取後，每隔五分鐘在前景重驗，回前景或恢復頁面時也重驗，每個請求逾時 15 秒。
  UI 僅使用最近一次成功重驗入口引用的檔案。價格顯示期限為最後一次成功網路重驗後 10 分鐘，到期即收起全部報價和走勢，即使重驗還在等待，也只顯示暫時無法更新與重試。
  系統時鐘校正不延長期限，也不恢復已到期的顯示。恢復前景時先查期限，再重驗。期限內重驗失敗則標示更新中斷。
- 分片或店家清單讀取失敗（含解碼失敗）時，重試先向網路重驗入口，再依新入口讀檔。仍被引用的失敗檔以 `cache: "no-cache"` 重驗。
- 撤下時重產所有受影響的 latest 和月份分片，換入口。客戶端一讀到 `withdrawn` 就先把該店移出畫面。
  如需停止從舊網址下載，移除舊物件，以無快取的網路請求驗證。已下載的副本無法遠端收回。
- 預設開啟價格與所有店家，位置在外部連結下方。舊的版次下方偏好套用此位置。關閉總開關時，卡片頁和設定頁停止價格請求。卡片區塊進入畫面後才開始讀取。
  開始切換版次、關閉或卸載時取消進行中的工作並忽略晚到回應。設定用穩定店家 ID 保存，在暫停顯示時仍保留使用者設定。

## 資料隔離與開發站驗收

開發站路徑沿用全站 Access。確認價格子路徑沒有另設政策、Worker 別名關閉、桶未啟用公開入口或自訂網域、Cache Rules 不覆寫表列標頭。
先以合成資料驗收已授權與未授權的讀取、條件請求、快取及撤下，再接真實資料。正式成品檢查價格模組、資產與路徑皆缺席，並以瀏覽器驗證卡片頁和設定頁的請求。

本機僅在 `SVE_PRICES_LOCAL_DIR` 指到 repo 外的絕對路徑，且 Vite 實際綁定 `127.0.0.1` 或 `::1` 時以請求讀未壓縮的 UTF-8 JSON 原文。
LAN 預覽如需價格，由瀏覽器測試提供合成回應。真實資料不進 repo、可打包路徑、CI、快取或產物。

## 完整合成範例

以下版次、店名、網址與價格為合成資料。雜湊以各 JSON 區塊原樣（含結尾換行）的 UTF-8 位元組計算。

### `v1/index.json`

```json
{
  "format": "sve-price/index@1",
  "generation": 1,
  "catalog_data_version": "2026-03-01.1",
  "generated_at": "2026-03-01T08:00:00Z",
  "families": {
    "demo": {
      "latest": "v1/latest/demo.1e5034a916c070e76049b3065dba98b0e8cb4abafd2d64240998eb84254f3b3e.json",
      "history": {
        "2026-03": "v1/history/demo/2026-03.a0a16b7b79c749dd2badb66bcf99fb44000afb3fe3493693c7b364303b567da0.json"
      }
    }
  },
  "shops": "v1/shops.9764ad69c0a3688a37572d6af5840d963d5eaaf9664d821c552ebd55e4709da8.json",
  "shop_status": {
    "shop-a": {
      "status": "ok",
      "stale_after_hours": 13
    }
  }
}
```

### `v1/latest/demo.1e5034a916c070e76049b3065dba98b0e8cb4abafd2d64240998eb84254f3b3e.json`

```json
{
  "format": "sve-price/latest@1",
  "generation": 1,
  "catalog_data_version": "2026-03-01.1",
  "generated_at": "2026-03-01T08:00:00Z",
  "owner": "demo",
  "printings": {
    "100": {
      "card_no": "DEMO-001aⓈ",
      "variant_key": "",
      "offers": [
        {
          "listing_id": 21,
          "shop": "shop-a",
          "condition_group": "a",
          "condition_native": "",
          "variant": "",
          "price": 1200,
          "available": true,
          "stock": 2,
          "stock_precision": "exact",
          "confirmed_at": "2026-03-01T07:30:00Z",
          "item_id": "42"
        },
        {
          "listing_id": 22,
          "shop": "shop-a",
          "condition_group": "a",
          "condition_native": "",
          "variant": "",
          "price": null,
          "available": false,
          "stock": 0,
          "stock_precision": "exact",
          "confirmed_at": "2026-03-01T07:30:00Z",
          "item_id": null
        },
        {
          "listing_id": 23,
          "shop": "shop-a",
          "condition_group": "a",
          "condition_native": "",
          "variant": "",
          "price": null,
          "available": true,
          "stock": null,
          "stock_precision": "none",
          "confirmed_at": "2026-03-01T07:30:00Z",
          "item_id": null
        },
        {
          "listing_id": 24,
          "shop": "shop-a",
          "condition_group": "unknown",
          "condition_native": "合成標示 A",
          "variant": "",
          "price": 750,
          "available": true,
          "stock": 2,
          "stock_precision": "exact",
          "confirmed_at": "2026-03-01T07:30:00Z",
          "item_id": null
        },
        {
          "listing_id": 25,
          "shop": "shop-a",
          "condition_group": "unknown",
          "condition_native": "合成標示 B",
          "variant": "",
          "price": 1550,
          "available": true,
          "stock": 2,
          "stock_precision": "exact",
          "confirmed_at": "2026-03-01T07:30:00Z",
          "item_id": null
        },
        {
          "listing_id": 26,
          "shop": "shop-a",
          "condition_group": "a",
          "condition_native": "",
          "variant": "sealed+damaged",
          "price": 1100,
          "available": true,
          "stock": 2,
          "stock_precision": "exact",
          "confirmed_at": "2026-03-01T07:30:00Z",
          "item_id": null
        }
      ]
    }
  }
}
```

### `v1/history/demo/2026-03.a0a16b7b79c749dd2badb66bcf99fb44000afb3fe3493693c7b364303b567da0.json`

```json
{
  "format": "sve-price/history@1",
  "generation": 1,
  "catalog_data_version": "2026-03-01.1",
  "generated_at": "2026-03-01T08:00:00Z",
  "owner": "demo",
  "month": "2026-03",
  "printings": {
    "100": [
      {
        "shop": "shop-a",
        "condition_group": "a",
        "variant": "",
        "first_day": "2026-03-01",
        "open": [1200, null, 1210],
        "high": [1200, null, 1210],
        "low": [1200, null, 1210],
        "close": [1200, null, 1210],
        "covered_hours": [0, 3.5, 1.5],
        "in_stock_hours": [0, 0, 1.5],
        "low_in_stock": [1200, null, 1210]
      },
      {
        "shop": "shop-a",
        "condition_group": "unknown",
        "variant": "",
        "condition_native": "合成標示 A",
        "first_day": "2026-03-01",
        "open": [750, null, 760],
        "high": [750, null, 760],
        "low": [750, null, 760],
        "close": [750, null, 760],
        "covered_hours": [0, null, 1.5],
        "in_stock_hours": [0, null, 1.5],
        "low_in_stock": [750, null, 760]
      },
      {
        "shop": "shop-a",
        "condition_group": "unknown",
        "variant": "",
        "condition_native": "合成標示 B",
        "first_day": "2026-03-01",
        "open": [1550, null, 1560],
        "high": [1550, null, 1560],
        "low": [1550, null, 1560],
        "close": [1550, null, 1560],
        "covered_hours": [0, null, 1.5],
        "in_stock_hours": [0, null, 1.5],
        "low_in_stock": [1550, null, 1560]
      }
    ]
  }
}
```

### `v1/shops.9764ad69c0a3688a37572d6af5840d963d5eaaf9664d821c552ebd55e4709da8.json`

```json
{
  "format": "sve-price/shops@1",
  "generation": 1,
  "catalog_data_version": "2026-03-01.1",
  "generated_at": "2026-03-01T08:00:00Z",
  "shops": {
    "shop-a": {
      "name": "shop-a",
      "home_url": "https://shop-a.example",
      "product_url_template": "https://shop-a.example/catalog/items/{item_id}",
      "search_url_template": "https://shop-a.example/catalog?query={card_no}",
      "currency": "JPY",
      "publication": "dev_only",
      "unlabelled_condition": "a",
      "unlabelled_basis": "assumed",
      "stock_note": "exact"
    }
  }
}
```
