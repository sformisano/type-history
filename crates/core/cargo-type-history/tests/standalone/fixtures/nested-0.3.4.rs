// Release 0.3.4 of cargo-type-history froze this source into nested-ledger-0.3.4.json.
use history_api::{versioned, Schema};
use serde::{Deserialize, Serialize};

#[versioned(stable_name = "shop.money")]
pub struct Money {
    pub amount: u64,
    pub currency: String,
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize, Schema)]
#[serde(deny_unknown_fields)]
pub struct Line {
    pub price: Money,
}

#[versioned(stable_name = "shop.order")]
pub struct Order {
    pub boxed: Option<Box<Money>>,
    pub maybe: Option<Money>,
    pub lines: Vec<Line>,
}
