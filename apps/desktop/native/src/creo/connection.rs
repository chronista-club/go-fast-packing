//! HTTPと資格情報の境界。GUIへtokenもOAuth応答本文も返さない。
use super::*;
use std::path::PathBuf;
use std::sync::Arc;
use std::time::{Duration, SystemTime, UNIX_EPOCH};

pub const ENDPOINT: &str = "https://mcp.creo-memories.in";
pub const SERVER_NAME: &str = "gfp-creo";

// Debugを導出しない。秘密はKeychainとnativeのメモリにのみ保持する。
#[derive(Clone, Serialize, Deserialize)]
pub struct Credential {
    connection_id: String,
    client_id: String,
    access_token: String,
    refresh_token: String,
    expires_at: u64,
}
pub trait CredentialStore: Send + Sync {
    fn load(&self) -> Result<Option<Credential>>;
    fn save(&self, credential: &Credential) -> Result<()>;
    fn clear(&self) -> Result<()>;
}
pub struct Service {
    endpoint: String,
    http: reqwest::Client,
    store: Arc<dyn CredentialStore>,
    lock_path: PathBuf,
}
impl Service {
    pub fn connection_id(&self) -> Result<Option<String>> {
        self.store
            .load()
            .map(|c| c.map(|c| c.connection_id))
            .map_err(|_| anyhow!("OS資格情報ストアを開けません"))
    }
    pub async fn access_token_for(&self, expected: &str) -> Result<String> {
        ensure!(
            self.connection_id()?.as_deref() == Some(expected),
            "Creoの接続が変わりました。新しい会話から再実行してください"
        );
        let token = self.access_token().await?;
        ensure!(
            self.connection_id()?.as_deref() == Some(expected),
            "Creoの接続が変わりました。新しい会話から再実行してください"
        );
        Ok(token)
    }
    pub fn new() -> Result<Self> {
        Ok(Self {
            endpoint: ENDPOINT.into(),
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(20))
                .redirect(reqwest::redirect::Policy::none())
                .build()?,
            store: Arc::new(KeychainStore),
            lock_path: crate::echoes::workspace::root().join("locks/creo-oauth.lock"),
        })
    }
    #[cfg(test)]
    pub(crate) fn for_test(store: Arc<dyn CredentialStore>, lock_path: PathBuf) -> Self {
        Self {
            endpoint: "http://127.0.0.1:0".into(),
            http: reqwest::Client::new(),
            store,
            lock_path,
        }
    }
    // GUIとstdio子プロセスによるrefresh rotationを直列化する。秘密はlock fileに書かない。
    fn lock(&self) -> Result<gfp_case_store::store::FileLock> {
        if let Some(parent) = self.lock_path.parent() {
            std::fs::create_dir_all(parent)?;
        }
        let file = std::fs::OpenOptions::new()
            .create(true)
            .truncate(false)
            .read(true)
            .write(true)
            .open(&self.lock_path)?;
        gfp_case_store::store::FileLock::try_lock(file)
            .map_err(|_| anyhow!("Creoの接続処理中です。しばらくして再確認してください"))
    }
    pub async fn connect(&self) -> Result<Vec<Atlas>> {
        self.connect_with(|url| {
            open::that(url.as_str()).map_err(|_| anyhow!("認証用ブラウザを開けませんでした"))
        })
        .await
    }
    async fn connect_with(
        &self,
        open_browser: impl FnOnce(&url::Url) -> Result<()>,
    ) -> Result<Vec<Atlas>> {
        let _lock = self.lock()?;
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await?;
        let redirect = format!(
            "http://127.0.0.1:{}/callback",
            listener.local_addr()?.port()
        );
        let registration = self
            .http
            .post(format!("{}/register", self.endpoint))
            .json(&json!({
                "client_name":"GFP Desktop", "redirect_uris":[redirect],
                "grant_types":["authorization_code","refresh_token"],"response_types":["code"],
                "token_endpoint_auth_method":"none","scope":"mcp:tools mcp:memories"
            }))
            .send()
            .await
            .map_err(|_| anyhow!("Creoへ接続できません"))?;
        let registration = checked_json(registration).await?;
        let client_id = registration["client_id"]
            .as_str()
            .filter(|s| !s.is_empty())
            .ok_or_else(|| anyhow!("認証クライアントを登録できません"))?;
        let pkce = crate::auth::pkce::Pkce::generate();
        let state = crate::auth::pkce::generate_state();
        let mut authorize = url::Url::parse(&format!("{}/authorize", self.endpoint))?;
        authorize.query_pairs_mut().extend_pairs([
            ("client_id", client_id),
            ("redirect_uri", &redirect),
            ("response_type", "code"),
            ("scope", "mcp:tools mcp:memories"),
            ("state", &state),
            ("code_challenge", &pkce.challenge),
            ("code_challenge_method", "S256"),
            ("resource", self.endpoint.as_str()),
        ]);
        open_browser(&authorize)?;
        let code =
            tokio::time::timeout(Duration::from_secs(300), receive_callback(listener, &state))
                .await
                .map_err(|_| anyhow!("認証の待ち時間を過ぎました。再接続してください"))??;
        let credential = self
            .token(
                &[
                    ("grant_type", "authorization_code"),
                    ("client_id", client_id),
                    ("code", &code),
                    ("code_verifier", &pkce.verifier),
                    ("redirect_uri", &redirect),
                ],
                client_id,
            )
            .await?;
        let atlases = self.list_with_token(&credential.access_token).await?;
        self.store
            .save(&credential)
            .map_err(|_| anyhow!("Creoの認証情報をOS資格情報ストアへ保存できませんでした"))?;
        Ok(atlases)
    }
    pub async fn check(&self) -> Result<Vec<Atlas>> {
        self.list_with_token(&self.access_token().await?).await
    }
    async fn list_with_token(&self, token: &str) -> Result<Vec<Atlas>> {
        let mut remote = self.remote();
        remote.send(token,&json!({"jsonrpc":"2.0","id":1,"method":"initialize","params":{
            "protocolVersion":"2025-11-25","capabilities":{},"clientInfo":{"name":"gfp-desktop","version":env!("CARGO_PKG_VERSION")}
        }})).await?.ok_or_else(||anyhow!("Creoの初期化応答がありません"))?;
        remote
            .send(
                token,
                &json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            )
            .await?;
        let response=remote.send(token,&json!({"jsonrpc":"2.0","id":2,"method":"tools/call","params":{"name":"list_atlas","arguments":{}}})).await?
            .ok_or_else(||anyhow!("CreoのAtlas応答がありません"))?;
        ensure!(
            response.get("error").is_none(),
            "CreoのAtlas一覧を取得できません"
        );
        atlas_list(response["result"].clone())
    }
    pub fn disconnect(&self) -> Result<()> {
        let _lock = self.lock()?;
        self.store
            .clear()
            .map_err(|_| anyhow!("Creoの認証情報を削除できませんでした"))
    }
    pub async fn access_token(&self) -> Result<String> {
        let _lock = self.lock()?;
        let mut credential = self
            .store
            .load()
            .map_err(|_| anyhow!("OS資格情報ストアを開けません"))?
            .ok_or_else(|| anyhow!("Creoに接続してください"))?;
        if credential.expires_at <= now() + 60 {
            let connection_id = credential.connection_id.clone();
            credential = self
                .token(
                    &[
                        ("grant_type", "refresh_token"),
                        ("client_id", &credential.client_id),
                        ("refresh_token", &credential.refresh_token),
                    ],
                    &credential.client_id,
                )
                .await?;
            credential.connection_id = connection_id;
            self.store.save(&credential).map_err(|_| {
                anyhow!("Creoの更新した認証情報を保存できません。再接続してください")
            })?;
        }
        Ok(credential.access_token)
    }
    async fn token(&self, params: &[(&str, &str)], client_id: &str) -> Result<Credential> {
        let response = self
            .http
            .post(format!("{}/token", self.endpoint))
            .form(params)
            .send()
            .await
            .map_err(|_| anyhow!("Creoの認証応答を確認できません。再接続してください"))?;
        let value = checked_json(response).await?;
        let field = |name: &str| {
            value[name]
                .as_str()
                .filter(|s| !s.is_empty())
                .map(str::to_owned)
                .ok_or_else(|| anyhow!("Creoの認証応答が不正です"))
        };
        ensure!(
            field("token_type")?.eq_ignore_ascii_case("Bearer"),
            "Creoの認証方式が未対応です"
        );
        let lifetime = value["expires_in"]
            .as_u64()
            .filter(|v| *v > 60)
            .ok_or_else(|| anyhow!("Creoの認証期限が不正です"))?;
        Ok(Credential {
            connection_id: uuid::Uuid::now_v7().to_string(),
            client_id: client_id.into(),
            access_token: field("access_token")?,
            refresh_token: field("refresh_token")?,
            expires_at: now().saturating_add(lifetime),
        })
    }
    pub fn remote(&self) -> Remote {
        Remote {
            endpoint: self.endpoint.clone(),
            http: self.http.clone(),
            session: None,
            protocol: None,
        }
    }
}

fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_secs()
}
struct KeychainStore;
impl KeychainStore {
    fn entry() -> Result<keyring::Entry> {
        Ok(keyring::Entry::new(
            crate::auth::store::SERVICE,
            "creo_oauth",
        )?)
    }
}
impl CredentialStore for KeychainStore {
    fn load(&self) -> Result<Option<Credential>> {
        match Self::entry()?.get_password() {
            Ok(raw) => Ok(Some(serde_json::from_str(&raw)?)),
            Err(keyring::Error::NoEntry) => Ok(None),
            Err(e) => Err(e.into()),
        }
    }
    fn save(&self, c: &Credential) -> Result<()> {
        Self::entry()?.set_password(&serde_json::to_string(c)?)?;
        Ok(())
    }
    fn clear(&self) -> Result<()> {
        match Self::entry()?.delete_credential() {
            Ok(()) | Err(keyring::Error::NoEntry) => Ok(()),
            Err(e) => Err(e.into()),
        }
    }
}
async fn checked_json(response: reqwest::Response) -> Result<Value> {
    ensure!(
        response.status().is_success(),
        "Creoの認証に失敗しました (HTTP {})。再接続してください",
        response.status().as_u16()
    );
    let mut response = response;
    let mut body = Vec::new();
    while let Some(chunk) = response
        .chunk()
        .await
        .map_err(|_| anyhow!("Creoの認証応答を確認できません"))?
    {
        ensure!(
            body.len() + chunk.len() <= 65536,
            "Creoの認証応答が大きすぎます"
        );
        body.extend_from_slice(&chunk);
    }
    serde_json::from_slice(&body).map_err(|_| anyhow!("Creoの認証応答を読めません"))
}
async fn receive_callback(listener: tokio::net::TcpListener, state: &str) -> Result<String> {
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    loop {
        let (mut stream, _) = listener.accept().await?;
        let request = tokio::time::timeout(Duration::from_secs(5), async {
            let mut bytes = Vec::new();
            let mut chunk = [0u8; 1024];
            loop {
                let n = stream.read(&mut chunk).await?;
                ensure!(n > 0, "認証の戻り先が閉じられました");
                bytes.extend_from_slice(&chunk[..n]);
                ensure!(bytes.len() <= 8192, "認証応答が大きすぎます");
                if bytes.windows(4).any(|s| s == b"\r\n\r\n") {
                    break;
                }
            }
            String::from_utf8(bytes).map_err(anyhow::Error::from)
        })
        .await
        .map_err(|_| anyhow!("認証の戻り先が応答しません"))??;
        let mut first = request.lines().next().unwrap_or("").split_whitespace();
        let method = first.next();
        let target = first.next().unwrap_or("");
        if method != Some("GET") || !target.starts_with("/callback?") {
            let _ = stream
                .write_all(
                    b"HTTP/1.1 404 Not Found\r\nContent-Length: 0\r\nConnection: close\r\n\r\n",
                )
                .await;
            continue;
        }
        let result = callback_code(target, state);
        let (status, body) = if result.is_ok() {
            ("200 OK", "Authentication received. Return to GFP.")
        } else {
            (
                "400 Bad Request",
                "Authentication failed. Return to GFP and reconnect.",
            )
        };
        let _=stream.write_all(format!("HTTP/1.1 {status}\r\nContent-Type: text/plain\r\nCache-Control: no-store\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await;
        return result;
    }
}

pub struct Remote {
    endpoint: String,
    http: reqwest::Client,
    session: Option<String>,
    protocol: Option<String>,
}
impl Remote {
    pub async fn send(&mut self, token: &str, message: &Value) -> Result<Option<Value>> {
        let mut request = self
            .http
            .post(&self.endpoint)
            .bearer_auth(token)
            .header("Accept", "application/json, text/event-stream")
            .json(message);
        if let Some(session) = &self.session {
            request = request.header("Mcp-Session-Id", session);
        }
        if let Some(protocol) = &self.protocol {
            request = request.header("Mcp-Protocol-Version", protocol);
        }
        let mut response = request
            .send()
            .await
            .map_err(|_| anyhow!("Creoの応答を確認できません。接続を再確認してください"))?;
        ensure!(
            response.status().is_success(),
            "Creoへ接続できません (HTTP {})。接続を再確認してください",
            response.status().as_u16()
        );
        let initialize = message["method"] == "initialize";
        if initialize {
            self.session = response
                .headers()
                .get("Mcp-Session-Id")
                .and_then(|v| v.to_str().ok())
                .map(str::to_owned);
        }
        let Some(id) = message.get("id") else {
            return Ok(None);
        };
        let content_type = response
            .headers()
            .get("Content-Type")
            .and_then(|v| v.to_str().ok())
            .unwrap_or("");
        let sse = content_type.starts_with("text/event-stream");
        ensure!(
            sse || content_type.starts_with("application/json"),
            "Creoの応答形式が未対応です"
        );
        let mut bytes = Vec::new();
        let value = loop {
            let chunk = response
                .chunk()
                .await
                .map_err(|_| anyhow!("Creoの応答が中断しました"))?;
            let done = chunk.is_none();
            if let Some(chunk) = chunk {
                ensure!(
                    bytes.len() + chunk.len() <= 8 * 1024 * 1024,
                    "Creoの応答が大きすぎます"
                );
                bytes.extend_from_slice(&chunk);
            }
            if (sse || done)
                && let Ok(body) = std::str::from_utf8(&bytes)
                && let Some(value) = rpc_message(body, sse, id)?
            {
                break value;
            }
            ensure!(!done, "Creoの応答が完了しませんでした");
        };
        if initialize {
            let protocol = value
                .pointer("/result/protocolVersion")
                .and_then(Value::as_str)
                .ok_or_else(|| anyhow!("Creoとの初期化に失敗しました"))?;
            ensure!(
                ["2024-11-05", "2025-03-26", "2025-06-18", "2025-11-25"].contains(&protocol),
                "Creoのプロトコル版が未対応です"
            );
            self.protocol = Some(protocol.to_owned());
        }
        Ok(Some(value))
    }
}

#[cfg(test)]
mod tests {
    // 設計記録: HTTP fixtureは本物のloopback socketを使う。
    use super::*;
    use std::sync::Mutex;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};
    #[derive(Default)]
    struct MemoryStore {
        value: Mutex<Option<Credential>>,
        fail_save: bool,
    }
    impl CredentialStore for MemoryStore {
        fn load(&self) -> Result<Option<Credential>> {
            Ok(self.value.lock().unwrap().clone())
        }
        fn save(&self, c: &Credential) -> Result<()> {
            ensure!(!self.fail_save, "fixture storage error");
            *self.value.lock().unwrap() = Some(c.clone());
            Ok(())
        }
        fn clear(&self) -> Result<()> {
            *self.value.lock().unwrap() = None;
            Ok(())
        }
    }
    // method/path/bodyを記録し、JSONとSSE・202を返す最小HTTPサーバ。
    async fn fixture() -> (String, Arc<Mutex<Vec<String>>>, tokio::task::JoinHandle<()>) {
        let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let url = format!("http://{}", listener.local_addr().unwrap());
        let log = Arc::new(Mutex::new(Vec::new()));
        let record = log.clone();
        let handle = tokio::spawn(async move {
            loop {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = Vec::new();
                let mut chunk = [0u8; 4096];
                let (header_end, length) = loop {
                    let n = stream.read(&mut chunk).await.unwrap();
                    if n == 0 {
                        return;
                    }
                    bytes.extend_from_slice(&chunk[..n]);
                    if let Some(index) = bytes.windows(4).position(|b| b == b"\r\n\r\n") {
                        let headers = String::from_utf8_lossy(&bytes[..index]);
                        let length = headers
                            .lines()
                            .find_map(|s| {
                                s.to_lowercase()
                                    .strip_prefix("content-length: ")
                                    .and_then(|s| s.parse::<usize>().ok())
                            })
                            .unwrap_or(0);
                        break (index + 4, length);
                    }
                };
                while bytes.len() < header_end + length {
                    let n = stream.read(&mut chunk).await.unwrap();
                    bytes.extend_from_slice(&chunk[..n]);
                }
                let request = String::from_utf8(bytes).unwrap();
                record.lock().unwrap().push(request.clone());
                let body = &request[header_end..];
                let (status, headers, response) = if request.starts_with("POST /register ") {
                    (
                        "201 Created",
                        "Content-Type: application/json\r\n",
                        json!({"client_id":"fixture-client"}).to_string(),
                    )
                } else if request.starts_with("POST /token ") {
                    ("200 OK","Content-Type: application/json\r\n",json!({"access_token":"fixture-access","refresh_token":"fixture-refresh-rotated","expires_in":3600,"token_type":"Bearer"}).to_string())
                } else {
                    let rpc: Value = serde_json::from_str(body).unwrap();
                    match rpc["method"].as_str().unwrap_or("") {
                        "initialize"=>("200 OK","Content-Type: application/json\r\nMcp-Session-Id: fixture-session\r\n",json!({"jsonrpc":"2.0","id":rpc["id"],"result":{"protocolVersion":"2025-11-25","capabilities":{"tools":{}},"serverInfo":{"name":"fixture","version":"1"}}}).to_string()),
                        "notifications/initialized"=>("202 Accepted","",String::new()),
                        "tools/call"=>("200 OK","Content-Type: text/event-stream\r\n",format!("event: message\ndata: {}\n\n",json!({"jsonrpc":"2.0","id":rpc["id"],"result":{"structuredContent":{"items":[{"id":"atl_real","name":"case","path":"/case"}]},"content":[]}}))),
                        _=>("400 Bad Request","",String::new()),
                    }
                };
                stream.write_all(format!("HTTP/1.1 {status}\r\n{headers}Content-Length: {}\r\nConnection: close\r\n\r\n{response}",response.len()).as_bytes()).await.unwrap();
            }
        });
        (url, log, handle)
    }
    fn service(endpoint: String, store: Arc<MemoryStore>, root: &Path) -> Service {
        Service {
            endpoint,
            http: reqwest::Client::builder()
                .timeout(Duration::from_secs(3))
                .redirect(reqwest::redirect::Policy::none())
                .build()
                .unwrap(),
            store,
            lock_path: root.join("oauth.lock"),
        }
    }
    fn browser(url: &url::Url) -> Result<()> {
        let values: std::collections::HashMap<_, _> = url.query_pairs().into_owned().collect();
        assert_eq!(values.get("code_challenge_method").unwrap(), "S256");
        assert_eq!(values.get("client_id").unwrap(), "fixture-client");
        assert_eq!(values.get("response_type").unwrap(), "code");
        let mut callback = url::Url::parse(values.get("redirect_uri").unwrap())?;
        callback
            .query_pairs_mut()
            .append_pair("code", "fixture-code")
            .append_pair("state", values.get("state").unwrap());
        tokio::spawn(async move {
            let _ = reqwest::get(callback).await;
        });
        Ok(())
    }
    #[tokio::test]
    async fn oauth_saves_only_after_mcp_success_and_reuses_secure_credentials() {
        let root = tempfile::tempdir().unwrap();
        let (endpoint, log, server) = fixture().await;
        let store = Arc::new(MemoryStore::default());
        let service = service(endpoint, store.clone(), root.path());
        let atlases = service.connect_with(browser).await.unwrap();
        assert_eq!(atlases[0].id, "atl_real");
        let credential = store.load().unwrap().unwrap();
        assert_eq!(credential.refresh_token, "fixture-refresh-rotated");
        assert_eq!(service.check().await.unwrap()[0].id, "atl_real");
        let requests = log.lock().unwrap();
        assert_eq!(
            requests
                .iter()
                .filter(|r| r.starts_with("POST /token "))
                .count(),
            1,
            "未失効tokenを再利用する"
        );
        assert!(
            requests.iter().any(
                |r| r.contains("grant_type=authorization_code") && r.contains("code_verifier=")
            )
        );
        let initialized = requests
            .iter()
            .find(|r| r.contains("notifications/initialized"))
            .unwrap()
            .to_lowercase();
        assert!(initialized.contains("mcp-session-id: fixture-session"));
        assert!(initialized.contains("mcp-protocol-version: 2025-11-25"));
        assert!(!root.path().join("credential.json").exists());
        server.abort();
    }
    #[tokio::test]
    async fn expired_token_rotates_before_use_and_storage_failure_is_reported() {
        let root = tempfile::tempdir().unwrap();
        let (endpoint, log, server) = fixture().await;
        let store = Arc::new(MemoryStore::default());
        store
            .save(&Credential {
                connection_id: "original".into(),
                client_id: "client".into(),
                access_token: "expired".into(),
                refresh_token: "old-refresh".into(),
                expires_at: 0,
            })
            .unwrap();
        let service = service(endpoint.clone(), store.clone(), root.path());
        assert_eq!(service.access_token().await.unwrap(), "fixture-access");
        assert_eq!(
            store.load().unwrap().unwrap().refresh_token,
            "fixture-refresh-rotated"
        );
        assert_eq!(
            service.connection_id().unwrap().as_deref(),
            Some("original"),
            "refreshで接続のidentityを変えない"
        );
        assert!(
            service.access_token_for("old-login").await.is_err(),
            "前のアカウントのプロセスへ新しい認証情報を渡さない"
        );
        assert!(log.lock().unwrap()[0].contains("grant_type=refresh_token"));
        store.clear().unwrap();
        assert!(service.check().await.is_err(), "未接続を成功扱いしない");
        server.abort();
    }
    #[tokio::test]
    async fn save_failure_does_not_claim_connected() {
        let root = tempfile::tempdir().unwrap();
        let (endpoint, log, server) = fixture().await;
        let store = Arc::new(MemoryStore {
            fail_save: true,
            ..Default::default()
        });
        let service = service(endpoint, store.clone(), root.path());
        assert!(service.connect_with(browser).await.is_err());
        assert!(store.load().unwrap().is_none());
        assert!(
            log.lock().unwrap().iter().any(|r| r.contains("list_atlas")),
            "認証・MCP成功後の保存失敗を観測する"
        );
        server.abort();
    }
    #[tokio::test]
    async fn stdio_preserves_rpc_ids_hides_credentials_and_stops_after_disconnect() {
        let root = tempfile::tempdir().unwrap();
        let (endpoint, log, server) = fixture().await;
        let store = Arc::new(MemoryStore::default());
        let service = service(endpoint, store.clone(), root.path());
        service.connect_with(browser).await.unwrap();
        let connection = service.connection_id().unwrap().unwrap();
        let input=[json!({"jsonrpc":"2.0","id":9,"method":"initialize","params":{"protocolVersion":"2025-11-25","capabilities":{"roots":{}}}}),
            json!({"jsonrpc":"2.0","method":"notifications/initialized"}),
            json!({"jsonrpc":"2.0","id":10,"method":"tools/call","params":{"name":"list_atlas","arguments":{}}})]
            .iter().map(Value::to_string).collect::<Vec<_>>().join("\n")+"\n";
        let mut output = Vec::new();
        crate::creo::stdio::serve(
            &service,
            &connection,
            std::io::Cursor::new(input),
            &mut output,
        )
        .await
        .unwrap();
        let output = String::from_utf8(output).unwrap();
        let replies: Vec<Value> = output
            .lines()
            .map(|l| serde_json::from_str(l).unwrap())
            .collect();
        assert_eq!(replies.len(), 2);
        assert_eq!(replies[0]["id"], 9);
        assert_eq!(replies[1]["id"], 10);
        assert_eq!(
            replies[1].pointer("/result/structuredContent/items/0/id"),
            Some(&json!("atl_real"))
        );
        assert!(!output.contains("fixture-access") && !output.contains("fixture-refresh"));
        assert!(
            !log.lock().unwrap().iter().any(|r| r.contains("\"roots\"")),
            "未対応のclient capabilitiesを広告しない"
        );
        service.disconnect().unwrap();
        let before = log.lock().unwrap().len();
        let mut denied = Vec::new();
        crate::creo::stdio::serve(
            &service,
            &connection,
            std::io::Cursor::new("{\"jsonrpc\":\"2.0\",\"id\":11,\"method\":\"tools/list\"}\n"),
            &mut denied,
        )
        .await
        .unwrap();
        assert!(
            serde_json::from_slice::<Value>(&denied)
                .unwrap()
                .get("error")
                .is_some()
        );
        assert_eq!(
            log.lock().unwrap().len(),
            before,
            "解除後はサーバへ送信しない"
        );
        server.abort();
    }
    #[tokio::test]
    async fn unauthorized_and_silent_servers_never_report_connection_success_or_leak_body() {
        for silent in [false, true] {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let endpoint = format!("http://{}", listener.local_addr().unwrap());
            let server = tokio::spawn(async move {
                let (mut stream, _) = listener.accept().await.unwrap();
                let mut bytes = [0u8; 4096];
                let _ = stream.read(&mut bytes).await;
                if silent {
                    std::future::pending::<()>().await;
                }
                let body = "sensitive-response-body";
                let _=stream.write_all(format!("HTTP/1.1 401 Unauthorized\r\nContent-Type: text/plain\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",body.len()).as_bytes()).await;
            });
            let root = tempfile::tempdir().unwrap();
            let store = Arc::new(MemoryStore::default());
            store
                .save(&Credential {
                    connection_id: "login".into(),
                    client_id: "client".into(),
                    access_token: "fixture-access".into(),
                    refresh_token: "refresh".into(),
                    expires_at: now() + 3600,
                })
                .unwrap();
            let mut service = service(endpoint, store, root.path());
            service.http = reqwest::Client::builder()
                .timeout(Duration::from_millis(100))
                .build()
                .unwrap();
            let error = service.check().await.unwrap_err().to_string();
            assert!(
                !error.contains("sensitive-response-body") && !error.contains("fixture-access")
            );
            if !silent {
                assert!(error.contains("401"));
            }
            server.abort();
        }
    }
}
