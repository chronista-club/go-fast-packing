//! Box Drive 一覧表示で用いるフォルダ・ファイル項目の共通型定義。
use serde::{Deserialize, Serialize};

pub const ROOT_FOLDER_NAME: &str = "案件";

#[derive(Debug, Deserialize, Serialize)]
pub struct Folder {
    pub id: String,
    pub name: String,
    #[serde(rename = "type")]
    pub kind: String,
    #[serde(default)]
    pub size: Option<u64>,
    #[serde(default)]
    pub modified_at: Option<String>,
    #[serde(default)]
    pub file_version: Option<FileVersion>,
}

#[derive(Debug, Deserialize, Serialize)]
pub struct FileVersion {
    pub id: String,
}
