use super::*;
use std::cmp::Ordering;

#[derive(Debug, Clone)]
pub struct Fill {
    pub quote: Quote,
    pub spent: u64,
    pub received: u64,
    pub gold: u64,
}
#[derive(Debug, Clone)]
pub struct Step {
    pub fills: Vec<Fill>,
    pub capacity: u64,
    pub quote: Quote,
    pub available: u64,
    pub spent: u64,
    pub received: u64,
    pub left: u64,
    pub gold: u64,
    pub depth_limited: bool,
}
impl Step {
    /// A limit order is charged for its requested amount, even on cancellation.
    /// Submitting the entire available balance can cost more than our smaller plan.
    pub fn full_request(&self) -> (u128, u128) {
        let want = match self.quote.manual_ratio {
            Some((give, want)) => self.available as u128 * want as u128 / give as u128,
            None => self.available as u128 * self.quote.numerator / self.quote.denominator,
        };
        (want, want * self.quote.unit_gold as u128)
    }
}
#[derive(Debug, Clone)]
pub struct Route {
    pub steps: Vec<Step>,
    pub gold: u64,
    pub gold_limited: bool,
    pub depth_limited: bool,
    pub output: u64,
    pub returned: u64,
    pub profit: i64,
    pub cycle: bool,
}
impl Route {
    fn leftover(&self, currency: Name) -> u64 {
        self.steps
            .iter()
            .skip(1)
            .find(|s| s.quote.from == currency)
            .map_or(0, |s| s.left)
    }
    pub fn surplus(&self) -> bool {
        self.steps.iter().skip(1).any(|s| s.left > 0)
    }
    pub fn positive(&self) -> bool {
        self.cycle && (self.profit > 0 || self.profit == 0 && self.surplus())
    }
    fn compare(&self, other: &Self) -> Ordering {
        let metric = if self.cycle {
            other
                .profit
                .cmp(&self.profit)
                .then(other.surplus().cmp(&self.surplus()))
                .then_with(|| other.leftover(EX).cmp(&self.leftover(EX)))
                .then_with(|| other.leftover("Chaos Orb").cmp(&self.leftover("Chaos Orb")))
        } else {
            other
                .output
                .cmp(&self.output)
                .then(self.steps[0].spent.cmp(&other.steps[0].spent))
        };
        metric
            .then(self.gold.cmp(&other.gold))
            .then(self.steps.len().cmp(&other.steps.len()))
            .then_with(|| {
                self.steps
                    .iter()
                    .map(|s| s.quote.to)
                    .cmp(other.steps.iter().map(|s| s.quote.to))
            })
    }
}

#[derive(Default)]
pub struct Report {
    pub direct: Option<Route>,
    pub routes: Vec<Route>,
    pub checked: usize,
    pub excluded: usize,
    pub positive: usize,
    pub limited_search: bool,
    pub directions: usize,
    pub observed: usize,
}

type Side<'a> = &'a [Quote];

fn sweep(side: Side<'_>, mut give: u64, mut record: impl FnMut(Quote, u64, u64)) -> (u64, bool) {
    let mut total = 0;
    for &q in side {
        let received = (give as u128 * q.numerator / q.denominator).min(q.cap as u128) as u64;
        if received == 0 {
            break;
        }
        let spent = (received as u128 * q.denominator).div_ceil(q.numerator) as u64;
        record(q, spent, received);
        total += received;
        give -= spent;
        if received < q.cap {
            break;
        }
    }
    let last = side.last().unwrap();
    (total, give as u128 * last.numerator >= last.denominator)
}

fn required(side: Side<'_>, mut need: u64) -> Option<u64> {
    let mut total = 0_u64;
    for q in side {
        let n = need.min(q.cap);
        total = total
            .checked_add(u64::try_from((n as u128 * q.denominator).div_ceil(q.numerator)).ok()?)?;
        need -= n;
        if need == 0 {
            return Some(total);
        }
    }
    None
}

// Find the smallest input at each step which produces the target. If one
// indivisible input buys more than needed, keep (and pay gold on) the surplus.
fn sized(path: &[Side<'_>], p: &Query, target: u64) -> Option<Route> {
    let mut amounts = [0u64; 4];
    let mut need = target;
    let mut min_fees = 0u64;
    for (q, amount) in path.iter().zip(&mut amounts).rev() {
        min_fees = min_fees.checked_add(need.checked_mul(q[0].unit_gold)?)?;
        *amount = required(q, need)?;
        need = *amount;
    }
    if need > p.amount || need == 0 || p.max_gold.is_some_and(|g| min_fees > g) {
        return None;
    }
    let mut steps = Vec::with_capacity(path.len());
    let mut available = p.amount;
    let mut gold = 0u64;
    let mut gold_limited = false;
    for (i, (side, spent)) in path.iter().zip(amounts).enumerate() {
        let q = side[0];
        let promised = if i + 1 == path.len() {
            target
        } else {
            amounts[i + 1]
        };
        min_fees -= promised * q.unit_gold;
        let mut fills = Vec::new();
        let budget = if !steps.is_empty() && p.sweep_intermediate {
            available
        } else {
            spent
        };
        let (mut received, _) = sweep(side, budget, |quote, give, want| {
            fills.push(Fill {
                quote,
                spent: give,
                received: want,
                gold: want * quote.unit_gold,
            })
        });
        let affordable = (p.max_gold.unwrap_or(u64::MAX) - gold - min_fees) / q.unit_gold;
        if received > affordable {
            if p.sweep_intermediate {
                let mut economical = sized(
                    path,
                    &Query {
                        sweep_intermediate: false,
                        ..p.clone()
                    },
                    target,
                )?;
                economical.gold_limited = true;
                return Some(economical);
            }
            // Keep enough gold for later legs. A smaller I Want can give a
            // worse effective ratio on an indivisible final input unit.
            let last = fills.last_mut()?;
            last.received = last.received.checked_sub(received - affordable)?;
            last.gold = last.received * q.unit_gold;
            received = affordable;
            gold_limited = true;
        }
        let spent = fills.iter().map(|f| f.spent).sum();
        if received < promised {
            return None;
        }
        let fee = received.checked_mul(q.unit_gold)?;
        gold = gold.checked_add(fee)?;
        let left = available.checked_sub(spent)?;
        let depth_limited = sweep(side, available, |_, _, _| {}).1;
        steps.push(Step {
            quote: q,
            available,
            spent,
            received,
            left,
            gold: fee,
            depth_limited,
            fills,
            capacity: side.iter().map(|q| q.cap).sum(),
        });
        available = received;
    }
    let cycle = p.from == p.to;
    let returned = available + if cycle { steps[0].left } else { 0 };
    let profit = if cycle {
        returned as i64 - p.amount as i64
    } else {
        0
    };
    Some(Route {
        steps,
        gold,
        gold_limited,
        depth_limited: false,
        output: available,
        returned,
        profit,
        cycle,
    })
}

fn solve(path: &[Side<'_>], p: &Query, limited_search: &mut bool) -> Option<Route> {
    let mut upper = p.amount;
    let mut depth_limited = false;
    for q in path {
        let (value, limited) = sweep(q, upper, |_, _, _| {});
        depth_limited |= limited;
        upper = value;
        if upper == 0 {
            return None;
        }
    }
    let full = sized(path, p, upper);
    let gold_limited = full.is_none();
    let mut best = if let Some(r) = full {
        r
    } else {
        // Required amounts, hence total fee, are monotone in the requested output.
        let (mut lo, mut hi) = (0, upper);
        while hi - lo > 1 {
            let mid = lo + (hi - lo) / 2;
            if sized(path, p, mid).is_some() {
                lo = mid
            } else {
                hi = mid
            }
        }
        sized(path, p, lo)?
    };
    if best.cycle {
        // Max volume may have worse profit than a smaller lot. Move below the
        // previous input breakpoint. At fixed initial spend the largest fill
        // dominates. Skip unreachable values via forward simulation.
        let mut input = best.steps[0].spent - 1;
        let mut remaining = 256;
        while input > 0 {
            let next = path.iter().fold(input, |n, q| sweep(q, n, |_, _, _| {}).0);
            if next == 0 || (next as i64) - 1 < best.profit {
                break;
            }
            if remaining == 0 {
                *limited_search = true;
                break;
            }
            remaining -= 1;
            let Some(candidate) = sized(path, p, next) else {
                break;
            };
            input = candidate.steps[0].spent - 1;
            if candidate.compare(&best).is_lt() {
                best = candidate
            }
            // A smaller lot cannot earn more than its unrounded product.
            // Use an upward bound for pruning only, never to compute a fill.
            let rate = path.iter().fold(1., |r, q| r * q[0].rate());
            if (rate < 1. && best.profit >= -1)
                || (rate >= 1. && ((rate - 1.) * input as f64 + 0.001).floor() < best.profit as f64)
            {
                break;
            }
        }
    }
    best.gold_limited |= gold_limited;
    best.depth_limited = depth_limited;
    Some(best)
}

pub fn analyse(book: &Snapshot, p: &Query, manual: &[Manual], now: i64) -> Report {
    let mut report = Report::default();
    if !(1..=LIMIT).contains(&p.amount) {
        return report;
    }
    let edges = book.edges(p, manual, now);
    report.directions = edges.values().map(|row| row.len()).sum();
    report.observed = edges
        .values()
        .flat_map(|row| row.values())
        .filter(|q| matches!(q[0].source, Source::Alva(_) | Source::Book(_)))
        .count();
    if p.free_slots == 0 {
        return report;
    }
    let Some(first) = edges.get(p.from) else {
        return report;
    };
    if let Some(q) = first.get(p.to) {
        report.direct = solve(&[q], p, &mut report.limited_search);
    }
    let mut inspect = |path: &[Side<'_>]| {
        if p.via
            .is_some_and(|v| !path[1..].iter().any(|q| q[0].from == v))
        {
            return;
        }
        report.checked += 1;
        if let Some(route) = solve(path, p, &mut report.limited_search) {
            report.positive += usize::from(route.positive());
            report.routes.push(route);
            if report.routes.len() >= 48 {
                report.routes.sort_unstable_by(Route::compare);
                report.routes.truncate(12);
            }
        } else {
            report.excluded += 1
        }
    };
    // Close paths by lookup. Never revisit an intermediate, consume a side
    // twice, or use inventory outside the explicitly supplied budget.
    for (&x, a) in first.iter().filter(|&(&x, _)| x != p.to) {
        let Some(second) = edges.get(x) else { continue };
        if let Some(b) = second.get(p.to) {
            inspect(&[a, b])
        }
        if p.max_steps < 3 {
            continue;
        }
        for (&y, b) in second {
            if y == p.from || y == p.to {
                continue;
            }
            let Some(third) = edges.get(y) else { continue };
            if let Some(c) = third.get(p.to) {
                inspect(&[a, b, c])
            }
            if p.max_steps < 4 {
                continue;
            }
            for (&z, c) in third {
                if z == p.from || z == p.to || z == x {
                    continue;
                }
                if let Some(d) = edges.get(z).and_then(|row| row.get(p.to)) {
                    inspect(&[a, b, c, d])
                }
            }
        }
    }
    report.routes.sort_unstable_by(Route::compare);
    report.routes.truncate(12);
    report
}
