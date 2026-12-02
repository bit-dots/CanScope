use crate::key::SeriesKey;

const MB: u64 = 1024 * 1024;
const GB: u64 = 1024 * MB;
const MIN_BUDGET: u64 = 256 * MB;
const TOTAL_CAP: u64 = 2 * GB;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct PinToken(pub u64);

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct MemoryBudget {
    pub raw_limit_bytes: u64,
    pub total_limit_bytes: u64,
}

impl MemoryBudget {
    pub fn default_budget() -> Self {
        let available = sysinfo::System::new_all().available_memory();
        let total = (available / 4).clamp(MIN_BUDGET, TOTAL_CAP);
        Self {
            raw_limit_bytes: total,
            total_limit_bytes: total,
        }
    }

    pub fn with_limit(total_limit_bytes: u64) -> Self {
        Self {
            raw_limit_bytes: total_limit_bytes,
            total_limit_bytes: total_limit_bytes,
        }
    }
}

impl Default for MemoryBudget {
    fn default() -> Self {
        Self::default_budget()
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct PinRecord {
    pub token: PinToken,
    pub series: Vec<SeriesKey>,
    pub t0: f64,
    pub t1: f64,
}
