//! cad-pdf のエラー型

use thiserror::Error;

#[derive(Debug, Error)]
pub enum PdfError {
    #[error("PDF を開けませんでした: {0}")]
    Open(String),

    #[error("ページが見つかりません: page_index={0}")]
    PageNotFound(usize),

    #[error("ベクトルデータの抽出に失敗: {0}")]
    Extract(String),

    #[error("PDF実行上限: {0}")]
    ExecutionLimit(String),

    #[error("スケールを推定できませんでした（寸法テキストが見つからない）")]
    ScaleDetection,

    #[error("建物の輪郭を検出できませんでした")]
    BuildingOutline,

    #[error("I/O エラー: {0}")]
    Io(#[from] std::io::Error),
}

pub type Result<T> = std::result::Result<T, PdfError>;
