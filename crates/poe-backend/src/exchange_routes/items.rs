//! Cross-market shortlist. Aggregate trades are useful leads even without a
//! single unit of stock. They must never make an item cycle executable.
use super::*;
#[cfg(test)]
mod tests;
pub const CHAOS: Name = "Chaos Orb";
pub const BASES: [Name; 3] = [DIV, CHAOS, EX];

#[derive(Clone, Copy, Debug)]
pub struct History {
    pub paid: u64,
    pub units: u64,
}
impl History {
    pub fn unit(self) -> f64 {
        self.paid as f64 / self.units as f64
    }
}

#[derive(Default)]
pub(super) struct Reference {
    pub at: i64,
    prices: BTreeMap<Name, f64>,
}
impl Reference {
    pub(super) fn read(league: &str) -> Self {
        let mut r = Self::default();
        if let Some(table) = crate::poe2_pricing::Poe2PriceTable::load_cached(league, 60)
            .filter(|t| t.league.eq_ignore_ascii_case(league))
        {
            r.at = table.fetched_at.timestamp();
            for &name in currencies().keys() {
                if let Some(v) = table
                    .by_name
                    .get(&name.to_lowercase())
                    .map(|x| x.divine_value)
                    .filter(|n| n.is_finite() && *n > 0.)
                {
                    r.prices.insert(name, v);
                }
            }
        }
        r
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Side {
    Missing,
    Expired(i64),
    Empty(Source),
    Unknown(i64),
    Stock { top: Quote, capacity: u64 },
}
impl Side {
    pub fn price(self) -> Option<f64> {
        if let Side::Stock { top, .. } = self {
            Some(top.rate())
        } else {
            None
        }
    }
}

#[derive(Clone, Copy, Debug)]
pub struct Market {
    pub base: Name,
    pub history: Option<History>,
    pub normalized: Option<f64>,
    pub buy: Side,
    pub sell: Side,
}
#[derive(Debug)]
pub struct Item {
    pub name: Name,
    pub category: Name,
    pub markets: [Market; 3],
    pub fallback: Option<(i64, f64)>,
    pub reference: Option<f64>,
    // Quotes for the cheapest & dearest completed trades by hourly mean.
    pub difference: Option<(Name, Name, f64)>,
    // Positive = current ask below the historical average in that currency.
    pub discount: Option<(Name, f64)>,
    pub units: u64,
    pub available: usize,
    pub affordable: Option<bool>,
    pub best: Option<Route>,
    pub limited: bool,
}
impl Item {
    pub fn positive(&self) -> bool {
        self.best.as_ref().is_some_and(Route::positive)
    }
    pub fn spread(&self) -> f64 {
        self.difference.map_or(0., |d| d.2)
    }
    pub fn signal(&self) -> f64 {
        self.discount.map_or(0., |d| d.1).max(self.spread())
    }
}

// Return only the best route per item, independent of the main top-12 list.
// Paths may go via either, or both, of the other settlement currencies.
fn cycles(edges: &Edges, item: Name, p: &Query, limited: &mut bool) -> Option<Route> {
    if p.free_slots == 0
        || !BASES.contains(&p.from)
        || p.to != p.from
        || !(1..=LIMIT).contains(&p.amount)
    {
        return None;
    }
    let mut best: Option<Route> = None;
    let mut check = |path: &[Name]| {
        if path.len() - 1 > p.max_steps as usize {
            return;
        }
        let mut sides = Vec::with_capacity(path.len() - 1);
        for pair in path.windows(2) {
            let Some(side) = edges.get(pair[0]).and_then(|r| r.get(pair[1])) else {
                return;
            };
            sides.push(side.as_slice());
        }
        if let Some(r) = solver::solve(&sides, p, limited) {
            if best.as_ref().is_none_or(|b| r.compare(b).is_lt()) {
                best = Some(r);
            }
        }
    };
    let start = p.from;
    check(&[start, item, start]);
    for a in BASES.into_iter().filter(|&x| x != start) {
        check(&[start, item, a, start]);
        check(&[start, a, item, start]);
        for b in BASES.into_iter().filter(|&x| x != start && x != a) {
            check(&[start, item, a, b, start]);
            check(&[start, a, item, b, start]);
            check(&[start, a, b, item, start]);
        }
    }
    best
}

pub fn screen(book: &Snapshot, p: &Query, manual: &[Manual], now: i64) -> Vec<Item> {
    let q = Query {
        stock_only: true,
        ..p.clone()
    };
    let edges = book.edges(&q, manual, now);
    let mut states = BTreeMap::new();
    if !p.manual_only {
        for pair in &book.scans {
            let status = if !pair.fresh(now) {
                Side::Expired(pair.at)
            } else if pair.top.is_none() {
                Side::Empty(Source::Book(pair.at))
            } else {
                Side::Unknown(pair.at)
            };
            states.insert((pair.have.as_str(), pair.want.as_str()), status);
        }
    }
    for m in manual {
        let status = if !m.fresh(now) {
            Side::Expired(m.time)
        } else if m.stock == 0 {
            Side::Empty(Source::Manual(m.time))
        } else {
            Side::Unknown(m.time)
        };
        states.insert((m.from, m.to), status);
    }
    let side = |a: Name, b: Name| {
        if let Some(rows) = edges.get(a).and_then(|r| r.get(b)) {
            Side::Stock {
                top: rows[0],
                capacity: rows.iter().map(|x| x.cap).sum(),
            }
        } else {
            states.get(&(a, b)).copied().unwrap_or(Side::Missing)
        }
    };
    let recent = book.end > 0 && !book.stale(now);
    let history = |base: Name, item: Name| {
        if recent {
            book.history.get(&(base, item)).copied()
        } else {
            None
        }
    };
    let mut list = Vec::new();
    for &name in currencies().keys().filter(|x| !BASES.contains(x)) {
        let mut values = Vec::with_capacity(3);
        let mut discount: Option<(Name, f64)> = None;
        let mut units = 0;
        let mut available = 0;
        let mut affordable = None;
        let markets = BASES.map(|base| {
            let h = history(base, name);
            let buy = side(base, name);
            let sell = side(name, base);
            let to_div = if base == DIV {
                Some(1.)
            } else {
                history(DIV, base).map(History::unit)
            };
            let normalized = h.zip(to_div).map(|(volume, ratio)| volume.unit() * ratio);
            if let Some(value) = normalized {
                values.push((base, value));
            }
            if let Some(hist) = h {
                units += hist.units;
                if let Some(rate) = buy.price() {
                    let pct = 100. * (1. - 1. / (rate * hist.unit()));
                    if discount.is_none_or(|(_, prior)| pct > prior) {
                        discount = Some((base, pct));
                    }
                }
            }
            available += usize::from(buy.price().is_some()) + usize::from(sell.price().is_some());
            // Filter for scouting only. Any real cycle still needs all individual
            // levels, integer fills and its own gold budget in cycles().
            let in_budget = if base == p.from {
                Some(1.)
            } else {
                history(p.from, base).map(History::unit)
            };
            let price = buy.price().map(f64::recip).or_else(|| h.map(History::unit));
            if let Some((cost, unit)) = price.zip(in_budget) {
                affordable = Some(affordable.unwrap_or(false) || cost * unit <= p.amount as f64);
            }
            Market {
                base,
                history: h,
                normalized,
                buy,
                sell,
            }
        });
        values.sort_by(|a, b| a.1.total_cmp(&b.1));
        let difference = (values.len() >= 2).then(|| {
            let (cheap, min) = values[0];
            let (dear, max) = *values.last().unwrap();
            (cheap, dear, 100. * (max / min - 1.))
        });
        let fallback =
            if values.is_empty() && (0..HOUR).contains(&now.saturating_sub(book.reference.at)) {
                book.reference
                    .prices
                    .get(name)
                    .map(|&v| (book.reference.at, v))
            } else {
                None
            };
        let reference = if values.is_empty() {
            fallback.map(|x| x.1)
        } else {
            Some((values[(values.len() - 1) / 2].1 + values[values.len() / 2].1) / 2.)
        };
        let mut limited = false;
        let best = if available >= 2 {
            cycles(&edges, name, p, &mut limited)
        } else {
            None
        };
        list.push(Item {
            name,
            category: classes::category(name),
            markets,
            reference,
            difference,
            discount,
            units,
            available,
            best,
            limited,
            affordable,
            fallback,
        });
    }
    list
}
