//! League-scoped, per-direction observations. Never synthesize the reverse book.
use super::*;
use serde::{Deserialize, Serialize};
use std::sync::atomic::{AtomicU64, Ordering};

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ScanMode {
    #[default]
    Combined,
    Currency,
    AllToEx,
    Quick,
    Runes,
    Items,
}

/// Each selected item adds six independent market observations to a scan.
pub const ITEM_LIMIT: usize = 20;
pub(crate) const ITEM_MARKETS: [Name; 3] = [EX, DIV, "Chaos Orb"];

#[derive(Default)]
struct Selection {
    league: String,
    names: Vec<Name>,
}
impl Selection {
    fn new(league: &str, names: &[Name]) -> Self {
        if league.trim().is_empty() {
            return Self::default();
        }
        let mut selected = Self {
            league: league.to_owned(),
            names: Vec::new(),
        };
        for &name in names {
            if !ITEM_MARKETS.contains(&name)
                && !selected.names.contains(&name)
                && name.len() <= 80
                && !name.chars().any(char::is_control)
                && currencies().contains_key(name)
            {
                selected.names.push(name);
                if selected.names.len() == ITEM_LIMIT {
                    break;
                }
            }
        }
        selected
    }

    fn snapshot(&self, league: &str) -> Vec<Name> {
        if self.league == league {
            self.names.clone()
        } else {
            Vec::new()
        }
    }
}
static ITEMS: std::sync::Mutex<Selection> = std::sync::Mutex::new(Selection {
    league: String::new(),
    names: Vec::new(),
});

/// Replaces the pending selection without starting or changing an active scan.
pub fn set_items(league: &str, names: &[Name]) {
    let selected = Selection::new(league, names);
    *ITEMS.lock().unwrap_or_else(|e| e.into_inner()) = selected;
}
pub fn items(league: &str) -> Vec<Name> {
    ITEMS
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .snapshot(league)
}

static MODE: std::sync::Mutex<ScanMode> = std::sync::Mutex::new(ScanMode::Combined);
static REV: AtomicU64 = AtomicU64::new(0);
pub fn mode() -> ScanMode {
    *MODE.lock().unwrap_or_else(|e| e.into_inner())
}
pub fn set_mode(mode: ScanMode) {
    *MODE.lock().unwrap_or_else(|e| e.into_inner()) = mode;
}
pub fn revision() -> u64 {
    REV.load(Ordering::Acquire)
}
pub(crate) fn notify() {
    REV.fetch_add(1, Ordering::Release);
}

#[derive(Clone, Debug, Serialize, Deserialize)]
pub struct Pair {
    pub have: String,
    pub want: String,
    pub at: i64,
    pub top: Option<f64>,
    /// [I Have, I Want, Stock in I Want]. Exact displayed integer ratios.
    pub levels: Vec<[u64; 3]>,
}
impl Pair {
    pub fn fresh(&self, now: i64) -> bool {
        (0..MANUAL_TTL).contains(&now.saturating_sub(self.at))
    }
}
#[derive(Default, Serialize, Deserialize)]
struct File {
    league: String,
    pairs: Vec<Pair>,
}
fn path(league: &str) -> std::path::PathBuf {
    feed::directory(league).join("market-depth-v1.json")
}
pub(super) fn read(league: &str) -> Vec<Pair> {
    std::fs::read(path(league))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<File>(&bytes).ok())
        .filter(|f| f.league == league)
        .map(|f| f.pairs)
        .unwrap_or_default()
}
#[cfg(windows)]
pub(crate) fn record(league: &str, pair: Pair) -> anyhow::Result<()> {
    let mut pairs = read(league);
    pairs.retain(|q| {
        (q.want != pair.want || q.have != pair.have) && pair.at.saturating_sub(q.at) < 24 * HOUR
    });
    pairs.insert(0, pair);
    let bytes = serde_json::to_vec_pretty(&File {
        league: league.to_owned(),
        pairs,
    })?;
    crate::config::atomic_write_cache_bytes(&path(league), &bytes)?;
    notify();
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn selection_is_league_scoped_and_uses_only_known_items() {
        let names = [
            DIV,
            "Omen of Chance",
            "Unknown item",
            EX,
            "Omen of Chance",
            "Chaos Orb",
            "Iron Rune",
        ];
        let selection = Selection::new("league", &names);
        assert_eq!(
            selection.snapshot("league"),
            ["Omen of Chance", "Iron Rune"]
        );
        assert!(selection.snapshot("other league").is_empty());
        assert!(Selection::new("", &names).snapshot("").is_empty());
        assert!(Selection::new("league", &ITEM_MARKETS)
            .snapshot("league")
            .is_empty());
    }
    #[test]
    fn first_twenty_distinct_items_stay_in_priority_order() {
        let names: Vec<_> = currencies()
            .keys()
            .copied()
            .filter(|n| !ITEM_MARKETS.contains(n))
            .rev()
            .take(ITEM_LIMIT + 2)
            .collect();
        let selection = Selection::new("league", &names);
        assert_eq!(selection.snapshot("league"), &names[..ITEM_LIMIT]);
    }
}
