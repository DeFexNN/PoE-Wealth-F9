//! Currency Exchange charges gold for each unit requested on the "I Want" side.
//! Gold is paid when placing the order. The digest has no gold field.
//! See https://poe2db.tw/us/Currency_Exchange and https://exileradar.com/poe2/gold-cost.

use std::{collections::HashMap, sync::OnceLock};

const TABLE: &str = include_str!("gold.tsv");

/// Estimated gold per requested unit. Unknown items must not be treated as free.
pub fn unit_cost(id: &str) -> Option<u64> {
    static FEES: OnceLock<HashMap<&'static str, u64>> = OnceLock::new();
    FEES.get_or_init(|| {
        TABLE
            .lines()
            .filter_map(|line| {
                let (key, cost) = line.split_once('\t')?;
                let gold = cost.parse().ok()?;
                (gold > 0).then_some((key, gold))
            })
            .collect()
    })
    .get(id.strip_prefix("Metadata/Items/").unwrap_or(id))
    .copied()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn unit_costs_are_direction_specific() {
        assert_eq!(unit_cost("Currency/CurrencyModValues"), Some(800));
        assert_eq!(
            unit_cost("Metadata/Items/Currency/CurrencyAddModToRare"),
            Some(120)
        );
        assert_eq!(unit_cost("Currency/CurrencyRerollRare"), Some(160));
        assert_eq!(unit_cost("Expedition/Expedition2Logbook"), Some(1_500));
        assert_eq!(unit_cost("Unknown"), None);
        assert_eq!(unit_cost("Expedition/ExpeditionLogbook"), None);
    }

    #[test]
    fn fees_are_positive_unique_and_match_f7_ids() {
        let ids: HashSet<_> = include_str!("../poe2_screenshot/four_tabs/win/runes/exchange.tsv")
            .lines()
            .filter_map(|l| l.split_once('\t').map(|(id, _)| id))
            .collect();
        let mut seen = HashSet::new();
        for line in TABLE.lines().filter(|l| !l.starts_with('#')) {
            let (id, value) = line.split_once('\t').unwrap();
            assert!(ids.contains(id) && seen.insert(id), "{id}");
            let gold: u64 = value.parse().unwrap();
            assert!(gold > 0);
            assert_eq!(unit_cost(id), Some(gold));
        }
        assert!(seen.len() * 100 >= ids.len() * 95);
    }
}
