//! 通り芯システム (意-004: 通り芯)

use serde::{Deserialize, Serialize};

/// 通り芯の1本
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridAxis {
    /// 符号（"A", "B", "1", "X1" 等）
    pub symbol: String,
    /// 位置 (mm) — 原点からの距離
    pub position: f64,
}

impl GridAxis {
    pub fn new(symbol: impl Into<String>, position: f64) -> Self {
        Self {
            symbol: symbol.into(),
            position,
        }
    }
}

/// 通り芯システム
///
/// X 方向（東西、通常アルファベット）と Y 方向（南北、通常数字）で構成。
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GridSystem {
    /// X 方向の通り芯（東西方向、通常 A, B, C...）
    pub x_axes: Vec<GridAxis>,
    /// Y 方向の通り芯（南北方向、通常 1, 2, 3...）
    pub y_axes: Vec<GridAxis>,
}

impl GridSystem {
    pub fn new() -> Self {
        Self::default()
    }

    /// X 方向のスパン一覧 (mm) — 隣接する通り芯間の距離
    pub fn x_spans(&self) -> Vec<(String, f64)> {
        spans(&self.x_axes)
    }

    /// Y 方向のスパン一覧 (mm)
    pub fn y_spans(&self) -> Vec<(String, f64)> {
        spans(&self.y_axes)
    }

    /// 符号から通り芯を検索（X/Y両方から）
    pub fn find_axis(&self, symbol: &str) -> Option<&GridAxis> {
        self.x_axes
            .iter()
            .chain(self.y_axes.iter())
            .find(|a| a.symbol == symbol)
    }
}

fn spans(axes: &[GridAxis]) -> Vec<(String, f64)> {
    if axes.len() < 2 {
        return Vec::new();
    }
    let mut sorted: Vec<_> = axes.iter().collect();
    sorted.sort_by(|a, b| a.position.partial_cmp(&b.position).unwrap());
    sorted
        .windows(2)
        .map(|w| {
            let name = format!("{}-{}", w[0].symbol, w[1].symbol);
            let span = (w[1].position - w[0].position).abs();
            (name, span)
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn test_spans() {
        let mut grid = GridSystem::new();
        grid.x_axes = vec![
            GridAxis::new("A", 0.0),
            GridAxis::new("B", 6_000.0),
            GridAxis::new("C", 12_000.0),
        ];
        let spans = grid.x_spans();
        assert_eq!(spans.len(), 2);
        assert_eq!(spans[0], ("A-B".to_string(), 6_000.0));
        assert_eq!(spans[1], ("B-C".to_string(), 6_000.0));
    }
}
