use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct GridAxis {
    pub symbol: String,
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

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct GridSystem {
    pub x_axes: Vec<GridAxis>,
    pub y_axes: Vec<GridAxis>,
}

impl GridSystem {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn x_spans(&self) -> Vec<(String, f64)> {
        spans(&self.x_axes)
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
