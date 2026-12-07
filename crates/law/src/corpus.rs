//! 法令コーパス管理（`~/.gfp/houritsu` / `GFP_HOURITSU_DIR`）と建築・建設コア法令の内蔵シード。
//!
//! - ローカルに `houritsu` のファイル群（`<root>/main/laws/...` または `<root>/laws/...`）があればそれを読む。
//! - 未同期（初回起動・オフライン）でも、建築基準法・建築基準法施行令・建設業法・消防法の内蔵シードにより
//!   `law_browse` / `law_structure` / `law_content` / `law_search` が即座に機能する。
//! - `sync_corpus` で `https://github.com/Kohei-Wada/houritsu.git` から `main`（現行施行版）と
//!   `upcoming`（未施行改正版）を shallow checkout / 更新できる。

use std::collections::BTreeMap;
use std::io::{BufRead, BufReader};
use std::path::{Path, PathBuf};
use std::process::Command;
use std::sync::Mutex;

use serde::{Deserialize, Serialize};

use crate::frontmatter::{AmendmentMeta, LawMeta, parse_frontmatter};
use crate::tree::{SearchHit, search_in_markdown};

/// コーパスのルートディレクトリを指定する環境変数。
pub const ENV_HOURITSU_DIR: &str = "GFP_HOURITSU_DIR";
/// `gfp-app` が渡す app support dir 環境変数。
pub const ENV_APP_SUPPORT_DIR: &str = "GFP_APP_SUPPORT_DIR";
/// 既定のアップストリーム URL。
pub const HOURITSU_REPO_URL: &str = "https://github.com/Kohei-Wada/houritsu.git";

/// カタログの 1 エントリ（`law_browse` の返却要素）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CatalogEntry {
    pub law_id: String,
    pub law_num: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub title_kana: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abbrev: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub category: Option<String>,
    pub revision_id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub source: Option<String>,
    pub has_upcoming_amendment: bool,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upcoming_revision_id: Option<String>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub upcoming_amendment: Option<AmendmentMeta>,
    /// `"local"`（同期済みディスク）または `"embedded_seed"`（内蔵コア法令）。
    pub origin: &'static str,
}

/// コーパス全体の全文検索ヒット（法令メタ + 条ノードのヒット一覧）。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusSearchResult {
    pub law_id: String,
    pub title: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub abbrev: Option<String>,
    pub revision_id: String,
    pub hits: Vec<SearchHit>,
}

/// コーパスの同期状態。
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct CorpusStatus {
    pub root_dir: String,
    pub local_main_laws: usize,
    pub local_upcoming_laws: usize,
    pub embedded_seed_laws: usize,
    pub synced: bool,
}

/// 法令コーパスへのアクセスハンドル。
#[derive(Debug)]
pub struct LawCorpus {
    root_dir: PathBuf,
    catalog_cache: Mutex<Option<Vec<CatalogEntry>>>,
}

impl LawCorpus {
    pub fn new(root_dir: PathBuf) -> Self {
        Self {
            root_dir,
            catalog_cache: Mutex::new(None),
        }
    }

    /// 環境変数（`GFP_HOURITSU_DIR` → `GFP_APP_SUPPORT_DIR/houritsu` → `~/.gfp/houritsu`）から解決する。
    pub fn from_env() -> Self {
        if let Some(dir) = std::env::var_os(ENV_HOURITSU_DIR).filter(|v| !v.is_empty()) {
            return Self::new(PathBuf::from(dir));
        }
        if let Some(support) = std::env::var_os(ENV_APP_SUPPORT_DIR).filter(|v| !v.is_empty()) {
            return Self::new(PathBuf::from(support).join("houritsu"));
        }
        let home = std::env::var_os("HOME")
            .or_else(|| std::env::var_os("USERPROFILE"))
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from("."));
        Self::new(home.join(".gfp").join("houritsu"))
    }

    pub fn root_dir(&self) -> &Path {
        &self.root_dir
    }

    /// `main`（現行施行版）の `laws/` ディレクトリ。`<root>/main/laws` または `<root>/laws`。
    fn main_laws_dir(&self) -> Option<PathBuf> {
        let candidate1 = self.root_dir.join("main").join("laws");
        if candidate1.is_dir() {
            return Some(candidate1);
        }
        let candidate2 = self.root_dir.join("laws");
        if candidate2.is_dir() {
            return Some(candidate2);
        }
        None
    }

    /// `upcoming`（未施行改正版）の `laws/` ディレクトリ。`<root>/upcoming/laws`。
    fn upcoming_laws_dir(&self) -> Option<PathBuf> {
        let candidate = self.root_dir.join("upcoming").join("laws");
        candidate.is_dir().then_some(candidate)
    }

    /// 現在のコーパス状態を返す。
    pub fn status(&self) -> CorpusStatus {
        let local_main = self
            .main_laws_dir()
            .map(|d| collect_md_files(&d).len())
            .unwrap_or(0);
        let local_upcoming = self
            .upcoming_laws_dir()
            .map(|d| collect_md_files(&d).len())
            .unwrap_or(0);
        CorpusStatus {
            root_dir: self.root_dir.to_string_lossy().into_owned(),
            local_main_laws: local_main,
            local_upcoming_laws: local_upcoming,
            embedded_seed_laws: EMBEDDED_SEEDS.len(),
            synced: local_main > 0,
        }
    }

    /// 指定した `law_id` の現行施行版（`main`）と未施行改正版（`upcoming`）の Markdown を読み込む。
    pub fn load_law_markdown(
        &self,
        law_id: &str,
    ) -> Result<(String, Option<String>, &'static str), String> {
        let id = law_id.trim();
        if id.is_empty()
            || !id
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
        {
            return Err(format!("不正な law_id です: {law_id:?}"));
        }
        if let Some(main_dir) = self.main_laws_dir()
            && let Some(main_path) = find_law_file(&main_dir, id)
        {
            let main_md = std::fs::read_to_string(&main_path)
                .map_err(|e| format!("法令ファイルを読めません ({}): {e}", main_path.display()))?;
            let upcoming_md = self
                .upcoming_laws_dir()
                .and_then(|up_dir| find_law_file(&up_dir, id))
                .and_then(|p| std::fs::read_to_string(p).ok());
            return Ok((main_md, upcoming_md, "local"));
        }

        if let Some(seed) = EMBEDDED_SEEDS.iter().find(|s| s.law_id == id) {
            return Ok((
                seed.main_md.to_string(),
                seed.upcoming_md.map(str::to_string),
                "embedded_seed",
            ));
        }

        Err(format!(
            "法令 {id:?} が見つかりません。law_browse で law_id を確認するか、未同期の場合は law_sync で houritsu コーパスを同期してください。"
        ))
    }

    /// 法令カタログを分野（`category`）およびキーワード（`query`: 題名・略称・読み・法令番号・ID）で検索する。
    pub fn browse(
        &self,
        category: Option<&str>,
        query: Option<&str>,
        only_upcoming: bool,
        limit: usize,
    ) -> Vec<CatalogEntry> {
        let limit = limit.clamp(1, 200);
        let cat_filter = category.map(str::trim).filter(|s| !s.is_empty());
        let q_filter = query
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .map(str::to_lowercase);

        let all = self.collect_all_entries();
        all.into_iter()
            .filter(|entry| {
                if only_upcoming && !entry.has_upcoming_amendment {
                    return false;
                }
                if let Some(cat) = cat_filter
                    && !entry.category.as_deref().is_some_and(|c| c.contains(cat))
                {
                    return false;
                }
                if let Some(ref q) = q_filter {
                    let matched = entry.law_id.to_lowercase().contains(q)
                        || entry.title.to_lowercase().contains(q)
                        || entry
                            .title_kana
                            .as_deref()
                            .is_some_and(|k| k.to_lowercase().contains(q))
                        || entry.law_num.to_lowercase().contains(q)
                        || entry
                            .abbrev
                            .as_deref()
                            .is_some_and(|a| a.to_lowercase().contains(q))
                        || entry
                            .category
                            .as_deref()
                            .is_some_and(|c| c.to_lowercase().contains(q));
                    if !matched {
                        return false;
                    }
                }
                true
            })
            .take(limit)
            .collect()
    }

    /// 複数法令を横断してキーワードで条文本文を検索し、PageIndex の `node_id` 付きで返す。
    pub fn search(
        &self,
        query: &str,
        category: Option<&str>,
        law_ids: &[String],
        max_laws: usize,
        max_hits_per_law: usize,
    ) -> Vec<CorpusSearchResult> {
        let q = query.trim();
        if q.is_empty() {
            return Vec::new();
        }
        let max_laws = max_laws.clamp(1, 50);
        let max_hits_per_law = max_hits_per_law.clamp(1, 20);
        let cat_filter = category.map(str::trim).filter(|s| !s.is_empty());
        let explicit_ids: Vec<&str> = law_ids
            .iter()
            .map(String::as_str)
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .collect();

        let mut results = Vec::new();
        for (law_id, main_md) in self.iter_law_sources(&explicit_ids) {
            let Ok(meta) = parse_frontmatter(&main_md) else {
                continue;
            };
            if let Some(cat) = cat_filter
                && !meta.category.as_deref().is_some_and(|c| c.contains(cat))
            {
                continue;
            }
            let hits = search_in_markdown(&main_md, q, max_hits_per_law);
            if !hits.is_empty() {
                results.push(CorpusSearchResult {
                    law_id,
                    title: meta.title,
                    abbrev: meta.abbrev,
                    revision_id: meta.revision_id,
                    hits,
                });
                if results.len() >= max_laws {
                    break;
                }
            }
        }
        results
    }

    /// `Kohei-Wada/houritsu` から `main` と `upcoming` を `<root_dir>/main`・`<root_dir>/upcoming` に shallow sync する。
    pub fn sync_from_remote(&self, repo_url: Option<&str>) -> Result<CorpusStatus, String> {
        let url = repo_url
            .map(str::trim)
            .filter(|s| !s.is_empty())
            .unwrap_or(HOURITSU_REPO_URL);
        if url.starts_with('-') || !(url.starts_with("https://") || Path::new(url).is_dir()) {
            return Err(format!("不正な repo_url です: {url:?}"));
        }
        std::fs::create_dir_all(&self.root_dir).map_err(|e| {
            format!(
                "ディレクトリを作成できません ({}): {e}",
                self.root_dir.display()
            )
        })?;

        let run_git = |args: &[&str], label: &str| -> Result<(), String> {
            use std::process::Stdio;
            // stdout は MCP stdio の JSON-RPC 専用ストリームのため、子プロセスの出力を決して継承しない。
            let output = Command::new("git")
                .args(args)
                .stdin(Stdio::null())
                .stdout(Stdio::piped())
                .stderr(Stdio::piped())
                .env("GIT_TERMINAL_PROMPT", "0")
                .output()
                .map_err(|e| format!("{label} の起動に失敗しました: {e}"))?;
            if !output.status.success() {
                let stderr = String::from_utf8_lossy(&output.stderr);
                let detail = stderr.trim();
                if detail.is_empty() {
                    return Err(format!("{label} が失敗しました"));
                }
                return Err(format!("{label} が失敗しました: {detail}"));
            }
            Ok(())
        };

        for branch in ["main", "upcoming"] {
            let target = self.root_dir.join(branch);
            let target_str = target.to_string_lossy();
            if target.join(".git").exists() {
                run_git(
                    &["-C", &target_str, "fetch", "--depth", "1", "origin", branch],
                    &format!("git fetch origin {branch}"),
                )?;
                run_git(
                    &["-C", &target_str, "reset", "--hard", "FETCH_HEAD"],
                    &format!("git reset --hard FETCH_HEAD ({branch})"),
                )?;
            } else {
                if target.exists() {
                    std::fs::remove_dir_all(&target)
                        .map_err(|e| format!("既存の一時ディレクトリを削除できません: {e}"))?;
                }
                run_git(
                    &[
                        "clone",
                        "--depth",
                        "1",
                        "--single-branch",
                        "--branch",
                        branch,
                        "--",
                        url,
                        &target_str,
                    ],
                    &format!("git clone --branch {branch} {url}"),
                )?;
            }
        }
        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = None;
        }
        Ok(self.status())
    }

    fn collect_all_entries(&self) -> Vec<CatalogEntry> {
        if let Ok(guard) = self.catalog_cache.lock()
            && let Some(cached) = guard.as_ref()
        {
            return cached.clone();
        }
        let mut map: BTreeMap<String, CatalogEntry> = BTreeMap::new();

        // 1. まず内蔵シードを登録
        for seed in EMBEDDED_SEEDS {
            if let Ok(meta) = parse_frontmatter(seed.main_md) {
                let up_meta = seed.upcoming_md.and_then(|u| parse_frontmatter(u).ok());
                map.insert(
                    meta.law_id.clone(),
                    build_catalog_entry(meta, up_meta, "embedded_seed"),
                );
            }
        }

        // 2. ローカルコーパスがあれば frontmatter 部分だけ読んで高速に上書き・追加
        if let Some(main_dir) = self.main_laws_dir() {
            let up_dir = self.upcoming_laws_dir();
            for path in collect_md_files(&main_dir) {
                let Ok(meta) = read_frontmatter_only(&path) else {
                    continue;
                };
                let up_meta = up_dir
                    .as_ref()
                    .and_then(|d| find_law_file(d, &meta.law_id))
                    .and_then(|p| read_frontmatter_only(&p).ok());
                map.insert(
                    meta.law_id.clone(),
                    build_catalog_entry(meta, up_meta, "local"),
                );
            }
        }

        let entries: Vec<CatalogEntry> = map.into_values().collect();
        if let Ok(mut guard) = self.catalog_cache.lock() {
            *guard = Some(entries.clone());
        }
        entries
    }

    fn iter_law_sources(&self, explicit_ids: &[&str]) -> Vec<(String, String)> {
        if !explicit_ids.is_empty() {
            return explicit_ids
                .iter()
                .filter_map(|id| {
                    self.load_law_markdown(id)
                        .ok()
                        .map(|(md, _, _)| ((*id).to_string(), md))
                })
                .collect();
        }
        let mut map: BTreeMap<String, String> = BTreeMap::new();
        for seed in EMBEDDED_SEEDS {
            map.insert(seed.law_id.to_string(), seed.main_md.to_string());
        }
        if let Some(main_dir) = self.main_laws_dir() {
            for path in collect_md_files(&main_dir) {
                if let Ok(content) = std::fs::read_to_string(&path)
                    && let Ok(meta) = parse_frontmatter(&content)
                {
                    map.insert(meta.law_id, content);
                }
            }
        }
        map.into_iter().collect()
    }
}

fn build_catalog_entry(
    meta: LawMeta,
    up_meta: Option<LawMeta>,
    origin: &'static str,
) -> CatalogEntry {
    let diff_up = up_meta.filter(|u| u.revision_id != meta.revision_id);
    CatalogEntry {
        law_id: meta.law_id,
        law_num: meta.law_num,
        title: meta.title,
        title_kana: meta.title_kana,
        abbrev: meta.abbrev,
        category: meta.category,
        revision_id: meta.revision_id,
        source: meta.source,
        has_upcoming_amendment: diff_up.is_some(),
        upcoming_revision_id: diff_up.as_ref().map(|u| u.revision_id.clone()),
        upcoming_amendment: diff_up.and_then(|u| u.amendment),
        origin,
    }
}

/// ファイル全体を読まず、先頭の YAML frontmatter（2 回目の `---` まで、最大 64 行）だけを読んで解析する。
fn read_frontmatter_only(path: &Path) -> Result<LawMeta, String> {
    let file = std::fs::File::open(path).map_err(|e| e.to_string())?;
    let reader = BufReader::new(file);
    let mut buf = String::new();
    let mut fence_count = 0usize;
    for (idx, line) in reader.lines().enumerate() {
        if idx > 64 {
            break;
        }
        let line = line.map_err(|e| e.to_string())?;
        if line.trim_end() == "---" {
            fence_count += 1;
        }
        buf.push_str(&line);
        buf.push('\n');
        if fence_count >= 2 {
            break;
        }
    }
    parse_frontmatter(&buf)
}

fn find_law_file(laws_dir: &Path, law_id: &str) -> Option<PathBuf> {
    if law_id.is_empty()
        || !law_id
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '_' || c == '-')
    {
        return None;
    }
    let filename = format!("{law_id}.md");
    let prefix = law_id.get(..3).unwrap_or("");
    // houritsu の標準配置: laws/<type>/<prefix>/<law_id>.md
    for kind in [
        "act",
        "cabinet-order",
        "ministerial-ordinance",
        "rule",
        "constitution",
        "imperial-order",
    ] {
        if !prefix.is_empty() {
            let direct = laws_dir.join(kind).join(prefix).join(&filename);
            if direct.is_file() {
                return Some(direct);
            }
        }
        let flat_kind = laws_dir.join(kind).join(&filename);
        if flat_kind.is_file() {
            return Some(flat_kind);
        }
    }
    let root_direct = laws_dir.join(&filename);
    if root_direct.is_file() {
        return Some(root_direct);
    }
    // フォールバック走査
    collect_md_files(laws_dir)
        .into_iter()
        .find(|p| p.file_name().and_then(|n| n.to_str()) == Some(filename.as_str()))
}

fn collect_md_files(dir: &Path) -> Vec<PathBuf> {
    let mut out = Vec::new();
    collect_md_rec(dir, &mut out);
    out.sort();
    out
}

fn collect_md_rec(dir: &Path, out: &mut Vec<PathBuf>) {
    let Ok(entries) = std::fs::read_dir(dir) else {
        return;
    };
    for entry in entries.flatten() {
        let path = entry.path();
        if path.is_dir() {
            collect_md_rec(&path, out);
        } else if path.extension().and_then(|e| e.to_str()) == Some("md") {
            out.push(path);
        }
    }
}

struct EmbeddedSeed {
    law_id: &'static str,
    main_md: &'static str,
    upcoming_md: Option<&'static str>,
}

/// 初回（`law_sync` 実行前）でも即座に建築・積算の法規照合が機能するコア法令シード。
const EMBEDDED_SEEDS: &[EmbeddedSeed] = &[
    EmbeddedSeed {
        law_id: "325AC0000000201",
        main_md: r#"---
law_id: "325AC0000000201"
law_num: "昭和二十五年法律第二百一号"
title: "建築基準法"
title_kana: "けんちくきじゅんほう"
abbrev: "建基法"
law_type: "Act"
category: "建築・住宅"
revision_id: "325AC0000000201_20261124_508AC0000000023"
amendment:
  law_id: "508AC0000000023"
  law_num: "令和八年法律第二十三号"
  title: "都市再生特別措置法等の一部を改正する法律"
  promulgated: 2026-05-27
  enforced: 2026-11-24
source: "https://laws.e-gov.go.jp/law/325AC0000000201"
---

# 建築基準法

## 第一章　総則

### 第一条（目的）

この法律は、建築物の敷地、構造、設備及び用途に関する最低の基準を定めて、国民の生命、健康及び財産の保護を図り、もつて公共の福祉の増進に資することを目的とする。

### 第二条（用語の定義）

この法律において次の各号に掲げる用語の意義は、当該各号に定めるところによる。

- 一 建築物 土地に定着する工作物のうち、屋根及び柱若しくは壁を有するもの（これに類する構造のものを含む。）、これに附属する門若しくは塀、観覧のための工作物又は地下若しくは高架の工作物内に設ける事務所、店舗、興行場、倉庫その他これらに類する施設をいい、建築設備を含むものとする。
- 二 特殊建築物 学校、体育館、病院、劇場、観覧場、集会場、展示場、百貨店、市場、ダンスホール、遊技場、公衆浴場、旅館、共同住宅、寄宿舎、下宿、工場、倉庫、自動車車庫、危険物の貯蔵場、と畜場、火葬場、汚物処理場その他これらに類する用途に供する建築物をいう。
- 三 建築設備 建築物に設ける電気、ガス、給水、排水、換気、暖房、冷房、消火、排煙若しくは汚物処理の設備又は煙突、昇降機若しくは避雷針をいう。
- 四 居室 居住、執務、作業、集会、娯楽その他これらに類する目的のために継続的に使用する室をいう。
- 五 主要構造部 壁、柱、床、はり、屋根又は階段をいい、建築物の構造上重要でない間仕切壁、間柱、付け柱、揚げ床、最下階の床、回り舞台の床、小ばり、ひさし、局部的な小階段、屋外階段その他これらに類する建築物の部分を除くものとする。
- 六 延焼のおそれのある部分 隣地境界線、道路中心線又は同一敷地内の二以上の建築物（延べ面積の合計が五百平方メートル以内の建築物は、一の建築物とみなす。）相互の外壁間の中心線から、一階にあつては三メートル以下、二階以上にあつては五メートル以下の距離にある建築物の部分をいう。

## 第二章　建築物の敷地、構造及び建築設備

### 第二十八条（居室の採光及び換気）

住宅、学校、病院、診療所、寄宿舎、下宿その他これらに類する建築物で政令で定めるものの居室には、採光のための窓その他の開口部を設け、その採光に有効な部分の面積は、その居室の床面積に対して、住宅にあつては七分の一以上（政令で定める技術的基準に適合する措置を講ずる場合にあつては、十分の一以上）、その他の建築物にあつては五分の一から十分の一までの間において政令で定める割合以上としなければならない。
２ 居室には換気のための窓その他の開口部を設け、その換気に有効な部分の面積は、その居室の床面積に対して、二十分の一以上としなければならない。ただし、政令で定める技術的基準に従つて換気設備を設けた場合においては、この限りでない。

### 第三十五条（特殊建築物等の避難及び消火に関する技術的基準）

学校、病院、劇場、観覧場、集会場、展示場、百貨店、市場、ダンスホール、遊技場、公衆浴場、旅館、共同住宅、寄宿舎、下宿、工場、倉庫、自動車車庫、危険物の貯蔵場、と畜場、火葬場、汚物処理場その他これらに類する用途に供する建築物又は階数が三以上である建築物、政令で定める窓その他の開口部を有しない居室を有する建築物若しくは延べ面積が千平方メートルをこえる建築物にあつては、廊下、階段、出入口その他の避難施設、消火栓、スプリンクラー、貯水槽その他の消火設備、排煙設備、非常用の照明装置及び進入口並びに敷地内の避難上及び消火上必要な通路は、政令で定める技術的基準に従つて、避難上及び消火上支障がないようにしなければならない。
"#,
        upcoming_md: None,
    },
    EmbeddedSeed {
        law_id: "325CO0000000338",
        main_md: r#"---
law_id: "325CO0000000338"
law_num: "昭和二十五年政令第三百三十八号"
title: "建築基準法施行令"
title_kana: "けんちくきじゅんほうしこうれい"
abbrev: "建基法施行令"
law_type: "CabinetOrder"
category: "建築・住宅"
revision_id: "325CO0000000338_20261101_508CO0000000284"
amendment:
  law_id: "508CO0000000284"
  law_num: "令和八年政令第二百八十四号"
  title: "建築基準法施行令の一部を改正する政令"
  promulgated: 2026-09-16
  enforced: 2026-11-01
source: "https://laws.e-gov.go.jp/law/325CO0000000338"
---

# 建築基準法施行令

## 第一章　総則

### 第一節　用語の定義等

#### 第一条（用語の定義）

この政令において次の各号に掲げる用語の意義は、それぞれ当該各号に定めるところによる。

- 一 敷地 一の建築物又は用途上不可分の関係にある二以上の建築物のある一団の土地をいう。
- 二 地階 床が地盤面下にある階で、床面から地盤面までの高さがその階の天井の高さの三分の一以上のものをいう。
- 三 構造耐力上主要な部分 基礎、基礎ぐい、壁、柱、小屋組、土台、斜材、床版、屋根版又は横架材で、建築物の自重若しくは積載荷重、積雪荷重、風圧、土圧若しくは水圧又は地震その他の震動若しくは衝撃を支えるものをいう。

#### 第二条（面積、高さ等の算定方法）

次の各号に掲げる面積、高さ及び階数の算定方法は、それぞれ当該各号に定めるところによる。

- 一 敷地面積 敷地の水平投影面積による。
- 二 建築面積 建築物（地階で地盤面上の一メートル以下にある部分を除く。）の外壁又はこれに代わる柱の中心線（軒、ひさし、はね出し縁その他これらに類するもので当該中心線から水平距離一メートル以上突き出たものがある場合においては、その端から水平距離一メートル後退した線）で囲まれた部分の水平投影面積による。
- 三 床面積 建築物の各階又はその一部で壁その他の区画の中心線で囲まれた部分の水平投影面積による。

## 第二章　一般構造

### 第二節　居室の天井の高さ、床の高さ及び防湿方法

#### 第二十一条（居室の天井の高さ）

居室の天井の高さは、二・一メートル以上でなければならない。
２ 前項の天井の高さは、室の床面から測り、一室で天井の高さが異なる部分がある場合においては、その平均の高さによるものとする。

### 第三節　階段

#### 第二十三条（階段及びその踊場の幅並びに階段のけあげ及び踏面の寸法）

階段及びその踊場の幅並びに階段のけあげ及び踏面の寸法は、次の表によらなければならない。ただし、屋外階段の幅は、第百二十条又は第百二十一条の規定による直通階段にあつては九十センチメートル以上、その他のものにあつては六十センチメートル以上、住宅の階段（共同住宅の共用の階段を除く。）のけあげは二十三センチメートル以下、踏面は十五センチメートル以上とすることができる。
"#,
        upcoming_md: None,
    },
    EmbeddedSeed {
        law_id: "324AC0000000100",
        main_md: r#"---
law_id: "324AC0000000100"
law_num: "昭和二十四年法律第百号"
title: "建設業法"
title_kana: "けんせつぎょうほう"
abbrev: "建設業法"
law_type: "Act"
category: "建築・住宅"
revision_id: "324AC0000000100_20251212_506AC0000000049"
amendment:
  law_id: "506AC0000000049"
  law_num: "令和六年法律第四十九号"
  title: "建設業法及び公共工事の入札及び契約の適正化の促進に関する法律の一部を改正する法律"
  promulgated: 2024-06-14
  enforced: 2025-12-12
source: "https://laws.e-gov.go.jp/law/324AC0000000100"
---

# 建設業法

## 第一章　総則

### 第一条（目的）

この法律は、建設業を営む者の資質の向上、建設工事の請負契約の適正化等を図ることによつて、建設工事の適正な施工を確保し、発注者を保護するとともに、建設業の健全な発達を促進し、もつて公共の福祉の増進に寄与することを目的とする。

## 第三章　建設工事の請負契約

### 第十九条（建設工事の請負契約の内容）

建設工事の請負契約の当事者は、前条の趣旨に従つて、契約の締結に際して次に掲げる事項を書面に記載し、署名又は記名押印をして相互に交付しなければならない。

### 第二十条（建設工事の見積り等）

建設業者は、建設工事の請負契約を締結するに際して、工事内容に応じ、工事の種別ごとの材料費、労務費その他の経費の内訳並びに工事の工程ごとの作業及びその準備に必要な日数を明らかにして、建設工事の見積りを行うよう努めなければならない。
"#,
        upcoming_md: None,
    },
];
