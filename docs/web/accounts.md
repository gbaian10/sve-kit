# 帳號、雲端牌組與伺服器短碼

[需求與維護者決定](https://github.com/gbaian10/sve-kit/issues/1601#issuecomment-7254224882)

## 資料與存取

| D1 資料表              | 內容與不變量                                                                                                |
| ---------------------- | ----------------------------------------------------------------------------------------------------------- |
| `accounts`             | 帳號 UUID 與建立時間。                                                                                      |
| `account_identities`   | 供應商、穩定主體 ID、顯示名稱及有提供時的 email。每帳號每種供應商至多一筆，每個供應商主體至多屬於一個帳號。 |
| `account_sessions`     | 隨機 session token 的 SHA-256、帳號及到期時間。                                                             |
| `account_oauth_flows`  | 一次性 state 與瀏覽器證明的 SHA-256、PKCE verifier、供應商、到期時間及綁定時的 session。                    |
| `account_decks`        | 帳號、牌組 ID、伺服器同步版本與牌組內容。牌組內容沿用建牌器格式。                                           |
| `account_deck_imports` | 帳號及已搬移的本機牌組內容指紋，保證搬移重試時只匯入一次。                                                  |
| `account_deck_shares`  | 伺服器短碼、所有者、來源牌組 ID 與版本、不可變的公開內容。                                                  |

帳號資料依目前 session 限定至該帳號。讀寫皆檢查仍有效的 session。帳號管理及牌組 API 回應禁止快取；分享讀取只回傳明確公開的牌組內容。

## 登入與管理

```mermaid
sequenceDiagram
    participant B as 瀏覽器
    participant W as Worker
    participant D as D1
    participant P as Google 或 Discord
    B->>W: POST 開始登入或綁定
    W->>D: 保存 state、PKCE 與到期時間
    W-->>B: 設暫存 cookie，轉往供應商
    B->>P: 授權
    P-->>B: 回呼網址與授權碼
    B->>W: GET 回呼，帶暫存 cookie
    W->>D: 驗證並取用一次性 state
    W->>P: 用 PKCE 交換並讀取身分
    W->>D: 建立會話或綁定身分
    W-->>B: 回帳號頁
```

OAuth 使用授權碼、S256 PKCE 和 10 分鐘的一次性 state。state 同時綁定瀏覽器 cookie 及供應商。綁定要求原本的有效 session 與帳號仍相符。登入使用供應商及其穩定主體 ID 查帳號；相同 email 不會合併帳號。供應商 token 用完即丟棄。

Session 為 30 天固定效期，cookie 採用 `__Host-`、`HttpOnly`、`Secure`、`SameSite=Lax` 及 `Path=/`。每次登入發行新的 session，登出撤銷目前的 session。解綁在單次原子寫入中確認仍有其他登入方式，成功後撤銷其他 session。回呼使用固定同源目的地與 `Referrer-Policy: no-referrer`。會改變狀態的其他 API 皆要求精確同源 Origin。

匯出以 JSON 提供自己的帳號資料、登入方式、雲端牌組及分享。刪除帳號會撤銷所有 session，同時刪除登入方式、雲端牌組、搬移紀錄及分享，已發出的伺服器短碼隨即失效。

## 牌組

訪客在 IndexedDB 使用本機牌組。登入後逐副搬移本機牌組至雲端，重試沿用同一筆搬移結果。有同 ID 的雲端牌組時兩份皆保留。瀏覽器只在確認該內容已入庫後移除對應本機資料，且只移除未在搬移期間變動的內容。

已登入時，牌組頁載入、回到前景或定期重新讀取雲端。每副牌組的同步版本為不可重用的版本識別碼。寫入與刪除需帶編輯所依據的版本，D1 在同一敘述比對並更新。兩台裝置從同一版本編輯時，先到的寫入成功，後到的更新會顯示最新雲端內容及可另存的草稿。刪除衝突保留雲端牌組。儲存失敗可將目前頁面內的草稿另存，登入後不會把雲端資料寫入訪客資料庫。

使用者主動分享時，Worker 為指定牌組版本建立六碼代號。同一版本重複分享會取得相同代號。之後的編輯可產生新代號，舊代號仍指向原先內容。公開回應保留名稱、版本地區、構築方式及卡片配置，排除帳號與牌組內部識別資訊。已知代號或連結即可開啟匯入預覽。

## 容量與濫用

Worker 依來源位址限制 OAuth 啟動與回呼、短碼查詢，以及依帳號限制寫入。Worker 關閉 invocation logs，避免將回呼查詢參數寫入日誌。要求 JSON 的端點以串流上限截斷請求。每帳號最多保存 200 副牌組與 200 份分享。過期的 OAuth 流程與 session 由後續登入活動清理。
