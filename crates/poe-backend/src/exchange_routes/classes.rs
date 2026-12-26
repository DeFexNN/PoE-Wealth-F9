//! Item filters for the Currency Exchange. Use F7 metadata IDs, since names such
//! as "Astrid's Creativity" and "Idol of Sirrius" hide the underlying families.
use super::{feed, gold, Name};
use std::{collections::HashMap, sync::OnceLock};

pub const CATEGORIES: &[&str] = &[
    "Omens",
    "Runes",
    "Idols",
    "Soul Cores",
    "Ancient Augments",
    "Support Gems",
    "Uncut Gems",
    "Essences",
    "Catalysts",
    "Delirium",
    "Verisium",
    "Expedition",
    "Fragments & Keys",
    "Abyss",
    "Incursion",
    "Conquerors",
    "Flux",
    "Currency",
];

fn classify(id: &str) -> &'static str {
    match id.split_once('/') {
        Some(("SoulCores", key)) if key.starts_with("Rune") || key.starts_with("Emergent") => {
            "Runes"
        }
        Some(("SoulCores", key))
            if key.starts_with("Idol")
                || key.starts_with("Talisman")
                || key.starts_with("Carved") =>
        {
            "Idols"
        }
        Some(("SoulCores", key)) if key.starts_with("SoulCore") => "Soul Cores",
        Some(("SoulCores", _)) => "Ancient Augments",
        Some(("Gem" | "Gems", key)) if key.contains("Uncut") => "Uncut Gems",
        Some(("Gem" | "Gems", _)) => "Support Gems",
        Some(("Expedition", _)) => "Expedition",
        Some(("Pinnacle" | "MapFragments" | "Ultimatum", _)) => "Fragments & Keys",
        Some(("Currency", key)) => match key {
            "CurrencyAfflictionShard" | "CurrencyBreachShard" | "StrongboxKey" => {
                "Fragments & Keys"
            }
            // Subdirectories like Conquerors/ contain keys rather than crafting items.
            k if k.contains('/') => "Fragments & Keys",
            k if k.starts_with("Omen") => "Omens",
            k if k.starts_with("AbyssalBench") => "Abyss",
            k if k.starts_with("Conquerors") => "Conquerors",
            k if k.contains("DistilledEmotion") => "Delirium",
            k if k.contains("Essence") => "Essences",
            k if k.starts_with("CurrencyJewel") => "Catalysts",
            k if k.starts_with("CurrencyIncursion") => "Incursion",
            k if k.starts_with("CurrencyVerisium") || k == "CurrencyRerollRemnant" => "Verisium",
            k if k.starts_with("CurrencyArcaneFlux")
                || k.starts_with("CurrencySetKalguuranSkillGemLevel")
                || k == "CurrencyUpgradeInherentTo20" =>
            {
                "Flux"
            }
            _ => "Currency",
        },
        _ => "Other",
    }
}

pub fn category(name: Name) -> &'static str {
    static INDEX: OnceLock<HashMap<Name, &'static str>> = OnceLock::new();
    INDEX
        .get_or_init(|| {
            feed::names()
                .iter()
                .filter_map(|(&id, &name)| {
                    gold::unit_cost(id)?;
                    Some((name, classify(id)))
                })
                .collect()
        })
        .get(name)
        .copied()
        .unwrap_or("Other")
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::collections::HashSet;

    #[test]
    fn every_priced_name_belongs_to_one_filter() {
        let mut names = HashSet::new();
        let mut categories = HashSet::new();
        for (&id, &name) in feed::names() {
            if gold::unit_cost(id).is_some() {
                assert!(names.insert(name), "duplicate priced name {name}");
                assert_eq!(category(name), classify(id));
                categories.insert(category(name));
            }
        }
        assert_eq!(names.len(), super::super::currencies().len());
        assert_eq!(categories.len(), CATEGORIES.len());
        assert_eq!(categories, CATEGORIES.iter().copied().collect());
    }

    #[test]
    fn id_filters_include_named_variants_and_exclude_unpriced_legacy_ids() {
        for (name, group) in [
            ("Omen of Whittling", "Omens"),
            ("Astrid's Creativity", "Runes"),
            ("Breath of Aldur", "Runes"),
            ("Idol of Sirrius", "Idols"),
            ("Hawk Idol", "Idols"),
            ("Jiquani's Soul Core of Radiance", "Soul Cores"),
            ("Emergent Instinct", "Runes"),
            ("Carved Majesty", "Idols"),
            ("Core Destabiliser", "Incursion"),
            ("The Runefather's Alloy", "Verisium"),
            ("Expedition Logbook", "Expedition"),
            ("Tempered Rune", "Other"),
        ] {
            assert_eq!(category(name), group, "{name}");
        }
    }
}
