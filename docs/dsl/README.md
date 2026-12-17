# 效果 DSL 規格

文件中的官方卡名、卡文及規則／Q&A 原文片段為引用，不在本專案授權內；
專案自有規格與解讀依 Apache-2.0。來源及版本定位方式見[文件引用說明](../quotations.md)。

語義規格：**DSL 1.0**，2026-09-28 採用。作者主檔與具名本體的承載依 DSL 承載契約。規則依據：綜合規則（CR）1.27.0。

2026-10-23 補核的抽牌、付款取代、費用讀值、LKI、材料種類、資訊與目標語義，
引用 CR 1.27.0 及各處列明的官方 Q&A；個別執行契約原先引用的較新版 CR 另保留版號。
EX 滿時挑中未移動者算入「其餘」則是已採用的 `inferred` 專案解讀，官方未答，
見 [runtime §3.2](runtime-semantics.md#32-精確成功-before)；CR 4.8.3.2 只規定不移動。

原型引擎的有限能力與資源身分設定另見 [engine-rules/1](engine-rules-1.md)，
其語法權威在 `dsl/`；不把該格式當作 DSL 1.0 已有的執行支援。

## 文件

| 文件 | 內容 |
| ------------------------------------ | -------------------------------------------------------------------------------- |
| [DSL 1.0](author-syntax-1.0.md) | 人寫卡片 YAML 的唯一格式：能力頭、費用與目標、決定、表達式、動作原子、事件與歷史 |
| [DSL 承載契約 1.0](author-contract-1.0.md) | 封套、companion、葉參數、本體版本、證據、公開 IR 與能力准入 |
| [IR 詞彙 1.0](ir-vocabulary-1.0.md) | DSL 語法降低後的有型別 IR：型別、決定、捕捉、receipt、事件、持續效果、裁定型別 |

文件的關係：寫的人只寫 **DSL 語法**；載入時經語法檢查、巨集展開，降低成 **IR**，再做引擎 capability 檢查。
DSL 構造以 `A.*` 標示，IR 元素以 `I.*`、`K.*`、`L.*`、`E.*` 等標示，穩定 ID 不重用給不同語義。
DSL 語法的每個構造都說明降低到哪些 IR 元素；IR 詞彙不另設 DSL 文法。

語法的唯一權威是 `dsl/` 的 JSON Schema；本目錄只記 schema 表達不了的規則語義。
新增寫法只改 schema 與測試，語義規則改變時才改這裡。

文中的 GAP 家族 ID（`GAP-A-nnn`、`GAP-S-nnn`）與句型 ID（`T…`）來自設計期全卡句型分類，供規格定位；它們不是已驗收能力標記。

## 決定與規格對照

| 主題 | 決定或規格 | 主要章節 |
| ------------------------------ | ------------------------------------------- | ------------------------ |
| 執行與資訊邊界 | [ADR-0001](../adr/0001-engine-skeleton.md) | IR §1、§7 |
| 單一 DSL 層、IR、YAML 1.2 解析 | [ADR-0002](../adr/0002-author-ir.md) | DSL §0、§1、§11；IR §10 |
| 四種決定與輸入點 | [ADR-0003](../adr/0003-decisions.md) | DSL §4；IR §2 |
| 讀值捕捉與條件求值 | [ADR-0004](../adr/0004-capture.md) | DSL §5；IR §3、§6 |
| 物件世代、LKI、follow | [ADR-0005](../adr/0005-object-ref.md) | DSL §6；IR §1、§14 |
| 動作與付款結果（receipt） | [ADR-0006](../adr/0006-receipts.md) | DSL §6；IR §4 |
| 歷史事實與 UB | [ADR-0007](../adr/0007-history.md) | DSL §8；IR §8 |
| 持續效果、依存、取代、數值事件 | [ADR-0008](../adr/0008-continuous.md) | DSL §9；IR §9、§14 |
| PlayerRef／PlayerSet | [玩家型別規格](ir-vocabulary-1.0.md#1-型別身分與能力來源) | DSL §6；IR §1 |
| 分層證據與測試 | [DSL 驗收規格](validation.md) | DSL §10、§12 |
| 裁定登錄與證據強度 | [ADR-0009](../adr/0009-rulings-evidence.md) | DSL §12；IR §0、§11 |
| 公開程式包 | [ADR-0023](../adr/0023-publish-expanded-ast.md) | 承載 §7 |
| 版本與每卡 meta | [ADR-0010](../adr/0010-version-meta.md) | DSL §1 |

## 執行與驗收

- [引擎邊界](engine-boundaries.md)：權威狀態、投影、付款回復與跨玩家程序
- [驗證責任表](validation-responsibilities.md)：作者 Schema、CardDB、Rust 良構與執行准入的驗證責任
- [讀值與結構走訪政策](read-policy.md)：來源、權限、時點、scope 與 consumer 分工
- [驗收規格](validation.md)：分層證據、正反例與資格失效
- [作者工具](authoring-tools.md)與[共用本體](common-family-authoring.md)：寫入、檢查與共用本體的審查

## 執行語義

- [執行語義](runtime-semantics.md)：分配、移動、搜尋、排列與抽牌
- [正式打出](play-semantics.md)、[打出費用修正](play-cost-semantics.md)、[付款交換](play-payment-exchange.md)
- [Quick 許可](quick-semantics.md)、[チョイス與起動限次](choice-limit-semantics.md)
- [常見自動能力與 LKI](trigger-lki-semantics.md)、[第二批自動能力](trigger-second-semantics.md)
- [已選目標與進化承接](target-evolution-semantics.md)、[數值修正、排序與期限](numeric-timing.md)
- [食事與出走](meal-race-semantics.md)

## 裁定

需要依綜合規則或 Q&A 才能決定的判讀登錄在 `authored/rules/rulings/`（`R-0001`…）。
IR §0 列出各裁定對應的 IR 元素與證據強度。`strength: inferred` 表示本專案解讀，
輔助模式提示時必須說明；不存決定者；裁定日期以頂層 `decided_on` 保留。

R-0006 已於 2026-10-09 經官方確認採路線 B（`official`）：spell 本文與チョイス選項費用是打出時的可選追加費用。先決定模式、目標、X 與各組是否支付，合計付款在 play 事件之前，效果依卡面順序結算；不支付的選項不適用效果，選擇支付卻付不起則取消打出。官方確認只登錄結論。

## 如何引用

- 引用規格：寫文件與版本，例如「DSL 1.0 §4」「IR 詞彙 1.0 §7」
- 引用構造或元素：用穩定 ID，例如 `A.act.move`、`I.install-effect`、`E.stat-change`
- 引用決定理由：用 ADR 編號，例如「見 ADR-0008」
- 引用判讀：用裁定 ID，例如「依 R-0009」；卡片 meta 的 `rulings` 只列裁定 ID，不直接貼 Q&A

## 版本規則

DSL 1.0 目前是草案，尚未凍結；正式上線前可以做破壞性修改，並在同一支 PR 遷移資料，不要求向下相容。正式上線時凍結 1.0；之後只新增寫法且舊檔仍合法時升為 1.1、1.2 等次版，不相容的改動升為 2.0。規格文字修正若不改變哪些檔合法，不升版號。此規則依 [ADR-0010](../adr/0010-version-meta.md) 的主次版語義相容承諾；有效版本的規格與 Schema 同步維護，退役格式不在現行文件保留全文，歷史由 Git 查閱。
