//! `gfp_law` — 日本法令コーパス（`Kohei-Wada/houritsu`）の PageIndex 型階層ツリー探索エンジンと stdio MCP サーバ（spec/design 45）。
//!
//! - [`frontmatter`]: `houritsu` の YAML frontmatter（`law_id`, `title`, `abbrev`, `category`, `revision_id`, `amendment`, `source`）解析
//! - [`tree`]: Markdown 見出し階層からの PageIndex 階層ツリー（`node_id`, `title`, `article`, `start_line`, `end_line`, `children`）構築・条文抽出・未施行改正（`upcoming`）との条単位差分・キーワード逆引き
//! - [`corpus`]: ローカルの `houritsu` コーパス（`main` & `upcoming`）と内蔵コア法令シードの統合・同期
//! - [`mcp`]: `gfp-law --mcp-stdio` の 5 ツール（`law_browse`, `law_structure`, `law_content`, `law_search`, `law_sync`）

pub mod corpus;
pub mod frontmatter;
pub mod mcp;
pub mod tree;

#[cfg(test)]
mod tests {
    use rmcp::handler::server::wrapper::Parameters;

    use crate::corpus::LawCorpus;
    use crate::frontmatter::parse_frontmatter;
    use crate::mcp::{BrowseArgs, ContentArgs, LawMcp, SearchArgs, StructureArgs, SyncArgs};
    use crate::tree::{
        build_tree, extract_nodes, filter_tree, normalize_article_query, parse_article_key,
        parse_kanji_or_ascii_num, search_in_markdown,
    };

    const SAMPLE_MAIN: &str = r#"---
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

この法律は、建築物の敷地、構造、設備及び用途に関する最低の基準を定める。

### 第二条（用語の定義）

この法律において次の各号に掲げる用語の意義は、当該各号に定めるところによる。

- 六 延焼のおそれのある部分 隣地境界線から一階にあつては三メートル以下。

### 第七条の二（国土交通大臣等の指定を受けた者による完了検査）

指定確認検査機関が完了検査を行う。

## 附　則

### 第一条（施行期日）

この法律は、公布の日から施行する。
"#;

    const SAMPLE_UPCOMING: &str = r#"---
law_id: "325AC0000000201"
law_num: "昭和二十五年法律第二百一号"
title: "建築基準法"
title_kana: "けんちくきじゅんほう"
abbrev: "建基法"
law_type: "Act"
category: "建築・住宅"
revision_id: "325AC0000000201_20270401_509AC0000000001"
amendment:
  law_id: "509AC0000000001"
  law_num: "令和九年法律第一号"
  title: "建築基準法の一部を改正する法律"
  promulgated: 2026-11-01
  enforced: 2027-04-01
source: "https://laws.e-gov.go.jp/law/325AC0000000201"
---

# 建築基準法

## 第一章　総則

### 第一条（目的）

この法律は、建築物の敷地、構造、設備及び用途に関する最低の基準を定める。

### 第二条（用語の定義）

この法律において次の各号に掲げる用語の意義は、当該各号に定めるところによる。

- 六 延焼のおそれのある部分 隣地境界線から一階にあつては三メートル以下（特定防火対策区域では二・五メートル以下）。

### 第七条の二（国土交通大臣等の指定を受けた者による完了検査）

指定確認検査機関が完了検査を行う。

## 附　則

### 第一条（施行期日）

この法律は、公布の日から施行する。
"#;

    #[test]
    fn frontmatter_extracts_revision_id_and_amendment() {
        let meta = parse_frontmatter(SAMPLE_MAIN).expect("valid frontmatter");
        assert_eq!(meta.law_id, "325AC0000000201");
        assert_eq!(meta.title, "建築基準法");
        assert_eq!(meta.abbrev.as_deref(), Some("建基法"));
        assert_eq!(meta.category.as_deref(), Some("建築・住宅"));
        assert_eq!(meta.revision_id, "325AC0000000201_20261124_508AC0000000023");
        let amend = meta.amendment.expect("amendment block");
        assert_eq!(amend.enforced.as_deref(), Some("2026-11-24"));
        assert_eq!(
            meta.source.as_deref(),
            Some("https://laws.e-gov.go.jp/law/325AC0000000201")
        );
    }

    #[test]
    fn kanji_numbers_and_article_keys_normalize_deterministically() {
        assert_eq!(parse_kanji_or_ascii_num("一"), Some(1));
        assert_eq!(parse_kanji_or_ascii_num("二十八"), Some(28));
        assert_eq!(parse_kanji_or_ascii_num("百二十"), Some(120));
        assert_eq!(parse_kanji_or_ascii_num("千二百三十四"), Some(1234));
        assert_eq!(
            parse_article_key("第二条（用語の定義）").as_deref(),
            Some("2")
        );
        assert_eq!(
            parse_article_key("第七条の二（国土交通大臣等の指定）").as_deref(),
            Some("7-2")
        );
        assert_eq!(normalize_article_query("第2条").as_deref(), Some("2"));
        assert_eq!(normalize_article_query("第二十八条").as_deref(), Some("28"));
        assert_eq!(normalize_article_query("第7条の2").as_deref(), Some("7-2"));
        assert_eq!(normalize_article_query("7-2").as_deref(), Some("7-2"));
        assert_eq!(
            normalize_article_query("附則第1条").as_deref(),
            Some("附則:1")
        );
    }

    #[test]
    fn build_tree_preserves_hierarchy_and_separates_supplementary_articles() {
        let tree = build_tree(SAMPLE_MAIN);
        assert_eq!(tree.len(), 1);
        let root = &tree[0];
        assert_eq!(root.node_id, "0000");
        assert_eq!(root.title, "建築基準法");
        assert_eq!(root.children.len(), 2); // 第一章 と 附則

        let chap1 = &root.children[0];
        assert_eq!(chap1.node_id, "0001");
        assert_eq!(chap1.title, "第一章　総則");
        assert_eq!(chap1.children.len(), 3);
        assert_eq!(chap1.children[0].article.as_deref(), Some("1"));
        assert_eq!(chap1.children[1].article.as_deref(), Some("2"));
        assert_eq!(chap1.children[2].article.as_deref(), Some("7-2"));

        let suppl = &root.children[1];
        assert_eq!(suppl.title, "附　則");
        assert_eq!(suppl.children.len(), 1);
        assert_eq!(
            suppl.children[0].article.as_deref(),
            Some("附則:1"),
            "附則の第一条は本則の第一条と混同しない"
        );

        // max_depth=2 なら章・附則見出しまでで条は折りたたまれる
        let pruned = filter_tree(&tree, None, Some(2));
        assert_eq!(pruned[0].children.len(), 2);
        assert!(pruned[0].children[0].children.is_empty());
    }

    #[test]
    fn extract_nodes_and_compute_upcoming_diff_per_article() {
        // 第1条（未施行改正でも不変）と第2条（未施行改正で変更あり）を同時に引く
        let extracted = extract_nodes(
            SAMPLE_MAIN,
            &[],
            &["第1条".into(), "第2条".into()],
            Some(SAMPLE_UPCOMING),
        );
        assert_eq!(extracted.len(), 2);
        assert_eq!(extracted[0].article.as_deref(), Some("1"));
        let diff1 = extracted[0]
            .upcoming_diff
            .as_ref()
            .expect("upcoming exists");
        assert!(!diff1.changed, "第一条は upcoming でも文言不変");
        assert!(diff1.upcoming_content.is_none());

        assert_eq!(extracted[1].article.as_deref(), Some("2"));
        let diff2 = extracted[1]
            .upcoming_diff
            .as_ref()
            .expect("upcoming exists");
        assert!(diff2.changed, "第二条は upcoming で改正あり");
        assert_eq!(
            diff2.upcoming_revision_id,
            "325AC0000000201_20270401_509AC0000000001"
        );
        assert!(
            diff2
                .upcoming_content
                .as_deref()
                .unwrap()
                .contains("特定防火対策区域では二・五メートル以下")
        );
    }

    #[test]
    fn search_in_markdown_maps_hits_to_deepest_pageindex_node() {
        let hits = search_in_markdown(SAMPLE_MAIN, "延焼のおそれのある部分", 5);
        assert_eq!(hits.len(), 1);
        assert_eq!(hits[0].article.as_deref(), Some("2"));
        assert_eq!(hits[0].title, "第二条（用語の定義）");
    }

    #[test]
    fn corpus_and_mcp_tools_work_out_of_the_box_and_with_local_files() {
        let tmp = tempfile::tempdir().unwrap();
        let main_dir = tmp.path().join("main/laws/act/325");
        let up_dir = tmp.path().join("upcoming/laws/act/325");
        std::fs::create_dir_all(&main_dir).unwrap();
        std::fs::create_dir_all(&up_dir).unwrap();
        std::fs::write(main_dir.join("325AC0000000201.md"), SAMPLE_MAIN).unwrap();
        std::fs::write(up_dir.join("325AC0000000201.md"), SAMPLE_UPCOMING).unwrap();

        let mcp = LawMcp::new(tmp.path().to_path_buf());

        // 1. law_browse
        let browse = mcp.law_browse(Parameters(BrowseArgs {
            category: Some("建築・住宅".into()),
            query: Some("建基法".into()),
            only_upcoming: Some(true),
            limit: None,
        }));
        assert!(browse.is_success());
        let browse_v: serde_json::Value = serde_json::from_str(&browse).unwrap();
        assert_eq!(browse_v["count"], 1);
        assert_eq!(browse_v["laws"][0]["law_id"], "325AC0000000201");
        assert_eq!(browse_v["laws"][0]["has_upcoming_amendment"], true);
        assert_eq!(browse_v["laws"][0]["origin"], "local");

        // 2. law_structure
        let structure = mcp.law_structure(Parameters(StructureArgs {
            law_id: "325AC0000000201".into(),
            parent_node_id: Some("0001".into()),
            max_depth: None,
        }));
        assert!(structure.is_success());
        let struct_v: serde_json::Value = serde_json::from_str(&structure).unwrap();
        assert_eq!(struct_v["structure"][0]["title"], "第一章　総則");
        assert_eq!(
            struct_v["structure"][0]["children"]
                .as_array()
                .unwrap()
                .len(),
            3
        );

        // 3. law_search
        let search = mcp.law_search(Parameters(SearchArgs {
            query: "延焼のおそれ".into(),
            category: None,
            law_ids: None,
            max_laws: None,
            max_hits_per_law: None,
        }));
        assert!(search.is_success());
        let search_v: serde_json::Value = serde_json::from_str(&search).unwrap();
        assert_eq!(search_v["count"], 1);
        let hit_node = search_v["results"][0]["hits"][0]["node_id"]
            .as_str()
            .unwrap()
            .to_string();

        // 4. law_content (by node_id from search)
        let content = mcp.law_content(Parameters(ContentArgs {
            law_id: "325AC0000000201".into(),
            node_ids: Some(vec![hit_node]),
            articles: None,
        }));
        assert!(content.is_success());
        let content_v: serde_json::Value = serde_json::from_str(&content).unwrap();
        assert_eq!(
            content_v["revision_id"],
            "325AC0000000201_20261124_508AC0000000023"
        );
        assert_eq!(content_v["nodes"][0]["upcoming_diff"]["changed"], true);

        // 5. 内蔵シードの建築基準法施行令（ローカルファイル未配置でも引ける）
        let order_content = mcp.law_content(Parameters(ContentArgs {
            law_id: "325CO0000000338".into(),
            node_ids: None,
            articles: Some(vec!["第21条".into()]),
        }));
        assert!(order_content.is_success());
        let order_v: serde_json::Value = serde_json::from_str(&order_content).unwrap();
        assert_eq!(order_v["origin"], "embedded_seed");
        assert!(
            order_v["nodes"][0]["content"]
                .as_str()
                .unwrap()
                .contains("二・一メートル以上")
        );

        // 6. law_sync status
        let sync_st = mcp.law_sync(Parameters(SyncArgs {
            action: Some("status".into()),
        }));
        assert!(sync_st.is_success());
        let sync_v: serde_json::Value = serde_json::from_str(&sync_st).unwrap();
        assert_eq!(sync_v["status"]["local_main_laws"], 1);
        assert_eq!(sync_v["status"]["local_upcoming_laws"], 1);

        // コーパス単体でも未同期ディレクトリで内蔵シードが返る（読み仮名検索・不正 law_id 拒否も確認）
        let empty_tmp = tempfile::tempdir().unwrap();
        let empty_corpus = LawCorpus::new(empty_tmp.path().to_path_buf());
        assert_eq!(empty_corpus.browse(None, None, false, 10).len(), 3);
        assert_eq!(
            empty_corpus
                .browse(None, Some("けんちくきじゅんほう"), false, 10)
                .len(),
            2
        );
        assert!(empty_corpus.load_law_markdown("αβ").is_err());
        assert!(empty_corpus.load_law_markdown("../etc/passwd").is_err());
        assert!(
            empty_corpus
                .sync_from_remote(Some("--upload-pack=evil"))
                .is_err()
        );
        assert!(
            empty_corpus
                .sync_from_remote(Some("ext::sh -c evil"))
                .is_err()
        );
    }
}
