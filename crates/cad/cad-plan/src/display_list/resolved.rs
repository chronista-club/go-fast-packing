//! groupの見た目を解決する描画先向けの入口。SVGの保持形式は変更しない。

use super::{Command, DisplayList, Layer, Length, Shape, Style, TextRun};
use std::fmt::Write as _;

/// 色はsRGBの8bit RGB。Noneは塗り/線なし。長さの単位は変換しない。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedStyle {
    pub fill: Option<[u8; 3]>,
    pub fill_opacity: f64,
    pub stroke: Option<[u8; 3]>,
    pub stroke_width: Length,
    pub dash: Vec<Length>,
    /// 祖先groupと当該項目のopacityの積。groupを一度合成するSVGの近似。
    pub opacity: f64,
    /// 未指定はNone。文字に至ってもNoneならMissingFontSizeを返す。
    pub font_size: Option<Length>,
    pub text_anchor_middle: bool,
}

/// 描く順に返す項目。形と画像bytesは借用し、複製しない。Pointは返さない。
#[derive(Debug, Clone, PartialEq)]
pub struct ResolvedItem<'a> {
    pub command_index: usize,
    pub layer: Layer,
    pub source: Option<usize>,
    pub shape: &'a Shape,
    pub style: ResolvedStyle,
    /// 最上位BeginGroupを0から数える（空groupも数える）。group外はNone。
    pub top_level_group: Option<usize>,
}

#[derive(Debug, Clone, PartialEq, thiserror::Error)]
pub enum ResolveError {
    #[error("解釈できない色: command {command}: {value}")]
    UnsupportedColor { command: usize, value: String },
    #[error("文字の大きさが指定されていない: command {command}")]
    MissingFontSize { command: usize },
    #[error("groupの開始と終了が対応していない: command {command}")]
    UnbalancedGroup { command: usize },
    #[error("不透明度が有限でない: command {command}: {value}")]
    InvalidOpacity { command: usize, value: f64 },
}

impl Default for ResolvedStyle {
    fn default() -> Self {
        Self {
            fill: Some([0, 0, 0]),
            fill_opacity: 1.0,
            stroke: None,
            stroke_width: Length::DrawingMm(1.0),
            dash: vec![],
            opacity: 1.0,
            font_size: None,
            text_anchor_middle: false,
        }
    }
}

impl DisplayList {
    /// 継承と上書きを解き、Point以外を元の描画順で返す。誤った色・group・未指定文字サイズはエラー。
    pub fn resolved_items(&self) -> Result<Vec<ResolvedItem<'_>>, ResolveError> {
        let mut stack = vec![(ResolvedStyle::default(), None)];
        let mut next_group = 0;
        let mut items = Vec::with_capacity(self.commands.len());
        for (command_index, command) in self.commands.iter().enumerate() {
            let (parent, top_level_group) = stack.last().expect("root style remains on stack");
            match command {
                Command::BeginGroup { style, .. } => {
                    let group = if stack.len() == 1 {
                        let group = next_group;
                        next_group += 1;
                        Some(group)
                    } else {
                        *top_level_group
                    };
                    stack.push((apply_style(parent, style, command_index)?, group));
                }
                Command::EndGroup => {
                    if stack.len() == 1 {
                        return Err(ResolveError::UnbalancedGroup {
                            command: command_index,
                        });
                    }
                    stack.pop();
                }
                Command::Draw(draw) => {
                    if matches!(draw.shape, Shape::Point { .. }) {
                        continue;
                    }
                    let style = apply_style(parent, &draw.style, command_index)?;
                    if matches!(draw.shape, Shape::Text { .. }) && style.font_size.is_none() {
                        return Err(ResolveError::MissingFontSize {
                            command: command_index,
                        });
                    }
                    items.push(ResolvedItem {
                        command_index,
                        layer: draw.layer,
                        source: draw.source,
                        shape: &draw.shape,
                        style,
                        top_level_group: *top_level_group,
                    });
                }
            }
        }
        if stack.len() != 1 {
            return Err(ResolveError::UnbalancedGroup {
                command: self.commands.len(),
            });
        }
        Ok(items)
    }
}

fn apply_style(
    parent: &ResolvedStyle,
    properties: &[Style],
    command: usize,
) -> Result<ResolvedStyle, ResolveError> {
    let mut style = parent.clone();
    // Opacityは継承値ではない。同じ要素の最後の指定を、祖先の積へ一度だけ掛ける。
    let mut opacity = 1.0;
    for property in properties {
        match property {
            Style::Fill(value) => {
                style.fill = value.as_deref().map(|v| color(v, command)).transpose()?
            }
            Style::Stroke(value) => {
                style.stroke = value.as_deref().map(|v| color(v, command)).transpose()?
            }
            Style::StrokeWidth(value) => style.stroke_width = *value,
            Style::Dash(value) => style.dash.clone_from(value),
            Style::FillOpacity(value) => style.fill_opacity = alpha(*value, command)?,
            Style::Opacity(value) => opacity = alpha(*value, command)?,
            Style::FontSize(value) => style.font_size = Some(*value),
            Style::TextAnchorMiddle => style.text_anchor_middle = true,
        }
    }
    style.opacity = parent.opacity * opacity;
    Ok(style)
}

fn alpha(value: f64, command: usize) -> Result<f64, ResolveError> {
    if value.is_finite() {
        Ok(value.clamp(0.0, 1.0))
    } else {
        Err(ResolveError::InvalidOpacity { command, value })
    }
}

fn color(value: &str, command: usize) -> Result<[u8; 3], ResolveError> {
    let trimmed = value.trim();
    if trimmed.eq_ignore_ascii_case("black") {
        return Ok([0, 0, 0]);
    }
    if trimmed.eq_ignore_ascii_case("white") {
        return Ok([255, 255, 255]);
    }
    let invalid = || ResolveError::UnsupportedColor {
        command,
        value: value.into(),
    };
    let hex = trimmed.strip_prefix('#').ok_or_else(invalid)?;
    let digits: Option<Vec<u8>> = hex
        .bytes()
        .map(|b| (b as char).to_digit(16).map(|n| n as u8))
        .collect();
    match digits.as_deref() {
        Some([r, g, b]) => Ok([r * 17, g * 17, b * 17]),
        Some([r1, r2, g1, g2, b1, b2]) => Ok([r1 * 16 + r2, g1 * 16 + g2, b1 * 16 + b2]),
        _ => Err(invalid()),
    }
}

/// 面積・寸法・リテラルを描画用の文字列にする。XMLエスケープは描画先の責務。
pub fn format_text_runs(runs: &[TextRun]) -> String {
    let mut text = String::new();
    for run in runs {
        match run {
            TextRun::Literal { text: literal } => text.push_str(literal),
            TextRun::Fixed { value, decimals } => {
                let _ = write!(text, "{value:.decimals$}");
            }
            TextRun::Dimension { mm } => {
                let _ = write!(text, "{:.0}", mm.round());
            }
        }
    }
    text
}
