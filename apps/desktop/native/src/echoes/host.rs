//! EchoesAgentHost — Claude CLI を headless stream-json で常駐駆動する。
//!
//! stdout を EchoesTranslator に通し、broadcast 経由でアプリの EventLoopProxy と
//! WebView へ届ける。セッションIDは注入された SessionRecorder に記録する。
//!
//! data / calculations / actions:
//! - calculations: stdin メッセージ JSON 生成（[`user_message_json`]、純関数）
//! - actions: spawn / stdout→translate→broadcast / cc_session 記録 / stdin 書き込み

use std::process::Stdio;
use std::sync::Arc;

use tokio::io::{AsyncBufReadExt, AsyncWriteExt, BufReader};
use tokio::process::Child;
use tokio::sync::broadcast;

use super::event::EchoesEvent;
use super::mcp_auth::{ENV_API_KEY, McpInject};
use super::translate::EchoesTranslator;

/// SessionInit で観測した session id の記録 seam（seam②）。
///
/// VP は `crate::lane::cc_session` に記録して Act I ⇄ II の resume SSOT にしていた。
/// GFP は [`super::store::StoreRecorder`] を注入して会話ごとの resume ID を保存する。
/// 記録不要のテストでは [`NoopRecorder`] を使う。
pub trait SessionRecorder: Send + Sync + std::fmt::Debug {
    /// session id を記録する（`project` / `lane` は VP 由来のラベル、GFP では窓/セッション識別子）。
    fn record(&self, project: &str, lane: &str, session_id: &str);

    /// 記録済み session id を破棄する（E1: turn-scoped engine の resume 空振り self-heal 用）。
    ///
    /// 既定は no-op（claude の常駐 host は self-heal 経路を持たないため実装不要）。
    fn clear(&self, _project: &str, _lane: &str) {}
}

/// 記録が不要なテスト用の実装。
#[derive(Debug, Default, Clone)]
pub struct NoopRecorder;

impl SessionRecorder for NoopRecorder {
    fn record(&self, _project: &str, _lane: &str, _session_id: &str) {}
}

/// EchoesAgentHost の起動設定。
#[derive(Debug, Clone)]
pub struct EchoesHostConfig {
    /// engine の作業ディレクトリ（lane の project dir）。
    pub cwd: String,
    /// cc_session 記録キー（project 名）。
    pub project: String,
    /// cc_session 記録キー（lane label: conductor / performer 名）。
    pub lane: String,
    /// 再開する session id（`--resume`）。Act I ⇄ II 切替 / SP 再起動復帰に使う。
    pub resume_session_id: Option<String>,
    /// 使用モデル（`--model`）。None = claude default。
    pub model: Option<String>,
    /// claude CLI パス（未指定なら PATH / well-known から解決）。
    pub claude_cli_path: Option<String>,
    /// 承認のパスポリシー（`docs/PROJECT-LAYOUT.md` §4.5）。cwd（`<案件>/GFP/`）の外に出た
    /// tool 要求のうち、案件フォルダ / references 配下のものは GFP が自動で答える
    /// （Read allow / Write deny）。判断できないものだけ GUI のカードへ流す。
    ///
    /// 旧 `add_dirs`（`--add-dir`）の後継。`--add-dir` は渡すと案件フォルダ全体が cwd と同じ
    /// 扱いになり原本の Edit すら関所に来なくなる（§1.5 ②）ため、**もう渡さない**。
    pub policy: super::policy::PathPolicy,
    /// 共通積算ルール（`--append-system-prompt-file`、`docs/PROJECT-LAYOUT.md` §4.3）。
    /// `None` = 渡さない。ファイル継承に依存しないので、cwd が案件フォルダ（ユーザーの Box）に
    /// あっても届く。案件固有の指示は cwd 直下の `CLAUDE.md` を Claude Code が自動で読む。
    pub system_prompt_file: Option<std::path::PathBuf>,
    /// 積算 MCP の注入材料。`Some` なら `--mcp-config` で server を足す。ローカル注入
    /// （`docs/LOCAL-FIRST.md`、既定）は stdio でキー無し、live（凍結）はキーを env でだけ渡す。
    /// `None`（バイナリ不在 / 未ログイン）は注入なし。
    pub mcp: Option<McpInject>,
    /// 承認モード（`--permission-mode`）。C3。`auto` / `default` / `acceptEdits` /
    /// `manual` / `plan` / `bypassPermissions` / `dontAsk`。
    ///
    /// ⚠️ **明示必須**: 未指定は `auto`（classifier 判定）に落ち、承認要求が 1 回も
    /// 飛んでこない（実測 2026-08-28）。`bypassPermissions` も canUseTool を呼ばずに
    /// 全許可する。既定は [`DEFAULT_PERMISSION_MODE`]。
    pub permission_mode: String,
    /// SessionInit の session id 記録先。アプリは StoreRecorder を注入する。
    pub recorder: Arc<dyn SessionRecorder>,
}

/// 積算 MCP 注入の CLI 引数（純関数）。`None` なら空（引数を増やさない）。
pub fn mcp_cli_args(mcp: Option<&McpInject>) -> Vec<String> {
    match mcp {
        Some(m) => vec!["--mcp-config".to_string(), m.mcp_config_json.clone()],
        None => Vec::new(),
    }
}

/// 承認モードの既定（`auto` = CC の既定。classifier が危険操作だけ承認要求に回す）。
///
/// `bypassPermissions` を既定にしていた頃は「他人のマシンで他人の図面フォルダに対し
/// Agent が無条件に全 tool 実行」となり配布できなかった（C3 の出発点）。
pub const DEFAULT_PERMISSION_MODE: &str = "auto";

/// GUI が選べる承認モード（表示順 = 緩い→厳しいではなく「よく使う順」）。
///
/// 値は claude CLI の `--permission-mode` choices と一致させる（2.1.250 実測）:
/// `auto`（classifier 判定・既定） / `acceptEdits`（編集は自動）/ `manual`（毎回聞く）/
/// `plan`（実行しない）/ `bypassPermissions`（全許可）/ `default` / `dontAsk`。
pub const PERMISSION_MODES: [&str; 7] = [
    "auto",
    "acceptEdits",
    "manual",
    "plan",
    "bypassPermissions",
    "default",
    "dontAsk",
];

/// 承認モード文字列を検証する（純関数）。未知の値は既定へ落とす。
///
/// GUI / store から来た文字列をそのまま argv に流すと、CLI が起動時に落ちて会話が
/// 始まらない（mode は起動時に検証される）。ここで必ず通す。
pub fn sanitize_permission_mode(mode: &str) -> String {
    if PERMISSION_MODES.contains(&mode) {
        mode.to_string()
    } else {
        tracing::warn!(target: "echoes", "未知の permission mode {mode:?} → {DEFAULT_PERMISSION_MODE}");
        DEFAULT_PERMISSION_MODE.to_string()
    }
}

/// `--settings` に渡す sandbox 設定（純関数、`docs/PROJECT-LAYOUT.md` §4.5 の第 2 層）。
///
/// - `enabled`: Bash を macOS Seatbelt で包む。既定で **書き込みは cwd + 一時 dir のみ**、
///   読み取りは自由 — §4.5 の表が Bash に対して OS レベルで成立する（実測 2026-09-02:
///   `sd -i ../01_意匠図/A.txt` が `Operation not permitted`、原本は無傷）
/// - `allowUnsandboxedCommands: false`: sandbox で失敗したコマンドを「非 sandbox で再試行」する
///   escape hatch を閉じる。開いていると再試行が通常の承認フローに落ち、`auto` の classifier や
///   ユーザーの allowlist に通されうる
/// - `failIfUnavailable`: sandbox が張れない環境では **起動を失敗させる**。黙って sandbox 無しで
///   動くと今日の穴がそのまま再現するため、静かな退化より大きな失敗を選ぶ
///
/// **macOS のみ注入する**（レビュー指摘 B）。Claude Code の sandbox はネイティブ Windows 非対応、
/// Linux は bubblewrap + socat が要る。無条件に `failIfUnavailable:true` を渡すと、`mise.toml` が
/// 対象と宣言している Windows で engine が起動しなくなる。非 macOS は `None`（第 2 層なし。
/// `docs/PROJECT-LAYOUT.md` §4.5 の残余リスクとして記録）。
pub fn sandbox_settings_json() -> Option<String> {
    sandbox_settings_json_for(std::env::consts::OS)
}

/// [`sandbox_settings_json`] の OS を引数にした版（テスト用）。
pub fn sandbox_settings_json_for(os: &str) -> Option<String> {
    if os != "macos" {
        return None;
    }
    Some(
        serde_json::json!({
            "sandbox": {
                "enabled": true,
                "allowUnsandboxedCommands": false,
                "failIfUnavailable": true
            }
        })
        .to_string(),
    )
}

/// 共通積算ルールの CLI 引数（純関数）。`None` なら空 = 何も渡さない。
///
/// `--append-system-prompt-file` は `--help` に載らないが動作を確認済み（2026-08-31、
/// `docs/PROJECT-LAYOUT.md` §1.2）。**存在しないファイルを渡すと CLI が起動時に落ちる**
/// （`Error: Append system prompt file not found`）ので、呼び元は実在するときだけ `Some` にする。
pub fn system_prompt_cli_args(file: Option<&std::path::Path>) -> Vec<String> {
    match file {
        Some(p) => vec![
            "--append-system-prompt-file".to_string(),
            p.to_string_lossy().to_string(),
        ],
        None => Vec::new(),
    }
}

/// 承認関所の CLI 引数（純関数）。stdio 経路は常に張り、mode は呼び元が決める。
pub fn permission_cli_args(mode: &str) -> Vec<String> {
    vec![
        "--permission-prompt-tool".to_string(),
        "stdio".to_string(),
        "--permission-mode".to_string(),
        sanitize_permission_mode(mode),
    ]
}

/// 承認カードの判断（GUI → engine）。IPC からそのまま deserialize される。
#[derive(Debug, Clone, serde::Deserialize)]
#[serde(tag = "behavior", rename_all = "snake_case")]
pub enum PermissionDecision {
    /// 許可。`updated_permissions` が空でなければ「以後も許可」を engine に登録する
    /// （`EchoesEvent::PermissionRequest.suggestions` をそのまま渡す設計 — GFP は
    /// ルール文法を解釈しない）。
    Allow {
        #[serde(default)]
        updated_permissions: Vec<serde_json::Value>,
    },
    /// 拒否。`message` は **Agent への説明チャネル**（tool_result に is_error で入り、
    /// Agent が理由を読んで代替案に切り替える。実測 2026-08-28）。
    Deny { message: String },
}

/// 承認応答の control_response JSON（純関数）。
///
/// 形は実測（2026-08-28）:
/// `{"type":"control_response","response":{"subtype":"success","request_id":…,"response":<inner>}}`
/// inner = `{"behavior":"allow"}` / `{"behavior":"allow","updatedPermissions":[…]}` /
/// `{"behavior":"deny","message":…}`。
fn control_response_json(request_id: &str, decision: &PermissionDecision) -> String {
    let inner = match decision {
        PermissionDecision::Allow {
            updated_permissions,
        } if updated_permissions.is_empty() => serde_json::json!({ "behavior": "allow" }),
        PermissionDecision::Allow {
            updated_permissions,
        } => serde_json::json!({
            "behavior": "allow",
            "updatedPermissions": updated_permissions,
        }),
        PermissionDecision::Deny { message } => serde_json::json!({
            "behavior": "deny",
            "message": message,
        }),
    };
    serde_json::json!({
        "type": "control_response",
        "response": { "subtype": "success", "request_id": request_id, "response": inner },
    })
    .to_string()
}

/// 答えられない control_request を終端する error 応答（純関数）。
///
/// engine は応答するまで待つため、未対応 subtype（`request_user_dialog` / `elicitation`）を
/// 捨てると会話が無言で固まる。CLI 自身の文言慣例（"… is not supported in this context"）に倣う。
fn control_error_json(request_id: &str, message: &str) -> String {
    serde_json::json!({
        "type": "control_response",
        "response": { "subtype": "error", "request_id": request_id, "error": message },
    })
    .to_string()
}

/// 承認モード変更の control_request JSON（純関数）。
///
/// **プロセス再起動を伴わない** — model 切替（host 差し替え）と違い、実行中の engine に
/// そのまま効く（`set_permission_mode` control_request、2.1.250 実測）。
fn set_permission_mode_json(request_id: &str, mode: &str) -> String {
    serde_json::json!({
        "type": "control_request",
        "request_id": request_id,
        "request": { "subtype": "set_permission_mode", "mode": mode },
    })
    .to_string()
}

/// lane 単位の headless claude engine host。
///
/// doc 33: LanePool のエンジンスロットに保持される。`RwLock<LanePool>` の **read lock 下で
/// submit** できるよう、stdin は内部 `tokio::sync::Mutex` で持つ（`submit(&self)`）。
pub struct EchoesAgentHost {
    child: Child,
    /// stdin は Arc — 3 経路から書く: `submit`（プロンプト）/ `respond_permission`・
    /// `set_permission_mode`（C3、`&self`）/ **stdout ポンプの安全弁**（答えられない
    /// control_request の error 終端）。Mutex で直列化して交錯を防ぐ。
    stdin: Arc<tokio::sync::Mutex<tokio::process::ChildStdin>>,
    event_tx: broadcast::Sender<EchoesEvent>,
    pid: Option<u32>,
}

impl EchoesAgentHost {
    /// headless claude を spawn し、stdout ポンプを起動する。
    ///
    /// stdout の各行は [`EchoesTranslator`] を通り、[`EchoesEvent`] として broadcast される。
    /// `SessionInit` を観測したら session id を cc_session に記録する（resume の SSOT）。
    pub fn spawn(config: EchoesHostConfig) -> anyhow::Result<Self> {
        let claude_path = super::claude_path::resolve(config.claude_cli_path.as_deref());
        let mut cmd = crate::proc::async_command(&claude_path);
        // 親（SP）の env を継承 — spawn_env 済みの PATH 等を引き継ぐ。
        cmd.envs(std::env::vars());
        // cwd 空は「継承」（呼び元の cwd を使う）— test / project_dir 未解決時の防御。
        if !config.cwd.is_empty() {
            cmd.current_dir(&config.cwd);
        }

        // 双方向 stream-json + partial（Step 0 で確定した Act II 駆動形、doc 32 §10）。
        cmd.arg("-p")
            .arg("--input-format")
            .arg("stream-json")
            .arg("--output-format")
            .arg("stream-json")
            .arg("--include-partial-messages")
            .arg("--verbose");

        // 承認の関所（C3）: 承認要求を control protocol で受け、GUI のカードで人が決める。
        //
        // `--permission-prompt-tool stdio` の `stdio` は「MCP tool 名」の位置に入る**特別値**で
        // 意味は逆 — MCP を経由せず **この stdio パイプに `can_use_tool` control_request が飛ぶ**
        // （Agent SDK が canUseTool callback に対し内部で渡すのと同じ形。2.1.250 で実測）。
        // 旧コメントの「--permission-prompt-tool は 2.1.197 で削除済」は誤り（hidden option として現存）。
        //
        // ⚠️ mode の明示が必須。未指定は `auto` に落ち承認要求が 1 回も来ない（実測 2026-08-28）。
        cmd.args(permission_cli_args(&config.permission_mode));
        // 共通積算ルール（§4.3）。argv に直接渡す path なので shell 引用は不要（headersHelper とは違う）。
        cmd.args(system_prompt_cli_args(config.system_prompt_file.as_deref()));

        if let Some(ref model) = config.model {
            cmd.arg("--model").arg(model);
        }
        // `--add-dir` は**渡さない**（`docs/PROJECT-LAYOUT.md` §1.5 ②）。図面は関所を通して
        // 読ませ、[`super::policy::decide`] がポンプ側で自動応答する。
        //
        // sandbox（第 2 層、§4.5 / §1.7）: Bash の書き込みを cwd（`<案件>/GFP/`）に OS レベルで
        // 限定する。承認レイヤは「聞く」層で、ユーザーの `Bash(sd:*)` allow や `auto` の
        // classifier に黙らされる（2026-09-02 の実機で原本が書き換わった）。書けない層が別に要る。
        if let Some(json) = sandbox_settings_json() {
            cmd.arg("--settings").arg(json);
        }
        // resume: session id 保持で文脈継続（Step 0 Spike C で実証）。
        if let Some(ref sid) = config.resume_session_id {
            cmd.arg("--resume").arg(sid);
        }
        // 積算 MCP（SPEC docs/ECHOES-MCP-AUTH.md §3.3）: credential があれば `--mcp-config` で
        // server `gfp` を注入する。キーは **env でだけ**渡し（argv に出さない）、helper script が
        // env から `Gfp-Api-Key` ヘッダを作る。`.mcp.json` の `gfp-oauth` とは別名なので共存する。
        cmd.args(mcp_cli_args(config.mcp.as_ref()));
        if let Some(ref m) = config.mcp
            && let Some(ref key) = m.api_key
        {
            cmd.env(ENV_API_KEY, key);
        }

        cmd.stdin(Stdio::piped());
        cmd.stdout(Stdio::piped());
        cmd.stderr(Stdio::piped());
        // host が drop されたら engine プロセスも殺す（map から外れた headless claude を
        // orphan にしない）。stop() を明示しない撤収経路の安全網。
        cmd.kill_on_drop(true);

        tracing::info!(
            "EchoesAgentHost spawn (project={}, lane={}, resume={:?})",
            config.project,
            config.lane,
            config.resume_session_id.as_deref().unwrap_or("new")
        );

        let mut child = cmd.spawn().map_err(|e| {
            anyhow::anyhow!("headless claude の起動に失敗（PATH に claude があるか確認）: {e}")
        })?;

        let stdin = child
            .stdin
            .take()
            .ok_or_else(|| anyhow::anyhow!("stdin のキャプチャに失敗"))?;
        let stdout = child
            .stdout
            .take()
            .ok_or_else(|| anyhow::anyhow!("stdout のキャプチャに失敗"))?;
        let stderr = child
            .stderr
            .take()
            .ok_or_else(|| anyhow::anyhow!("stderr のキャプチャに失敗"))?;

        let stdin = Arc::new(tokio::sync::Mutex::new(stdin));

        // broadcast: 複数 consumer（echoes_pump / 将来の Act I mirror）に配れる。
        let (event_tx, _rx) = broadcast::channel::<EchoesEvent>(256);

        // stdout ポンプ: 行 → translate → broadcast（+ SessionInit で session 記録 seam）。
        let tx = event_tx.clone();
        let project = config.project.clone();
        let lane = config.lane.clone();
        let recorder = config.recorder.clone();
        let pump_stdin = stdin.clone();
        let spawned_mode = sanitize_permission_mode(&config.permission_mode);
        let pump_policy = config.policy.clone();
        tokio::spawn(async move {
            let mut translator = EchoesTranslator::new();
            let reader = BufReader::new(stdout);
            let mut lines = reader.lines();
            // 起動時の承認モードを GUI へ通知する（セレクタ表示の初期値）。engine は
            // 現在のモードを自発的に流さないので、host が知っている値をここで 1 度出す。
            tracing::info!(target: "echoes", "permission mode: {spawned_mode}");
            let _ = tx.send(EchoesEvent::PermissionMode { mode: spawned_mode });
            while let Ok(Some(line)) = lines.next_line().await {
                // 安全弁（C3）: C3 が答えられない control_request を error で終端する。
                // engine は control_response が来るまで待つため、捨てると会話が無言で固まる
                // （`request_user_dialog` / `elicitation` が該当。実測 2026-08-28）。
                if let Some(rid) = super::translate::unanswerable_control_request(&line) {
                    tracing::warn!(
                        target: "echoes",
                        "未対応 control_request を error で終端（request_id={rid}）"
                    );
                    let json = control_error_json(
                        &rid,
                        "this control_request subtype is not supported by gfp-app",
                    );
                    if let Err(e) = write_line_to(&pump_stdin, &json).await {
                        tracing::warn!(target: "echoes", "control error 応答の送信に失敗: {e}");
                    }
                    continue;
                }
                for event in translator.ingest(&line) {
                    if let EchoesEvent::SessionInit { session_id, .. } = &event {
                        recorder.record(&project, &lane, session_id);
                    }
                    // 承認要求の観測（C3）: 「カードが出ない」ときに *engine が要求を投げて
                    // いないのか / GUI に届いていないのか* を切り分ける材料。承認は engine が
                    // 応答まで turn を止める経路なので、無言で詰まったときの手がかりが要る。
                    if let EchoesEvent::PermissionRequest {
                        request_id,
                        tool_name,
                        input,
                        ..
                    } = &event
                    {
                        // パスポリシー（§4.5）: 案件フォルダ配下の Read は allow / Write は deny を
                        // **人を介さず**返す。図面 30 枚を読ませても人は 1 度も押さない（§7-6c）。
                        // 判断できないもの（Bash / 想定外の場所 / 未紐付け）だけカードへ。
                        if let Some(decision) =
                            super::policy::decide(tool_name, input, &pump_policy)
                        {
                            let verdict = match &decision {
                                PermissionDecision::Allow { .. } => "allow",
                                PermissionDecision::Deny { .. } => "deny",
                            };
                            tracing::info!(
                                target: "echoes",
                                "permission auto-{verdict}: tool={tool_name} request_id={request_id} (policy)"
                            );
                            let json = control_response_json(request_id, &decision);
                            if let Err(e) = write_line_to(&pump_stdin, &json).await {
                                tracing::warn!(target: "echoes", "policy 応答の送信に失敗: {e}");
                            }
                            continue; // カードは出さない
                        }
                        tracing::info!(
                            target: "echoes",
                            "permission request: tool={tool_name} request_id={request_id} (card)"
                        );
                    }
                    // 受信者不在（Closed）は無視 — engine は購読者に依存せず動く。
                    let _ = tx.send(event);
                }
            }
            tracing::debug!("EchoesAgentHost stdout ポンプ終了（project={project}, lane={lane}）");
            // stream 途絶（engine crash / stop）を GUI に可視化する。stdout close =
            // engine プロセス終了だが、従来は debug log に落ちるだけで購読者（chatview）に
            // 届かず「止まった?」が見えなかった（Act I は PTY 切断が xterm に即見える）。
            // 既存 Error 経路に相乗りして chatview に途絶を出す。
            // （stop/crash の区別・EngineExited 専用 variant・再起動ボタンは後続 PR）
            let _ = tx.send(EchoesEvent::Error {
                message: "エンジンとの接続が途絶しました（メッセージ送信で再起動します）"
                    .to_string(),
            });
        });

        // stderr はログのみ。
        let lane_err = config.lane.clone();
        tokio::spawn(async move {
            let reader = BufReader::new(stderr);
            let mut lines = reader.lines();
            while let Ok(Some(line)) = lines.next_line().await {
                tracing::warn!("headless claude stderr (lane={lane_err}): {line}");
            }
        });

        let pid = child.id();
        Ok(Self {
            child,
            stdin,
            event_tx,
            pid,
        })
    }

    /// EchoesEvent の broadcast receiver を得る（echoes_pump などが購読）。
    pub fn subscribe(&self) -> broadcast::Receiver<EchoesEvent> {
        self.event_tx.subscribe()
    }

    /// engine プロセスの pid（spawn 直後に採取。LaneInfo.pid に載せる）。
    pub fn pid(&self) -> Option<u32> {
        self.pid
    }

    /// ユーザープロンプトを engine に投入する（1 ターン開始）。
    ///
    /// `&self`: 内部 Mutex で stdin を直列化（LanePool read lock 下から呼べる）。
    pub async fn submit(&self, prompt: &str) -> anyhow::Result<()> {
        write_line_to(&self.stdin, &user_message_json(prompt)).await
    }

    /// 承認カードの判断を engine に返す（C3）。
    ///
    /// これを返すまで engine は当該 tool を実行せず turn を止めている（実測）ので、
    /// カードを出したら必ず終端させること（GUI 側の責務）。
    pub async fn respond_permission(
        &self,
        request_id: &str,
        decision: &PermissionDecision,
    ) -> anyhow::Result<()> {
        tracing::info!(
            target: "echoes",
            "permission response: request_id={request_id} decision={}",
            match decision {
                PermissionDecision::Allow {
                    updated_permissions,
                } if updated_permissions.is_empty() => "allow",
                PermissionDecision::Allow { .. } => "allow+session",
                PermissionDecision::Deny { .. } => "deny",
            }
        );
        write_line_to(&self.stdin, &control_response_json(request_id, decision)).await
    }

    /// 承認モードを実行中の engine に適用する（C3）。**プロセス再起動を伴わない** —
    /// model 切替（host 差し替え）と違い、走っている会話にそのまま効く。
    pub async fn set_permission_mode(&self, mode: &str) -> anyhow::Result<()> {
        let mode = sanitize_permission_mode(mode);
        let request_id = uuid::Uuid::now_v7().to_string();
        write_line_to(&self.stdin, &set_permission_mode_json(&request_id, &mode)).await?;
        // engine の success 応答（`{mode}` echo）は待たない — 表示は host が知る値で先に
        // 更新する（楽観 UI）。失敗は次 turn の挙動で露見する。
        let _ = self.event_tx.send(EchoesEvent::PermissionMode { mode });
        Ok(())
    }

    /// engine プロセスを停止する（drop でも kill_on_drop が効くが、明示停止用）。
    pub async fn stop(&mut self) -> anyhow::Result<()> {
        self.child.kill().await?;
        Ok(())
    }
}

/// stdin へ 1 行 JSON を書く（actions）。3 経路（submit / 承認応答 / 安全弁）の共通路。
async fn write_line_to(
    stdin: &tokio::sync::Mutex<tokio::process::ChildStdin>,
    json: &str,
) -> anyhow::Result<()> {
    let mut stdin = stdin.lock().await;
    stdin.write_all(json.as_bytes()).await?;
    stdin.write_all(b"\n").await?;
    stdin.flush().await?;
    Ok(())
}

/// stdin 用 user メッセージ JSON を生成する（純関数）。
///
/// 形式: `{"type":"user","message":{"role":"user","content":[{"type":"text","text":"..."}]}}`
fn user_message_json(text: &str) -> String {
    serde_json::json!({
        "type": "user",
        "message": {
            "role": "user",
            "content": [{ "type": "text", "text": text }]
        }
    })
    .to_string()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// sandbox 設定は enabled + escape hatch 閉鎖 + 張れなければ失敗、の 3 点を必ず含む
    /// （§1.7 の事故は「Bash が自由に書けた」ことに尽きる。1 つでも欠けると再現する）。
    #[test]
    fn sandbox_settings_close_every_hole() {
        let json = sandbox_settings_json_for("macos").expect("macOS では注入する");
        let v: serde_json::Value = serde_json::from_str(&json).unwrap();
        assert_eq!(v["sandbox"]["enabled"], true);
        assert_eq!(
            v["sandbox"]["allowUnsandboxedCommands"], false,
            "escape hatch は閉じる"
        );
        assert_eq!(
            v["sandbox"]["failIfUnavailable"], true,
            "静かな退化を許さない"
        );
    }

    /// Windows / Linux には注入しない（レビュー指摘 B）— `failIfUnavailable:true` を渡すと
    /// sandbox 非対応環境で engine が起動しなくなる。
    #[test]
    fn sandbox_is_only_injected_on_macos() {
        assert!(sandbox_settings_json_for("windows").is_none());
        assert!(sandbox_settings_json_for("linux").is_none());
        assert!(sandbox_settings_json_for("macos").is_some());
    }

    /// 共通ルールは path があるときだけ引数になる。空白を含む path でも引用しない
    /// （argv 直渡し。shell 経由の headersHelper とは経路が違う）。
    #[test]
    fn system_prompt_args_only_when_file_given() {
        assert!(system_prompt_cli_args(None).is_empty());
        let p = std::path::Path::new(
            "/Users/x/Library/Application Support/works.gfp.app/rules/estimate.md",
        );
        assert_eq!(
            system_prompt_cli_args(Some(p)),
            vec![
                "--append-system-prompt-file".to_string(),
                "/Users/x/Library/Application Support/works.gfp.app/rules/estimate.md".to_string(),
            ]
        );
    }

    /// 承認関所の引数は常に stdio 経路 + 明示 mode（未指定は auto に落ちる罠の対策）。
    #[test]
    fn permission_cli_args_always_wires_stdio() {
        assert_eq!(
            permission_cli_args("manual"),
            vec![
                "--permission-prompt-tool".to_string(),
                "stdio".to_string(),
                "--permission-mode".to_string(),
                "manual".to_string(),
            ]
        );
    }

    /// 未知 mode は既定へ落ちる（argv に流して CLI 起動を落とさない）。
    #[test]
    fn unknown_permission_mode_falls_back_to_default() {
        assert_eq!(sanitize_permission_mode("manual"), "manual");
        assert_eq!(
            sanitize_permission_mode("bypassPermissions"),
            "bypassPermissions"
        );
        assert_eq!(sanitize_permission_mode(""), DEFAULT_PERMISSION_MODE);
        assert_eq!(sanitize_permission_mode("YOLO"), DEFAULT_PERMISSION_MODE);
        // 全 mode が自分自身へ写る（PERMISSION_MODES と CLI choices の対応の見張り）。
        for m in PERMISSION_MODES {
            assert_eq!(sanitize_permission_mode(m), m);
        }
    }

    /// 既定は auto（配布可能性の起点 — bypassPermissions を既定にしない）。
    #[test]
    fn default_permission_mode_is_not_bypass() {
        assert_eq!(DEFAULT_PERMISSION_MODE, "auto");
        assert!(PERMISSION_MODES.contains(&DEFAULT_PERMISSION_MODE));
    }

    /// allow / allow+updatedPermissions / deny の 3 形（2026-08-28 実測の wire）。
    #[test]
    fn control_response_json_covers_three_decisions() {
        // 1 回だけ許可 — updatedPermissions を**付けない**（付けると恒久ルール化してしまう）。
        let once = control_response_json(
            "rid-1",
            &PermissionDecision::Allow {
                updated_permissions: vec![],
            },
        );
        let v: serde_json::Value = serde_json::from_str(&once).unwrap();
        assert_eq!(v["type"], "control_response");
        assert_eq!(v["response"]["subtype"], "success");
        assert_eq!(v["response"]["request_id"], "rid-1");
        assert_eq!(v["response"]["response"]["behavior"], "allow");
        assert!(v["response"]["response"]["updatedPermissions"].is_null());

        // 以後も許可 — 提案をそのまま返す（GFP はルール文法を解釈しない）。
        let always = control_response_json(
            "rid-2",
            &PermissionDecision::Allow {
                updated_permissions: vec![serde_json::json!({
                    "type": "addRules",
                    "rules": [{"toolName": "Bash"}],
                    "behavior": "allow",
                    "destination": "session",
                })],
            },
        );
        let v: serde_json::Value = serde_json::from_str(&always).unwrap();
        let ups = &v["response"]["response"]["updatedPermissions"];
        assert_eq!(ups[0]["destination"], "session");
        assert_eq!(ups[0]["rules"][0]["toolName"], "Bash");

        // 拒否 — message は Agent への説明チャネル（tool_result に is_error で入る）。
        let denied = control_response_json(
            "rid-3",
            &PermissionDecision::Deny {
                message: "この図面フォルダは触らないで".to_string(),
            },
        );
        let v: serde_json::Value = serde_json::from_str(&denied).unwrap();
        assert_eq!(v["response"]["response"]["behavior"], "deny");
        assert_eq!(
            v["response"]["response"]["message"],
            "この図面フォルダは触らないで"
        );
    }

    /// 安全弁の error 応答は control_response の error arm（実測形）。
    #[test]
    fn control_error_json_uses_error_arm() {
        let v: serde_json::Value =
            serde_json::from_str(&control_error_json("rid-x", "not supported")).unwrap();
        assert_eq!(v["response"]["subtype"], "error");
        assert_eq!(v["response"]["request_id"], "rid-x");
        assert_eq!(v["response"]["error"], "not supported");
    }

    /// モード変更は host → CLI 方向の control_request（応答は待たない）。
    #[test]
    fn set_permission_mode_json_is_a_control_request() {
        let v: serde_json::Value =
            serde_json::from_str(&set_permission_mode_json("rid-m", "manual")).unwrap();
        assert_eq!(v["type"], "control_request");
        assert_eq!(v["request_id"], "rid-m");
        assert_eq!(v["request"]["subtype"], "set_permission_mode");
        assert_eq!(v["request"]["mode"], "manual");
    }

    /// GUI から来る decision JSON（snake_case）がそのまま deserialize できる。
    #[test]
    fn permission_decision_deserializes_from_ipc_shape() {
        let allow: PermissionDecision = serde_json::from_str(r#"{"behavior":"allow"}"#).unwrap();
        assert!(matches!(
            allow,
            PermissionDecision::Allow { ref updated_permissions } if updated_permissions.is_empty()
        ));
        let always: PermissionDecision = serde_json::from_str(
            r#"{"behavior":"allow","updated_permissions":[{"type":"addRules"}]}"#,
        )
        .unwrap();
        assert!(matches!(
            always,
            PermissionDecision::Allow { ref updated_permissions } if updated_permissions.len() == 1
        ));
        let deny: PermissionDecision =
            serde_json::from_str(r#"{"behavior":"deny","message":"やめて"}"#).unwrap();
        assert!(matches!(deny, PermissionDecision::Deny { ref message } if message == "やめて"));
    }

    /// 積算 MCP 注入の引数は Some のときだけ `--mcp-config <json>`、None なら増えない。
    #[test]
    fn mcp_cli_args_only_when_injected() {
        assert!(mcp_cli_args(None).is_empty());
        let inj = McpInject {
            api_key: Some("gfp_secret".into()),
            mcp_config_json: "{\"mcpServers\":{}}".into(),
        };
        let args = mcp_cli_args(Some(&inj));
        assert_eq!(
            args,
            vec![
                "--mcp-config".to_string(),
                "{\"mcpServers\":{}}".to_string()
            ]
        );
        // キー本体は argv に出ない（env で渡す）。
        assert!(!args.iter().any(|a| a.contains("gfp_secret")));
    }

    #[test]
    fn user_message_json_is_valid_stream_json() {
        let json = user_message_json("こんにちは");
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(v["type"], "user");
        assert_eq!(v["message"]["role"], "user");
        assert_eq!(v["message"]["content"][0]["type"], "text");
        assert_eq!(v["message"]["content"][0]["text"], "こんにちは");
    }

    #[test]
    fn user_message_json_escapes_quotes_and_newlines() {
        // quote / 改行 / バックスラッシュを含むプロンプトでも valid JSON 1 行になる。
        let tricky = "say \"hi\"\nnext\tline \\ end";
        let json = user_message_json(tricky);
        assert!(
            !json.contains('\n'),
            "serialized JSON は 1 行（生改行なし）"
        );
        let v: serde_json::Value = serde_json::from_str(&json).expect("valid json");
        assert_eq!(v["message"]["content"][0]["text"], tricky);
    }

    /// 実機統合: headless claude を spawn → submit → EchoesEvent 列を受け取り、
    /// SessionInit / MessageChunk(PONG) / TurnCompleted が揃うことを確認する。
    /// `cargo test -p vantage-point --ignored echoes_host_roundtrip` で実行（要 claude CLI）。
    #[tokio::test]
    #[ignore = "requires claude CLI + subscription"]
    async fn echoes_host_roundtrip() {
        use std::time::Duration;

        let tmp = tempfile::tempdir().expect("tempdir");
        let mut host = EchoesAgentHost::spawn(EchoesHostConfig {
            cwd: tmp.path().to_string_lossy().to_string(),
            project: "gfp-test".to_string(),
            lane: "spike".to_string(),
            resume_session_id: None,
            model: Some("haiku".to_string()),
            claude_cli_path: None,
            policy: super::super::policy::PathPolicy::none(),
            system_prompt_file: None,
            permission_mode: DEFAULT_PERMISSION_MODE.to_string(),
            mcp: None,
            recorder: std::sync::Arc::new(NoopRecorder),
        })
        .expect("spawn host");

        let mut rx = host.subscribe();
        host.submit("Reply with exactly: PONG")
            .await
            .expect("submit");

        let mut got_init = false;
        let mut text = String::new();
        let mut got_done = false;
        let deadline = tokio::time::Instant::now() + Duration::from_secs(90);
        while tokio::time::Instant::now() < deadline {
            match tokio::time::timeout(Duration::from_secs(90), rx.recv()).await {
                Ok(Ok(ev)) => match ev {
                    EchoesEvent::SessionInit { session_id, .. } => {
                        assert!(!session_id.is_empty());
                        got_init = true;
                    }
                    EchoesEvent::MessageChunk { text: t } => text.push_str(&t),
                    EchoesEvent::TurnCompleted { .. } => {
                        got_done = true;
                        break;
                    }
                    EchoesEvent::Error { message } => panic!("engine error: {message}"),
                    _ => {}
                },
                _ => break,
            }
        }
        host.stop().await.ok();

        assert!(got_init, "SessionInit を受信");
        assert!(got_done, "TurnCompleted を受信");
        assert!(
            text.to_uppercase().contains("PONG"),
            "本文に PONG を含む: {text:?}"
        );
    }
}
