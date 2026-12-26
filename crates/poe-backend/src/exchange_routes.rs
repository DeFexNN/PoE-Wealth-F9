//! Read-only currency planner. All inputs are snapshots; never submit an order.
use crate::currency_exchange as feed;
use std::{collections::BTreeMap, sync::OnceLock};

pub mod classes;
pub mod f7;
pub mod gold;
pub mod items;
pub mod ledger;
pub use f7::ScanMode;
mod solver;
pub use solver::{analyse, Report, Route, Step};
#[cfg(test)]
mod tests;

pub type Name = &'static str;
pub const DIV: Name = "Divine Orb";
pub const EX: Name = "Exalted Orb";
pub const ANNUL: Name = "Orb of Annulment";
pub const MANUAL_TTL: i64 = 900;
pub const LIMIT: u64 = 1_000_000_000;
pub const HOUR: i64 = feed::HOUR;
const MAX_VOLUME: u64 = 1_000_000_000_000;

pub fn currencies() -> &'static BTreeMap<Name, u64> {
    static MAP: OnceLock<BTreeMap<Name, u64>> = OnceLock::new();
    MAP.get_or_init(|| {
        feed::names()
            .iter()
            .filter_map(|(&id, &name)| Some((name, gold::unit_cost(id)?)))
            .collect()
    })
}

fn identify(id: &str) -> Option<Name> {
    let key = id.strip_prefix("Metadata/Items/")?;
    gold::unit_cost(key)?;
    feed::names().get(key).copied()
}

pub fn current_hour(now: i64) -> i64 {
    (now - 90).div_euclid(HOUR) * HOUR
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Source {
    Hourly,
    Alva(i64),
    Book(i64),
    Manual(i64),
}
#[derive(Clone, Copy, Debug)]
pub struct Quote {
    pub from: Name,
    pub to: Name,
    // Receive numerator / denominator per one unit offered. Always directional.
    pub numerator: u128,
    pub denominator: u128,
    pub stock: u64,
    pub volume: Option<u64>,
    pub cap: u64,
    pub unit_gold: u64,
    pub manual_ratio: Option<(u64, u64)>,
    pub source: Source,
}
impl Quote {
    pub fn rate(&self) -> f64 {
        self.numerator as f64 / self.denominator as f64
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Manual {
    pub from: Name,
    pub to: Name,
    pub give: u64,
    pub want: u64,
    pub stock: u64,
    pub time: i64,
}
impl Manual {
    pub fn fresh(&self, now: i64) -> bool {
        (0..MANUAL_TTL).contains(&now.saturating_sub(self.time))
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Query {
    pub from: Name,
    // Same currency selects a cycle, including returning untouched principal.
    pub to: Name,
    pub amount: u64,
    pub haircut_bps: u32,
    pub volume_pct: u32,
    pub max_gold: Option<u64>,
    pub manual_only: bool,
    pub stock_only: bool,
    pub via: Option<Name>,
    pub free_slots: u8,
    pub max_steps: u8,
    pub sweep_intermediate: bool,
}
impl Default for Query {
    fn default() -> Self {
        Self {
            from: DIV,
            to: DIV,
            amount: 1,
            haircut_bps: 100,
            volume_pct: 10,
            max_gold: None,
            manual_only: false,
            stock_only: false,
            via: None,
            free_slots: 1,
            max_steps: 4,
            sweep_intermediate: true,
        }
    }
}

#[derive(Default)]
pub struct Snapshot {
    pub scans: Vec<f7::Pair>,
    pub end: i64,
    pub fetched_at: i64,
    pub warning: Option<String>,
    pub traded_pairs: usize,
    pub skipped: usize,
    // Item pricing must also cover thin markets where historical lowest_stock
    // hit zero. These entries are never inserted into the executable graph.
    history: BTreeMap<(Name, Name), items::History>,
    reference: items::Reference,
    sides: Vec<Quote>,
    alva: feed::Observed,
}

pub fn load(league: &str) -> Snapshot {
    let now = chrono::Utc::now().timestamp();
    if league.trim().is_empty() {
        return Snapshot {
            warning: Some("Вибери лігу PoE 2 в налаштуваннях.".into()),
            ..Default::default()
        };
    }
    let scans = f7::read(league);
    let reference = items::Reference::read(league);
    let (hour, warning) = match feed::load_hour(current_hour(now)) {
        Ok(h) => (h, None),
        Err(e) => match feed::cached(now) {
            Ok(h) => (h, Some(format!("Завантажено старий кеш. {e:#}"))),
            Err(_) => {
                return Snapshot {
                    scans,
                    reference,
                    warning: Some(format!("Доступні F7 та ручні курси. {e:#}")),
                    ..Default::default()
                }
            }
        },
    };
    let mut book = Snapshot::from_hour(&hour, league);
    book.reference = reference;
    book.scans = scans;
    book.warning = warning.or_else(|| {
        (book.traded_pairs == 0).then(|| "У зведенні немає угод вибраної ліги.".into())
    });
    if let Some(saved) = std::fs::read(feed::directory(league).join("prices.json"))
        .ok()
        .and_then(|bytes| serde_json::from_slice::<feed::Saved>(&bytes).ok())
        .filter(|s| s.league == league)
    {
        book.alva = saved.items;
    }
    book
}

type Edges = BTreeMap<Name, BTreeMap<Name, Vec<Quote>>>;
impl Snapshot {
    fn from_hour(hour: &feed::Hour, league: &str) -> Self {
        let mut book = Self {
            end: hour.digest.next_change_id,
            fetched_at: hour.fetched_at,
            ..Default::default()
        };
        for m in hour
            .digest
            .markets
            .iter()
            .filter(|m| m.league.eq_ignore_ascii_case(league))
        {
            let [a, b] = m.market_pair.as_slice() else {
                continue;
            };
            let (Some(&av), Some(&bv)) = (m.volume_traded.get(a), m.volume_traded.get(b)) else {
                continue;
            };
            if av == 0 || bv == 0 || av.max(bv) > MAX_VOLUME {
                continue;
            }
            let (Some(an), Some(bn)) = (identify(a), identify(b)) else {
                book.skipped += 1;
                continue;
            };
            if an == bn {
                continue;
            }
            book.traded_pairs += 1;
            for (from, to, id, den, num) in [(an, bn, b, av, bv), (bn, an, a, bv, av)] {
                if items::BASES.contains(&from) {
                    book.history.insert(
                        (from, to),
                        items::History {
                            paid: den,
                            units: num,
                        },
                    );
                }
                // Historical low stock is only a conservative *proxy* for this output side.
                let stock = m.lowest_stock.get(id).copied().unwrap_or(0);
                if stock == 0 {
                    continue;
                }
                book.sides.push(Quote {
                    from,
                    to,
                    stock,
                    volume: Some(num),
                    cap: 0,
                    unit_gold: currencies()[to],
                    numerator: num as u128,
                    denominator: den as u128,
                    source: Source::Hourly,
                    manual_ratio: None,
                });
            }
        }
        book
    }
    pub fn stale(&self, now: i64) -> bool {
        self.end != 0 && (self.end < current_hour(now) || self.end > now)
    }
    pub fn next_expiry(&self, manual: &[Manual], now: i64) -> i64 {
        self.alva
            .values()
            .map(|&(t, _)| t.saturating_add(feed::ALVA_TTL))
            .chain(manual.iter().map(|m| m.time.saturating_add(MANUAL_TTL)))
            .chain(self.scans.iter().map(|m| m.at.saturating_add(MANUAL_TTL)))
            .chain(std::iter::once(self.reference.at.saturating_add(HOUR)))
            .filter(|&t| t > now)
            .min()
            .unwrap_or(i64::MAX)
    }
    fn edges(&self, p: &Query, manual: &[Manual], now: i64) -> Edges {
        let mut edges = Edges::new();
        if !p.manual_only && !p.stock_only && !self.stale(now) {
            for mut q in self.sides.iter().copied() {
                q.cap = q
                    .stock
                    .min(q.volume.unwrap() * p.volume_pct.min(100) as u64 / 100);
                if q.cap == 0 {
                    continue;
                }
                // Old single-price F7 and passive observations are always toward Ex.
                if let Some(&(at, rate)) = self.alva.get(q.from).filter(|&&(at, rate)| {
                    q.to == EX
                        && (0..feed::ALVA_TTL).contains(&now.saturating_sub(at))
                        && (0.0001..=1_000_000.).contains(&rate)
                }) {
                    q.source = Source::Alva(at);
                    q.numerator = (rate * 100_000_000.).round() as u128;
                    q.denominator = 100_000_000;
                } else {
                    // The extrema in a GGG digest are NOT bid and ask. Apply the user's
                    // assumed cost independently in each direction, before integer rounding.
                    q.numerator *= (10_000 - p.haircut_bps.min(10_000)) as u128;
                    q.denominator *= 10_000;
                }
                if q.numerator > 0 {
                    edges.entry(q.from).or_default().insert(q.to, vec![q]);
                }
            }
        }
        let mut scanned = Vec::new();
        if !p.manual_only {
            for pair in self.scans.iter().filter(|pair| pair.fresh(now)) {
                let (Some((&from, _)), Some((&to, _))) = (
                    currencies().get_key_value(pair.have.as_str()),
                    currencies().get_key_value(pair.want.as_str()),
                ) else {
                    continue;
                };
                // Unknown stock or No Stock in a recent scan must not fall back
                // to the hourly average. Still display top ratio in the scan list.
                edges.entry(from).or_default().remove(to);
                if pair.top.is_none() {
                    continue;
                }
                for &[give, want, stock] in &pair.levels {
                    scanned.push(Manual {
                        from,
                        to,
                        give,
                        want,
                        stock,
                        time: pair.at,
                    });
                }
            }
        }
        let mut replaced = std::collections::BTreeSet::new();
        for (m, source) in scanned
            .iter()
            .map(|m| (m, Source::Book(m.time)))
            .chain(manual.iter().map(|m| (m, Source::Manual(m.time))))
        {
            let side = edges.entry(m.from).or_default();
            // An expired observation or "No Stock" must not silently revert to an average.
            if replaced.insert((matches!(source, Source::Manual(_)), m.from, m.to)) || m.stock == 0
            {
                side.remove(m.to);
            }
            if m.from == m.to
                || !m.fresh(now)
                || [m.give, m.want, m.stock]
                    .iter()
                    .any(|x| !(1..=LIMIT).contains(x))
            {
                continue;
            }
            let Some(&unit_gold) = currencies().get(m.to) else {
                continue;
            };
            let mut q = Quote {
                from: m.from,
                to: m.to,
                numerator: m.want as u128,
                denominator: m.give as u128,
                stock: m.stock,
                volume: None,
                cap: m.stock,
                unit_gold,
                source,
                manual_ratio: Some((m.give, m.want)),
            };
            let levels = side.entry(m.to).or_default();
            // Don't let a few units at a nominally better price use a whole
            // indivisible Divine before a full lot one tick further down.
            if m.want > m.give {
                let whole = m.stock * m.give / m.want;
                let bulk = whole * m.want / m.give;
                if bulk < m.stock && (whole + 1) * m.want / m.give > m.stock {
                    let tail = m.stock - bulk;
                    levels.push(Quote {
                        cap: tail,
                        numerator: tail as u128,
                        denominator: 1,
                        ..q
                    });
                    q.cap = bulk;
                }
            }
            if q.cap > 0 {
                levels.push(q)
            }
        }
        for side in edges.values_mut().flat_map(|row| row.values_mut()) {
            side.sort_by(|a, b| (b.numerator * a.denominator).cmp(&(a.numerator * b.denominator)));
        }
        edges
    }
}
