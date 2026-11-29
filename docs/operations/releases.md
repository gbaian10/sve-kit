# 版號與發版規則

公開 tag 採 [ADR-0024](../adr/0024-independent-release-tags.md) 的決定。本頁記錄發布政策，
已可執行的開發站操作見 [Cloudflare 開發環境](../deployment/cloudflare-development.md)。

## 版號與選版

| 版號                           | 格式                 | 何時配號                                                                                                                |
| ------------------------------ | -------------------- | ----------------------------------------------------------------------------------------------------------------------- |
| 網站版本                       | `YY.M.D`             | 維護者每次正式發版配號，同日最多一個正式版                                                                              |
| 套件版                         | `0.x.y`              | 讀取介面或支援的快照格式變動，或有值得交付的 CLI 變更或修正時，由維護者選版並打 tag                                     |
| 快照格式版（`format_version`） | SemVer               | 改變傳輸結構或欄位語意的 PR 依[傳輸契約 §1.1](../schema/export/snapshot-transport.md#11-版本與相容判斷)處理升版及格式鎖 |
| 資料版（`data_version`）       | UTC 時戳加同秒流水號 | 每次匯出配號。格式與預覽命名空間依[傳輸契約 §1.1](../schema/export/snapshot-transport.md#11-版本與相容判斷)             |
| 對戰協定版（規劃）             | 隨對戰伺服器實作決定 | 改協定的 PR 在 `battle-contract` 定義，連線握手比對                                                                     |

新增卡片、翻譯或資料修正，只要相容就可以單獨發新資料版。網站程式修正也可以沿用相容的卡表快照。
現行預覽匯出從配方讀取 `data_version`。發版政策規劃由匯出入口自動配號，涵蓋預覽與正式批次。

## 網站

- 開發站由維護者在本機部署，不打 tag。版本顯示規格採「開發版 · commit」，設定頁的關於區塊取目前實際載入的卡表快照。
- 正式網站版本按 `Asia/Taipei` 發版日期配號，各段不補零，例如 `26.1.5`。維護者對已在開發站驗過的 commit 發布正式 GitHub Release，使用 `web-<YY.M.D>`，網站顯示「網站版本 · commit」。網站和套件都只用正式 tag，推出即發布，公開後固定指向原 commit。
- 正式站的規劃流程只由 GitHub Release 的 `published` 事件觸發 CI，且 tag 必須符合網站格式，`prerelease` 必須為 `false`。CI 依事件的 tag 及 commit 以正式設定建置並部署網站，正式站使用相容且可讀的正式卡表。卡表與卡圖依既有資料發布授權，由維護者本機上傳。
- 以成功的部署紀錄確認線上版本，保留 tag、完整 commit SHA 與 Worker deployment，並核對線上版本資訊。若同日正式版需要急修，先回滾到上一個已成功部署的正式版，修正版隔天發；已發布的 tag 不移動、不重用。
- 未來 Tauri 安裝包的 MSI 只供正式版。`YY` 從 `99` 回到 `00` 時，按數值比較會倒序。

## `sve-carddb` 套件

維護者在確認要交付的變更後選 `0.x.y`。在 `0.x` 期間，破壞性變更升 minor，其餘升 patch。
套件發布使用 `carddb-v<X.Y.Z>`，同一 commit 上可以同時有網站 tag 和套件 tag。
套件建置由 hatch-vcs 從 `carddb-v*` tag 取得發版版號。套件版號忽略 `web-*` tag，
未加套件 tag 的 checkout 產生 `dev` 版號。下游固定版本的安裝指令見 [Python 卡表快照讀取](../schema/export/read-api.md)。

## 卡表發布與回放

正式卡表須以正式資料版重新建置並通過完整發布閘門。正式發布入口使用
`snapshots/versions/index.json`，發布窗口及快取依[快照格式 §4.1](../schema/export/snapshot-format.md#41-發布窗口圖片新鮮度與回收)。
正式發布交接由 [#42](https://github.com/gbaian10/sve-kit/issues/42) 交付下游只查 `current.data_version`
和 `current.format_version` 的查詢與快取契約，以 sve-price 確認的下游需求驗收。

規則引擎沿用所屬產物的發版流程。對局與回放對實際引擎及內容的識別、驗收目標的契約見
[回放與儲存](../deployment/replays.md#權威回放與觀看資料)。
