# Cloudflare 開發環境設定與快照上傳

部署分工與回放儲存邊界見 [部署文件索引](README.md)。

前端使用 **Workers 靜態資源**，建置與部署為 Vite build → Wrangler deploy。
本清單由維護者親手操作。Agent 不取得 Cloudflare 憑證，也不執行真實部署或上傳。
CI 的 Cloudflare 權限僅限[發版規則](../operations/releases.md#網站)所定的正式網站部署。
資料契約見 [preview 建置與接線](../schema/export/preview-handoff.md)。

第 5 節配置已查核官方文件並以 Wrangler 離線打包驗證，未部署；其餘維護者提供
官方依據的內容標為「依官方文件，未實測」。控制台、Access／網域／預覽與 R2 平台行為仍為
**未驗證，需維護者實測**。範例是設定與驗收方案，不是已部署配置；
其餘官方連結供維護者查核，不代表本輪重新確認了當下的功能、方案或費率。

## 1. 同網域資料入口與環境表

開發環境採同網域方案：**dev.svekit.app 由同一個 Worker 提供前端靜態資源，
並綁私有 R2，在 /cdn-preview/ 提供資料**。桶不開公開網域；前端與資料共用
Access 保護，不建立獨立開發 CDN 網域。

讀取 handler、登入與 host gate 須審核；資料路徑不能落進 SPA fallback，須拒絕
任意 key 與私有內容，避免 cache 洩漏。Worker 轉送可能增加請求／CPU 成本，
平台行為未驗證，需維護者實測。

正式環境維持 **cdn.svekit.app 的 R2 自訂網域直出，不經 Worker**；正式發布與
網域啟用另行安排，不由本清單自動執行。

| 項目        | 開發                 | 正式保留                          |
| ----------- | -------------------- | --------------------------------- |
| 前端        | `dev.svekit.app`     | `svekit.app`                      |
| 資料入口    | 同源 `/cdn-preview/` | `cdn.svekit.app`，R2 自訂網域直出 |
| R2 bucket   | `svekit-dev`         | `svekit-prod`                     |
| 前端 Worker | `svekit-web-dev`     | `svekit-web-prod`                 |
| 存取        | 指定人員、預設拒絕   | 公開前另行確認                    |
| 寫入 token  | 只限開發桶           | 另建，不共用開發 token            |

這些開發名稱可在設定前替換。主站使用 `svekit.app`；查卡、建牌、對戰共用前端與路徑，
前端與對戰服務分開部署。`svekit.com` 待正式主站就緒後轉址，本清單不啟用轉址或對戰後端。

## 2. 維護者建立 R2

1. 登入啟用 MFA 的 Cloudflare 帳號，確認 account 與 `svekit.app` zone。
2. 建立不同的開發／正式 bucket，資料與寫入 token 分離；本輪不上傳正式桶。
3. 確認開發桶的公開 `r2.dev` 入口為停用，記下控制台顯示的完整 URL（若有），不由 account ID 猜 URL。
4. 保持開發 bucket 無任何公開 custom domain；由第 5 節 Worker 的 R2 binding 讀取。
5. 正式桶保持未發布；未來 `cdn.svekit.app` 以 R2 自訂網域提供資料，不經 Worker。
   檢查沒有其他 public URL／Worker 可繞過開發入口保護。

依 [R2 public buckets](https://developers.cloudflare.com/r2/buckets/public-buckets/)
官方文件，bucket 預設不公開，使用 Access 保護時須停用可繞過保護的 r2.dev，**未實測**。
本方案另不開開發桶的自訂網域，只由受保護的 Worker 讀取。
Custom domain、r2.dev 停用後的回應與實際入口保護，仍需維護者實測。

## 3. 維護者建立單桶 token 與本機 shell

1. 在 R2 token 管理入口選 Object Read & Write，只包含開發桶，不選全部 bucket／帳號管理。
   讀取權限用來取得控制清單、JSON 與回收清單。控制台權限項目與限制能力未驗證，需維護者實測。
2. 保存產生的 S3 access key ID 與 secret access key；與 account ID、Wrangler 部署登入分開。
   工具不使用 Cloudflare Bearer token，也不讀 AWS profile 或秘密檔。
3. key pair 只留本人本機，不進 git、CI、shell 設定檔、`mise.local.toml`、前端或分享記錄。
   到期／撤銷由維護者設定。平台 Object Write 可能包含刪除與覆寫，未驗證，需維護者實測；
   **create-only 是工具的條件寫入保證**，不是 token 自身的權限模型。

參考 [R2 S3 tokens](https://developers.cloudflare.com/r2/api/s3/tokens/)。
在沒有啟動 agent、沒有除錯 trace 或終端轉錄的本機終端操作以下 Bash 指令。
不同終端不是同一 OS 使用者之間的安全邊界；不要在執行上傳時讓 agent 讀取進程環境。

```bash
bash --noprofile --norc
set +x
IFS= read -r -s -p 'R2 access key ID: ' SVE_R2_ACCESS_KEY_ID
printf '\n'
IFS= read -r -s -p 'R2 secret access key: ' SVE_R2_SECRET_ACCESS_KEY
printf '\n'
export SVE_R2_ACCESS_KEY_ID SVE_R2_SECRET_ACCESS_KEY
trap 'unset SVE_R2_ACCESS_KEY_ID SVE_R2_SECRET_ACCESS_KEY' EXIT
IFS= read -r -p 'R2 account ID: ' R2_ACCOUNT_ID
IFS= read -r -p 'Development bucket: ' R2_DEV_BUCKET
```

貼上秘密只發生在不回顯的 read 提示，不打進指令或歷史。不要 `env`、`set` 或 trace 輸出值。
作業結束執行 `unset SVE_R2_ACCESS_KEY_ID SVE_R2_SECRET_ACCESS_KEY` 再 `exit`。
Brotli 由鎖定的 Python 套件在行程內處理，不啟動外部壓縮子行程；離線檢查不讀憑證。

## 4. 維護者設定 Access 與所有入口保護

1. 選用本人要用的登入方式，建立精確 email／群組 Allow 規則，未命中者預設拒絕。
   不設 Everyone 或匿名 GET Bypass，不建立給 agent／CI 的 service token。
2. 保護 `dev.svekit.app` 全路徑，包含 `/cdn-preview/*`；前端與資料使用同一個 Access application。
   開發使用的工作階段期限建議設 **一個月**，降低頻繁重登成本；依
   [Access session management](https://developers.cloudflare.com/cloudflare-one/access-controls/access-settings/session-management/)
   官方文件，預設為 **24 小時**，**未實測**。維護者須核對 application／policy 的有效期限；
   較長期限也延長已登入者的存取時間，撤銷／登出與到期後重新登入仍須驗收。
3. 關閉開發 Worker 的 `workers.dev` 與每版 preview URL。若保留任何別名，必須逐一保護，
   並在 handler／靜態路徑都驗收；僅 custom domain 的 Access 不能當作別名安全證明。
4. 關閉或全面保護的設定、既有部署別名是否仍可取用，未驗證，需維護者實測。
   無法證明保護時，使用受審的全路由 host gate，讓別名回 403／404；未通過前不部署真實資料。
5. handler 只接受 GET／HEAD，固定剝除 `/cdn-preview/`，只讀核准 snapshots／images／scan key
   與 `ui/` 底下三個固定 key（`card_back.webp`、`counter_chip_a.webp`、`counter_chip_b.webp`；
   `ui/` 其餘路徑不開放），
   不列桶、不提供任意 pathname、private／reports／PNG；缺物件回 404，不能回 SPA HTML。
6. 部署前由維護者將同一個 Access application 的資料填入
   [Wrangler 設定](../../web/wrangler.dev.jsonc)的 `vars`。
   `ACCESS_TEAM_DOMAIN` 填 `https://<team>.cloudflareaccess.com`（不加尾斜線），
   `ACCESS_AUD` 填該應用程式的 Application Audience (AUD) Tag。兩者都是公開設定。
   Worker 使用 team 的 JWKS 驗證 `Cf-Access-Jwt-Assertion` 的 RS256 簽章、簽發者、
   audience 和有效時間。驗證套用到 `/cdn-preview/`、`/prices-private/` 和
   `POST /api/card-reports`。設定缺漏、取不到公鑰或 JWT 驗證失敗時回 404。
   參考 [Cloudflare Access JWT 驗證](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/authorization-cookie/validating-json/)。

參考 [Access HTTP applications](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/)。
同源路徑不需要跨網域資料請求，仍須完整執行 Access 與 host gate。

## 5. Workers 靜態資源與 Wrangler 配置

Wrangler 設定放在 **`web/wrangler.dev.jsonc`**；未來正式設定另放
`web/wrangler.prod.jsonc`，不同 Worker／桶／網域，不共用開發部署配置。
採 JSONC 是因為 Cloudflare 建議新專案使用此格式，並可引用已鎖定 Wrangler 的本機 schema。
配置已關閉 `workers.dev` 與 preview URLs，僅綁 `dev.svekit.app`；gate 亦拒絕其他 origin。
部署設定及 R2 讀取 handler 屬 `web` 元件，Wrangler 依賴另作依賴 PR，核可後才由維護者部署。

目前同一個 Worker 提供臨時首頁與 R2 讀取，配置如下；離線打包不代表通過部署驗收：

```jsonc
{
  "name": "svekit-web-dev",
  "main": "src/cloudflare/worker.ts",
  "compatibility_date": "2026-10-06",
  "workers_dev": false,
  "preview_urls": false,
  "routes": [{ "pattern": "dev.svekit.app", "custom_domain": true }],
  "vars": {
    "SITE_ORIGIN": "https://dev.svekit.app",
    "REPORT_GITHUB_APP_ID": "5853202",
    "REPORT_GITHUB_INSTALLATION_ID": "184135707",
  },
  "r2_buckets": [{ "binding": "PREVIEW_BUCKET", "bucket_name": "svekit-dev" }],
  "d1_databases": [
    {
      "binding": "DB",
      "database_name": "svekit-dev",
      "database_id": "218943f8-b31d-4999-98cd-fd44f08bed4d",
      "migrations_dir": "migrations",
    },
  ],
  "ratelimits": [
    {
      "name": "CARD_REPORT_VERIFY_LIMITER",
      "namespace_id": "19907",
      "simple": { "limit": 20, "period": 60 },
    },
    {
      "name": "CARD_REPORT_LIMITER",
      "namespace_id": "19901",
      "simple": { "limit": 3, "period": 60 },
    },
    {
      "name": "DECKLOG_LIMITER",
      "namespace_id": "19902",
      "simple": { "limit": 10, "period": 60 },
    },
    {
      "name": "DECKLOG_UPSTREAM_LIMITER",
      "namespace_id": "19903",
      "simple": { "limit": 30, "period": 60 },
    },
  ],
  "observability": { "enabled": true },
  "assets": {
    "directory": "./dist",
    "binding": "ASSETS",
    "not_found_handling": "none",
    "run_worker_first": true,
  },
}
```

`main` 指向受審的 Worker entrypoint，`PREVIEW_BUCKET` 綁開發桶，`ASSETS` 提供前端。
配置以 `assets.run_worker_first: true` 讓 handler 在 SPA fallback 之前驗 host，
資料路徑讀 R2，卡片回報由第 11 節、DeckLog 代查由第 12 節的端點處理，其餘委派 `ASSETS.fetch`。
所有靜態路徑亦會經過 Worker，可能有額外計費。
`observability.enabled` 開啟 Workers Logs；設定以此檔為準，不在後台手動切換，部署時才不會與後台設定不一致。
依官方文件（2026-10-25 查核），Workers Logs 免費方案每天 20 萬筆、保留 3 天；2026-12-01 起改用
Cloudflare Observability 計價，額度以當時公告為準。開發環境的卡圖與快照也經 Worker：2026-10-25 的一次
24 小時觀測為約 1,280 次 Worker 執行對 182 次頁面瀏覽，僅供參考，不是固定倍率。
Workers 免費方案每天 10 萬次，超過會失敗（官方文件，2026-10-25 查核）。正式環境資料走
`cdn.svekit.app` 不經 Worker，是否保留 `run_worker_first` 上線前評估。
`/assets/` 缺檔時由 Worker 回傳 404 和 `Cache-Control: no-store`。其他非根路徑的 GET／HEAD 請求找不到靜態檔時，Worker 會改取 SPA 首頁。
Worker 對 `Content-Type` 為 `text/html` 的靜態回應設定 `Cache-Control: no-store`，包含同樣帶有此媒體類型的 SPA 首頁和 304 回應。
Chromium 還原或喚醒分頁時可能直接使用 HTTP 快取中的舊版 HTML，進而載不到新部署已移除的程式檔。
`/assets/` 下以內容雜湊命名的非 HTML 建置輸出（200／304）使用 `private, max-age=31536000, immutable`，
重新整理時不必逐檔回源確認。`public/` 的固定檔名非 HTML 檔案沿用平台預設的快取標頭。
`/cdn-preview/` 僅接受 GET／HEAD 與 2.0 公開 JSON／三檔 WebP key，缺件或拒絕均不回 HTML；
拍卡另只放行 `scan/manifest.json`、`scan/models/<sha256>.onnx` 與 `scan/index/<sha256>.{i8,scale,hub,json}`；
雜湊檔與 snapshot blob 一樣進邊緣快取，清單與版本索引一樣每次讀 R2。
R2 壓縮旁檔依 [Response 官方文件](https://developers.cloudflare.com/workers/runtime-apis/response/)
以 `encodeBody: "manual"` 保留 wire bytes。Access 保護與平台行為仍需維護者實測。
沿用發布器設定的 Cache-Control，dev 改為 private（僅將 public 換成 private），其餘指令保持原樣。
物件缺少 Cache-Control 時退回 `private, no-cache`。

Worker 對 `snapshots/blobs/<64 位小寫 hex>.json` 與
`snapshots/manifests/<64 位小寫 hex>.json`（含 `.br` 旁檔）查詢
`caches.default`，未命中時讀 R2，成功的 GET 以 `ctx.waitUntil` 寫入完整回應。
這些 key 內容定址且不可變，內部快取使用 `public, max-age=31536000, immutable`；
瀏覽器的 Cache-Control 另存於內部標頭，命中時還原並移除該標頭，維持上述 private 轉換與缺值退回。
快取鍵使用已驗證的同源完整路徑與 GET，不帶 query、Cookie、Range 或條件標頭；
不同壓縮旁檔分別存放。命中後由 handler 處理 ETag／If-None-Match 與 HEAD，保留壓縮位元組；
HEAD 未命中僅讀 R2 metadata，不寫入空 body；304、404 與錯誤不寫入快取。
`snapshots/versions/index.json` 必須取得最新版本，卡圖 key 可能覆寫，即使帶 `?v=` 也不使用邊緣快取，
兩者仍直接讀 R2 並沿用發布器的 Cache-Control。

快取只由 Worker 內部存取。開發部署會先驗每次請求的 Access JWT，再查快取。
瀏覽器只收到 private 快取回應。全路徑 Access、別名關閉與 host gate 依 §4 設定。
依 [Cache API 官方文件](https://developers.cloudflare.com/workers/runtime-apis/cache/)，
此快取只存在當次資料中心、不跨區複寫，各資料中心第一次讀取仍會回源 R2。
官方文件對 Access 前方保護的 Worker 可能無法使用 Cache API 的限制敘述與實測不符，以實測為準：
2026-10-11 在 Access 保護的開發網域上，第二次讀取同一 blob 的回應帶
`server-timing: cfCacheStatus;desc="HIT"`，Worker 讀 R2 的 300～700 ms 消失。
查詢失敗會退回 R2，背景寫入失敗不影響回應；本機測試只驗證程式行為，平台命中以線上實測為準。
邊緣條目一年內不回源驗證，不要覆寫既有 blob／manifest key，內容改變須改用新的內容雜湊路徑。

維護者以本機 Wrangler 登入或最小部署權限操作，登入方式／權限需依當下官方介面核對，
未驗證，需維護者實測。部署登入只留本人本機，不把 R2 key pair 當部署 token，不交 CI／agent。
在 `web` 執行 `bun run deploy:dev`，呼叫本機鎖定的 Wrangler 與開發設定檔，不依賴全域 PATH。
確認型別、測試與建置檢查後，維護者亦可從 repo 根執行：

```bash
mise exec -- bun run --cwd web deploy:dev
```

`deploy:dev` 先以 `VITE_CDN_BASE=/cdn-preview` 執行既有 Vite build，再部署 `./dist`：
前端的正式資料根指向同源 `/cdn-preview/`，讀開發桶的版本索引，與本機伺服器的 `/cdn` 分開。
`dist` 只含前端程式與介面資源，不混 preview root、來源庫、卡圖、private 或 reports。
Worker 在頁面路徑缺少靜態檔案時提供 SPA 首頁，`/assets/` 缺檔則回 404。維護者登入後用
`/cards` 及一條未對應實體檔的前端路由驗證 HTML／導航。資料路徑另驗 JSON、WebP 與缺件 404，
不能拿 SPA fallback 當上傳成功證據。Wrangler deploy 不能替代本機型別或測試檢查。

參考 [Workers 靜態資源](https://developers.cloudflare.com/workers/static-assets/)、
[SPA routing](https://developers.cloudflare.com/workers/static-assets/routing/single-page-application/)、
[Wrangler configuration](https://developers.cloudflare.com/workers/wrangler/configuration/)、
[Workers 前端部署方向](https://blog.cloudflare.com/full-stack-development-on-cloudflare-workers/)
及 [從 Pages 遷移](https://developers.cloudflare.com/workers/static-assets/migration-guides/migrate-from-pages/)。
本文不依賴 Pages project、Pages Functions 或 pages.dev 別名。

## 6. 分開的卡圖與快照離線對帳

先成功執行 `sve-carddb images build-index`，取得公開圖片根與 stdout `image_upload`；文字匯出釘住同批的私有圖片索引。
`IMAGE_UPLOAD` 指向公開 `image-upload/<sha256>.json`，`IMAGE_DIR` 為圖片根，`EXPORT_DIR` 為文字匯出根，均由維護者填入。
卡圖描述只含公開 key、事件版本、SHA-256、bytes 與 producer 身分；不把私有圖片索引或媒體狀態上傳。

```bash
uv --directory publish run sve-publish images upload \
  --image-upload "$IMAGE_UPLOAD" --image-dir "$IMAGE_DIR" --dry-run
uv --directory publish run sve-publish snapshot upload \
  --export-dir "$EXPORT_DIR" --dry-run
```

兩種 dry-run 都完全離線，不讀憑證、不開網路、不讀 bitmap。卡圖只驗描述；快照照常驗 pointer、manifest、
JSON hash／大小／Schema、br 解碼、reader join 與引用閉包，列出圖片需求，但不宣稱遠端已備妥。
`--export-dir` 可讀 `SVE_EXPORT_DIR`；完整操作見 [publish](../../publish/README.md)。

## 7. 當次授權與上傳

所有真實 Cloudflare 請求都由維護者當次同意後親手執行，agent 與 CI 不代跑。
正式網站的 CI 部署另依[發版規則](../operations/releases.md#網站)，R2 寫入仍依本清單的授權邊界。
核對目標桶、當次 key pair 與離線數字後，依序執行；僅文字更新可省圖片步驟：

```bash
uv --directory publish run sve-publish images upload \
  --image-upload "$IMAGE_UPLOAD" --image-dir "$IMAGE_DIR" \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --jobs 16 --execute
uv --directory publish run sve-publish snapshot upload \
  --export-dir "$EXPORT_DIR" \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --jobs 16 --execute
```

圖片上傳讀 `_publish/images.json`，只上傳新增或變動圖，不逐件 GET／HEAD／讀回。覆寫前先條件移除清單舊列，
所有候選成功才登錄新列；同 bytes 升版只改清單。同版本不同 bytes、版本倒退與壞清單停止，首次沒有清單整批重傳。
快照只核對遠端圖片的精確版本／bytes，JSON 只 create-only 上傳 current／previous 快照清單以外的差集，最後條件更新版本索引。
日常發布不做全量 CDN 讀取；圖片或快取規則變更時另由維護者驗收完整帶 v URL，不把 origin PUT 當 CDN freshness 證據。

`_publish/images.json` 是桶內公開卡圖的成功紀錄，以 `application/json`、`no-store` 保存。
Dev Worker 白名單不放行 `/cdn-preview/_publish/images.json`，登入後仍須 404；publisher 由 S3 讀寫。
正式環境若採 R2 自訂網域直出，接受此清單可匿名讀取，底線前綴不構成權限隔離。

## 8. 執行成本、回收與恢復

未變卡圖不讀本機檔、不逐圖網路請求，同輸入成功重跑零 PUT。快照讀清單一次並在提交前重驗，
JSON 一般成功不逐檔 GET 或讀回，只有 create-only 碰撞才下載該檔比對。`--jobs` 預設 16，I/O timeout 30 秒，進度在 stderr、摘要在 stdout。
卡圖 PUT 對暫時性錯誤最多重試 2 次；條件寫入的 JSON 不重試。最終失敗時用同一圖片描述及未變動輸出根重跑；清單缺列時快照會拒絕，已完成候選可能重傳。
producer 的私有 `media-state.json` 與備份必須跨次保存，不由遠端清單重建歷史高水位。

圖片建置、上傳與 GC 都不能並行。固定順序是圖片成功 → 快照成功 → 視需要 GC，兩次上傳間不要回收。
`sve-publish snapshot gc` 僅列舉／刪除 JSON，保留 current＋previous；
`sve-publish images gc` 只處理三種卡圖 prefix，保留 current，刪前先移除清單列，亦以 LIST 找中斷孤兒。
兩者 dry-run 都會連遠端、需要憑證，詳細恢復與限制見 publish。

維護者的 dev 演練應記錄首次接管與同輸入重跑的耗時／PUT 數、無圖片掛載的文字上傳、
少量合成圖覆寫／GC 中斷後的同輸入恢復、清單條件寫、登入後控制 key 404、
未登入 Access 拒絕，以及 query 分離與 browser／SW。離線測試不代替實際部署驗收。

### 拍卡模型與索引

拍卡產物與卡表、卡圖無先後關係，可單獨發佈。`python -m sve_scan release` 產出的資料夾（`manifest.json`、`models/`、`index/`）
整份上傳到 `scan/`，不做增量；格式見[拍卡產物格式](../schema/scan/artifacts.md)。`SCAN_RELEASE` 由維護者填入：

```bash
uv --directory publish run sve-publish scan upload "$SCAN_RELEASE"
uv --directory publish run sve-publish scan upload "$SCAN_RELEASE" \
  --account-id "$R2_ACCOUNT_ID" --bucket "$R2_DEV_BUCKET" --jobs 16 --execute
```

1. 先跑 dry-run：完全離線，驗 `format: 1`、前端讀得懂的欄位、每個引用檔存在、bytes 與 SHA-256 相符、檔名＝內容雜湊、
   索引的 `rec` 等於辨識模型版本；有任何不符就停，不讀憑證
2. 核對 stdout 的 `det-N`、`rec-N`、各版次 `data_version` 與張數，再由維護者當次同意後加 `--execute`
3. execute 只上傳桶內還沒有的雜湊檔（長快取 immutable），全部成功才條件寫入 `scan/manifest.json`（`no-store`）並讀回；
   中途失敗時舊清單仍有效，用同一資料夾重跑

舊版的雜湊檔留在桶內，目前沒有 `scan/` 的回收，清理日後另議並經維護者同意。

## 9. 每個入口的未登入驗法與預期結果

由維護者在不帶登入 cookie 的本機終端驗證。`curl -q` 不讀 curlrc，不加 `-L`、Cookie、
Authorization 或憑證選項；body 丟到 /dev/null，不印官方內容。取**已知存在**的路徑，
登入後確認同一路徑可取，不能把物件不存在的 404 當作保護證據。

先填入控制台記錄的 Worker URL／實際部署版本 URL；下面的尖括號須替換：

```bash
DEV_URL='https://dev.svekit.app'
WORKERS_URL='https://<worker>.<subdomain>.workers.dev'
WORKER_PREVIEW_URL='https://<version-preview-host-from-dashboard>'
R2_DEV_URL='https://<full-r2.dev-host-from-dashboard>'
```

| 入口                       | 命令的 URL 參數                                                            | 預期／通過條件（平台回應未驗證，需維護者實測）                                                    |
| -------------------------- | -------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------- |
| 開發前端                   | "$DEV_URL/cards"                                                           | 401／403 或導向已核對 Access 登入的 302；不能匿名回 200 的開發 UI                                 |
| 同源資料                   | "$DEV_URL/cdn-preview/snapshots/versions/index.json"                       | 302 且轉往確認過的 team Access 登入入口，登入後回傳指標 JSON                                      |
| workers.dev 前端           | "$WORKERS_URL/cards"                                                       | 已關閉者拒絕／不可用；若保留，須同樣受 Access 或 host gate 拒絕，不能 200                         |
| workers.dev 資料           | "$WORKERS_URL/cdn-preview/snapshots/versions/index.json"                   | 已關閉或 gate 拒絕，不能 200／206                                                                 |
| 每個 preview URL           | "$WORKER_PREVIEW_URL/cards"及其 /cdn-preview/snapshots/versions/index.json | 每個版本逐一測，關閉或全面保護，不能只保護 custom domain                                          |
| r2.dev                     | "$R2_DEV_URL/snapshots/versions/index.json"                                | 先確認控制台停用，再驗不可取得；沒有 URL 時記錄未啟用，不猜 host；404／DNS 失效單獨不構成保護證據 |
| 其他綁定網域／既有預覽版本 | 依控制台列的完整 host，同樣測 /cards 及資料路徑                            | 都要關閉或拒絕；新舊部署不能留下未受保護入口                                                      |

每個表格 URL 都執行一次以下命令，例如：

```bash
curl -q --max-time 20 --silent --show-error --output /dev/null \
  --write-out '%{http_code} %{redirect_url}\n' "$DEV_URL/cards"
curl -q --max-time 20 --silent --show-error --output /dev/null \
  --write-out '%{http_code} %{redirect_url}\n' "$DEV_URL/cdn-preview/snapshots/versions/index.json"
curl -q --max-time 20 --silent --show-error --output /dev/null \
  --write-out '%{http_code} %{redirect_url}\n' "$WORKERS_URL/cards"
curl -q --max-time 20 --silent --show-error --output /dev/null \
  --write-out '%{http_code} %{redirect_url}\n' "$WORKER_PREVIEW_URL/cards"
curl -q --max-time 20 --silent --show-error --output /dev/null \
  --write-out '%{http_code} %{redirect_url}\n' "$R2_DEV_URL/snapshots/versions/index.json"
```

只測確有記錄的 URL；workers.dev／每個 preview URL 都須同時驗前端與資料路徑。
302 必須是已核對的 Access 登入入口；其他資料 host 的轉址或不明 404 不能冒充拒絕保護。
任何入口匿名回傳 200／206 都停止，先查設定。別名關閉／Access 設定的有效性不由程式假定。

維護者最後用全新瀏覽器 profile 確認未登入拒絕；登入後可讀指標／清單／分片／WebP、
hash 驗證與 pending 標記正確，缺資料路徑是 404 而非 SPA，登出後不能取得新資料。
不宣稱可以收回已授權下載的 browser cache。key pair 清除後才結束作業。

如該應用程式已有獲准的服務憑證，維護者也用它請求同一個快照索引，確認回 200 與 JSON。
以本機 Worker 單元測試直接呼叫開發部署的 handler，確認有效 JWT 可讀取資料，
且無 JWT 的快照索引、私有價格及卡片回報請求皆回 404：

```bash
bun run --cwd web test:prepared tests/dev-worker.test.ts -t 'Cloudflare Access on the development deployment'
```

GitHub Actions 的 [Development Access probe](../../.github/workflows/dev-access.yml) 每天
09:23 UTC 以未登入 GET 檢查快照索引，要求第一個回應為 302 且指向 Access 登入頁。
維護者可在 Actions 手動執行一次確認。為了讓排程失敗通知送到維護者，合併後請維護者
用自己的 GitHub 帳號停用再啟用此 workflow，並在通知設定啟用 GitHub Actions 的失敗通知。
GitHub 將排程通知寄給最後更新排程或重新啟用 workflow 的使用者。
參考 [GitHub Actions 通知](https://docs.github.com/en/actions/concepts/workflows-and-actions/notifications-for-workflow-runs)。

此清單不放行 region_text_review，不代替來源、採納與正式發布所需的既有守門。

## 10. 未採用的做法與原因

未採用 B 案的獨立 `cdn-dev.svekit.app`。依
[Access CORS 官方文件](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/authorization-cookie/cors/)，
Access 登入 cookie 每個網域各一份；未登入第二個網域時，跨來源資料請求會失敗並出現
CORS error，須先個別登入該網域，工作階段到期後也須重新登入。**依官方文件，未實測**。
開發環境因此採同源前端與資料路徑，避免第二個登入入口；不以匿名 GET Bypass 解決此問題。
正式 `cdn.svekit.app` 維持獨立 R2 自訂網域直出，公開操作另行安排。

## 11. 單卡頁問題回報

同源 `POST /api/card-reports` 由 Worker 處理。開發端點也受第 4 節的 Access 保護。
送出成功時，Worker 將回報以 `pending` 狀態存入 `DB`，並回傳 HTTP 201。
維護者在 `/admin/reports` 查看待審回報，可以修改標題及說明後公開，也可以丟掉。
只有公開動作會在 `gbaian10/sve-kit` 建立帶 `card-report` 標籤的 issue，並把編號寫回 D1。
issue 包含資料版本、卡號、版次、介面語言、問題類型、審核後說明，以及可用的官方卡片頁連結。
無官方卡號的印刷品以永久印刷 ID 識別。聯絡方式僅供維護者在審核頁查看，公開 issue 不包含聯絡欄位。

維護者前置設定如下。

1. 在 `gbaian10/sve-kit` 建立 `card-report` 標籤。代開 issue 的 GitHub App 是 `sve-kit-report`
   （App ID `5853202`），開發與正式共用，之後其他類型的回報也沿用並以標籤區分；
   安裝範圍只選 `sve-kit`，repository permissions 設定 **Issues: Read and write**。
   App ID 與 installation ID 已以字串填在 `web/wrangler.dev.jsonc` 的 `vars`，
   分別對應 `REPORT_GITHUB_APP_ID`、`REPORT_GITHUB_INSTALLATION_ID`。開發站的 `SITE_ORIGIN`
   已在同一處設為 `https://dev.svekit.app`。以下兩種憑證使用 `wrangler secret put`。
2. 將 App 私鑰以 **PKCS#8 PEM** 放入 Worker secret `REPORT_GITHUB_PRIVATE_KEY`。
   GitHub 下載的 PKCS#1 PEM 可由維護者在本機以管線轉換並輸入 Wrangler，
   先把 `GITHUB_APP_PEM` 指向剛下載的私鑰檔，再於 `web` 執行。

   ```bash
   openssl pkcs8 -topk8 -nocrypt -in "$GITHUB_APP_PEM" |
     bun x wrangler secret put REPORT_GITHUB_PRIVATE_KEY --config wrangler.dev.jsonc
   ```

   Worker 用 Web Crypto 簽 RS256 App JWT，每次公開回報時換取限 `sve-kit` 與
   `issues: write` 的短效 installation token。參考 [GitHub App JWT](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-a-json-web-token-jwt-for-a-github-app)、
   [installation token](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/generating-an-installation-access-token-for-a-github-app)
   及 [App 私鑰格式](https://docs.github.com/en/apps/creating-github-apps/authenticating-with-a-github-app/managing-private-keys-for-github-apps)。

3. 開發部署的 `deploy:dev` 使用 Cloudflare 的可見測試 site key。維護者執行
   `bun x wrangler secret put TURNSTILE_SECRET --config wrangler.dev.jsonc`，
   並輸入對應的 always-pass 測試 secret。正式環境建立只允許正式
   hostname 的 Turnstile widget，以 `VITE_TURNSTILE_SITE_KEY` 傳入公開 site key 後
   建置，並以正式設定檔執行 `wrangler secret put TURNSTILE_SECRET`。
   維護者在正式的 `web/wrangler.prod.jsonc` 的 `vars` 中填入兩個 ID 欄位，
   並設 `SITE_ORIGIN` 為 `https://svekit.app`。正式站的兩個回報限流 binding 各用獨立 namespace。
   若另在平台設定了 CSP，`script-src` 與 `frame-src` 須允許 `https://challenges.cloudflare.com`。
   參考 [Turnstile 測試金鑰](https://developers.cloudflare.com/turnstile/troubleshooting/testing/)、
   [Siteverify](https://developers.cloudflare.com/turnstile/get-started/server-side-validation/)
   及 [CSP](https://developers.cloudflare.com/turnstile/reference/content-security-policy/)。
4. 開發設定的 `CARD_REPORT_VERIFY_LIMITER` 每來源每 60 秒約允許 20 次 Siteverify 請求。
   驗證成功後，`CARD_REPORT_LIMITER` 每來源每 60 秒約允許三次回報。
   Cloudflare 按位置計數，維護者須確認兩個 `namespace_id` 在帳號內未被占用。
   計數鍵使用來源 IP 的 HMAC，原始 IP 不寫入 issue、應用程式日誌或送往 Siteverify。
   參考 [Workers Rate Limiting binding](https://developers.cloudflare.com/workers/runtime-apis/bindings/rate-limit/)。
5. 開發站沿用 `svekit-dev` 的 `DB` binding。由維護者在部署前從 `web` 套用 migration。
   正式站啟用前須配置獨立的 D1、綁定 `DB`，並以正式站設定檔套用 migration。

   ```bash
   bun x wrangler d1 migrations apply DB --remote --config wrangler.dev.jsonc
   ```

6. 各為 `dev.svekit.app` 與 `svekit.app` 建立一個僅允許維護者 email 的 self-hosted Access application。
   同一站點的管理應用程式加入該網域的 `/admin`、`/admin/*`、`/api/admin` 與 `/api/admin/*` 四個路徑，
   讓審核頁與審核 API 收到同一個應用程式簽發的 JWT。這些路徑比開發站整站的設定更具體，
   會優先套用。在各站的 Wrangler 設定檔 `vars` 中填入 `ACCESS_TEAM_DOMAIN`，並將管理應用程式的
   Audience Tag 填入 `ADMIN_ACCESS_AUD`。開發站的 Audience Tag 對應 `svekit-dev-admin`。
   `ADMIN_EMAILS` 是 Worker secret，輸入逗號分隔的允許 email，值只儲存在 Cloudflare。
   開發站從 `web` 執行下列指令，正式站則使用正式站的 Wrangler 設定檔。

   ```bash
   bun x wrangler secret put ADMIN_EMAILS --config wrangler.dev.jsonc
   ```

   Worker 驗證管理應用程式的 audience 及 JWT 的 email。缺設定或驗證未通過時回傳 404。
   審核頁與 API 都設定 `noindex`。參考 [Access 應用程式路徑](https://developers.cloudflare.com/cloudflare-one/access-controls/policies/app-paths/)
   與 [self-hosted 應用程式設定](https://developers.cloudflare.com/cloudflare-one/access-controls/applications/http-apps/self-hosted-public-app/)。

7. 如要通知，在各站點設定 Discord webhook secret。通知只包含卡號（或永久印刷 ID）與問題類型。
   Discord 暫時失敗時，D1 仍保留待審回報。

   ```bash
   bun x wrangler secret put REPORT_NOTIFY_WEBHOOK --config wrangler.dev.jsonc
   ```

8. 切換完成且舊 Worker 已停用後，由維護者在 Cloudflare 控制台的 Workers KV 頁面，
   依舊版設定中的 namespace ID 確認目標，再刪除舊的 `CARD_REPORT_KV` namespace。
   既有 KV 僅含測試資料，無須移轉。

每日上限每站 100 則，以 UTC 00:00 切換。D1 在新增回報的同一個 SQL 陳述式內計算當日筆數，
達上限回傳 HTTP 429。回報公開或丟掉滿 60 天後，會在後續回報寫入時清除聯絡方式。

若審核頁顯示「正在公開或等待確認 GitHub 結果」，先以回報編號比對 GitHub issue
原始內文的 `<!-- card-report:站點網域/回報編號 -->`。確認已建立時，在 D1 一次把該筆的 `status`、
`issue_number`、`processed_at`（Unix 毫秒）與 `publishing` 設為 `published`、對應編號、
處理時間和 `0`。確認請求已結束且未建立 issue 時，將該筆的 `publishing` 改為 `0` 後可重試。
操作前核對站點、回報 ID 和目前狀態。

本機可在 `web` 用下列指令驗證，D1 migration 只套用到本機資料庫，測試模擬外部服務。

```bash
bun x wrangler d1 migrations apply DB --local --config wrangler.dev.jsonc
bun run test:all tests/card-report-worker.test.ts src/pages/card/CardReport.test.tsx
```

維護者在開發站完成設定後，從單卡頁送出一則含合成聯絡方式的測試回報。
確認送出後顯示已收到，Discord 通知只有卡號與問題類型，再到 `/admin/reports` 檢查待審資料。
編輯後公開一次，確認 issue 有 `card-report` 標籤、內文未包含聯絡方式、審核頁已記錄唯一 issue 編號。
另確認沒有管理用 JWT 的請求無法取得審核頁或審核 API。Workers Logs 可依固定的 `card-report:` 階段名稱查詢失敗。

## 12. DeckLog 代碼匯入

DeckLog 的 API 不開放跨網域，匯入頁經同源 `GET /api/decklog/{jp|en}/{代碼}` 由同一個 Worker 代查。
API 與前端、R2 讀取共用 Worker、網域與第 4 節的 Access，不另開 Worker 或子網域：只有一個端點，
沒有獨立的部署節奏，另一支 Worker 只會多一份路由、host gate 與 Access 設定。

- 日版查 `https://decklog.bushiroad.com`，英版查 `https://decklog-en.bushiroad.com`，兩者都是
  `POST /system/app/api/view/{代碼}`（body `{}`、瀏覽器 User-Agent 與 Referer），回應格式相同；
  兩套系統的代碼不通用，所以存放與查詢都以「版本＋代碼」為鍵（2026-11-27 實測各一次）。
- 代碼須是 4～10 個大寫英數字，否則回 400 `invalid-code`，不計入頻率也不查 DeckLog。
- 發行後的代碼不能改卡，所以第一次查到就存進 D1 `decklog_deck`，之後同一個代碼只讀 D1。
  只存版本、代碼、賽制代號（`deck_param1`）、職業或作品名（`deck_param2`）、三區的卡號與張數及取得時間；
  牌組名稱、備註、作者等其餘欄位不存也不回傳。已存的牌組回應帶 `private, max-age=31536000, immutable`。
- DeckLog 對不存在的代碼回 200 與 `[]`，Worker 回 404 `not-found`；`game_title_id` 不是 6 回 422 `not-sve`；
  連不上、逾時（10 秒，含讀取內容途中）、狀態不是 200 或轉址回 502 `upstream-unavailable`；
  內容讀不懂（非 JSON、沒有主牌組 `list` 或主牌組是空的、卡號或張數不合格式、超過 512 KiB）回 502 `upstream-invalid`。
  主戰者 `p_list` 與進化牌組 `sub_list` 缺少或為 `null` 時視為空。這些結果都不存。綁定缺少回 503 `not-configured`。
- 頻率限制有兩層：`DECKLOG_LIMITER` 以來源 IP 計數，每 60 秒 10 次，D1 命中也計入，
  所以不能拿它當公開代理；`DECKLOG_UPSTREAM_LIMITER` 只計真的去問 DeckLog 的查詢，每個版本一個共用鍵、每 60 秒 30 次，
  限制我們對 DeckLog 的總請求量。兩者超過都回 429 `rate-limited`。Cloudflare 依資料中心各自計數，
  計數同步前可能暫時超過設定值，所以這是近似的上限。
- 只有 D1 確定沒有這一列時才問 DeckLog：D1 讀取失敗回 503 `store-unavailable`，不改問 DeckLog。
  讀得到但內容讀不回來的列（理論上不會發生）會刪掉並重查一次。
  同一個代碼同時有兩個未命中時，兩者都會問 DeckLog，先寫入的那一列保留（`ON CONFLICT DO NOTHING`）。
  寫入失敗時照常回傳牌組，但帶 `no-store`，下次匯入會再查一次並寫入。
- Workers Logs 以 `decklog:` 開頭：每次向 DeckLog 發出請求之前記一筆 `decklog: upstream jp`／`en`（`console.warn`，
  不論之後成功或失敗），
  錯誤記 `decklog: <錯誤碼>`、`decklog: store-write`、`decklog: unreadable-row`（`console.error`）。

### 維護者建立與綁定

Agent 不建立遠端資源；建立新環境或重建資料庫時，以下由維護者在 `web` 執行。

開發環境只有一個 D1 資料庫 `svekit-dev`，綁定名稱 `DB`，由所有需要資料庫的 Worker 功能共用、各自一張表
（DeckLog 是 `decklog_deck`）；正式環境另建一個，不共用。結構只由 `migrations/` 依序套用，不在後台手動改。

1. 建立資料庫，記下輸出的 `database_id`：

   ```bash
   bun x wrangler d1 create svekit-dev
   ```

2. 把 `database_id` 寫進 `wrangler.dev.jsonc` 的 `d1_databases`。
3. 確認 `namespace_id` `19902`、`19903` 在帳號內未被占用，再套用遷移：

   ```bash
   bun x wrangler d1 migrations apply DB --remote --config wrangler.dev.jsonc
   ```

4. 照第 5 節部署後，登入開發站，在 `/decks/import` 貼一個 D1 還沒存過、主戰者、主牌組、進化牌組都有的 DeckLog 網址，
   按「從 DeckLog 讀取」，確認預覽與對不到的卡號。Workers Logs 應有一筆 `decklog: upstream`。
   用 `bun x wrangler d1 execute DB --remote --config wrangler.dev.jsonc --command "SELECT region, code, fetched_at FROM decklog_deck"`
   確認已存。接著在瀏覽器開發者工具勾選停用快取（或改用無痕視窗，否則瀏覽器會直接用一年快取、不會進 Worker），
   重新載入匯入頁，貼同一個網址再讀一次：Workers Logs 應有這次請求的路徑，但不會多出 `decklog: upstream`。
   正式環境另建資料庫與 Rate Limiting namespace，不共用開發的。

### 本機試用

本機用 Wrangler 的本機 D1，不碰遠端。先建置，再於 `web` 起 Worker（`SITE_ORIGIN` 要等於 Vite 轉送時的來源）：

```bash
bun x wrangler d1 migrations apply DB --local --config wrangler.dev.jsonc
bun x wrangler dev --config wrangler.dev.jsonc --local --port 8787 \
  --var SITE_ORIGIN:http://127.0.0.1:8787 --var SVE_SITE_DEPLOY:local
```

另開一個終端機，讓開發伺服器把 `/api/` 轉給它：

```bash
SVE_DEV_WORKER=http://127.0.0.1:8787 bun run dev:lan
```

Worker 測試用同一份設定的本機 D1（`getPlatformProxy`，不寫檔），DeckLog 回應是合成資料：

```bash
bun run test:all tests/decklog-worker.test.ts src/domain/decklog.test.ts src/domain/deck/import.test.ts
```

## 13. 開發站 OAuth 與雲端牌組

帳號沿用開發 D1 的 `DB` 綁定。維護者在功能部署前從 `web/` 套用 migration。

```bash
bun x wrangler d1 migrations apply DB --remote --config wrangler.dev.jsonc
```

維護者在 Google 與 Discord 的 OAuth 應用程式登記
`https://dev.svekit.app/api/auth/google/callback` 與
`https://dev.svekit.app/api/auth/discord/callback`。Worker secrets 為
`GOOGLE_CLIENT_ID`、`GOOGLE_CLIENT_SECRET`、`DISCORD_CLIENT_ID` 與
`DISCORD_CLIENT_SECRET`。從 `web/` 執行
`bun x wrangler secret put <名稱> --config wrangler.dev.jsonc` 會立即部署新的 Worker 版本。
也可用 `wrangler versions secret put` 在同一次開發站部署中安排版本。

本機 OAuth 用 `https://localhost:8787`，同樣需要逐一登記兩個完整回呼 URI。
從 `web/` 先套用本機 migration，以忽略於 Git 的 `.dev.vars` 提供本機憑證，並啟用 HTTPS。
瀏覽器在首次測試前需信任開發用自簽憑證。
設定檔有 `routes`，不加 `--host` 時 Worker 收到的 `request.url` 仍是開發站網域，來源檢查會回 404。

```bash
bun x wrangler d1 migrations apply DB --local --config wrangler.dev.jsonc
bun x wrangler dev --config wrangler.dev.jsonc --local --ip localhost --port 8787 \
  --host localhost:8787 --local-protocol https --var SITE_ORIGIN:https://localhost:8787 \
  --var SVE_SITE_DEPLOY:local
```

[Google Web Server OAuth](https://developers.google.com/identity/protocols/oauth2/web-server) ·
[Discord OAuth2](https://docs.discord.com/developers/topics/oauth2) ·
[Workers Secrets](https://developers.cloudflare.com/workers/configuration/secrets/) ·
[帳號與牌組契約](../web/accounts.md)

## 14. Sentry 錯誤與效能追蹤

Sentry 託管在 US 區域的 `svekit` 組織。瀏覽器與 Worker 分別使用
`svekit-web`、`svekit-worker`。兩個 DSN 是公開設定，部署時使用相同的建置 commit SHA
作為 release。瀏覽器的環境取自 `SVE_SITE_DEPLOY`，Worker 的環境由 Wrangler 設定提供。
`deploy:dev` 將建置 commit 傳給 Worker。本機 Vite 與 Wrangler 預覽停用 Sentry。`dev` 的效能取樣是 100%，
`prod` 使用 `SVE_SENTRY_PROD_SAMPLE_RATE`，預設為 0.2，接受 0 到 1。
正式站啟用 Worker 時，需讓前端建置與 Worker 使用相同的取樣設定。無效的比例會讓前端建置失敗，Worker 執行期則採預設值。

瀏覽器只向同源 Worker 傳送追蹤標頭，Worker 的對外請求不轉送追蹤標頭。
SDK 11 透過 `dataCollection` 關閉使用者資訊、HTTP 標頭、Cookie、查詢參數與內容的收集。
效能 span 名稱依路由群組彙總。錯誤事件的 `request.url` 保留完整站內路徑，
例如 `/cards/BP01-001`，省略 origin、query 與 fragment。帳號、牌組及 OAuth 等私有路徑
收斂為路由群組，一般路徑逐段遮蔽電子郵件與長 token。送出前只保留除錯與效能所需欄位，移除
OAuth `code`／`state`、Authorization、Cloudflare Access 標頭、回報表單及聯絡方式、使用者識別資料。
錯誤訊息保留可除錯的文字與錯誤型別，並遮掉 URL 的 query、fragment、
電子郵件、20 字以上的 base64url／hex 樣式字串，以及可辨識的憑證與表單資料。
卡片回報路徑的錯誤保留型別與堆疊，省略可能夾帶回報內容的自由文字。
瀏覽器保留頁面導航、點擊元素類型、fetch／XHR 的 URL、HTTP 方法與狀態碼。
Breadcrumbs 的 URL 清除 query 與 fragment，fetch／XHR 的 body 與標頭、點擊的 DOM 識別資料
及 console breadcrumbs 都會移除。未啟用 Session Replay、Logs 或 Application Metrics。

`deploy:dev` 一律產生瀏覽器的 hidden source map，`.assetsignore` 會排除所有 `.map`。
維護者將 `SENTRY_AUTH_TOKEN` 提供給部署行程時，Vite 先將前端的 map 上傳到
`svekit-web`，Wrangler 再將 Worker bundle 與 map 建在暫存目錄，由 Sentry CLI 加上
Debug ID 並上傳到 `svekit-worker`，最後部署帶相同 Debug ID 的 Worker bundle。
Worker 的 map 不上傳到 Cloudflare。環境未提供 token 時，兩邊各印一行略過上傳，
Vite build 和一般 Wrangler 部署照常執行。

部署後由維護者在開發環境確認頁面載入、站內導航和同源 API 請求出現在同一條 trace，
並檢查兩個專案的環境、release、事件欄位及 Artifact Bundles。用不含私人資料的測試錯誤確認
source map 可還原檔名與行號，再核對事件及 span 都不包含 URL 參數或請求內容。
參考 [React Router 追蹤](https://docs.sentry.io/platforms/javascript/guides/react/features/react-router/v8/)、
[Vite source map](https://docs.sentry.io/platforms/javascript/guides/react/sourcemaps/uploading/vite/)
與 [Wrangler source map](https://docs.sentry.io/platforms/javascript/guides/cloudflare/sourcemaps/uploading/wrangler/)。
