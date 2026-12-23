# 卡表快照格式（4.0.0／4.1.0／4.2.0／4.3.0 候選）

本文的格式與一致性「驗證／拒絕」由 carddb 匯出、Python 完整 reader 與上傳前離線檢查執行。
瀏覽器 runtime 信任這些已驗的自有公開 JSON，只在下載／快取邊界以 WebCrypto 驗未壓縮 bytes 的 SHA-256（同一份 bytes 不在 decoder 重算），並核對檔案長度；仍保留已登錄格式與必要能力的准入，以及版本索引的常數成本一致性核對（§4.1）。
瀏覽器使用原生 `JSON.parse`，不重做嚴格 token 掃描、canonical 重編碼、Schema、descriptor、分片位置／bucket 或跨表一致性驗證。
固定 schema 欄序只用於 tuple 解碼，內部 hash bucket 只用於固定 band 分配與按需定位；JSON 語法錯誤與必要欄位使用時的例外均轉成資料載入失敗，更新失敗保留舊 active。

引用與授權：範例中沿用的官方卡名、商品名、詞彙及卡文片段不在本專案授權內；
專案欄位、合成值、中文說明與資料規則依文件授權。來源及適用範圍見[文件引用說明](../../quotations.md)。

卡表快照是由[建置資料庫](../build/build-db.md)投影出的精簡契約。表名相同不代表欄位相同；本文件是出貨欄位白名單。精確 JSON 形狀、欄序、版本及分片規則見 [傳輸契約](snapshot-transport.md)。沒有指定的建置資料庫欄位不出貨，尤其 decision、`source_record`、逐列 hash、翻譯依賴、載入/考題報告與巨集。保留玩家可見的來源 URL、Q&A/CR 引文、印刷歷史、更正原值，不提供建置稽核包。

圖片與有限保留契約，依 [ADR-0012](../../adr/0012-image-url-version.md)／[ADR-0013](../../adr/0013-snapshot-retention.md)。

四層翻譯的來源政策已改依[翻譯契約 §1／§7.2](../domains/translation-contract.md#1-來源與顯示原則)：
有效且已確認同卡同面的 JP 可供繁中，divergence 不構成此顯示門檻。
本文的 basis、annotation 與改動欄序依 [4.0.0 公開 annotation 契約](public-annotation.md)。
文字欄序使用 4.0.0 profile；4.1.0 使用 `dsl-programs-v1`。4.2.0 供應程式及其永久版次關聯。4.2.0 沿用 4.1.0 的非程式資料封套，程式封套見傳輸 §3.4。4.3.0 在 manifest 加入[主戰者頭像取景](snapshot-transport.md#22-主戰者頭像取景)，新增必要能力 `leader-portraits-v1`，沿用 4.2.0 的所有 payload。已接線四層建置、annotation、每包每區基本目錄及固定背景帶。詳情字典按檔局部化，JP 來源正文譯文固定共用，來源呈現按一跳載入；容量與記憶體效能依 [size-budget](size-budget.md) 分別驗收。

## 1. 快照清單（manifest）、版本與容器

`format_version` 是傳輸格式 SemVer；`data_version` 是資料批次識別，正式版表示 UTC 發布批次，`preview-` 前綴保留給不發布的預覽批次、不得用於正式版；`dsl_version` 是 DSL 主版.次版，不能混用。快照清單一份釘住 `format_version,data_version,published_at,data_as_of,regions,languages,required_capabilities,engine_support_target,files,config_ref,partitioning,coverage,mechanic_universe_id,restriction_coverage,source_windows,qa_card_ids,errata_card_ids,changes_ref`；完整型別及命名規則見 [傳輸契約 §1–2](snapshot-transport.md#2-快照清單與檔案描述)。

`engine_support_target` 恰含 `engine_version,engine_build_hash,validation_policy_id`，三欄全 null 或全有值；逐卡狀態不重複它。files 的完整形狀、hash／壓縮大小及依賴規則見 [傳輸契約 §2](snapshot-transport.md#2-快照清單與檔案描述)。

傳輸容器採 `{format_version,types,tables:{table_name:[Fragment]}}`；wire Fragment 為固定 tuple `[OwnerTuple,partition,segment,base,rows]`，File 明示 purpose／region／segment；root row 欄序與型別由 format 的固定 `(table,partition)` schema 決定，容器 types 只保存用到的巢狀 tuple descriptor，精確身分與欄序見 [傳輸契約 §4](snapshot-transport.md#4-fragment-容器與-join)。這是具名 schema 的 row tuple 編碼，不是欄式分析資料庫。邏輯欄位仍以下表為權威。§2 是 join 後邏輯白名單；實際 columns 必須符合 §3.1 固定的啟動包／詳情分片欄位分割，不可任意省略 required/null 欄。4.0 manifest 的 `format_version` 及完整八個 `required_capabilities` 依[公開 annotation §1](public-annotation.md#1-版本與驗證邊界)；缺能力或未知版本即拒絕。

巢狀的 RegionView/PrintingFace/Section/FieldTranslation/Correction/Support 等記錄同樣用 tuple，types 以具名型別→columns 順序及引用型別描述（固定於 format）供載入器驗列長度；producer 以本文件的具名型別作型別名。`parameter_schema/corrected_from` 等值保持受限 JSON，不轉成位置陣列，值域依 [傳輸契約 §3.2–3.3](snapshot-transport.md#32-公開參數宣告)。純 ID/code 陣列亦保持原樣。每個容器只附用到的巢狀 types，各型別一份，producer 驗其與 format 定義一致；consumer 不執行資料提供的轉換程式。

reader 編譯具型別 accessor，詳情分片保留 tuples＋ID→row 索引；啟動包轉 typed 索引後釋放原 tuples，只在畫面當前項目建立 view，不能全量展開成物件再多存一份。這項編碼主要節省未壓縮傳輸/快取大小；原型量測顯示 heap 並未因此降低，記憶體要靠 §3 的逐片解析/淘汰。每表按穩定主鍵排序、集合陣列按 ID/code 排序、有序段落保留 ordinal。payload 不含 `data_version/published_at/data_as_of`，未變內容跨版 bytes/hash 完全相同。公共永久 ID 保持不透明字串；text ID 固定為 `t:{lang}:{sha256(exact UTF-8 text)[:16]}`，同一份快照內同鍵不同內容即停止匯出，不能重配舊鍵或自動加長，快照不附完整 hash。不另保存跨版本的已發布文字鍵索引（[ADR-0015](../../adr/0015-upload-from-export.md)）。

下面列出的欄位全部存在，`?` 表示可 null，不表示任意省略。內嵌同型陣列可以空；未知與空的規則在 [build-db.md](../build/build-db.md) 定義。顯示 label 參照 `text_unit`，介面通用提示留 app i18n。枚舉值與型別沿建置資料庫同名定義，投影新增型別於下節明列；不可帶出建置資料庫未列欄位。

職業／卡種正式採納不改欄位或格式版本，但公開資料內容會變：class_code／type_code 由暫碼變正式代碼、special_kinds 開始有值、公開 vocabulary 新增 special_kind 類別；資料版本須更新。producer／reader 的引用閉包驗證須涵蓋 vocabulary(kind=special_kind)，不能把新標記當成 type 或忽略未定義引用。

## 2. 公開表、完整欄位與玩家用途

| 集合 | 公開欄位 | 鍵與玩家用途（未註明 PK 者以首欄 `id` 為 PK） |
| ------------------------ | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- | ------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `card` | `id, layout, identity_state, home_set_id, faces:[face_id], regions:[RegionView], exclusive_regions:[region], engine_supported:Bool` | 每卡一格、各區預設入口、發行/對照狀態；`engine_supported` 是對戰引擎支援標記。`exclusive_regions` 是這張卡的限定地區（日版限定／英版限定，最多一區）：卡只在該區有版次（含人工版次），且已審查確認另一區無對應卡（`confirmed_none`），或它在該區所有版次的卡包（`printing.home_set_id`）另一區都已有版次。卡包另一區尚未有版次時是領先發售，不算限定。各區目錄只帶自己的 RegionView，前端只讀這欄 |
| `face` | `id, card_id, ordinal, side, current:[{region,revision_id,basis}], wording:[WordingView]` | 雙面切換，兩面算同一實物 |
| `printing` | `id, card_id, region, card_no, card_no_state, catalog_state, listing_confidence?, review_level, reference_urls:[url], variant_key, rarity_code?, rarity_badge?, rarity_raw, premium?, serial_total?, int_id, decklog_available, decklog_verification:unverified/verified, decklog_source_url?, decklog_checked_on?, faces:[PrintingFace], leader_name_frame:gold/white?, reprint?, stamp:{kind:Text?,year:Text?}?, serial:Bool?, printed_code?, manual_name_unit_id?, manual_type_code:ep/sep?, manual_available_on?, manual_date_precision:day/month/unknown?, official_format:Any/Gloryfinder?` | 每版次一格、版本區、分享碼解碼、圖像定位；`card_no_state=none` 時 `card_no` 為空字串，`printed_code` 到 `manual_date_precision` 五欄只供人工版次使用；日期值在 unknown 時為 null。`official_format` 保留英版卡片頁原值，日版或缺少來源值時為 null，並隨 printing bootstrap 匯出，供英版 Gloryfinder 篩選 |
| `product_family` | `id, code, public_code, kind, name_unit_id, translations:[FieldTranslation]` | /sets 與 set 搜尋 |
| `product` | `id, family_ids:[ID], region, product_code?, name_unit_id, product_type?, released_on?, date_precision, date_raw?, translations:[FieldTranslation]` | 單卡頁補充的商品名稱與日期 |
| `printing_product` | `printing_id, product_id, available_on?, date_precision?, date_raw?, inclusion_kind, note_unit_id?, first_inclusion_state` | 複合 `PK(printing_id,product_id)`；單卡頁列出 PR／再錄收錄；初收錄（首次／再錄）篩選 |
| `identity_change` | `id, kind, old_card_id, new_card_id, printing_id?, data_version, reason` | 舊牌組身分修復提示、split 不猜 |
| `art` | `id, card_id, face_id, classification, review_level, regions:[region], artists:[{artist_id,role}]` | 每圖一格、繪師瀏覽 |
| `artist` | `id, display_name` | 畫師名稱/篩選 |
| `stamp` | `id, code, series_code?, text_raw, kind, displayed_year?, review_level` | 大賽標誌搜尋，不捏造場次 |
| `annotation_set` | `id, text_unit_id, occurrences:[Annotation]` | 非空概念位置集合；同文字不同概念分集合，ID 依 annotation-v1 |
| `field_annotation` | `owner:PublicTextOwner, field, ordinal?, annotation_set_id` | 複合 PK(owner,field,ordinal)；原文有 occurrence 時不依賴譯文也有位置 |
| `annotation_concept` | `id, category, explanations:[ExplanationReference], card_ids:[id]` | 必要公開概念、說明及已確認卡名目標；不是 DB glossary／採納紀錄 |
| `text_unit` | `id, lang, text` | 全卡原文/譯文/問答/詞彙字串去重 |
| `face_revision` | `id, face_id, region, revision, effective_from?, effective_until?, temporal_status, change_kind, name_unit_id, effect_unit_id, class_code?, type_code, cost?, attack?, defense?, traits:[code], titles:[code], special_kinds:[code], sections:[Section], translations:[FieldTranslation], corrections:[Correction], name_concept_id?` | 現行與歷史卡文、數值、翻譯、更正徽章 |
| `translation` | `id, source_unit_id, target_lang, text_unit_id, origin, authority, low_confidence, annotation_set_id?, annotation_kind:none/explicit/whole_name` | 只收當前有效選用譯文；來源類別與 authority 分開，低信心仍顯示並標待校對 |
| `qa` | `id, region, official_number?, source_url, current_version_id?` | 官方問答編號與連結 |
| `qa_version` | `id, qa_id, revision, published_on?, updated_on?, date_raw?, question_unit_id, answer_unit_id, state, cards:[card_id], translations:[FieldTranslation]` | 問答全文/卡片關聯/同日歷史更新 |
| `cr_version` | `id, region, version, published_on?, effective_on?, source_url` | 輔助提示的規則版本 |
| `cr_clause` | `id, cr_version_id, number, text_unit_id, translations:[FieldTranslation]` | 離線逐字證據與條號 |
| `errata` | `id, region, official_url, versions:[ErrataVersion]` | 勘誤徽章、公告/生效分開、before/after/適用印刷 |
| `ruling_revision` | `id, ruling_id, revision, question_unit_id, decision_unit_id, strength, decided_on, review_state, active_scopes:[text_unit_id], replaced_scopes:[{scope_unit_id,replacement_revision_id}], cards:[card_id], evidence:[Evidence], hints:[{lang,text_unit_id,parameter_schema}]` | 輔助說明、證據、部分取代與待重審警示 |
| `rules_name` | `id, region, official_name` | 同名限張及禁限目標 |
| `face_rules_name` | `face_id, region, rules_name_id, role` | 複合 `PK(全部欄)`；同名/合作名/`treated_as` 構築 |
| `rules_profile` | `id, region, format_code, name_unit_id, revisions:[{id,effective_from,effective_until?,cr_version_id?,default_copy_limit?,construction_rules_ref?}]` | 各區各賽制/日期規則 |
| `restriction` | `id, profile_id, announced_on?, effective_from, effective_until?, kind, state, max_copies?, max_selected_groups?, members:[{rules_name_id,choice_option,deck_scope}]` | 禁止、限張、二擇一/多選項；不以 `card_id` 漏限 |
| `card_related` | `from_card_id, to_card_id, relation, suggested_count?, applicable_regions?:[Region]` | 複合 `PK(全部欄)`；進化/相關卡與牌組追加區建議；`same_rules_reskin` 為換皮卡指向原卡的「規則相同」提示：`applicable_regions` 必填（非空、去重、排序），由建置逐地區驗證結果填入，reader 只在目前卡面地區包含於其中時顯示，結果為空則不投影；其他 relation 為 null。不合併構築張數，reader 不得據此推導 DSL 共用或跨區等義 |
| `card_mentioned_by` | `card_id, region, from_card_id` | 卡名標註與官方單向關聯的反查；`card_id` 是被提到者，`from_card_id` 是提到者。複合 `PK(card_id,region,from_card_id)`，依序排序；同地區同一對卡只出一列，不含自我提及。採現行版本效果與段落的卡名標註，聯集官方 `official_unspecified` 單向相關卡的反向列；單向判定與地區選擇見[反查投影](public-projection.md#卡名反查投影) |
| `digital_card` | `id, game, official_id` | 官方數位頁連結，僅 SVE 所需閉包 |
| `digital_art` | `id, digital_card_id, phase, style_key` | 數位進化面/styles/異畫對照 |
| `digital_link` | `card_id, face_id?, digital_card_id, digital_phase?, relation, effect_similarity?, review_level` | 複合 `PK(全部欄)`；區分 `same_card/same_character/name_only/same_name`；`same_name` 待能力實作，本批不產生；`model_reviewed` 只供瀏覽、不供名 |
| `digital_art_link` | `art_id, digital_art_id, relation, review_level` | 複合 `PK(art_id,digital_art_id)`；實體圖對數位圖 |
| `digital_art_coverage` | `art_id, game, state, scope, as_of` | 複合 `PK(art_id,game)`；matched/not_found/unknown，缺列為未知；scope 為 same_card 或 catalogue |
| `digital_link_coverage` | `card_id, game, state, as_of` | 複合 `PK(card_id,game)`；尚未核對與核對無結果分開 |
| `voice` | `id, digital_card_id, digital_phase?, lang, kind_code, variant?, interaction_target_id?, label_raw?, source_url, asset_path?, mime?, bytes?, duration_ms?, availability` | 語音瀏覽與來源切換；不預載音檔 |
| `card_voice` | `card_id, voice_id, usage` | 複合 `PK(card_id,voice_id,usage)`；可播放的已採納對照/場景 |
| `keyword` | `id, code, kind, name_unit_id, definition_unit_id?, actions:[{action,label_unit_id}], translations:[FieldTranslation]` | 關鍵字/資源及產生消耗篩選 |
| `mechanic_projection` | `card_id, keyword_id, scope, relations:[code], actions:[code]` | 複合 `PK(前三欄)`；has/grants/refers/counts 與三態搜尋 |
| `card_mechanic_coverage` | `card_id, scope, complete_all, complete_mode:include/exclude, complete_keyword_ids:[id], partial_mode:include/exclude, partial_keyword_ids:[id], has_complete_keyword_ids:[id], ability_types:[AbilityType], ability_types_complete:Bool, printed_mechanisms:[PrintedMechanism], checked_mechanisms:[MechanismCode]` | 複合 `PK(前兩欄)`；稀疏三態搜尋的完整性，不展開 absent 列 |
| `card_engine_support` | `card_id, shared:Support, overrides:[{region,support:Support}], region_blocks:[{region,reasons:[code]}]` | PK(`card_id`)；未實作頁/單卡徽章/建牌數量/手動回退 |
| `vocabulary` | `kind, code, label_unit_id, active, translations:[FieldTranslation]` | 複合 `PK(kind,code)`；穩定英文 filter code，多語 label 經 translation |
| `search_alias` | `kind, code, lang, text, normalized` | 複合 `PK(kind,code,lang,text)`；三語輸入/Discord 暱稱 |
| `text_symbol` | `id, code, parameter_schema, keyword_id?, spellings:[Spelling], localizations:[Localization]` | 自製圖示、aria、tooltip、複製文字 |
| `card_route_alias` | `namespace, old_key, target_namespace, target_key, reason` | PK(`namespace`,`old_key`)；改卡號永久轉址；official 路由由已確認 `card_no` 推導；provisional 用 `int_id` 保留命名空間 |
| `route_override` | `route_key, printing_id` | PK(`route_key`)；僅多 variant 的穩定入口例外，正常卡不重複 route 列 |

`card_related` 與 `digital_link` 不公開建置端的內容雜湊列 ID；建置 schema 仍保留 ID 供來源、審核與採納核對，投影完成後才移除。兩集合以全部公開欄位為值集合主鍵，僅完整相同的列去重；`suggested_count`、`applicable_regions`、數位面／關係／相似度／審核層級任一不同都保留。沒有其他公開集合引用這兩種列 ID；路由與牌組仍使用既有卡片／印刷身分。變更任一公開值視為舊列移除與新列加入，changes 的 key 不含建置 ID。

數位瀏覽採用既有 `model_reviewed` 值；不改欄序、公開 enum、格式版號或必要能力。真人 `sampled`／`confirmed` 的語義不變。模型連結的逐筆或抽樣查核方法保存在 authored reason，不作官方名稱證據。離線匯出公開 fresh `same_card`／`same_character` 連結與已採納的 digital_art／digital_art_link／digital_art_coverage 閉包；不公開數位卡文、原圖或語音。圖級採納見[線上版卡圖採納](../domains/digital-art-matches.md)。本入口不採納 `name_only`；卡級 digital_link_coverage 未實作時維持 `[]`，無候選仍是「尚未核對」，不能推導 `reviewed_none`。入口與來源重驗見[數位對應採納](../domains/digital-link-adoption.md)。

上表列出物件投影的全部公開文字集合。config 是單一設定物件，精確型別見 [傳輸契約 §3](snapshot-transport.md#3-config-與巢狀-tuple-型別)：languages（`code/fallback_order/display_name`）、`digital_endpoints`（`game/card_url_template/language_map/status/refresh_policy`）、`shop_links`（`id/url_template/parameters/feature_key/enabled_dev/enabled_prod`）、`image_sizes`（key/purpose/max_width/max_height）、search（`grammar_version/normalizer_version`），另含 `catalog_feedback_url`、`third_party_image_policy`（固定 `mirror_reviewed`）、`deck_eligibility_policy`（固定 `regional_decklog`）；v1 producer/reader 必須實施這兩項已決政策。不含作者/hash/審核流程。僅 `image_sizes` 在影像清單中也會被引用；避免兩份獨立設定，快照清單指向同一 config 檔。

| 巢狀型別 | 完整欄位與語意 |
| ---------------- | ----------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| RegionView | `region, release_state:released/unknown/announced/not_released_confirmed, mapping_state:unmapped/pending/confirmed/confirmed_none, availability_override_as_of?, mapping_as_of?, mapping_scope?, default_printing_id?, default_method?, deck_role?, debut_product_ids:[id], debut_state:known/unknown`；來自建置資料庫推導，無法判最早時 unknown |
| PrintingFace | `face_id, art_id?, frame_code?, signed?, embellishment_state, printed_name_unit_id?, printed_effect_unit_id?, flavor_unit_id?, printed_text_state, observations:[ObservedText], sections:[Section], stamps:[{stamp_id,position?,color?}], translations:[FieldTranslation], corrections:[Correction], name_concept_id?, name_unit_id?, name_translations:[FieldTranslation]`；不帶 `card_id/credit_raw/source`。`name_unit_id` 在該版次自己觀測到的唯一 revision 卡名與該面同區顯示 revision（current，否則表記未定的 display）卡名不同時填（聯名版次、併入的 EP 等），供列表與單卡頁以版次自己的名字顯示。同一卡面、同一地區若至少兩個各有唯一觀測 revision 的 token 版次卡名不同，該組所有各有唯一觀測 revision 的 token 版次皆填自己的名稱，包含與顯示卡名相同者；`name_translations` 是所用 revision 的 name 譯名（日版 own_source；英版依審定的日版對應版次 jp_source），沒有 `name_unit_id` 時為空；同名判定與構築名稱不用它們 |
| WordingView | `region, state:pending, display:{revision_id?,basis:current/latest_known_release/candidates}, candidates:[{printing_id,revision_id?}], undated_printing_ids:[id], common_name:CommonName?, classification:same_effect/pending_review/errata/unresolved, method:mechanical/ai/manual/none, reason, basis_printing_id?, basis_released_on?`；見 §2.3 |
| ObservedText | `revision_id?, state:available/missing_effect/correction_conflict, source_url`；同版次觀測，不等於 printed，見 §2.3 |
| Section | `ordinal, text_unit_id, kind` |
| FieldTranslation | `field:name/effect/flavor/question/answer/section/label/action_label, ordinal?, target_lang, translation_id, basis:own_source/jp_source/official_counterpart, source:PublicTextPointer, counterpart:PublicTextPointer?`；逐 card/face/region 選用，不能只以共享文字單元判同語義 |
| Correction | `field, corrected_from:JSON, is_corrected:true, reason, source_url?`；綁引用者，不標污染去重文字單元 |
| ErrataVersion | `id, revision, announced_on?, effective_on?, date_raw?, reason_unit_id?, exchange_offered?, changes:[{face_id,field,before:JSON,after:JSON,wording_translations:[{lang,before,after,origin,low_confidence}]}], printings:[{printing_id,scope}]`；版本不可變，`scope=listed/confirmed_applies` 沿建置資料庫範圍，面由 `changes.face_id` 定位 |
| Evidence | `qa_version_id?, cr_clause_id?, source_url?, role, quote, locator?`；前三欄恰一；非 QA/CR 的官方來源仍保留 URL/quote |
| Support | `status, dsl_status?, dsl_version?, dsl_id?, validation_state, reasons:[code], reason_detail?, program_ref?, ruling_revision_ids:[id]`；automatic 由套用區域 block 後 `effective_status=engine_passed` 推導，不另存重複布林 |
| `program_ref` | `file_key, entry_id`；由快照清單得檔 hash，entry 是已展開 AST，無 `author_macro`；draft/invalid 可 null；機械 verified/fresh 門檻只在建置資料庫計算 |
| Spelling | `lang, literal_prefix, literal_suffix, parameter_name?, parse_kind:literal/uint/variable` |
| Localization | `lang, name, tooltip, copy_pattern`；純字串，以 `parameter_schema` 驗參數 |

新增巢狀型別 AnnotationRange／Annotation／PublicTextPointer 與有限 JSON reference 的逐欄型別、required/null、
合法域、驗證者及反例 ID 依[公開 annotation §2](public-annotation.md#2-公開型別欄序與欄位責任)，是本白名單的一部分。
只公開非空且被引用的 annotation_set 與非空 field_annotation；相關分片完整載入驗畢後，缺原文用途列表示空集合。
translation.annotation_set_id 與 annotation_kind 必填；wire null 依 none／whole_name 分別表示空集合／可推導整名，explicit 的非 null 引用仍須存在，不能降為空。
producer 以來源／render occurrence 驗省略完整性；reader 不從缺列推論原文沒有術語。

卡表快照的 `card_engine_support.shared` 可以是 `missing_dsl`；EN-only 文件放 overrides；`region_blocks` 至少含未確認對應/語義差異/未有該區來源的理由。消費優先選 region override，否則 shared，最後套 `region_blocks`；block 強制手動且合併 reasons。若選中 `status=engine_passed` 但有 block，該區 `effective_status` 降為 reviewed（顯示「共用實作已審核，此區待核對」），不能在未實作清單顯示此區已通過。其餘四態保留並附區域原因；automatic 恰為 `effective_status=engine_passed`。不得從沒有 override 推斷「英版已確認」；block 完整性是發布閘門。

translation 僅輸出上述欄位，用 `text_unit_id` 取譯文；同一 chosen translation 可供多個引用者。`origin` 固定為 `official/project/machine`，`authority` 維持 `sve_official/digital_official/unofficial`；數位官方名稱不因此取得實體官方 counterpart 資格。`low_confidence` 是必填 Bool，原樣保留 current producer 的結果；true 直接顯示譯文、標「待校對」並提供該 owner 的原文，false 不表示逐筆人工確認。不輸出或查詢舊 `status`，不把 false 轉成 reviewed，也不把所有 machine 改成 true。官英/官方日文 counterpart 由建置產生選用記錄（`origin=official, authority=sve_official`），無需人工 equivalence 表。繁中依據的 `source_unit_id` 仍是 JP 來源；JP 自身選用為 own_source、EN 接收為 jp_source。source 明指 JP 原文 owner，counterpart 在這兩種 basis 都為 null；舊 shared_jp／shared_jp_unchecked 拒絕。官方 counterpart 逐 owner 直接引用，不占共用 translation_selection。詞彙與商品標籤亦在引用者存 FieldTranslation，不以共享 `source_unit` 字串去猜唯一翻法。keyword action 用 `field=action_label`、ordinal 對應 actions 順序；其他標籤 field=label。

`keyword.name_unit_id` 由建置資料庫的 `glossary_term.source_ja` 建文字單元，translations 選同概念多語名稱；`definition_unit_id` 另供說明。relation/action 篩選的三態必合併兩個稀疏集合：指定 relation/action 在 projection 集合內→present；無吻合但 `coverage.complete_all=true` 或 keyword 在依 `complete_mode` 解碼的 complete 集合→absent；否則 unknown。另一 relation 已 present 不能推本項 absent。未列 coverage 等於尚未檢查；`partial_keyword_ids` 不代表完整。只有 fresh 標籤進 projection，universe/source/producer 改版重算 coverage；EN region block 使不適用的 shared 結果 unknown。config.search 的版本必與 reader 能力匹配，normalized 別名與使用者輸入用同一規則。

### 稀有度與商品卡包對應

候選契約將 `product.family_id?` 改為 `family_ids:[ID]`；啟動包的同一欄位位置改存陣列，
元素為已存在的 `product_family.id`，排序且不重複，空陣列表示未能對應並列入私人建置報告。
依[候選期規則](snapshot-contract.md)，`format_version` 維持 4.0.0；
producer／reader／合成 fixture 同步更新，既有 preview 必須重新匯出，不新增相容路徑。
商品代碼先與已確認卡包代碼作不分大小寫的精確比對；複合碼全部成分都能對應時取其聯集。
集合商品可取同代碼加單一小寫字母尾碼的已確認子卡包，例如 DSD01→DSD01a、DSD01b。
其餘由 producer 沿明示家族或同區 `printing_product` 所連版次的建置所有權推導，沿用已登錄的收錄關係。
公開快照在 `product.family_ids` 提供推導結果。版次的所有權保存在分片的 `owner`，
參見[傳輸契約的擁有者規則](snapshot-transport.md#5-永久-owner-與固定背景-band)。
首頁可沿 `family_ids` 與 `product_family.kind`，取得每區商品發售日；商品型別的原採納規則不變。

官方版次的 `rarity_raw` 保持原值，`rarity_code` 使用以下共用代碼；字典標籤是 JP 卡面標籤（即代碼的大寫）：

| JP 原值 | EN 原值 | 代碼 |
| --- | --- | --- |
| BR | Bronze | `br` |
| SR | Silver | `sr` |
| GR | Gold | `gr` |
| LG | Legendary | `lg` |
| SL | Super Legendary | `sl` |
| GBF | （EN 無此稀有度） | `gbf` |
| UR | Ultimate | `ur` |
| SP | Special | `sp` |
| SSP | Super Special | `ssp` |
| PR | Promo | `pr` |
| - | - | null（`premium=null`） |
| プレミアム | Premium | null（`premium=true`） |

`X・プレミアム`／`X / Premium` 保留 X 的代碼並設 `premium=true`；已辨識的一般標籤設 `premium=false`。
依[詞彙契約 §1、§4.1、§7](../domains/catalog-route-adoption.md)，單獨 Premium 不捏造基礎階級，「-」也不採為稀有度代碼，
兩者 `rarity_code=null`，但不列為未辨識。
未辨識拼法（例如「-・プレミアム」）保持 `rarity_code/premium=null`，私人建置報告逐版次列出原值與原因。
版次列固定分 JP、EN 行，各行依無代碼→BR→SR→GR→LG→SL→GBF→UR→SP→SSP→單獨 premium→PR；
無代碼的排序位置由 `premium` 區分，不另造稀有度代碼。相同階級先一般版再 premium；
同一階級、同一 premium 狀態內，一般編號（卡號連字號後為純數字、`T` 或 `LD` 字首）先於特殊編號
（`SL`、`PR`、`EP`、`SEP`、`UT` 等其他字首），再依卡號自然排序、永久版次 ID 定序。
編號類別僅決定版次列顯示順序，不推導稀有度或版次身分，也不改變卡頁預設版次選取。

PR 卡包（family code `pr`）的官網稀有度標法不一致，快照照原值保存，但 Web 分類與顯示這個卡包的版次時不看
`rarity_code`／`rarity_raw`，只看 `rarity_badge`：有標籤（style 不是 `none`）視為 PR 並按外觀分級；
`none` 或 null 視為沒有稀有度，卡片不顯示稀有度。Web 由同一條規則取得顯示及篩選用的版次稀有度。

Web 的 `rarity` 篩選依上述採用的稀有度代碼歸類。沒有稀有度的 PR 卡包版次歸入 `pr:none`，其他沒有可用代碼的版次歸入 `unrated`。
碎閃版次計入 `premium`。選取「碎閃」時，可再按上述稀有度分類縮小結果。
PR 父項目全選時 URL 寫 `pr`，部分選取時寫 `pr:<style>`（含 `none`、`unknown`）；子項目僅列該地區有資料的外觀。
計數按該地區版次計算，不隨目前文字或其他篩選條件縮減；PR 子項目互斥且完整，加總等於父項目。
`rarity=sp,pr:br,unrated` 同時選取查卡分類為 SP、PR（BR）與無分類的版次。圖牌依卡面外觀顯示。

`printing.rarity_badge` 是與 `rarity_code` 一同載入的可空物件：`null` 表示待確認；
`{style: "none"}` 表示已確認無標籤；其他 style 為 `br / sr / gr / lg / sl / sp / gbf`，
必須帶 `text` 原樣印字（例如 `PR` 或 `BR`）。每版次一筆，雙面標註時一起確認；
不由同名卡、另一地區或卡號前綴推導。採物件讓「無資料」和「無標籤」各自有明確表示，且 style／text 同屬一筆外觀。

稀有度代碼為 `pr` 的版次按卡面標籤外觀歸入 `pr:br / pr:sr / pr:gr / pr:lg / pr:sl / pr:gbf / pr:sp / pr:none`，
PR 卡包以外的外觀為 null 時歸入 `pr:unknown`。早期印 BR 的 PR 仍屬 PR（BR），七種有標籤的子項以 style 大寫顯示。
多選稀有度時為聯集，其他版次條件仍需同一版次滿足。匯出的預設版次照官方代碼選取；Web 的版次排序依採用後的代碼，卡片依卡面標籤外觀顯示。

### 主戰者卡名框篩選

`printing.leader_name_frame` 是 required nullable 欄，值為 `gold`／`white`／null，
非主戰者與未確認版次為 null；位於 printing/bootstrap tuple 尾端。
查卡的牌組位置篩選用 `loc`。選 `leader` 包含全部主戰者，`leader:gold`／`leader:white`
選各卡名框，`leader:unknown` 保留未確認主戰者。卡名框子項只列出目前地區有資料的選項。
`loc=token` 表示同一面的 `special_kinds` 含 `token`，標籤取 `vocabulary(kind=special_kind,code=token)`。
`loc=token:spell` 等子項同時要求 Token 標記及指定類型，不新增 type_code。
同一列的選項取聯集，與 `type`（卡面類型）、職業、稀有度、卡包等不同列的條件取交集。
候選 4.0.0 依 §4 與 snapshot-contract 同步修訂 Schema、golden 與 reader，不另升版。

### 再錄版次

`printing.reprint` 是 required nullable 布林欄，位於 printing/bootstrap tuple 尾端（`leader_name_frame` 之後）：
`true` 表示該版次已登錄為再錄版次，`null` 表示未登錄；沒有 `false`，未登錄不代表已確認不是再錄。
此欄只描述版次本身，與 `printing_product.first_inclusion_state`（商品收錄的首次／再錄）分開，不由卡號前綴推導。
查卡的「不顯示再錄卡」開關在版次層過濾 `reprint=true` 的版次；卡頁仍列出全部版次，「同一張卡只顯示一次」時不作用。
候選 4.0.0 依 §4 與 snapshot-contract 同步修訂 Schema、golden 與 reader，不另升版。

### 2.1 獨立影像清單與 DSL 附件

三個影像集合如下。

| 集合 | 公開欄位 | 鍵與用途（未註明 PK 者以首欄 `id` 為 PK） |
| --- | --- | --- |
| `image_asset` | `id, source_src_raw, source_url?, width?, height?, format?` | PK(id)；來源詳情，沿既有型別；人工母檔的 `source_src_raw` 是母檔 sha256，`source_url` 可為 null |
| `printing_image` | `printing_id, face_id, image_id, publication_state, availability, card_version?, art_version?, variants` | PK(printing_id,face_id)；卡包 media 的當頁顯圖投影 |
| `image_variant` | `image_id, size_key, format, width, height, bytes` | PK(前三欄)；當次輸出的詳情尺寸／大小，不含公開 path、不阻擋首圖 |

publication_state 為 `pending|approved`，availability 為 `available|missing|unfetched`；公開格式只在 printing_image 放狀態，image_asset 不重複。兩個 version 為正安全整數或 null。
variants 是按 size_key 排序唯一的 `ImageDisplayVariant=[size_key:Code,width:UInt,height:UInt]` tuple 陣列，尺寸皆 >0。
approved 且 available 時 card_version／art_version 均非 null、恰有三檔；其他狀態兩者均 null、variants=[]，不得組可用 URL。
每個 display variant 與 image_variant 的尺寸一致；完整 bytes／SHA 由發布器核實，不能只驗 metadata。
同 image_id 被不同版次引用時，各版次的路徑及版本獨立，來源詳情可共用。

卡圖 URL 為 `images/<size>/<int_id>[-f<ordinal>].webp?v=<version>`；ordinal=0 省略後綴，其餘使用永久 face.ordinal，不用陣列位置。
int_id 讀 printing 的永久配號，不能由卡號或號段推 region；image_id 只供來源／詳情 join。
card_s／l 取 card_version，art_s 取 art_version；ID、ordinal、版本皆用無前導零的十進位整數。
query 由 reader 附加，不寫入 File.path；背景資源 URL 與玩家卡片頁路由分開。
版本配發、產製／覆寫及新鮮度規則見 [卡圖衍生檔契約](../images/image-variants.md)。

printing_image 唯一存於 printing.home_set 的 media 分片，取得文字啟動包及一層卡包 metadata 後即可組圖；
image_asset／image_variant 是按需詳情，不再為顯圖預取全域影像表。裝檔與精確依賴見[傳輸契約 §5.4](snapshot-transport.md#54-卡包-media-與-id-圖片)。
普通 img 成功不宣稱端到端 SHA 校驗；歷史圖片 metadata 不保證目前同 key 仍有歷史 bytes。
JSON hash、當前 metadata FK 與來源核可檢查不變；建置／發布計畫仍保存完整輸出 hash 與本機內容定址位置。

DSL 程式包（`dsl-programs`）不是集合；封套及 AST 驗證統一依 [傳輸契約 §3.4](snapshot-transport.md#34-dsl-程式包與版本准入)。
所有 reference（含 JSON 內 ID）由 producer 驗閉包；瀏覽器不全量驗 FK。voice.asset_path 仍是不透明 CDN path；本次只改卡圖，不由卡號推算官方來源網址。

### 2.2 留在建置端與延後項

建置資料庫才有 `source_record`、`printing_face_observation`、`translation_context/use`、`decision/decision_source`、`correction_evidence/application`、所有模板/術語/translation binding/history、ruling review/supersession/template、DSL load/exam/review/source/macro、`card_mechanic/coverage/override`、`digital_text/face/source` 對齊、`restriction_event`、`build_issue`。卡表快照的引用均投影成公開 ID/文字，不殘留指向建置資料庫的 FK。

只保留玩家查閱需要的歷史：face revision、勘誤、QA 歷史、被引用的 CR、裁定有效片段與被替代鏈。完整 CR 當前版與裁定引用的歷史 CR 條文進文字包；未被引用的舊 CR 全文可不出貨。已不用的翻譯/文字單元不出貨，避免累積所有建置歷史。

延後 `event/printing_event`、`signature/printing_signature`、`artist_link/art_post`、`query_alias`、Decklog 外部 ID 格式；不是先做空表出貨。provenance 不是離線文字包，也沒有預設的公開按需稽核包；如未來要開發者除錯另設發行產物，不能偷偷加回玩家快照清單。

### 2.3 卡文版本與依據版本

公開 `face_revision.revision` 沿用[建置端的候選編號](../build/build-db.md#4-文字現行版本與印刷原文)。
序號的範圍是同一快照中的單一卡面與地區。版本引用使用 `face_revision.id`。

各版次的日文／英文原文取該版次官網頁面的 `PrintingFace.observations`，不以共享依據版本覆寫。
單一 available 觀測的 revision 提供該版次卡名、數值、主文與補充段落；同版次多種觀測且無可驗更新順序時列候選，不任取一筆。
missing_effect 表示未知，不能顯示為沒有能力；correction_conflict 不作可信依據。
`printed_*` 與 `printed_text_state` 仍保留既有印刷證據語意，不由觀測填入。

`face.wording` 保留有觀測差異或來源問題的 face-region，各項固定欄位為
`region,state,display,candidates,undated_printing_ids,common_name,classification,method,reason,basis_printing_id,basis_released_on`。
state 固定 pending，表示有比較資料，不表示效果一定未定；完全相同且無問題的 region 省略 wording。
分類 classification 為 same_effect／pending_review／errata／unresolved；method 為 mechanical／ai／manual／none。
reason 是判定或未定原因，AI 判定不等於真人核可。basis_printing_id 與 basis_released_on 只在 same_effect 時非空，
日期依商品證據核對，人工指定日期不明版次或以下空白原文例外時日期可 null。

依據版本依以下規則產生，瀏覽器只消費結果：

1. 同一卡面／地區有非空主文時，空白版次不參與比較，也不能當共享依據；全部空白才維持空白。
   缺來源的 null 不等於空白主文。非空版次通常比較完整日精度發售／首次收錄日；日期不明不參與，也不阻擋。
   precision 繼承、unknown 覆寫及多次收錄的最早日證明依商品契約；不以爬取時間、卡號或 ID 推斷年代。
2. 現行卡文與效果分類分開：只差已識別括號提醒時選沒有提醒者（含 Token 補充段落）；
   只差補充段落有無時選附完整段落者；其他文字差異（包括勘誤）選最新已知發售版次。
   同一偏好下先取最新完整日，再取原樣卡號字典序最小者；詳見[卡文依據契約](../domains/wording-basis.md)。
3. 已知日期候選須有唯一完整觀測；缺來源、身分未定或未解更正衝突仍阻擋新依據。
   人工可指定唯一有效觀測；紀錄綁定全部比較內容的 hash，來源改變即拒絕過期紀錄。
4. 空白與非空主文並存、卻沒有非空版次的完整日期時，比較全部非空主文；同效果才按候選穩定排序選依據，
   `face.current.basis=latest_observed_no_errata`、`basis_released_on=null`，不推斷年代或製造日期。
   其他完全沒有可信日期的差異維持未定。
5. 選定依據寫入 face.current，basis=latest_known_release，供翻譯／DSL／搜尋使用；display 同時指向它、basis=current。
   已採納勘誤或其他有效非空 current 優先；空白 current 在有非空主文時不保留。
   face_wording 的 same_effect／pending_review／errata／unresolved 分類照實保留；取得 current 不等於版次效果相同，
   也不新增「已勘誤」呈現。basis_printing_id／basis_released_on 仍只描述 same_effect 的依據。

candidates 恰列同 printing face 的 `{printing_id,revision_id?}` 觀測並穩定排序；
undated_printing_ids 保存無完整日精度日期的候選身分。兩者皆不以排序暗示年代。
沒有 current 時 display 可以定位 latest_known_release，或用 null／candidates 表示無唯一版本；
這個定位本身不准許共用譯文或啟用 DSL。每個缺 current 的必要卡面仍附 wording_pending 區域 block。

單卡頁總是呈現該版次原文；繁中使用共享依據版本，兩者不同且有譯文時標明「繁中翻譯依據」與版次連結，並另列自己的原文。
沒有採用版本的卡面亦從自己的觀測 revision 取得卡名與數值，不退成只有卡號。
`display_ref` 為所有 current、display 與非 null candidates 的 revision ID 聯集；
這些卡文版本的名稱／數值放入啟動包，效果按需載入。
所有引用在同份快照可達，不能指向私人報告。公開欄序、Schema、Python／TS reader 與合成 golden 同步維護。

無 display 時，`wording.common_name` 是全候選名稱一致的輕量投影 `{name_unit_id, translations}`；其他情況為 null。所有候選都須有非 null revision 且同一名稱單元，不能跳過未知候選。翻譯只保留每個候選都選用的相同 target_lang／translation_id／basis，投影為 `CommonNameTranslation`（field 固定 name，不宣稱某個 revision 已採納）。名稱與翻譯文字閉包隨 face 進基本目錄，不帶候選完整 revision 或正文，也不建立 current／display。共同名稱只有匯出端一處推導，完整 reader 核對同一規則。

候選的輕量名稱與數值隨 display_ref 進啟動包；效果與補充原文仍按需載入，不能因基本目錄已完成就宣稱全文索引完整。

須依 [size-budget](size-budget.md) 量測當次 JP／EN 的完整基本目錄冷載；共用／混區檔整檔計入，候選正文按需增量另報。

判定輸入與建置欄位見[卡文依據契約](../domains/wording-basis.md)。

## 3. 分檔、下載順序與記憶體

穩定 owner 是資料分片規則，與商品收錄分開：card/revision/support 跟 `card.home_set_id`；printing 跟第一次配發的 `printing.home_set_id`；再錄新 printing 到新 owner，舊列不搬。`printing_product` 新關係跟 printing owner，可引用舊 card，不能複製舊 card。QA／CR 依固定 ID bucket；字典按檔局部出貨，JP 來源繁中正文譯文固定放來源 JP owner 家族的共用譯文檔，不依後續 EN 引用搬動。各 family 過大時依已固定 ID bucket 拆子片，快照清單決定檔案；翻譯/勘誤只更動涉及的片。

基本目錄是所選區全部卡片／面、current／觀測候選名稱與可用名稱翻譯、基本數值、卡號定位及基本 facet／字典的完整集合。首頁先顯示，之後背景下載所選 jp／en 基本目錄；整區驗畢且索引完成才開放搜尋。下載中可打字並顯示「資料下載中」，完成後自動搜尋一次，不顯示部分結果。稀有度、異圖與完整印刷資料在基本目錄之後背景補齊；未備妥的進階條件明示載入中，使用時須等完整用途閉包。另一區只在切換或對照時下載；效果全文、Q&A／裁定、商品收錄、引擎支援與歷史按需，不要求首訪三語全量或 PWA 整庫預取。所有連線使用同一政策，不做省流量模式。直接連結單卡可先讀其精確閉包，但不代表整區搜尋 ready。

**下載完成不等於全部常駐 JS heap。** Worker 逐檔解壓、驗證、解析及建立緊湊索引，主執行緒只取必要 view／結果 ID；詳情以 LRU 釋放，不把全庫物件傳回主端。全文搜尋先取得所選區該用途全部效果閉包，再回完整結果，不只掃已載入卡。持久 bytes 與衍生索引均可快取；IndexedDB 依根目錄、manifest hash、reader／normalizer 隔離，不能形成第二真值。儲存被拒時可重建記憶體索引並如實標示可用範圍。

需要完整文字的工具依快照清單逐片讀取 files 中的文字檔及其依賴閉包，再重接同一份快照。依[傳輸契約 §4.2](snapshot-transport.md#42-文字分片閉包)，全部文字檔及其依賴的 hash 皆驗過才標「文字離線備妥」；首訪部分可讀狀態不等於 active 完整離線版。

容量與量法依 [size-budget](size-budget.md)：兩區全部文字分片＋manifest 的 raw 每次報告、明顯成長時檢討；單一版本完整文字閉包（含共享、完整 JP source、counterpart、必要跨區檔、卡號索引、字典及實體重複裝檔）Brotli ≤10 MiB。基本目錄冷載 Brotli 2 MiB 為分界；基本目錄容器整檔 raw ≤2 MiB，詳情與其他資料檔 ≤512 KiB。手機目標是 main＋Worker 穩態合計 ≤48 MiB、更新峰值 ≤80 MiB、主線程單段 ≤50 ms、所選整區基本目錄完整解析累計 ≤1 秒；對象與量法以容量文件為準。這些是設計／發布效能驗收要求，Python reader 依實際 bytes、hash、欄序及閉包驗證，瀏覽器依 bytes、hash 與版本能力判准入，不用預算數字拒收合法快照。

### 3.1 欄位主儲存與載入用途

§2 表列的文字集合構成完整**邏輯讀取視圖**。傳輸以同一 table 的固定欄位分割（fragment）分成啟動包（bootstrap）和詳情分片（detail），跨表 FK 保留永久 ID；同表詳情分片不重複永久 PK，而以片內 `row_index` 指向啟動包列（printing.faces 用 `face_ordinal`），同 ID 的必要字典副本須完整同值。下表記錄 N0 已接線的完整欄位分割；基本目錄重新裝檔不把此表所有 bootstrap 欄位當成必載。「其餘」精確指 §2 白名單扣去該列啟動包欄，非任意省欄。

| 邏輯集合/列範圍 | 啟動包唯一儲存欄位 | 詳情分片唯一儲存欄位 |
| ----------------------------------------------------------------------- | ---------------------------------------------------------------------------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------- |
| card、face、`product_family`、product、`printing_product`、`identity_change` | 全部欄位 | 無資料列，不發僅 PK 的空殼 |
| `printing` | id 及除 faces 外全部欄位；faces 的裝飾欄位分割為 `face_id/art_id/frame_code/signed/embellishment_state/stamps` | id；faces 的文字欄位分割為 `face_id/printed_name_unit_id/printed_effect_unit_id/flavor_unit_id/printed_text_state/observations/sections/translations/corrections` |
| `face_revision`：§2.3 display_ref 的現行／觀測候選列 | `id/face_id/region/name_unit_id/class_code/type_code/cost/attack/defense/traits/titles/special_kinds`；translations 中 field=name 的列 | id＋其餘白名單欄；translations 僅非 name 列 |
| `face_revision`：display_ref 外的歷史列 | 無；以 §2.3 的 `display_ref` 區分，不另出貨集合 | history 的完整列，按需載入（不是現行／候選複本） |
| `card_engine_support`、`mechanic_projection`、`card_mechanic_coverage` | 全部欄位；status/reasons 不複製進 `card_facet` | 無 |
| `rules_name`、`face_rules_name` | 無 | 全部原欄位，global detail |
| `rules_profile`、restriction、vocabulary、`search_alias`、keyword、stamp | 全部欄位 | 無 |
| `text_unit` | 現行／暫顯名字、可用名字翻譯與 facet 字典引用的 ID 閉包，隨各 catalog 局部出貨 | 隨使用它的 detail／print-detail／history／product 局部出貨；自身所選共用譯文閉包已供應者不重出；同 ID 副本完整同值 |
| `translation` | 現行／暫顯 name 與 facet labels 使用的翻譯列，隨各 catalog 局部出貨 | 按檔局部出貨；JP 來源繁中正文譯文固定放來源 JP 家族的共用譯文檔；同 ID 副本完整同值 |
| `annotation_set`、`annotation_concept` | 可見名字／名稱翻譯／facet 必要的 annotation_set 隨各 catalog 局部出貨；annotation_concept 全部固定在共用 catalog | annotation_set 隨局部或共用譯文字典出貨；正文按需，全部文字檔合計含全部引用 |
| `field_annotation` | 隨原文欄位；display name／字典／商品等 | 隨 effect／printing／QA／CR 等；非 display revision 的用途在 history，詳[位置分片](public-annotation.md#5-分片閉包與消費表) |
| 其餘文字集合 | 無 | 完整白名單列 |

`rules_name`／`face_rules_name` 的全部欄位唯一存於 global detail，依 [傳輸契約 §5.1](snapshot-transport.md#51-固定配置) 定位。兩表的 PK、欄序、型別及邏輯參照不變，也沒有 row_index/base。名稱搜尋與一般 facet 仍用 current／display 的名稱閉包；同名規則／構築功能按需取兩表，未完成須標「規則資料載入中／未備妥」，不能當作沒有同名限制或完整合法性。商品收錄、完整 printing 裝飾與 support 可背景／按需；保留其完整欄位與邏輯參照。

表中 `id/face_id` 是 join 後欄名；詳情分片傳輸以 `row_index/face_ordinal` 取代這些重複鍵。`row_index` 是該啟動包欄位分割已排序 rows 的位置，不是永久 ID；快照清單 dependencies 必釘精確啟動包 key/hash，錯版本/越界/同 ordinal 重複皆拒絕。當啟動包排序改變，相關詳情分片必重建，不能沿用舊 `row_index`；這會增加更新片數，是省去複本鍵的明示取捨。display_ref 外的 `face_revision`使用獨立的 history 分片與完整列，不混在現行／暫顯詳情分片的 columns。欄位分割的 columns/type 白名單由 format 固定，files.role 指下載類別，與欄位 partition 解耦，`row_counts` 按欄位分割實際列數計；producer 另外驗 join 後邏輯主鍵唯一、必填欄齊與無欄位重複。printing.faces 兩片以 `(printing.id,face_id)` 一對一合併；translation 子陣列按 `field/ordinal/target_lang` 合併且不重複。永久 owner 與固定背景 band 穩定，不因分片切換改永久 ID；字典選用狀態變更可更新實際依賴它的檔案。

`card_facet/printing_facet/rules_facet` 只是 reader 建出的索引視圖，**不出貨三份 facet 列**。職業/作品/種類/數值/類型從現行 `face_revision`；無 current 的卡面依 §2.3 用各版次自己的觀測 revision，同版次沒有唯一觀測時不任取其中一筆，只用全部候選一致的值或保持未定，不因此隱藏卡片；稀有度/標誌/圖從 printing 與裝飾片；三語名字從 name 的 `FieldTranslation→translation→text_unit`，缺譯 state=missing 並回原文；引擎五態按 `Support/region_blocks` 推導。Q&A/errata 的存在與否用快照清單的稀疏 card ID 摘要 `qa_card_ids` 與依地區分組的 `errata_card_ids`，加 `source_windows` 覆蓋判 present/absent/unknown，無閉包不能假 absent。這兩項是唯一額外 facet 摘要，容量另量。`rules_facet` 從已下載 rules/profile/restriction 與指定日期計算，不存第二份每卡/賽制摘要；也不能把單卡摘要當整副牌合法性。

依使用者 2026-09-30 的規格變更（build-db §15），卡包（`set=`）facet 由已登錄的 `printing.home_set_id` 建立，以 `product_family.code` 為篩選值，並限定 `printing.region` 為全站目前選定的版本（`jp`／`en`），兩區結果不混。合併卡片顯示也只使用命中的版次；`card.home_set_id` 不代替這項篩選。商品與收錄（`product`／`printing_product`）供單卡頁補充資訊與連結，不作卡包（`set=`）facet，也不由卡號前綴推斷商品收錄。初收錄（首次／再錄）是獨立 facet，可依收錄資料建立；資料缺少或狀態未知時標示 coverage，不因此隱藏卡片（build-db §15 的協調者決定）。

基本目錄完成表示所選區的名稱／卡號／基本 facet 可完整搜尋，並不表示稀有度／異圖、機制、Q&A／勘誤、效果全文與規則資料全部就緒。非 display 候選的進階用途按需且明示未備妥；不得回部分卡片結果。reader 建完索引後丟棄原始 tuple／解碼字串，保留 TypedArray、唯一字串池與緊湊欄式 store；view 只持 ID／ordinal。基本文字就緒、日文依據／標註未備妥、完整檢視缺來源依[公開 annotation §4.1](public-annotation.md#41-三種就緒狀態與部分-reader)。

`complete_mode=include/exclude` 先在快照清單 keyword universe U 解碼 complete；`partial_mode` 再於 `U\complete` 解碼 partial。各集合選較短的正集/補集，同長選 include，列表長度不得超過其基底一半；兩集合解碼後互斥。`complete_all=true` 時 mode 皆 include、列表皆空。未知=`U\(complete∪partial)`，不因壓縮改成 absent。這個編碼也需 column-partition-v1 reader 能力，不能讓舊 reader 把補集當正集。

快照清單必填 `data_as_of: Date`，取輸入 recipe 宣告的資料基準日，與 `published_at` 發布時間分開。它不是單卡最後修改日或來源核對的「知識截至」，不保證該日前所有來源完整收錄；完整性仍依 source_windows 等證據判斷。此日期只在 manifest，不進 config或資料分片；單純改日期不改這些檔案的 bytes。

## 4. 更新、相容性與離線

比前一快照清單的檔 hash，重用未變片；新片在 staging 驗完完整 required 閉包後原子切 active。失敗/中止/空間不足保留舊完整 active，首訪失敗不稱離線備妥。更新時不把新舊兩版全解析到 heap；磁碟峰值另算本機 active＋更新 staging 新片，CacheStorage 容量失敗須有可恢復訊息。

row delta 延後，以替換不可變 JSON 分片更新。未知 format／規則 enum／能力不能默默忽略；只在 current／previous 或本機完整 active 中找相容者，無相容版則提示更新 reader，不從全歷史索引搜尋。保留本機舊資料時明示時效，合法性 unknown，自動對戰拒絕不支援能力。對局重播與歷史牌組還原留待另訂，不要求公開快照或 WebP 永久可取回。

card images 依完整 URL（含 v）快取或供已選牌組離線使用；啟用新版時改用新版 v，不回退舊圖，下載失敗明示 placeholder。尚未連線取得新版者明示資料時效，不宣稱圖片最新；看過不等於所有圖片離線備妥；雙面兩張皆列，追加區只抓玩家實選。音檔與圖片各自狀態，不影響文字完成判定。不預抓隱藏對手的卡，也不把未實作提示洩漏其牌組。

身分修復的永久 printing／int_id、卡片入口舊 URL 與 split 玩家選擇，沿 build-db §13／§15；快照保留僅依下述 §4.1，
建置端的追加封套與公開事件映射另見 [身分修復契約 §6](../domains/identity-repair.md#6-公開事件墓碑與路由)。
§2 表格的 identity_change 列是現行公開形狀；實作撤回時在原欄序尾端
追加 reverts_id，identity_change 新增 kind=revert 與 required nullable reverts_id，
一般事件填 null，撤回列指原公開事件並保留原 old/new／printing 欄位，不代表反向邊。
reader 先移除被指名的有效事件再解析修復圖；原事件與撤回事件皆保留，不改舊快照。
format `4.0.0` 仍為候選時，依 [機器契約的候選期規則](snapshot-contract.md) 在候選內同步修訂
Schema、欄序、golden 與 reader，不要求額外升版；正式凍結後才至少升 minor、加入
`identity-revert-v1` capability。未支援的 reader 依 §4 只選 current／previous 或本機 active 的相容版，否則提示更新。
不將 decision、完整移轉清單或逐列稽核 hash 出貨。

### 4.1 發布窗口、圖片新鮮度與回收

公開 CDN 的卡表快照只保留**最新版（current）及其直接前一發布版（previous）**，previous 僅供更新過渡。首次發布 previous 為 null。每一保留版本的清單、文字／其他分片、config、影像 metadata、programs、changes 及所列壓縮表示，均保留其必要 JSON／檔案閉包；共同內容依 hash 去重。清單及內容定址 JSON 一經寫入不可覆寫，但輪替出保留窗口後可依引用集合回收。「內容不可變」不表示「永久保存」。

**卡圖 WebP 僅提供當前圖片，不保存歷史圖片版本。** previous 或更舊 metadata 中的圖片引用不使舊 WebP 成為必留資產；其 image hash／bytes 不構成永遠可取得同一圖片的承諾。圖片產製、來源核可、格式／尺寸／內容檢查仍在發布前驗證。新版快照須提供足以選取新圖片的版本 token 或新 path；client 啟用新版後，瀏覽器／CDN／SW 不得以舊版本圖片作快取回退。未完成下載顯示載入狀態，失敗明示，不以舊圖充作新版圖。

版本入口是可更新的 current／previous 發布索引，revision 單調增加，不維護 append-only 全歷史 pages 或每代索引的公開歸檔。每個 entry 指向不可變 manifest 的 path／hash，並提供格式與所需能力等准入資訊。data_version 不重用，同一版號不可改指另一份 manifest；上傳只能對照遠端 current／previous，不保存更早的歷史。索引必在新版所需內容及圖片新鮮度驗證完成後，以條件寫入原子切換；索引不得設為 immutable 快取。
revision 的遞增與 entry／manifest 一致性由發布端產生並保證；瀏覽器另做不需逐列掃描的索引核對，不符即載入失敗，更新時保留舊 active。snapshot client 在同一工作階段內拒絕 revision 倒退及同 revision 的索引內容改變；client 與搜尋 Worker 都拒絕 current／previous 的 data_version 相同或 published_at 倒序，以及所選 entry 的 data_version、published_at、format_version、required_capabilities、engine_support_target 與其 manifest（或本機沿用紀錄）不一致。這些只擋得住工作階段內的回退與 index／manifest 不同步；首次載入就拿到整份自洽的舊索引時，內容雜湊與上述核對都無法察覺，索引仍以 no-cache 取得。

客戶端由 current 更新；若其本機版本恰為 previous，可使用對應 changes 摘要及未變 hash 重用分片。落後多版、所需舊片已回收或缺少相容前版時，直接取得 current 的完整所需閉包，不要求補齊歷史鏈；未知格式／能力時提示更新 reader，不猜讀。previous 是有限的過渡退路，不保證永遠有可供舊 reader 下載的相容版本。裝置已有的完整快照可在更新失敗時保留為本機 active 並明示時效，但不使伺服器延長歷史保留。

新版本提交成功後，回收不再被 current／previous 引用的公開 snapshot 產物；卡圖回收只依**當前圖片集合**判斷。回收在每批刪除前重讀索引，每批上限 100 個物件，索引變動即停止；卡圖先提交移除候選的盤點紀錄，再批次刪除。不在上傳進行中回收，因尚未進索引的新檔會被當成未引用。中斷後重跑相同回收指令即可，剩餘候選會再被列出；批次回應含刪除錯誤時停止並回報失敗數量，檢查後重跑。候選數及每批完成進度以純文字寫入 stderr，stdout 只輸出最後的 JSON；乾跑僅回報候選數進度。中斷留下的未發布檔案可清理後重傳，不列為第三個保留版本。失敗不得把半套新版宣告為 current。

本階段不承諾任意歷史 data_version 的重新下載、對局重播或舊牌組載入當年卡表。相關能力待實際開發時另訂保留／匯入方式，不以此限制當前發布策略。永久 ID／int_id、必要路由 alias、authored 採納及凍結來源歸檔仍依各自契約，不因公開 snapshot 回收而改寫或刪除。

索引入口為 `snapshots/versions/index.json`，形狀恰為
`{index_format:2,revision:UInt,current:Entry,previous:Entry|null}`。
Entry 恰含 `data_version,published_at,format_version,required_capabilities,manifest_path,manifest_sha256,engine_support_target`，型別沿 manifest；
manifest_path 為 `snapshots/manifests/<64hex>.json`，manifest_sha256 為其 canonical bytes 的 Hash。
payload 沿 `snapshots/blobs/<64hex>.json` 及 `.br`；兩版共用 blob 只存一次。
revision 是正安全整數，current／previous 的 data_version 不同，previous 恰為直接前一發布版；首版為 null。
卡圖版本號由匯出端的高水位整數配發，失敗的匯出也消耗號碼，不得重用；不另保存發布收據或首次事件收據。
reader 只從 current、previous 或本機已驗完整 active 選相容者；index_format 不支援時提示更新，不能猜讀。

changes 是相鄰發布摘要，不是重建鏈。previous manifest 引用的 changes blob 仍保留，
但其 from_data_version 只是批次識別，可指向已回收版本，不遞迴保留第三版。
慢 client 遇到已回收分片須重讀索引並更新；不以無限延長保留期維持過時下載。
本機引擎的確定性重播與來源重算仍可保留，均不構成公開歷史資料下載承諾。
決策理由見 [ADR-0013](../../adr/0013-snapshot-retention.md)。

### 4.2 預覽快照

預覽快照是正式匯出器產生、與卡表快照同格式的開發產物；僅供非公開開發，不發布給使用者。匯出器的公開根由 `--preview-dir` 或 `SVE_EXPORT_DIR` 指定；web dev server 以 `SVE_EXPORT_DIR` 掛載 `/cdn`（未設定時為合成 fixture），另以 `SVE_PREVIEW_DIR` 掛載 `/cdn-preview`。reader 須明確選擇資料根，預覽與正式版的 IndexedDB／Cache namespace 分開。

預覽 `data_version` 使用 §1 定義的 `preview-` 命名空間，不屬於正式發布版號；匯出只寫隔離根的 `snapshots/preview/current.json`，不改正式 active，也不提供永久分享碼、公開 URL 或回放 pin 的相容保證。`sve-publish snapshot upload` 可把預覽上傳到開發桶，在該桶的 `snapshots/versions/index.json` 以 `preview-` 版號寫入 current／previous entry，Entry 形狀與正式相同；這是開發 entry，不是正式發布。正式發布須重新建置並通過完整發布閘門，不能直接將預覽升為正式版。

建置參數、隔離檢查與前端接線見 [preview 建置與前端接線](preview-handoff.md)。

預覽仍須驗已啟用能力、JSON Schema、公開引用閉包、分片 join、hash／counts，並提供容量與排除清單、尚未通過的正式閘門報告。來源覆蓋不足維持未知語意；`source_windows` 只用 §8 的 complete／partial 或空窗口，不因集合為空就宣稱 absent 或合法。已知且適用的更正仍須套用；真正不相容的勘誤／來源更正衝突仍按既有閘門隔離受影響結果並列原因。純觀測表記差異／順序未定依 §2.3 顯示，不因沒有 current 排除整卡；診斷排除集合不是發布閘門。

## 5. 語言矩陣與取用

來源方向依 **2026-10-10 的日文唯一來源決定**（[#495](https://github.com/gbaian10/sve-kit/issues/495)）：
已確認同卡同面且來源有效即以 JP 翻譯，已知日英差異不改取 EN。
具體選用責任依[翻譯契約](../domains/translation-contract.md)；新版公開 basis／呈現與版本依[公開 annotation](public-annotation.md)。有效 selection／直接 owner 引用通過來源、context、語言與 owner 檢查即可出貨，machine 或低信心不排除；只有實際 FieldTranslation 引用的譯文及原文閉包出貨，未選候選與內部清冊不出貨。

機器與非官方來源仍須清楚標示；繁中可用「非官方翻譯」、機器另標「機器翻譯・非官方」，審過不改 origin。來源標示與 low_confidence 的「待校對」各自獨立；jp_source 明示「日文依據」，不能用顯示狀態抵銷規則核對；不把未核對譯文改成 aligned，也不放行對戰自動能力。合法低信心選用仍計 translated，沒有選用才標缺譯並回原文；來源失效或錯誤引用不得用低信心替代拒絕。

卡面 region 決定卡圖/原文；UI 語言決定翻譯列。指定 printing 不被語言切換偷偷換圖。官方 counterpart 只用已人工確認 card/face 且完成語義核對、無相關 divergence 的版本；否則用該原文的 project/machine 譯文或原文回退。官英到齊且核對通過才自動優先，當前譯文依有效來源、參數及選用資料重建，不使用舊翻譯收據或審核狀態作發布過濾；繁中來源與段落選用依翻譯契約 §7.2，取完整 JP 效果且不按 EN ordinal 拼接。區域規則與官方 counterpart 的資格另依 §7.1。

| UI | JP 卡面 | EN 卡面 |
| --- | --- | --- |
| zh-Hant | 日文＋繁中，缺翻譯留日文並標示 | 英文＋完整 JP 繁中（標日文依據），缺翻譯留英文並標示 |
| `ja` | 日文 | 英文＋適用官方日文/譯文，缺則留英文 |
| `en` | 日文＋適用官方英文，否則有效本站譯文/機翻，缺則留日文 | 英文 |

日/英 UI 不回退繁中。原文無翻譯列時仍取 field_annotation；JP 繁中與原文對照依 JP source 取位置，EN 原文只用 EN 的集合；不按 EN ordinal 拼接，也不套 JP offsets。`language.fallback_order` 只供 vocabulary/keyword 等介面詞彙。原文該區也缺時可顯示另一已確認區原文但明說，不自造英版 printing。printed 模式只用該印刷文字版本的 FieldTranslation，不拿 current 譯文冒充印刷翻譯；derived 狀態必標推定，unknown 仍可讀 current。逐欄 origin/authority 顯示，卡名官方數位譯名不把整段繁中效果變官方。

## 6. 未實作頁消費契約

前端從 support＋快照清單 target 即可列出未寫/草稿/已審/引擎通過/載入拒絕，**不需下載 AST 或 load 報告**。版本顯示為「此快照驗證的引擎版本」，target null 則「尚未指定引擎」。region override/block 的取用順序見 §2；missing row、未知 status、target 不符均視為未知與手動，不能誤算支援。

建牌提示計不同 card 數＋實際張數，不重複計雙面或版次；與禁限獨立。沙盒執行期再次載入檢查，與 metadata 不一致時實際拒絕優先，該局手動並報診斷，不改寫公開快照。/cards/unimplemented 是保留路由；篩選 reason/status 走同一 canonical q。

## 7. 發布閘門與變動報告

除了建置資料庫完整性，卡表快照需驗：所有表與內嵌 reference 有公開目標；§2 表列的文字集合與 3 個影像集合逐欄白名單；current/translation 選用/region blocks 完整；每卡 support 恰一列；所有非 passed 有原因；passed 的建置資料庫證據吻合；分片重接與公開邏輯投影等價；bytes/hash/count/依賴 closure 正確；無來源本機路徑、DSL 候選 YAML、逐列稽核 hash。

changes 是內容定址的公開摘要 `{format_version,from_data_version,to_data_version,added,modified,retired,errata,new_qa_versions,identity_changes,coverage_changes,support_changes}`，元素型別與複合主鍵表示見 [傳輸契約 §7](snapshot-transport.md#7-changes-元素)；建置待辦與原報告留建置資料庫。只是抓取時間/ETag 改變而內容相同不列修改。引擎版本/政策變化即使卡文不動仍發布新 `support/data_version`。

驗收反例：英文翻譯變更只改相關文字/owner、support 不憑翻譯改；sections/數值改則 source bundle stale；AST 改參數使舊考題失效；同題最新 fail 降級；同 hash 模板 ID 不准覆寫內容；有 img src 無 blob 可 unfetched；英文宣布但沒對照顯示 announced/unmapped；新未實作卡有文字與 `missing_dsl`，不阻止卡表先上線。

## 8. 投影的補充約束

`RegionView.availability_override_as_of` 只在無發行證據且已確認的 availability override 實際生效時保留該覆寫的查核日期；released／unknown 一律為 null。發行證據優先於覆寫；此欄不是資料截至日，`mapping_as_of` 等證據日期保留原義。

`RegionView.mapping_state`：unmapped 沒有對照候選；pending 已有未採納候選；confirmed 與另一區所有面已核對歸同 card；`confirmed_none` 指在 `mapping_scope/mapping_as_of` 的已核查範圍確認無對應（不是永遠不會發行）。目前不產 `not_applicable`，未知不能假造不適用。release 與 mapping 正交。RegionView.region 表示正在看的區域，mapping 是該區卡向另一區的對應，`confirmed_none` 的 `review.target_region` 必為另一區；查核日期/範圍隨 view 帶出。跨區正對應仍只靠 `printing.card_id`；`region_mapping_review` 只存 pending/無對應的證據，不能另建第二張對應表。EN-only 有已採納 `confirmed_none` 及新鮮 `en_override` 時可 `engine_passed`，不因不存在 JP 而加 block；其餘尚未核對仍 block。

art.regions 由實際 `printing_face→printing.region` 唯一推導，`[en]` 顯示「目前收錄僅英版插畫」，不宣稱永不出日版。BP18-SP01 與 BP18-SP01EN 雖去尾碼相同仍是不同卡；Vania 必經人工連到 ヴァンピィ 的 card/face。精確 EN 原卡號保留，不能拿猜測後綴當已確認證據。

`printing.int_id` 所有出貨列必填，發布後永久不改；依地區分段配發（[authored-layout.md](../domains/authored-layout.md) §3.2），但號段只是配號容量安排，地區一律讀 `printing.region`，不從號碼推算；解碼時一律查表取得版次，查無對應（含保留或未分配號段）即依下述未知 int 處理。`catalog_state/card_no_state/identity_state` 是獨立軸。`review_level=unreviewed/model_reviewed/sampled/confirmed`，由適用的 decision 推導，官方直抓未另審為 unreviewed，不把官方來源當人工確認。unlisted 才出已審可公開 `reference_urls`（至少一個，基本 EP／SEP 例外為空）；official 為 []，一般來源圖網址另在影像清單。信心 `listing_confidence` 不等於 `review_level`。暫定或無卡號的版次用 `/cards/_provisional/{int_id}`；官方 raw `card_no` 用 exact route；兩者改號 alias 分 namespace。非官方圖依 [build-db.md](../build/build-db.md) §17 採 `mirror_reviewed`，人工版次母檔的逐張核可依 [manual-printings §6](../domains/manual-printings.md#6-卡圖)；卡表快照 printing_image 的 `publication_state` 為 pending/approved，待確認不能出 variant/path；來源 URL 保留在 image_asset。建牌准入採 `regional_decklog`：依 printing.region 與 `decklog_available` 判斷，provisional 卡號/身分不擋加入、分享或匯出。verified 必有 `decklog_source_url` 與 `decklog_checked_on`；unverified 的日期為 null，available 依 `catalog_state=official` 預設 true，unlisted 預設 false，來源 URL 可空且 UI 明示未查證。建置資料庫的來源 FK 投影成可公開來源網址，不出完整稽核紀錄。Decklog 證據覆蓋預設，日英不得互相套用。這四欄屬 printing 頂層啟動包主儲存，詳情分片不重複，邏輯欄位白名單必填 Bool 與 verification，nullable 來源/日期依上述約束。

官方資料庫未收錄的人工版次沿 [manual-printings-v1](../domains/manual-printings.md#7-建置與匯出)：版次掛在 registry 既有的 EP／SEP card／face 下，`card_no_state=none` 時 `card_no=""`，`printed_code` 是卡面印字、`manual_name_unit_id` 是人工卡名的 text_unit、`manual_type_code` 是人工種類 ep／sep，`manual_available_on`／`manual_date_precision` 為發放日期與精度（上述五欄可為 null，官方版次均為 null），印刷原文狀態 unknown，不以人工名稱造官方文字或 current。人工版次的面沒有觀測，不參與表記比較，該面的 current 與 wording 照官方版次決定；`reference_urls` 可為空只限基本 EP／SEP。官方 PR（含 PR-442）照常顯示卡文。

舊碼照常解碼，既有牌組照常開啟保留原 `int_id`/數量/區域/位置；目前 unavailable 顯示 `decklog_unavailable` 警告與可用同地區同名版次替換建議，不能自動換卡/丟行。所有區域禁止新加入 unavailable 版次；新的分享碼與任何牌組匯出拒絕整次操作，舊解碼及本機牌組開啟/編輯不受此拒絕。未知 int 顯示 `needs_update` 並保留，不能猜版次後輸出。反向恢復可用即可再加入/分享/匯出；其他牌組合法性另驗。永久 `int_id` 不因此移除。

卡表快照的 `printing_product.available_on/date_precision/date_raw` 分別映射建置資料庫的 `first_available_on/first_available_precision/first_available_raw`（都是覆寫值，不重複有效日期），有效日由例外否則 product 求得；`inclusion_kind` 與 note 直接投影。`product.date_precision=day/month/year/unknown`；day 才有 `released_on`，月年保持 `date_raw`；`printing_product.date_precision=null` 代表沒有例外、沿用 product 日期，unknown 表示確有例外但日期不明。不得用 1 號/1 月補日期或假稱初收錄。`inclusion_kind` 含 `qr_redemption`；`serial_total` 已知必 >0，null 是未查，不記持有人第 n 號。

manifest 的可選 `qa_card_index` 提供每地區 card_id → 現行 qa_version ID 清單，依官方編號排序；只列有關聯的卡片。涵蓋範圍與截至日期沿同份 `source_windows`，不能由索引空集合推定沒有官方 Q&A；完整窗口與重疊 partial 的判斷及格式見[傳輸契約 §6](snapshot-transport.md#6-覆蓋與-qaerrata-摘要)。

`source_windows` 是 `[{kind:errata/qa/cardlist/cr,region,scope_key,from_date,until_date?,as_of,state:complete/partial,source_url}]`，由建置資料庫的 `source_coverage` 投影；`scope_key` 採 `region:*` 或 `product:<id>` 白名單。complete 只證明已抓完指定官方範圍截至 `as_of`，until=null 不涵蓋未來。印刷推導需期間涵蓋該 printing 可能勘誤期間，且有頁面未被回寫的核對，不因來源覆蓋存在就自動 verified。

`manifest.mechanic_universe_id` 是本次 keyword 的 canonical 集合（id、kind、`definition_unit_id`、actions）的 hash，含規則定義/動作變化；coverage.mechanics 為 `[{region,scope,total_cards,any_annotated_cards,fully_annotated_cards,unknown_cards,eligibility,by_keyword:[{keyword_id,complete_cards}]}]`。eligibility 固定 `all_non_retired_cards_in_region`（含 provisional，未可判者列 unknown），不以牌組政策偷偷改分母。`any_annotated_cards` 是有 fresh 標籤或 partial/complete 查核的去重卡數；`unknown_cards=total`−any；fully≤any≤total。`by_keyword` 不展開 card×keyword，最多 keyword 數筆。EN blocks 的卡不算 full，共用新鮮且可適用才算已查。

卡表快照的 `translation.source_unit_id` 由建置資料庫的 `translation.context_id→translation_context.source_unit_id` 投影；context/owner bindings 不出貨。不同 context 選出的 translation.id 可以指相同 `source_unit`，但 FieldTranslation 明確指定所用 translation，不全域依 `source_unit` 找唯一譯文。`stamp.series_code` 指 `vocabulary(kind=stamp_series)`；`search_alias.kind=stamp` 指單一 stamp.code，`kind=stamp_series` 指系列 vocabulary.code。

FieldTranslation 的逐 owner 來源檢查依[翻譯契約 §7.2](../domains/translation-contract.md#72-逐-owner-的顯示選用)。
JP 依據不要求 aligned、不偽造 EN 欄位擁有 JP 原文字串；官方 counterpart 仍須自己的 fresh 核對與適用資格。
逐 owner 的公開鍵、欄位、模式與 text identity 依[公開 annotation §2.3／§4](public-annotation.md#23-owner-與原文定位)：
face_revision 的 name/effect/section 綁精確 revision；printing_face 的 name/effect/flavor/section 綁自己的 printed 文字，
不借 current；QA 的 question/answer、CR 的 effect、商品／vocabulary 的 label、keyword 的 label/effect/action_label
都使用自身來源。只有卡片的 EN receiver 可用 jp_source，且 source 必為同種 owner、已確認同卡同面的有效 JP。
EN effect 固定取完整 JP effect，jp_source 不產 section 列；官方 counterpart 另驗自己的雙端精確用途。
P 驗 freshness／來源證據，Python reader 驗公開引用與矛盾，Web 按已驗資料取用；不出貨 dependency、來源 FK 或採納過程資料。

Spelling 與 RulingHint 的參數宣告、值域及拼法驗證依 [傳輸契約 §3.2](snapshot-transport.md#32-公開參數宣告)。`{Q}` 先登錄 literal、原樣文字顯示與複製，語意未查明前不賦予機制/引擎含義。文字 roundtrip 不以語意猜測為前提。

不再公開的圖片 variants 為空。舊快照不可變，已下載舊副本不保證立即移除；current 提交後按 §4.1 清理不再使用的卡圖 key；不因 previous metadata 引用而保留舊 WebP。`route_override` 僅作用於 official namespace，provisional 路由禁止覆寫。

**使用者 2026-10-01 核可（身分修復投影）**：identity_state=retired 的墓碑 card 與原 faces
只供 identity_change／歷史引用閉包，不進一般卡表、搜尋、卡包或插畫／繪師瀏覽；support 仍有 required
列但沒有自動能力。有效 printing_face 沒有引用的歷史 art 不進公開 art，對應 art_artist 不投影成 art.artists，
僅被排除 art 引用的 artist 不出貨；仍被現行 art 引用的 artist 保留。
公開 baseline 與其他引用依白名單留 null／省去相應列，不能指向被排除 art。
判定 uses 僅看此次地區投影的現行 printing_face，不把建置歷史或墓碑當現行用途。
同圖修復後的新 art 可展示，舊 art 留建置歷史；保留窗口內舊快照 JSON 不回寫，輪替後可回收，不保證舊圖片閉包。

### 卡片頁補充資料的離線投影

雙區離線候選 recipe 明確釘 JP／EN 卡片與更正證據圖片批次，重用同一套身分、文字及商品匯入，再加入卡片頁內 Q&A／相關卡；原 JP preview recipe 仍禁止未請求的補充資料。Q&A 依 `(region, official_number)` 分隔，去重保留所有卡片關聯及私有來源用途。卡片頁沒有 Q&A 或只有勘誤引用，不表示該類來源已完整；`source_windows` 與禁限覆蓋仍未知。

`Decisions.supplemental_restrictions` 由 `require_card_extras_ready` 的已驗 DB 結果提供；公開 `card_engine_support.region_blocks` 合併 `errata_current_pending`／`source_printing_missing` 與既有原因。尚未接入正式公告證據時另加 `errata_source_missing`；已接入公告但文字未核對則保留 `errata_current_pending`，兩者不表示封存庫是否已有 raw。限制以卡片／區域阻止自動操作，即使仍有舊 current 也成立；不刪卡、面、路由、已採納版次或預設候選。受影響面與精確來源缺口在私有報告，不公開 issue／decision／來源 hash。

勘誤巢狀 `versions[].changes[]` 的 `before`／`after` 是公告提供的逐欄位變更片段，消費端須明示是片段，不補全文或還原舊版次印刷文字。保留同一卡全部已知公告；`announced_on` 為 null 時省略日期，不能拿抓取／生效時間代填。只有引用時保留能力限制，不造空公告，也不將其列入正式 `errata_card_ids`。

逐區 reskin 在實際來源、current 與人工證據入庫後重新計算，透過 `Decisions.related_regions` 發布。只有一區成立時只公開該區關係，不繼承 DSL 或建牌身分。本離線入口只輸出勘誤待核對限制，沒有確認或解除接點；確認契約與核對結果另行接入，不建立新的 current 採納。

### Standard 構築資料與固定引用的實作邊界

[construction-adoption-v1](../domains/construction-adoption.md) 定義首批 JP／EN Standard 的來源、兩模型核對採納與後續必要 CR 引用，不承諾整副牌合法性。首發先上禁限資料，CR 條文引用等 #48；其間 cr_version_id／construction_rules_ref 可為 null，固定 ref 尚未兌現，介面如實標示。已知限制可查，partial／未知日期或 evaluator 未支援 ref 時仍 unknown；不因入口沒公告連結而推無禁限。CR context_key、profile revision／restriction source_urls、coverage as_of、config.construction_refs 只在該契約列為待實作方案，本次不改公開表格／欄序。後續須與機器 Schema／types／reader、格式版本／capability 協商同步，才可宣稱出貨支援。

## 9. 同名規則瀏覽

[數位名字政策](../domains/digital-name-policy.md) 的 same_name 卡層瀏覽使用
[傳輸契約 §5.4](snapshot-transport.md#54-卡包-media-與-id-圖片) 的 4.0.0 配置，版本與必要能力依公開 annotation §1。
公開欄序與引用閉包依 §2，relation 白名單、typed projector、Schema 與 reader 同步驗證。
不另設中間格式或相容 reader。

same_name 的公開欄位仍依 §2 的 digital_link 欄序：
`card_id, face_id, digital_card_id, digital_phase, relation, effect_similarity, review_level`。
face_id／digital_phase 皆 null、effect_similarity=null、review_level=unreviewed；
它是一張實體卡到一個數位 game／official_id 的卡層連結，不展開面×phase。
匯出與上傳前的 Python reader 必須拒絕 same_name 帶非 null 面／phase、效果相似度或非 unreviewed 的列。
規則連結沒有真人決定，不能經全域 Source.review 投成人工確認；其他 relation 的 review 映射不變。
畫面標「同名規則視為同卡，未逐筆確認」，不能拿它供官方取名、同概念、效果等義、DSL、art 或 voice。
不增加 policy_checked、政策／收據欄位或新的公開 review_level。

所有符合政策的數位 ID 兩代全列，每個 `(card_id,game,official_id)` 的規則連結最多一筆，
wire 依全部公開欄位的複合主鍵排序；UI 先 sv1 再 svwb，各代按原始 ASCII official_id 排序。
建置端 id 為 `dl:`＋H(`["digital-link-v1",subject]`)，只供來源／採納 join，不公開；subject 依 digital-link-adoption 的完整卡層鍵；
relation、時間、政策／排除清單 hash 不參與。政策卡層升真人且 subject 完全相同時沿建置 ID，
精確面的人審 subject 是另一 ID。有效真人同 card/game/ID 的任何合法關係優先，規則不得另出重複列；
刪除真人關係不會自動停用規則連結；要停用某卡對須在 links 政策的 excluded_targets 列出。

names 與 links 政策／排除互相獨立。被排除的名字不能供規則連結證據；
同一卡對仍有另一個未排除名字的有效證據時可保留，excluded_targets 則移除整個規則卡對。
此處指 links 的名字排除；names 的取名排除不撤真人連結，也不自動代簽 links 排除。
排除與有效真人關係重疊只報告，真人按自己的 review_level 顯示。

建置 digital_endpoint 不是新公開表：投影成既有 config.digital_endpoints，固定 sv1／svwb 兩列，
欄位、排序、模板與語言對照依傳輸契約 §3／§5.4；不連網就保持 status=unknown。
只公開有效關係所需的 digital_card 與必要引用閉包，不把完整凍結目錄全庫出貨；
digital_face／digital_text 留建置端，沒有資產採納就不出 digital art／voice。
純名字政策仍只用既有 translation／FieldTranslation；連結是否出貨依獨立能力。
首批不採納 coverage，digital_link_coverage=[] 是未知，不表示查無或真人查完。

| 驗收反例                                                                                      | 結果                                                                         |
| --------------------------------------------------------------------------------------------- | ---------------------------------------------------------------------------- |
| 未支援的格式，或缺該格式必要 capability                                                       | 拒絕整份快照，不能丟掉列後降版；4.0 依完整八個能力檢查                       |
| 因零配對／空 annotation 省必要 capability，或 config／fragment／programs 版本不符所選 profile | 拒絕，不因空列放寬准入，依各版固定配置驗證                                   |
| same_name 帶面／phase、effect_similarity、sampled／confirmed review                           | producer 與 Python reader 各自拒絕                                           |
| same_name 因不同面或 phase 重複出列，或同組真人與規則並存                                     | 拒絕重複規則列；建置端保留全部匹配來源，真人精確面的合法多筆沿自己的 subject |
| digital_card／link／endpoint 引用缺目標，或把凍結目錄全部當必要閉包                           | 拒絕缺引用；只投影實際有效關係所需內容                                       |
| 同名連結被拿來授官方譯名、概念、圖或語音，或空 coverage 被說成無對應                          | 不授權；各入口仍驗自己的採納／來源條件，未知如實呈現                         |

正式容量與變動報告依所宣告版本及 [size-budget](size-budget.md) 量測。完整文字或資料檔超上限不能宣稱發布效能驗收通過；基本目錄略超 Brotli 2 MiB 報精確差額，明顯超出才交維護者。不自動改 N 或發布後格式；保留窗口依 §4.1，不永久保存歷史快照。

整名 wire 省略與 logical 還原依[公開 annotation §2.6](public-annotation.md#26-整名集合的省略與還原)。`face_revision`（含 bootstrap／history）及 `PrintingFace`／`PrintingFaceDetail` 的末欄為 `name_concept_id?`，translation 第九欄為 `annotation_kind`；八項 capability 不變。

版次的 `stamp` 為 `{kind:Text?,year:Text?}` 或 null，`serial` 為是否印有序號牌的 Bool?；未審查為 null，已確認沒有序號牌為 false。種類／年份由 [printing marks 作者輸入](../domains/printing-marks.md) 保存，年份不由卡片發行日推定，序號牌不等於賽季數字，也不保存個人序號。兩欄隨 printing bootstrap 匯出。

`card_mechanic_coverage.has_complete_keyword_ids` 是只針對「自身」（卡片自己持有）的已確認集合，
按 ID 排序且不得重複，ID 必須屬於本快照 keyword universe。
consumer 先讀同地區的 has 正標籤；沒有正標籤時，只有此集合或原有四關係 complete 集合中的 keyword 才可視為 absent。
它不改變 `complete_all`、`complete_keyword_ids`、`partial_keyword_ids` 與 manifest 四關係 coverage 的語意。
四關係的 complete 集合由已准入整卡程式的推導提供，目前涵蓋八個持有性質的關鍵字；其餘登錄概念的授予、提到與計數維持未知。
EN 自己的 current 卡文產生 `en_override`，不依 JP 對應或引擎支援資格取得 has 完整性；
未知／缺面／待定來源不授予否定結果。來源與解析邊界見[關鍵字機制](../domains/keyword-mechanics.md#自身關鍵字的日英全卡表檢查)。

`card_mechanic_coverage.ability_types` 是同地區卡文任一面明印的能力種類 code 陣列，按 code 排序且不重複；
固定 code 為 quick、fanfare、last_words、on_evolve、on_attack、advanced_act、on_super_evolve、act、fusion。
`ability_types_complete=true` 表示所有必要 current 面均可檢查，且沒有未閉合引述造成的後續能力頭缺口；
false 時仍可使用已辨認的正標籤，不能把其餘種類當已確認沒有。JP 使用 shared、EN 使用自己的 en_override，
不從日文對照或 engine support 資格繼承。它們不屬於 keyword universe，不改四關係完整性的原義。

`card_mechanic_coverage.printed_mechanisms` 為依 code 排序且每個 code 唯一的
`{code, thresholds:[UInt]}` 陣列。code 與原生解析規則見[印刷機制](../domains/keyword-mechanics.md#職業與合作作品的印刷機制)；
Combo、Spellchain、Necrocharge、Lesson 的 thresholds 保留去重排序的印刷數字，其餘為空陣列。
`checked_mechanisms` 是已檢查的 code 集合，排序且無重複。正標籤優先；只有無正標籤且在
checked 集合內才能判為 absent，其他情況是 unknown。兩欄不屬 keyword universe，
不改變既有能力種類或四關係完整性。建置未執行此 adapter 時公開輸出補空陣列，代表未知。

`printing.manual_type_code` 為人工採納的 ep／sep 種類或 null，僅 unlisted 版次可填；official 必為 null。缺少官方 `type_code` 時，前端以它提供人工版次的種類標示、種類計數與牌組位置篩選；已有官方種類一律優先，不產生 revision 或 current。

人工版次的發放日期 `manual_available_on`／`manual_date_precision` 必須配對：day 為真實曆日 `YYYY-MM-DD`，month 只存 `YYYY-MM`，unknown 的日期為 null；不接受 month 配完整日期或 unknown 配非空日期。official 兩欄均為 null。日期欄同時出現在 printing bootstrap，只供單卡頁顯示；unknown 不顯示，不把月份補成 1 號。列表的「卡包」主排序依版次所屬商品家族（family）分組，無商品發售日的 family 置於有日期卡包之後，無日期組中 PR 最後；同 family 交給次排序，「卡號」次排序對無卡號版次依 `int_id` 比較。這個欄位只描述人工版次的發放，不改寫官方商品／收錄日期或地區發行狀態。
