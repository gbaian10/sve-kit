# 公開邏輯投影

`project(db, regions=..., settings=..., decisions=...)` 讀已驗證的建置 DB，
回傳 `Projection.tables/config/metadata`。`tables` 恰有[卡表快照格式 §2](snapshot-format.md#2-公開表完整欄位與玩家用途) 表列的文字集合與 3 個影像集合，
即使未啟用也保留空陣列。這是 join 後的公開邏輯物件，不是分片、tuple 快照或發布器；
輸入批次／採納／freshness 的 domain 驗證仍由建置器負責。

```python
from sve_carddb.export.project import Decisions, Settings, project

result = project(
    database,
    regions=("jp",),
    settings=Settings(
        catalog_feedback_url="https://example.invalid/feedback",
        grammar_version="card-query-v1",
        normalizer_version="card-normalizer-v1",
    ),
    decisions=Decisions(),
)
```

## 白名單與 null 邊界

`records.SCALARS` 逐集合列出同名直投的每個 scalar 欄；`source.Source` 僅經
`Database.select` 讀明列欄位。未列建置欄位不會帶出，包括作者、raw locator、來源 ID、
逐列 hash、載入報告與 template dependencies。所有公開物件及內嵌欄位以固定的
Schema descriptor 檢查完整欄序及額外鍵，不以 SQL 表名當出貨宣告。
投影保留公開引用閉包、face 身分及 text ID 檢查。`printing`、`face_revision` 因 wire
拆欄位，`annotation_concept`、`field_annotation` 因 logical-only `allOf`，仍驗完整
logical Schema；其他相同形狀的 row 不在投影重驗。完整 wire Schema 與跨列語意檢查
（詞彙、摘要、nested、符號／提示參數、分片 owner）由匯出器的獨立 reader 在
實際 Container、完整 manifest 與 fragments 上驗證；讀回 join 必須等於公開投影，
否則 `export_snapshot` 不回傳候選快照。

| 公開欄位                                                                                          | 來源／投影規則                                                                                                                                           | 空、未知與未啟用能力                                                                                                                                   |
| ------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------ |
| `card.faces`、`face.current`                                                                      | `face` 的永久 ordinal、`face_current`；current 僅含此次地區的公開 revision                                                                               | 退役墓碑可缺現行面；缺 current 不偽造 revision                                                                                                         |
| `card.regions`                                                                                    | 同卡版次、`region_availability_override`、`region_mapping_review`、日期、預設版次與角色                                                                  | 兩區各一項；無發行證據為 unknown；mapping/release 獨立；nullable 日期／預設／角色不補值                                                                |
| `printing.review_level/reference_urls/int_id/decklog_source_url/printed_code/manual_name_unit_id` | registry 與人工版次皆為人工確認身分，固定 `confirmed`；`printing_reference.url`、永久配號、Decklog 的 source URL；人工版次的卡面印字與人工卡名 text_unit | 官方 references=[]、兩個人工欄為 null；unlisted 至少一個官方公開 URL，基本 EP／SEP 例外為空；所有版次必有配號；來源／查核日依 verified/unverified 約束 |
| `printing.faces`                                                                                  | `printing_face` 加 section、stamp、觀測、翻譯、更正；按永久 face ordinal                                                                                 | 未知印刷原文維持 null/unknown；觀測不填回 printed 欄                                                                                                   |
| `printing_product.available_on/date_precision/date_raw`                                           | 三個 `first_available_*` 覆寫欄                                                                                                                          | null precision 沿 product；unknown 明示未知；month/year 不補一日                                                                                       |
| `printing_product.first_inclusion_state`、debut                                                   | 同卡同區全部 inclusion 的有效日期                                                                                                                        | 任一可能更早日期不明就 unknown，不把空 inclusion 宣稱 first                                                                                            |
| 預設版次                                                                                          | 直接使用 `routes.defaults.select_defaults` 的版次 ID／method                                                                                             | 依路由採納契約驗 override，按 vocabulary 稀有度、永久 home set 發售順序及卡號選取；本投影不另寫選取算法                                                |
| `card.regions.deck_role`                                                                          | confirmed override，否則依同卡同區 current 的已識別 type／special kind 推導                                                                              | 未確認 override 不採用；未知代碼、沒有 current 或多面角色衝突為 null                                                                                   |
| `art.review_level/regions/artists`、`artist`                                                      | registry 插畫固定 `confirmed`；此次地區的現行 `printing_face` 使用關係、`art_artist`                                                                     | 無現行用途的舊 art 與只被舊 art 引用的 artist 不出貨；被排除 art 的 nullable 引用留 null                                                               |
| `traits/titles/special_kinds/sections`                                                            | `face_trait/title/special_kind/text_section`、`printing_text_section`                                                                                    | ID/code 集合穩定排序；段落保留 ordinal；未有資料為 []                                                                                                  |
| `translation.source_unit_id/text_unit_id`、各 owner 的 translations                               | `translation_use/context/selection` 的精確 owner/field/ordinal，chosen translation 的原文與譯文                                                          | 未選、未 reviewed 不出；同 source 的不同 context 不合併；缺譯留原文                                                                                    |
| `annotation_set/field_annotation/annotation_concept`                                              | 建置端逐用途的 exact text、typed reference、Unicode scalar ranges 與當前 emphasis；用途沿精確 owner/field/ordinal                                        | 空或未被引用的 set 不出貨；非空用途不得遺漏；缺必要公開引用拒絕                                                                                        |
| `qa.current_version_id`、`qa_version.cards`                                                       | 同 QA 最高 revision、`qa_card`                                                                                                                           | 無版本 null；原版本歷史保留；QA/errata 稀疏摘要空不代表 absent                                                                                         |
| `errata.versions`                                                                                 | `errata_version/change/printing`                                                                                                                         | 可未知公告／生效日；before/after 保持受限 JSON                                                                                                         |
| `ruling_revision` 的 scopes/evidence/cards/hints                                                  | 建置器提供的有效 scope、supersession、精確 QA/CR 引文／source URL、ruling_card/hint                                                                      | 不推測文字切段；沒有明確有效 scope 或 undecided 不提供提示；無 active scope 接點直接拒絕                                                               |
| `rules_profile.revisions/restriction.members`                                                     | profile revision、restriction member                                                                                                                     | 未有資料 []；不從沒有 restriction 宣稱牌組合法                                                                                                         |
| `card_related.applicable_regions`                                                                 | 已驗證的 reskin 地區投影                                                                                                                                 | reskin 缺 eligibility 不出列；其他 relation=null，不推 DSL 或同名張數                                                                                  |
| `card_mentioned_by`                                                                               | 每個 `face.current` 的效果、段落及其已選用翻譯／來源標註，加上官方單向 `card_related`                                                                    | 卡名標註只取已確認公開目標；官方單向列依來源卡的公開 printing 地區收錄；不掃名稱、風味文或未選用歷史，不由相同字串補推；聯集去重並排除自身與非公開目標 |
| `digital_art.digital_card_id/phase`、link/voice 的 phase                                          | `digital_face` 的 parent/phase                                                                                                                           | nullable phase 保留 null；數位資訊只留被實體關聯、圖、語音引用的閉包                                                                                   |
| `keyword.name_unit_id/actions`                                                                    | 同概念 `glossary_term.source_ja` 與 mechanic_action                                                                                                      | 明列 glossary 概念；符號不推測機制；無能力集合為 []                                                                                                    |
| `mechanic_projection/card_mechanic_coverage`                                                      | 建置端新鮮投影直投，驗最短 include/exclude 編碼                                                                                                          | 缺 coverage 為未知；partial 不證明 absent；has_complete_keyword_ids 僅授「自身」否定；EN block 不計四關係 full                                         |
| manifest 的 `leader_portraits`                                                                    | 依主戰者版次與卡面核對[頭部標註](../images/leader-face-centers.md)和圖片索引                                                                             | 4.3 出貨整卡相對座標、半徑和頭部占比。只公開取景所需的五個整數，不公開來源鍵、原圖雜湊或標註備註                                                       |
| `image_asset`、`printing_image`、`image_variant`                                                  | `ImageIndex.attach` 加入已驗證、已配號的圖片索引公開列                                                                                                   | DB 投影時三集合為 []；接入索引後沿用既有公開 media 格式；不讀取 DB 圖片列、不輸出原 PNG blob                                                           |
| config                                                                                            | language、digital_endpoint、shop_link_template、固定三檔 image sizes、明示 search/feedback 設定                                                          | 缺 optional 能力陣列為 []；固定政策與大小仍完整；normalizer 不一致拒絕                                                                                 |
| metadata                                                                                          | source_coverage 的公開 windows、restriction_coverage、QA/errata ID 集合、mechanic universe/coverage                                                      | 不造 complete；window 只准 region:* 或此次公開 product；target 三欄全 null；未實作 review/translation coverage 為 []                                   |
| `card_engine_support`                                                                             | R1 每 card 一列 missing_dsl，包括墓碑；再附缺來源、未核對、divergence、wording 等區域 block                                                              | 無 DSL／program；`effective_support` 先 override、後 block；automatic=false；passed 被 block 降 reviewed                                               |

所有非 null ID，包括 nested wording、譯文、裁定與印刷歷史，均須在同一公開投影可達。
無用文字與翻譯不出貨；text ID 按 exact UTF-8 字串生成並驗碰撞，不重配舊鍵。
新建的 glossary／譯文字串使用相同配號規則；碰撞檢查只涵蓋同一份快照，不保存跨版本的發布鍵索引。

## 建置接點

`Decisions` 只承接其他建置能力已驗證的結果，不重新執行其採納邏輯：

- `wording`：face ID → pending WordingView 陣列；由 #145 計算 display、候選與未知日期。
  `observed_texts`：精確 `(printing_id,face_id)` → 完整公開觀測陣列，包含 revision、state、source URL。
  `Decisions.with_text_views(wording_views(db, plan), printing_observed_texts(db, plan))`
  直接接收 #145 的 Pydantic 模型，經 JSON 型別邊界保留全部公開欄位；不重算表記或觀測狀態。
  來源不可用時即使 DB 沒有觀測列，仍保留原生輸出的 `missing_effect`／null revision／來源 URL。
  `observation_states` 為既有 DB 觀測列的精確 `(printing_id,face_id,source_id)` 狀態接點；
  提供完整 `observed_texts` 的 parent 以完整模型為準，不走此推導。
  projector 驗 shape、唯一 region、同面同區 revision、候選能回 observations、display/current 與 ID 閉包。
  有觀測且沒有 current 時不得缺 wording；未定觀測不改 printed、route 或 Decklog。
- `display_bindings` 與 `aligned_regions`：建置器已核對且 fresh 的來源 owner／跨區顯示選用；
  來源 use 一律驗原始 owner/context；跨區以 destination 的結構鍵選定顯示 owner。
  官方 counterpart 的 display owner 就是原始 source owner，必須提供 direct translation ID，
  只取代該 owner 的同欄同語言共用選譯。繁中 `jp_source` 使用同卡同面的有效 JP 現行來源，
  不以 divergence 或缺 aligned 禁止選用；缺 JP current、錯身分／面或過期 binding 則拒絕。
  effect 使用完整 JP effect，不拼接 EN section；公開 source／counterpart 指標各自指精確原文用途。
  建置器仍須驗 exact source bundle／名稱來源。JP 唯一一般來源政策依
  [翻譯契約 §1](../domains/translation-contract.md#1-來源與顯示原則)與
  [§7.2](../domains/translation-contract.md#72-逐-owner-的顯示選用)；翻譯選用不解除 DSL 區域限制。
- `related_regions`：reskin 在各輸出地區的已驗證 eligibility。
- `active_scopes`：ruling revision 的已驗證現行有效文字單元；projector 不猜部分取代的切段。

投影沿 4.0.0 機器契約檢查 `face.wording`、PrintingFace.observations、annotation 與來源指標的完整欄序及閉包。
`Projection` 仍須經 `export_snapshot` 的 reader 驗證，才能作為完整候選快照；
實際 File、partition、hash、下載閉包、Schema 與公開 view 規則在該發布邊界檢查。

## 驗證

```bash
uv --directory carddb run pytest tests/export/test_snapshot_project.py
```

合成 DB 正例保留全部 46 集合。`tests/fixtures/snapshot-project/expected-ancillary.json`
是獨立手寫的完整附屬列 oracle；測試另驗核心、config、support、nullable 欄與缺能力反例。
`tests/fixtures/snapshot-contract/v3/annotated-native.json` 固定非空 annotation 的 DB→投影→wire 結果，
供 Python 與 Web 共同驗 exact text、ranges、說明引用及加粗呈現。
區域反例分別覆蓋混合日期、未確認 mapping／release／role、角色衝突、未知代碼、divergence 範圍與 QA 現行版本。
整體反例驗離線 DB 版號與 join 後的引用閉包；圖片狀態、版本與衍生檔閉包由獨立圖片流程及索引驗證。
正式卡文不進 fixture 或回報；真實封存來源與合成資料的數量須分開記錄。

### 卡名反查投影

`card_mentioned_by` 合併一張卡所有卡面現行版本的效果與段落引用，並聯集這些欄位已選用的各介面語言翻譯標註。
英文只沿用現有 `FieldTranslation.source` 選用結果；選到日文依據時，同時取該精確來源欄位與來源 owner 的段落標註，
不自行挑日文 current、不依卡號配對、不以共用字串找來源。未選用的歷史版本不計；已被選為來源的版本仍計入。
卡名 concept 的目標依既有人工確認結果，並與公開 card 集合取交集；無目標的 concept 不出列。
反查是卡面地區的資料，切換介面語言不改變結果；此表不代表效果 DSL、裁定或構築規則。

官方單向關聯也納入反查：只取 `relation=official_unspecified` 且不存在反向卡片對的 `card_related`，
反向是否存在以全部 relation 判斷；自指不納入。原列 `from_card_id → to_card_id` 轉為被提到者 `to_card_id`、
提到者 `from_card_id`，依來源卡在公開 printing 出現的地區各出一列，不要求目標也有該區 printing。
兩端都必須是公開 card；與標註反查聯集後，依 `(card_id,region,from_card_id)` 去重。
官方關聯未必是卡文的字面提及；此表不據此推導雙向關係或規則語義。

### 查卡的版次發售日

版次日期由其 `printing_product` 的日期覆寫求得；覆寫 precision 為 null 時沿用該 `product` 的日期。
只有 day 精度可用於發售日排序；月、年、明示未知或沒有商品收錄時，不補成完整日期。
同一版次有多筆收錄時，所有收錄都能判定完整日期才取最早日；任何一筆日期未定均保留未知。
查卡合併檢視採用篩選後代表版次的日期，不改用整張卡最早的日期。日期相同依卡號，未知日期在升冪與降冪都排最後。

### 來源更正的補充段落

同筆來源更正可原子修正本文及整份補充段落；建置端保存原始與更正後 revision 的各自段落，不覆寫原始觀測。公開 `Correction` 沿用既有型別：主要欄位照原 field，補充段落以 `field=other`、`corrected_from` 為原段落文字（多段以空行連接）呈現，共用 reason 與 source_url。只有成功套用的 printing／face 與結果 revision 帶標記；conflict 不產生修正內容或標記，上游已全部修正時也不重貼標記。
