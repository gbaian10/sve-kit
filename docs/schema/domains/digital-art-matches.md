# 線上版卡圖採納

`authored/digital/art-matches` 保存線上版卡圖的採納結果。原圖、特徵、
模型與完整比較報告不進 Git；普通離線建置只讀本入口及已釘住的數位 API，
不讀私人圖片快取、不重跑比較。圖的存在不推導同卡、名稱或語音資格。

## 入口

入口由 `domains.digital.art_matches.loader.load` 一次驗完整檔案閉包、
欄位與唯一 subject；未知欄位、符號連結、未列檔案、
重複 art/game 或不合法結論均拒絕。每檔嚴格小於 1 MiB。

| 路徑                                               | 欄位                                                                              |
| -------------------------------------------------- | --------------------------------------------------------------------------------- |
| `digital/art-matches/index.yaml`                   | `format:1, kind:digital_art_match_index, recipe, opencv_version, as_of, includes` |
| `digital/art-matches/<filing_key>/<sequence>.yaml` | `format:1, kind:digital_art_match_shard, records`                                 |

`includes` 列出全部分片的完整路徑。空集合以 `[]` 表示。

每筆 record 包含 `art_id, card_id, face_id, game, state, same_card_targets,
witness, candidates, complete, review_level, reason`。art 沿有效 registry 採納分組，
同組 PR、UR、閃卡與跨區版次共用結果；不按卡號／稀有度猜圖。
`same_card_targets` 是當時該卡、該遊戲的同卡目標 ID，排序去重；不是名字搜尋結果。

人工裁決另記可省略的 `manual_review`：`source, reviewed_on, matched_candidates`。
只有 `review_level: confirmed` 的明確結論可使用，source 不得空白；
matched_candidates 以 `official_id, phase, style_key` 唯一指向現有候選。
matched 必須至少採納一個同圖候選，not_found 必須明示空清單且候選完整。
全圖庫逐對比對同時有機械正面與人工裁決時，`automatic_candidates` 保存由門檻採納的候選，
`manual_review.matched_candidates` 只列人工確認的同圖。
原始分數、圖 hash 與裁框均保留，不能為符合門檻而改寫；沒有人工裁決時仍沿機械門檻。

缺少 `scope` 時沿同卡範圍 `same_card`。全卡片圖庫比對寫 `scope: catalogue`、
此次比對範圍的 `as_of` 及空的 `same_card_targets`。圖庫候選可來自同遊戲其他
卡片 ID、種類、面或 style，不會建立或修改同卡瀏覽連結。

`witness` 為 `printing_id, face_id, image_url, image_sha256, crop`，不可得時為 null。
candidate 為 `official_id, phase, style_key, image_url, image_sha256, crop, inliers`；
phase 為 normal/evolved，crop 是原生像素的半開整數框 `[left,top,right,bottom]`。
同卡範圍依全部同卡目標列舉正常、進化、Prize／異畫及 SVWB styles；全卡片圖庫比對將這些圖
納入同遊戲圖庫。拍卡模型的向量可初篩候選；SIFT 仍以原生裁框驗證，任一通過即有數位圖。
圖片 URL 與 hash 是採納斷言，不是假造已封存圖片的 source_record。

## 固定 recipe 與三態

沿 [art-candidates](../images/art-candidates.md) 的
`sift800-ratio075-ransac5-v1` 與 `images.art_sift.features/inliers`。
不另維護特徵或 cosine 主判定。SVE 沿圖片 producer 的 `crop_box` 與已採納覆寫，
保留原生裁圖像素；數位輸入也裁為 4:3，不拉伸。
SV1 框為 left=14%w、top=23%h、width=76%w；SVWB 為 12%w、22%h、82%w，
寬先取不超過比例值的 4 倍整數，高取其 3/4。

| state     | 條件與意義                                                                                |
| --------- | ----------------------------------------------------------------------------------------- |
| matched   | 至少一張候選 >=100 inliers，或人工明示同圖候選；不要求其他候選已齊全                      |
| not_found | 完整候選全部 <10，或人工確認完整候選全不同；只表示此 as_of、此 scope 的候選範圍未找到同圖 |
| unknown   | 缺資料、灰區或尚未核對；缺列同樣為 unknown                                                |

全卡片圖庫比對可保存完整負面或短名單判定。完整負面須逐張驗證此次凍結圖庫的卡片圖片，
也涵蓋可用的 SV1 替代圖。來源指紋包含 API 宣告的圖片鍵。若凍結圖庫缺少對應圖片，
採納審查須核對官方卡片頁的資源並記錄缺圖範圍。結論適用於實際比對的圖庫。

短名單用拍卡模型 cosine 排名，每代各驗前 100 名並加驗已採納的正面候選。
索引的 `shortlist_runs` 保存遊戲、圖庫指紋、SIFT recipe、已知配對分母與 Top 50／100 命中數，
以及跨舊同卡範圍新命中的配對數、最晚排名和晚於第 50 名的數量。run 的鍵是該筆資料的
canonical JSON SHA-256。每筆插畫的 `shortlist` 指向 run，並保存實際比對數與最高 inliers，
`candidates` 留最高分證據。短名單的 `complete: true` 表示已驗完整短名單。

短名單負面要求執行完整候選、最高分低於 10、已知 Top 50 召回率至少 99%，且該代跨卡片
新命中沒有晚於第 50 名的案例。建置重算當前圖庫指紋，驗回相同來源和候選。失去資格時
匯出 unknown。10～99 分的候選可由人工選定同圖。短名單的前三候選經人工判讀皆為不同圖時，
圖庫結果保持 unknown。原始分數始終保存。

完整的全卡片圖庫負面記 `complete: true` 與 `catalogue_coverage`。其中
`catalogue_sha256` 是下列陣列依 canonical JSON 計算的 SHA-256。

```text
["digital-art-catalogue-v1", game, [[page_url, page_sha256], ...], [[phase, image_key], ...]]
```

日文來源頁依正規化 URL 排序。圖片對鍵排序去重。一代的 image_key 是普通或進化面
使用的資源 ID，二代是各面的 API 圖片 hash。`max_inliers` 記完整比較最高分，
`candidates` 至少保留一張最高分圖的 URL、hash、裁框與分數，分片只需保存供審查的證據。
全圖庫比對指令產生的圖庫結果另記 `catalogue_coverage.compared`，表示該遊戲此次實際逐對比過的
去重圖檔數。
`image_set_sha256` 另釘住實際圖庫的去重圖檔、裁框、卡片別名及缺圖紀錄，供完整分數表驗回。
建置由完整凍結 API 重算圖庫指紋，並檢查列出的圖仍屬圖庫。採納審查核對完整分數表
與額外變體圖。離線建置使用釘住的 API 與 authored 證據。

全圖庫逐對比對後，灰區可依採納的人工裁決記為完整負面。裁決若明示適用於其餘候選，
分片保存實際目視的候選和最高分，並在 `manual_review` 記錄裁決來源及空的同圖清單。
指令寫入 `remaining_different: true` 標示該適用範圍。

既有工具 >=40 可合組，但 10～99 同時仍是 review；本入口不將這段直接採為 matched。
首批機械結果保持 `model_reviewed`，不冒稱真人 sampled/confirmed；灰區留 unknown。
not_found 不能因缺 link、低 cosine、PR／UR 標籤或讀圖失敗而產生。
周年 logo 等加印也可能使同圖落在 80～99；新增卡遇到時沿現有 10～99 清單交人工，
不因此降低門檻。人工日期記於 reviewed_on，影像比較範圍的 as_of 不因此改寫。

SV1 非零 `resource_card_id` 先解析為圖片資源 ID，0 回自身 card_id；base_card_id
只作家族，不代表同圖。正常與進化面各有明示身分。SVWB `card_resource_id`
沒有 SV1 的沿用語義，不能套同規則；依 common/evo/styles 列圖。
`style_key` 是保存於 authored 的永久標籤；base、SV1 的 ts-rotation 與首次配發的 alternate 標籤保留，
不能隨 API styles 重排重配，也不以圖片 hash 作永久身分。
SV1 的替代原圖若取自凍結卡片頁的圖片欄位，候選另存該張卡片頁的內容指紋
`sv1_card_page_sha256`。採納時從凍結頁確認圖片 URL 與面別，普通建置依 API 驗回卡片及面別，
並使用已採納的卡片頁斷言。
同遊戲／ID／phase／style_key 不得指向不同 URL 或圖片 hash，跨分片亦會檢查。

## 建置與公開

composer 將入口的 exact index/shard hash、recipe、OpenCV 版加入 BuildContext。
intake 驗 art/face 與 witness 的現行歸屬、數位 API 圖片 metadata。同卡範圍另驗
fresh 同卡目標集合；負面按範圍驗全部應涵蓋的面與 styles。任一範圍改變退 unknown，
不能繼續發布舊負面。機械正面取 >=100 的候選；人工正面合併明示的 matched_candidates 與 automatic_candidates，
建立 `digital_art`／`digital_art_link`，不擴及其他灰區候選；
`digital_art_coverage` 以 `(art_id,game)` 保存 state、scope 與 as_of。
數位卡／面與名稱最小閉包重用 `import_digital`，重複插入須逐欄相同，衝突失敗。

採納來源為真正的 authored source_record，parser_version=`digital-art-authored-v1`；
每筆 decision 連原分片，state 保持實際 review_level。不同 render 的 bytes/框/hash
留各筆 authored candidate，數位 art 的永久 ID 不由 render hash 重配。
本入口沒有擴張真人名字或語音資格。

公開 `digital_art_coverage` 恰為 `art_id,game,state,scope,as_of`，按 art owner 的 print
purpose 分片；既有 digital_art_link 保留正面關聯與實際 review_level。
不公開候選分數、裁框、原圖 URL、來源證據或私人路徑。只放行 art，不放行 voice。
reader 拒絕 matched 與正面 link 不一致的 coverage。

前端讀取版次各面的 art_id。任一遊戲有同圖即有數位圖；各面須在 SV1 與 SVWB
皆有符合採納條件的圖庫 `not_found` 才列為 SVE 專屬。公開的 `scope: catalogue` 涵蓋
採納的完整或短名單證據，原始範圍細節保存在 authored。Unknown 或僅有同卡範圍的負面都留待查核。

## 卡片頁連結去重

沿維護者在 [#2277 的決定](https://github.com/gbaian10/sve-kit/issues/2277#issuecomment-6917797088)，
同卡、同當前顯示文字／數值，而且正常／進化所有圖均由同 recipe 確認相同時，
authored/digital/links 只保留來源 base/resource 指回的最原始 ID。
不同圖、不同文字、缺圖或灰區皆保留，不能按 810／7xx 前綴刪除。
例如 810031040／810031050 與 107031020 同圖而去重；
123114010／715114010 為不同異畫，兩個都保留。
Git 保存刪除歷史；不新增第二份 alias 帳本。快照與卡片頁直接讀已去重的關係，
不在前端另訂判定。
