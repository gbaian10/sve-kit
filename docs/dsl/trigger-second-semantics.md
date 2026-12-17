# 第二批自動能力：超進化、main phase、離場與受傷

本文件補充[第一批觸發契約](trigger-lki-semantics.md)：超進化時、main phase 到來、自身離場與自身受傷。

規則依據為[日文 CR 1.28.0（2026-09-28）](https://shadowverse-evolve.com/wordpress/wp-content/uploads/2026/09/28121513/ShadowverseEVOLVE_cr_1.28.0_260928.pdf)，
PDF SHA-256 `c44b8f2ff7e1019bc2b4ec59df894d6a067179ff05eac2542b7723648a22cd47`。
以下條號均指此版；事件表示與准入限制是專案設計，不是官方新增裁定。

## 2. 共用交易與資訊邊界

直接沿用第一批 §2–5 的 pending occurrence、TurnId 額度、controller 選序、
SourceInformation／LKI、prepared play 與 rollback。新事件在實際動作完成的同一交易
入待機；檢查時點仍先規則處理，再由回合玩家選一個待機，不能以事件種類硬排順序。
不新增 queue、receipt 家族、歷史儲存或公開追蹤身分。

每個 producer 保留既有 EventHeader：EventId、OriginFactId、batch、cause、actor、
source、規則時間與 before／after snapshot。predicate 與 captures 讀 AtEvent；
本文「なら」留在結算時的 K.if。來源 controller 固定於待機時；事件 source、受事件影響者
與能力 holder 是不同角色。合法事件仍可因本文或介入效果未受驗而使整次操作預檢拒絕。

下文的 `AfterEntry` 沿用第一批表示「該事件完成後」，不是讓事件另發 EnterField。
內部 ObjectRef、SnapshotId 與 LKI handle 不直接送 wire；公開選序題只顯示事件當時
可見的卡名、場位／階段與當次 occurrence 選項。不得用相同實體牌之後的身分補讀事件。

## 3. 超進化時

### 3.1 程序與同時觸發

依 CR 12.2.2–.4、3.3、5.16、12.17：合法進化能力的打出成本包含公開適正進化卡；
原有 PP 成本照付，至多 1 點可用 EP 替代。先攻的**自身經過回合數**至少 7、後攻至少 6
時可額外支付 1 SEP；不是把 SEP 折抵 PP／EP，也不是以全局 TurnId 判門檻。
直接效果「進化する」不因剩餘 SEP 自動升級成超進化，食事／憑依亦不冒充本事件。

關聯進化卡並替換印刷資訊後（5.16.1.2），超進化再加攻擊力、體力各 1（12.2.4.1），
然後在 5.16.1.3 同一時點形成進化與超進化事實面（12.2.4.2）。
場上 holder 世代不換；進化資源離開 evolve deck 的世代及關聯照既有進化程序處理。
以**進化後有效能力**匹配；進化前能力消失，新印刷定義依第一批 §3 取得自己的能力實例。
數值保留與還原依[目標與進化契約 §3](target-evolution-semantics.md#3-純-add-跨進化與到期)，
不把 +1 混成另一個進化，不在兩個事實面之間插檢查或結算。

單一 `EvolveEvent {subject, with, kind, before, after}` 足夠：普通進化 `kind=Evolved`，
超進化 `kind=SuperEvolved`，after 包含 +1。自身進化時匹配兩者，自身超進化時只匹配
後者；同一次超進化共用 header／OriginFactId。兩個不同 AbilityInstance 各待機一次，
不能把進化時觸發兩次，也不能因共用事實而把兩個能力合併成一個。

兩種能力同時待機後，由其 controller 依第一批選序任選先後（10.7.3.1、10.5.2；Q2056）；
沒有「進化時一定先於超進化時」。兩者要先全部入待機，才交出選序題。
`view=AfterEntry`；source/cause 由真實付款與規則程序建立，不接受 caller 的 `kind` 字串。
來源與進化卡在此都是已公開資訊，但不公開內部關聯 ID。

## 4. main phase 到來

`PhaseEvent {turn, player, phase=Main, edge=Begin}`，`view=AfterEntry`，
header cause 指 CR 7.3.1、source=None。player 是回合玩家；holder 是當時場上能力來源，
兩者不必同一玩家。收 `whose=self/opp/each` 的 Printed phase 訂閱；each 只是兩方回合
均匹配，**不把能力 controller 改成當前回合玩家**。

CR 7.2.5 的 start 檢查完整結束、對局尚未終局，才在 7.3.1 發一次事件；
7.3.2 處理待機後才能進 7.3.3 自由行動。普通行動結束後回到 main、Quick 返回、
繼續回答 pending 或重入檢查，不重發同一個 Begin。首回合的 main 也要經相同入口。
開始階段不是 main；「次の…」延遲訂閱、phase=Start、一般 turn begin/end 均未解鎖。

`game/opening.rs` 的首回合入口與 `game/rules.rs` 的正常回合入口現在只收集
舊 `main_start`；D1 要接到既有 typed Phase／pending 程序。不能只擴充
`internal_end_event` 的比對，卻漏掉 producer 或首回合。
BP01-083「各プレイヤーは、自身の…」寫成 `whose: turn`：main phase 永遠屬於回合玩家，所以等於每位玩家自己的 main phase，lowering 與 each 一樣不限制玩家。
能力 controller 仍是護符的 controller（Q204），本體以 `turn` 指名當時的回合玩家：
他看自己的牌頂（`look.by: turn`）、從看過的牌選擇，並把選中的從者放到自己的場上。

## 5. 自身離場

只收 `auto.on.left_field.ref=this`，可附 `during.turn=self`；不收空 payload、
sel、who、by、監看他物或指定目的區。以 `LeaveFieldObjectBefore == SourceHolder`
匹配，`view=BeforeExit`；與 Last Words 共用 LeaveField producer，但**不加 to=Cemetery**。
CR 10.7.4.1.1–.2、10.7.4.2 要求離場前有效能力與資訊；破壞、成本、回手、消滅等
只要實際 Field→非 Field 都形成事件。Field→Field 控制轉移（被奪取不誘發，Q1305）、
同區重排及被完全取代而留場不形成事件。未受驗移區 producer 仍拒絕，不能因「離場」文字跳過取代／禁止檢查。

沿用 `LeaveFieldEvent {object_before, controller, lki, to}`；to 是實際目的玩家與區域，
object_before 為離場前世代，lki 在清除數值、進化關聯或換世代前封存。
同批移動共用 before 狀態；實際成功才提交 pending。來源 holder 與 object_before
相同；之後原物件回場的新世代不能被該待機能力操作。資訊讀值仍只有第一批 §5
SourceInformation 已准入的欄位，不開放離場 counter 讀值或泛用 MoveAfter。

本片對第一批 §4 隱藏區拒絕作一個窄例外：**公開場上物件離場到手牌／牌堆**時，
可以由公開 before 資訊建立待機，公開事件只含已知離場卡及目的區種類；
不得帶移動後 ObjectRef、手牌索引、牌堆位置或可連回隱藏牌的識別。
`lki` 不含隱藏目的區 after 視圖，也不能讓下一個新世代重新可追蹤。
裏向消滅、原本非公開來源及無法驗證此投影的路徑維持拒絕。

`game/internal/card/triggers.rs` 的 `internal_before_departures` 目前只為自身
Field→Cemetery 的 Last Words 建候選；D1 須把本片自身離場加入同一個 departure plan，
保留其他目的區及正確 LKI。不能再建一套離場 queue，或讓同一 Move 的多個 facets 重複入待機。

## 6. 自身受到傷害

收 `auto.on.damaged.recipient=this`，kind 省略或 ability，during 省略或
`{turn:self/opp}`；不收空 recipient、主戰者、其他物件、by、attack/combat 專屬訂閱。
kind 省略表示所有傷害，**包含戰鬥傷害**，不能靜默限縮為能力傷害。
`view=AfterEntry`；事件 recipient 的精確 ObjectRef 必須等於 holder。

依 CR 5.14、1.3.2.2，先處理取代／禁止與實際正傷害，完成扣體力才發
`DamageEvent {source, recipient, amount:PositiveInt, flags, controller}`。
amount 是真正給出的傷害，不是原提案或被剩餘體力截斷的值；體力可變成負數。
source 為傷害來源的 RuntimeObjectView，controller 是該傷害來源的 controller，
不是受傷者；pending controller 另外由受傷 holder 固定。cause／source 仍依動作來源保存。
全防止或 0 傷害沒有事件；直接扣體力、支付體力與降低數值不是 Damage。

`flags=Ability` 對應非 CR 8.4.9 的能力傷害；戰鬥用既有 Attack／Combat／AttackCombat，
單一 hit 即使帶兩種 facet 也只有一筆 DamageEvent。kind=ability 只匹配 Ability。
同時多個 hit 全部提交後才可能到檢查時點，仍依 PerFact 與第一批額度規則保留重數。
不把「受到傷害後仍存活」暗加成觸發條件：致命傷也先待機，檢查時依 10.5.2.1、11.3
先破壞，之後待機仍可解決（Q1090）；不能先讓自身加體力的受傷能力搶在規則破壞前救回自己。

場上來源／受傷者與傷害量可公開，source 的內部 snapshot 不可公開。
造成傷害的能力來源已離場時，事件 source 沿第一批 §5 LKI；不能用同張實體牌新世代替代。
事件 amount 可透過既有 `IntFrozen::DamageAmount` 在該 Damage binding 作用域讀取；
「そのダメージが5以上なら」仍是本文 if，不在觸發端篩掉小傷害與限次消耗。

`game/internal.rs` 已有能力 DamageEvent facts，但尚未使本片訂閱入待機；
`game/damage.rs::apply_damage` 及戰鬥傷害入口須在實際扣體力的共同提交點接上。
不得同時從 facts 回放與舊 damage log 再掃一次。載入無 kind 限制的訂閱前，
必須具備戰鬥與能力兩條 producer；只完成能力路徑時只能准入 kind=ability。
任何仍未受驗的傷害取代／禁止，沿整棵預檢拒絕，不能從 requested 值捏造 actual。

### 6.1 對敵方場上從者的傷害批次

收件者恰為 `{who: opp, zone: field, kind: follower}` 的 `dealt_damage` 只接受 `aggregation: batch`，封閉來源形狀為：

| 來源 | 傷害種類與回合 | 使用者 |
| --- | --- | --- |
| `ref: this`，沒有 `who`／`sel`／`zone` | `kind: ability`，沒有 `during` | CP04-T11 授予宿主 |
| `who: self`、`sel: {trait: <類型>}`、`zone: field` | 不限傷害種類（省略 `kind`）、`during: {turn: self}` | ECP02-057 |
| `who: self`、`sel: {trait: <類型>}`，沒有來源 `zone` | `kind: ability`、`during: {turn: self}` | CP03-064 |

來源類型使用同一事件主體篩選，後兩種不接受其他 `sel` 條件、`ref` 混用或額外傷害種類組合。其他物件查詢、額外條件或以 PerFact 解算這些形狀都不准入；既有自身／領袖篩選仍沿 PerFact。普通起動、進化、付款與每回合額度使用共同流程。

沿用實際正傷害的 DamageEvent、AfterEntry 視圖與每個指示既有的 before／batch。
同一次傷害指示的多名敵方從者，在共用額度准入前依 `(AbilityInstanceId, batch)` 去重；
分開的指示或不同裝備實例不合併；其中不同指示分別觸發，是依不同時點的事件分別誘發推得，並非 Q2549 的直接問答。
不另建事件表，也不從原提案或傷害量為零的結果推測觸發。
[Q2185～Q2188](https://shadowverse-evolve.com/cardlist/?cardno=ECP02-057) 要求一個多目標指示只觸發一次、交戰傷害也算、零攻擊不觸發，且入場曲來源已離場仍用場上最後資訊。

每筆內部傷害與其來源資訊成對傳遞，不依平行陣列補讀來源。能力傷害沿現有 SourceInformation 的成功離區封存；交戰在 `apply_damage` 扣血與狀態檢查前逐 hit 擷取，保留攻擊方與反擊方不同的來源。訂閱比對使用該份封存區域、特徵、種類、名稱、職業與 token 狀態，以及 DamageEvent 的 controller；不符合便略過，不因來源換世代而報錯。來源資訊只保存於既有 pending／execution 的生命週期，不新增全域歷史表。
[Q2549](https://shadowverse-evolve.com/cardlist/?cardno=CP04-T11) 的五名從者各受1點傷害，僅待機一次。

良構檢查先驗證整個事件篩選，再移除批次的單一事件 binding 與 payload 權限；
本文、宣告及捕捉不能任選其中一次命中當作唯一事件，來源資訊與能力實例則照常保存。
待機後來源離場及錯誤回復沿既有交易處理，不延伸為任意事件的聚合或新的事件欄位求值。

## 8. 裝備自身的裝備完成事件

`auto.zone: equipment` 搭配 `on.equipped: {equipment: this}` 沿用既有 EquipEvent，
在具名裝備建立且與宿主成功附屬後形成一次事實。普通建立、初始關聯與無效宿主不觸發；
來源為裝備自身，只有 Printed 一般能力、Equipment、AfterEntry、PerFact 與既有觸發額度可准入。
這是非 Field 觸發的封閉例外，不開放任意 Equipment 事件監看或一般事件欄位求值。

`{event: holder}` 綁定該次宿主的 ObjectRef，不是目前的 `host` 關聯查詢，也不是 `it` 的別名。
良構檢查、整卡本文准入與執行物件權限只接受同一事件 binding 的 EquipHolder，
其他 binding、事件 equipment 角色及裝備事件之外的此角色都拒絕。
宿主離場時以其成功移動作為裝備來源進入 LKI 的依據，保留待機與解算中的來源；
後續回手的新世代不會收到舊事件的數值修改。

CP04-055 的一般入場曲只在 PP 最大值至少7時裝備；UB 入場曲另沿既有作品規則與正式目標，
限制目標在下一次該玩家開始階段的規則站立，兩條入場曲可任選順序（Q2527）。
CP04-T08 的敵方從者目標必須可選，否則整個能力不能打出，不加宿主攻體（Q2539）。
多件裝備保留各自來源與能力實例；晚失敗須連建立、關聯與待機一起回復。

場上到墓場的己方守護從者訂閱使用共用離場事件，以 `BeforeExit` 的有效關鍵字判斷。只有此訂閱存在時，才在同批所有物件及守護授予來源仍在場上的階段讀取主體的守護；形成待機後不重查新世代。canonical 謂詞沿用 `HasAbility`，限定離場主體、有效能力與 `BeforeExit`，不開放一般本文關鍵字讀取或關鍵字歷史。

己方其他從者入場的原費相等訂閱使用同一進場提交邊界，以 `AfterEntry` 的主體與印刷費用比對正整數常量。只在存在原費觀察者時讀取印刷費用，不採用有效費用或實付金額，也不增加整份來源快照的讀取。守護離場及原費入場皆沿既有逐事實待機、同批次提交與失敗回復流程。
