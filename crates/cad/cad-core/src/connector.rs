use serde::{Deserialize, Serialize};
use uuid::Uuid;

#[derive(Debug, Clone, Serialize, Deserialize)]
pub enum Connector {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct Ramp {
    pub id: Uuid,
    pub from: ConnectorEndpoint,
    pub to: ConnectorEndpoint,
    pub gradient_pct: Option<f64>,
    pub length_m: Option<f64>,
    pub width_m: Option<f64>,
}

impl Ramp {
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

#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct ConnectorEndpoint {
    pub space_name: String,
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
