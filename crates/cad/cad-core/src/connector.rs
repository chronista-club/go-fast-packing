//! 階層間 / 空間間の動線接続 (A3: ramp connector backlog)
//!
//! design-spec で `connects-to "studio-basement" via="ramp"` と表現される
//! 「階段ではない動線」を schema 上で表す。Stair / Doorway も将来的に同 enum
//! へ追加予定。
//!
//! 居場所: [`crate::building::Building::connectors`] (Phase 1 は `#[kdl(skip)]`、
//! Phase 2 で `#[kdl(children)]` 化を検討)。

use serde::{Deserialize, Serialize};
use uuid::Uuid;

/// 動線接続 (将来的に Stair / Doorway を variant 追加)
#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Connector {
    /// スロープ
    Ramp(Ramp),
}

impl Connector {
    pub fn id(&self) -> Uuid {
        match self {
            Self::Ramp(r) => r.id,
        }
    }

    pub fn from(&self) -> &ConnectorEndpoint {
        match self {
            Self::Ramp(r) => &r.from,
        }
    }

    pub fn to(&self) -> &ConnectorEndpoint {
        match self {
            Self::Ramp(r) => &r.to,
        }
    }
}

/// スロープの実体
///
/// `gradient_pct` / `length_m` / `width_m` は solver が後で埋める想定で
/// `Option<f64>`。 design-spec 段階では「ramp で繋ぐ」事実のみ確定し、
/// 物理寸法は配置決定後に推論する。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ramp {
    pub id: Uuid,
    /// スロープの始点側 (= access_from)
    pub from: ConnectorEndpoint,
    /// スロープの終点側 (= connects_to.target)
    pub to: ConnectorEndpoint,
    /// 勾配 (%、上り側を正)。solver 未実装段階は None
    pub gradient_pct: Option<f64>,
    /// スロープ全長 (m)。solver 未実装段階は None
    pub length_m: Option<f64>,
    /// 有効幅員 (m)。 None = solver default 適用
    pub width_m: Option<f64>,
}

impl Ramp {
    /// 最小情報 (from / to のみ) で作成。物理寸法は後で埋める。
    pub fn new(from: ConnectorEndpoint, to: ConnectorEndpoint) -> Self {
        Self {
            id: Uuid::now_v7(),
            from,
            to,
            gradient_pct: None,
            length_m: None,
            width_m: None,
        }
    }
}

/// Connector の端点参照 (空間 + 必要なら階)
///
/// 空間名は同一 Building 内でユニークである前提。複数階に同名 Space がある
/// 場合は `floor_name` を併記して曖昧性を解消する。
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorEndpoint {
    /// 接続先 Space の name
    pub space_name: String,
    /// 接続先 Floor の name (省略時は同一 Building 内一意名で解決)
    pub floor_name: Option<String>,
}

impl ConnectorEndpoint {
    pub fn space(name: impl Into<String>) -> Self {
        Self {
            space_name: name.into(),
            floor_name: None,
        }
    }

    pub fn space_on_floor(space: impl Into<String>, floor: impl Into<String>) -> Self {
        Self {
            space_name: space.into(),
            floor_name: Some(floor.into()),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ramp_new_assigns_uuid_and_optional_fields_default_none() {
        let r = Ramp::new(
            ConnectorEndpoint::space("atelier"),
            ConnectorEndpoint::space("studio-basement"),
        );
        assert_eq!(r.from.space_name, "atelier");
        assert_eq!(r.to.space_name, "studio-basement");
        assert!(r.gradient_pct.is_none());
        assert!(r.length_m.is_none());
        assert!(r.width_m.is_none());
        assert!(!r.id.is_nil());
    }

    #[test]
    fn connector_helpers_return_endpoints() {
        let c = Connector::Ramp(Ramp::new(
            ConnectorEndpoint::space("a"),
            ConnectorEndpoint::space_on_floor("b", "B1F"),
        ));
        assert_eq!(c.from().space_name, "a");
        assert_eq!(c.to().space_name, "b");
        assert_eq!(c.to().floor_name.as_deref(), Some("B1F"));
    }
}
