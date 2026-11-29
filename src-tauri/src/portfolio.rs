//! Holdings and imports (phase 4). The traits are fixed now so holdings, CSV import and broker connectors plug in
//! later without touching the chart or data code. Nothing implements them in v1.
#![allow(dead_code)]

use serde::{Deserialize, Serialize};

#[derive(Serialize, Deserialize, Clone, Debug)]
pub struct Holding {
    /// Instrument id (ISIN when known).
    pub id: String,
    pub shares: f64,
    /// Average buy price in EUR.
    pub avg_price: f64,
    /// Where it came from: "manual", "csv:scalable", "broker:...".
    pub source: String,
}

/// A source of holdings: a CSV export, a broker API, Finanzfluss Copilot.
pub trait Importer: Send + Sync {
    fn name(&self) -> &'static str;
    fn import(&self, input: &[u8]) -> anyhow::Result<Vec<Holding>>;
}
