//! GFP native shell — ライブラリ層
//!
//! `main.rs` から使う app モジュール一式。
//! VP (`vp-app`) と同 pattern: tao + wry + Creo UI tokens の native shell。
//!
//! `apps/desktop/ui/dist/index.html` を埋め込み、案件・資料・積算・建築 CAD・Agent の
//! 会話 UI を表示する。各専門 MCP はローカル stdio で注入し、`GFP_PLAN_RENDER=gpu` 指定時は
//! `cad-render` / `plan_gpu` による wgpu 平面図描画を有効化する。現行方針は `docs/LOCAL-FIRST.md`、
//! チャット共有境界は `docs/design/11-shared-agent-chat.md` を参照。

pub mod app;
pub mod appearance;
mod appearance_window;
pub mod auth;
pub mod box_case;
pub mod box_drive;
pub mod box_folders;
pub mod case_setup;
pub mod control;
pub mod creo;
pub mod drive_settings;
pub mod echoes;
pub mod estimate;
pub mod estimate_documents;
pub mod estimate_workspace;
pub mod menu;
pub mod pages;
pub mod phases;
pub mod plan_edit;
pub mod plan_gpu;
pub mod plan_view;
pub mod proc;
pub mod session_snapshot;
pub mod sources;
pub mod startup;
pub mod workflow;
