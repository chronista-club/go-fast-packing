# Echoes セッション管理 — D4b/D4c 設計 SPEC

> 状態: **凍結**（2026-07-11、dev 決定: セッション単位 = cwd / engine 常駐 = LRU）。
> 実装 SSOT。performer への dispatch はこの spec の Work Package 単位で行う。
> 前提: D3（#25、ChatWindow + engine 配線）/ D4a（#26、catalog + resume/replay）出荷済み。
> **2026-08-31 改訂**: **「セッション単位 = cwd」は P1（2026-07-19）で反転済み** —
> 主キーは `ProjectId`（uuid v7）であり cwd ではない（[`ECHOES-PROJECTS.md`](./ECHOES-PROJECTS.md) §2.1）。
> 本文の `{cwd}` envelope / `attach{cwd}` / `remove{cwd}` は `project_id` に読み替えること。
> **`open_project` は廃止**（`create_project` + 案件フォルダ選択に分解、ECHOES-PROJECTS §4.1 →
> [`PROJECT-SOURCES.md`](./PROJECT-SOURCES.md) §3.1）。cwd の実体は
> [`PROJECT-LAYOUT.md`](./PROJECT-LAYOUT.md) §4.1 で `<案件フォルダ>/GFP/` になる。
> **LanePool / LRU / 発火順序（sessions を replay より先に）/ rfd の main thread 制約は不変**。

## 0. TL;DR

- **D4b** = LanePool + LRU: 複数 cwd の engine を直近 N 個（default 3）常駐させ、切替を hit=即時 / miss=resume にする。IPC out を `{cwd, event}` envelope 化
- **D4c** = 管理 UI: サイドバー（一覧・切替・フォルダ選択で新規・削除）+ native コマンド 3 種（list / remove / open_project）
- 会話本文の SSOT は claude transcript（D4a と不変）。GFP が持つのは catalog（索引）と pool（プロセスキャッシュ）だけ

## 1. 原則（D4a から不変）

| 層 | 持ち物 | 寿命 |
|---|---|---|
| claude transcript (`~/.claude/projects/*/<sid>.jsonl`) | 会話本文 SSOT | 永続（claude 管理） |
| `SessionCatalog` (`~/.gfp/echoes-sessions.json`) | cwd → session_id 索引 | 永続（GFP 管理） |
| `LanePool`（D4b 新規） | cwd → `EchoesAgentHost` | in-memory、LRU cap |

**host は捨てても会話は死なない**: evict → stop しても transcript + catalog が残るので、次の attach/submit で resume + replay 復元できる。pool は純粋な高速化キャッシュ。

## 2. 凍結インターフェース

### 2.1 IPC in（WebView → Rust、`IpcMessage::Echoes{cmd}`）

```jsonc
{"kind":"echoes","cmd":{"type":"attach","cwd":"/abs/path"}}  // 切替 or 新規。cwd 省略 = current_dir
{"kind":"echoes","cmd":{"type":"submit","text":"..."}}       // active cwd へ投入
{"kind":"echoes","cmd":{"type":"list"}}                       // D4c: sessions event を要求
{"kind":"echoes","cmd":{"type":"remove","cwd":"/abs/path"}}  // D4c: catalog+pool から削除
{"kind":"echoes","cmd":{"type":"open_project"}}               // D4c: フォルダ選択 → attach
{"kind":"echoes","cmd":{"type":"set_model","model":"fable"}} // D5c: active の使用モデル変更（model 省略/null = 明示選択クリア）
```

- **set_model（D5c）**: active_cwd の使用モデルを変更する。`model` は CLI alias（`opus` / `fable` / `sonnet` / `haiku`）で、**省略・null は明示選択のクリア = default へ戻す**。default = **Opus 4.8**（alias `"opus"` — version 番号を焼き込まず最新 opus に追従）。**セッション中いつでも変更可**（busy でも受け付ける）で、**適用は次メッセージから**（実行中ターンは殺さない — pool hit でも次 submit で希望モデルと差があれば resume 付き再 spawn で差し替え、会話文脈は resume が保持）。選択は catalog に永続し、再起動後は前回使用モデルから復元される（実測 model は SessionInit 観測時に catalog へ書かれる）

### 2.2 IPC out（Rust → WebView、CustomEvent 2 種）

```jsonc
// D4b で envelope 化（破壊的変更 — 同 PR 内で GUI 追従必須）
// EchoesEvent 語彙は凍結のまま。cwd は app 層 envelope が運ぶ（engine 語彙を汚さない）
"gfp:echoes-event"    detail = {"cwd": "/abs/path", "event": {"kind": "message_chunk", ...}}

// D4c: sidebar 用。発火点 = attach 完了時 / SessionInit 観測時(pump) / remove 後 / list 要求時
"gfp:echoes-sessions" detail = {"active_cwd": "/abs/path",
                                "sessions": [{"cwd": "...", "title": "...", "last_active_ms": 0}]}
```

- envelope 化の理由: 多 host 化で「どの会話の増分か」を GUI が識別する必要が生じる。background host の live event も流し、GUI が active でフィルタ（将来の unread badge の土台）
- `active_cwd` が `sessions[]` に無いケースあり（新規 attach 直後、初 submit まで catalog 未登録）。GUI は provisional 行「(new)」を補完描画する
- **発火順序（D4c 統合で確定）**: attach では sessions event を **replay より先に**発火する。GUI は envelope を activeCwd でフィルタするため、native 発の attach（open_project）では先に active を伝えないと replay が全て捨てられ空ペインになる
- **`active_cwd` 空文字の意味（D4c 統合で確定）**: active な cwd を remove した際、native は `active_cwd: ""` で sessions を発火する（= 遷移は GUI の optimistic 判断が正）。GUI は空文字を採用しない。削除済み cwd を名乗ると、並行 tokio task（remove ∥ attach{next}）の順序次第で GUI が削除済み cwd へ巻き戻る race になる

### 2.3 LanePool API（`echoes/pool.rs`、新規）

```rust
/// generic H: unit test は dummy 型、app は LanePool<EchoesAgentHost>
pub struct LanePool<H> { /* Vec<(String, H)> 直近順, cap */ }
impl<H> LanePool<H> {
    pub fn new(cap: usize) -> Self;                                // GFP_ECHOES_POOL_CAP (default 3)
    pub fn get(&self, cwd: &str) -> Option<&H>;
    pub fn touch(&mut self, cwd: &str);                            // 直近に昇格
    pub fn insert(&mut self, cwd: String, h: H) -> Option<(String, H)>; // 溢れは LRU を返す→呼び元 stop
    pub fn remove(&mut self, cwd: &str) -> Option<H>;
    pub fn len(&self) -> usize;
    pub fn is_empty(&self) -> bool;
}
```

- **eviction は純 LRU**（busy 考慮なし、D4b MVP）。turn 実行中の evict は部分 turn 消失リスクがあるが、単一ユーザーで cap 3 超の同時 turn は稀と判断。busy-skip eviction は follow-up（pump が TurnCompleted を見て busy map を維持すれば実装可能）

## 3. runtime 意味論（app.rs）

- `EchoesRuntime` を `{ pool: LanePool<EchoesAgentHost>, active_cwd: String }` へ改める（`resume_sid` は attach/submit 時に catalog から都度引く — pool miss 時のみ必要）
- **attach{cwd}**: cwd 解決 → pool hit なら `touch` + active 切替のみ（spawn なし）。miss でも spawn しない（lazy 維持）→ catalog から sid を引き `replay_events` を envelope 付きで GUI へ → sessions event 発火。replay は attach のたび実施（ReplayStart で冪等）
- **submit{text}**: active_cwd の host を pool から取得。miss なら catalog の sid で resume 付き lazy spawn → `insert`（evict されたら `stop().await`）。pump は spawn 時に cwd を焼き込み envelope 送出
- host spawn config: `project = cwd`（`CatalogRecorder` のキー、D4a と同じ）
- ロック順序（D4a と同じ規律): catalog(std Mutex) は式内で取得即 drop → runtime(tokio Mutex) を await ロック

## 4. GUI 意味論（App.tsx）

- state: `activeCwd`（attach 送信時に楽観更新）/ `sessions[]` / `busy: Map<cwd, bool>` / `lines`（**active のみ保持** — 切替時は replay が再構築するので per-cwd 保持は不要）
- `gfp:echoes-event`: `detail.cwd !== activeCwd` なら本文 fold をスキップし busy 更新のみ。`turn_completed` / `error` は該当 cwd の busy を解除
- `gfp:echoes-sessions`: sessions[] 置換 + active_cwd 同期（provisional 行の補完込み）
- sidebar（D4c）: title + 相対時刻の一覧（last_active 降順）、active ハイライト、クリック → attach{cwd}、「＋ プロジェクトを開く」→ open_project、削除（confirm 付き）→ remove{cwd}。**削除後の遷移は GUI が判断**（残りの先頭へ attach、無ければ current_dir へ attach）— native は削除だけ（責務分離）

## 5. D4c native 詳細

- **open_project**: `rfd` 0.15（新依存）の folder picker。macOS の NSOpenPanel は **main thread 必須** → `UserEvent::PickFolder` を main event loop で処理（modal block は許容）→ 選択パスで attach フローを tokio に投げる。キャンセルは no-op
- **remove{cwd}**: pool.remove → stop、catalog.remove、sessions event 発火。active だった場合の後続 attach は GUI に委ねる

## 6. Work Package（performer dispatch 単位）

| WP | 対象 | 内容 | 依存 | 受入基準 |
|---|---|---|---|---|
| **W1** | Rust | `echoes/pool.rs` — generic LRU + unit tests（insert/get/touch/evict/remove/cap/GFP_ECHOES_POOL_CAP） | なし | `cargo test -p gfp-app pool` 緑 |
| **W2** | Rust | app.rs 配線 — runtime の pool 化、envelope 化 `echoes_event_to_js(cwd, ev)`、attach/submit 改修 | W1 | `cargo clippy/test -p gfp-app` 緑 |
| **W3** | TS | App.tsx — envelope 追従、busy map、activeCwd 楽観更新（sidebar なし） | 契約 §2 のみ（W2 と並行可） | `bun run build` 緑、単一 cwd で D4a 挙動が非退行 |
| **W4** | Rust+TS | D4c — list/remove/open_project + rfd + sessions event + sidebar UI | W2, W3 | 一覧・切替・新規・削除が動く |
| **W5** | 統合 | fmt/clippy/test + 実機 E2E（§7）+ PR | 各 PR の最終 | チェックリスト全通過 |

**PR 分割**: PR-D4b = W1+W2+W3（envelope 破壊的変更を 1 PR に閉じる）→ PR-D4c = W4。W5 は各 PR の締めで実施。

## 7. 実機 E2E チェックリスト

**D4b**:
1. cwd A で会話 → cwd B へ attach（新規）→ 会話 → A へ戻る = **即時**（pool hit、ログで spawn なしを確認）
2. C, D と増やし cap 3 超過 → LRU evict をログで確認（`stop`）
3. evict 済み cwd へ戻る → replay 復元 + submit で resume 継続（部分ロスなし）
4. 再起動 → active だった cwd の会話が D4a 同様に復元

**D4c**:
5. sidebar に一覧（last_active 降順、active ハイライト）
6. 「＋ プロジェクトを開く」→ フォルダ選択 → 新規会話開始、provisional 行 →初 submit で正式化
7. 削除 → 一覧から消え、残り先頭へ遷移。再起動で一覧が catalog から復元

## 8. 非対象（この spec で先送り）

- busy-skip eviction（§2.3 注記）
- セッション rename UI（`SessionMeta.title` は既に永続、UI は後続）
- 同一 cwd 複数会話（catalog が cwd 1:1 の間は非対応。必要になったら catalog キーを拡張）
- unread badge / background 完了通知（envelope に cwd が載った時点で土台は完成）
