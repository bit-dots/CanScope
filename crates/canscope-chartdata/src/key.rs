#[derive(
    Clone, Debug, PartialEq, Eq, PartialOrd, Ord, Hash, serde::Serialize, serde::Deserialize,
)]
pub struct SeriesKey {
    pub bus_id: u8,
    pub can_id: u32,
    pub is_extended: bool,
    pub signal_name: Box<str>,
}

#[derive(Clone, Debug, PartialEq)]
pub struct SeriesMeta {
    pub unit: Box<str>,
    pub physical_min: Option<f64>,
    pub physical_max: Option<f64>,
    pub precision: Precision,
}

impl Default for SeriesMeta {
    fn default() -> Self {
        Self {
            unit: Box::<str>::from(""),
            physical_min: None,
            physical_max: None,
            precision: Precision::F32,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Precision {
    F32,
    F64,
}

impl Default for Precision {
    fn default() -> Self {
        Self::F32
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn key() -> SeriesKey {
        SeriesKey {
            bus_id: 1,
            can_id: 0x18ff_1234,
            is_extended: true,
            signal_name: Box::<str>::from("发动机转速/温度"),
        }
    }

    #[test]
    fn series_key_supports_unicode_and_special_characters() {
        let key = key();
        assert_eq!(key.signal_name.as_ref(), "发动机转速/温度");
        assert_eq!(key, key.clone());
    }

    #[test]
    fn default_metadata_uses_f32_and_empty_unit() {
        let meta = SeriesMeta::default();
        assert_eq!(meta.unit.as_ref(), "");
        assert_eq!(meta.precision, Precision::F32);
        assert_eq!(meta.physical_min, None);
        assert_eq!(meta.physical_max, None);
    }
}
