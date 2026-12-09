# 架構決策紀錄（ADR）

只在三個條件同時成立時寫 ADR：難以回頭、缺少背景會令人不解，而且確實比較過有取捨的替代方案。
一份只記一個決定，以一段一至三句交代背景、選擇與理由；標題直接寫決定。
只有能補充實質資訊時才加 `Status` frontmatter、Considered Options 或 Consequences。
欄位、流程及驗收規格放 `docs/schema/`、`docs/dsl/`、`docs/sim/` 或 `docs/web/`，ADR 連到它們；排程、進度及待決問題放 issue／milestone。

全 repo 共用序號，檔名為 `NNNN-<主題>.md`，新增時取現有最大編號加一，內文用繁體中文。
決定改變時新增一份，舊文以 frontmatter `Status: superseded by ADR-NNNN` 指向新決定；不在舊文底下疊落地註記。
文件整理可修正文字與連結，不應讓舊決定和現行規格相互覆蓋。
專案用語依[名詞表](../../GLOSSARY.md)；來源與引用界線依[文件引用說明](../quotations.md)。

| 編號 | 決定 |
| --- | --- |
| [ADR-0001](0001-engine-skeleton.md) | 引擎只維護一份權威狀態 |
| [ADR-0002](0002-author-ir.md) | 效果只從單一 DSL 語法降低成有型別 IR |
| [ADR-0003](0003-decisions.md) | 輸入點依規則階段保留 |
| [ADR-0004](0004-capture.md) | 讀值捕捉與條件求值分離 |
| [ADR-0005](0005-object-ref.md) | 以世代限制物件引用與跨區追蹤 |
| [ADR-0006](0006-receipts.md) | 動作使用有型別結果而非成功布林 |
| [ADR-0007](0007-history.md) | 以適正打出的單一事實記錄 UB |
| [ADR-0008](0008-continuous.md) | 持續特徵求值與事件提交分離 |
| [ADR-0009](0009-rulings-evidence.md) | 集中裁定並逐結論保留證據強度 |
| [ADR-0010](0010-version-meta.md) | DSL 語義版本與驗收證據分開記錄 |
| [ADR-0011](0011-license-policy.md) | 按路徑授權自有貢獻並排除第三方內容 |
| [ADR-0012](0012-image-url-version.md) | 卡圖採永久版次路徑與按需版本 |
| [ADR-0013](0013-snapshot-retention.md) | 公開快照留兩版而卡圖只留當前 |
| [ADR-0014](0014-translation-validation.md) | 翻譯以當前值檢查取代核可帳本 |
| [ADR-0015](0015-upload-from-export.md) | 上傳直接讀取匯出閉包 |
| [ADR-0016](0016-four-layer-translation.md) | 翻譯與 DSL 共用四層來源綁定 |
| [ADR-0017](0017-trust-image-inventory.md) | 卡圖上傳與快照分開並信任成功清單 |
| [ADR-0018](0018-review-parsed-card-inputs.md) | 已審查的解析卡片輸入以純文字進版控 |
| [ADR-0019](0019-publish-typed-ir.md) | 公開程式包承載已展開的有型別 IR（由 ADR-0023 取代） |
| [ADR-0020](0020-effect-anchors.md) | 手寫效果與精確來源錨點分開保存 |
| [ADR-0021](0021-direct-effect-admission.md) | 以直接作者准入取代機器錨點與巨集資格 |
| [ADR-0022](0022-battle-contract.md) | 本機與線上共用有型別的對戰契約 |
| [ADR-0023](0023-publish-expanded-ast.md) | 公開 DSL 程式包承載展開後的 AST |
| [ADR-0024](0024-independent-release-tags.md) | 網站與套件以獨立 tag 發版 |
| [ADR-0025](0025-third-party-prices.md) | 第三方價格維持私有，先在開發站顯示 |
| [ADR-0026](0026-typed-engine-state.md) | 引擎以型別化結構保存權威狀態 |
| [ADR-0027](0027-board-deltas.md) | 對戰更新以基線加逐席差異交付盤面 |

現行公開 DSL 程式包依 [DSL 承載契約 §7](../dsl/author-contract-1.0.md#7-公開-dsl-程式包與引擎能力)。

作者工具另行產生可信的 [C0 交接](../dsl/author-contract-1.0.md#6-c0-與-d0-的交接)。
引擎的 [`ExpandedLowerer::lower_current`](../../sim/engine/src/ir/lowering.rs) 讀取這份交接並降低成有型別 IR。
