//! Isolated, sequential accounting for outcomes entered by the player.
use super::{currencies, Name};
use std::collections::BTreeMap;

#[derive(Clone, Copy, Debug)]
pub struct Order {
    pub from: Name,
    pub to: Name,
    pub give: u64,
    pub want: u64,
}

impl Order {
    /// Upfront fee for the entire requested quantity.
    pub fn gold(self) -> Result<u64, Name> {
        if self.from == self.to || self.give == 0 || self.want == 0 {
            return Err("Вибери різні валюти й додатні кількості I Have та I Want.");
        }
        let fees = currencies();
        if !fees.contains_key(self.from) || !fees.contains_key(self.to) {
            return Err("Невідома валюта або ставка gold.");
        }
        self.want
            .checked_mul(fees[self.to])
            .ok_or("Завелика комісія gold.")
    }
}

#[derive(Clone, Copy, Debug)]
pub enum Settlement {
    /// Final amounts, including any confirmed refund on a partial fill.
    Filled {
        spent: u64,
        received: u64,
        gold_refund: u64,
    },
    /// Closed without any fill. The whole input returns, the fee is lost.
    Close,
}

#[derive(Clone, Copy, Debug)]
pub struct Receipt {
    pub returned: u64,
    pub gold_paid: u64,
    pub gold_net: u64,
    pub cycle_closed: bool,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Ledger {
    pub base: Name,
    pub balance: BTreeMap<Name, u64>,
    /// Net changes only, excluding untouched capital and earlier balances.
    pub closed: BTreeMap<Name, i128>,
    pub open: BTreeMap<Name, i128>,
    pub closed_cycles: u64,
    pub gold_spent: u64,
    pub closed_gold: u64,
    pub open_gold: u64,
    pub cancelled_gold: u64,
}

fn change(map: &mut BTreeMap<Name, i128>, name: Name, delta: i128) {
    let value = map.entry(name).or_default();
    *value += delta;
    if *value == 0 {
        map.remove(name);
    }
}

impl Ledger {
    pub fn new(base: Name, amount: u64) -> Result<Self, Name> {
        if amount == 0 || !currencies().contains_key(base) {
            return Err("Вибери стартову валюту та додатний бюджет.");
        }
        Ok(Self {
            base,
            balance: BTreeMap::from([(base, amount)]),
            closed: BTreeMap::new(),
            open: BTreeMap::new(),
            closed_cycles: 0,
            gold_spent: 0,
            closed_gold: 0,
            open_gold: 0,
            cancelled_gold: 0,
        })
    }

    /// Record a settled order once. All validation precedes balance changes.
    pub fn apply(&mut self, order: Order, settlement: Settlement) -> Result<Receipt, Name> {
        let gold_paid = order.gold()?;
        let Order {
            from,
            to,
            give,
            want,
        } = order;
        let available = self.balance.get(from).copied().unwrap_or(0);
        if give > available {
            return Err("Для I Have бракує валюти в бюджеті журналу.");
        }
        let (spent, received, gold_net) = match settlement {
            Settlement::Close => (0, 0, gold_paid),
            Settlement::Filled {
                spent,
                received,
                gold_refund,
            } => {
                if spent == 0 || received == 0 || spent > give || received > want {
                    return Err("Фактичні кількості мають бути додатні й у межах ордера.");
                }
                if u128::from(received) * u128::from(give) < u128::from(spent) * u128::from(want) {
                    return Err("Фактичний курс гірший за ліміт ордера.");
                }
                if gold_refund > (want - received) * currencies()[to] {
                    return Err("Повернення gold перевищує комісію за невиконану частину.");
                }
                (spent, received, gold_paid - gold_refund)
            }
        };
        let credit = self
            .balance
            .get(to)
            .copied()
            .unwrap_or(0)
            .checked_add(received)
            .ok_or("Завеликий баланс.")?;
        self.gold_spent = self
            .gold_spent
            .checked_add(gold_net)
            .ok_or("Забагато gold.")?;
        let mut cycle_closed = false;
        if spent == 0 {
            self.cancelled_gold += gold_net;
        } else {
            if spent == available {
                self.balance.remove(from);
            } else {
                self.balance.insert(from, available - spent);
            }
            self.balance.insert(to, credit);
            change(&mut self.open, from, -i128::from(spent));
            change(&mut self.open, to, i128::from(received));
            self.open_gold += gold_net;

            // A partial return cannot realise the remaining working inventory.
            let recovered = self.open.get(self.base).copied().unwrap_or(0) >= 0;
            if to == self.base && (recovered || self.open.values().all(|&v| v <= 0)) {
                for (currency, amount) in std::mem::take(&mut self.open) {
                    change(&mut self.closed, currency, amount);
                }
                self.closed_gold += std::mem::take(&mut self.open_gold);
                self.closed_cycles += 1;
                cycle_closed = true;
            }
        }
        Ok(Receipt {
            returned: give - spent,
            gold_paid,
            gold_net,
            cycle_closed,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::super::{ANNUL, DIV, EX};
    use super::*;
    const CHAOS: Name = "Chaos Orb";

    fn order(from: Name, give: u64, to: Name, want: u64) -> Order {
        Order {
            from,
            give,
            to,
            want,
        }
    }
    fn fill(spent: u64, received: u64, gold_refund: u64) -> Settlement {
        Settlement::Filled {
            spent,
            received,
            gold_refund,
        }
    }
    fn full(book: &mut Ledger, o: Order) -> Receipt {
        book.apply(o, fill(o.give, o.want, 0)).unwrap()
    }

    #[test]
    fn two_cycles_then_cancellation_and_open_inventory() {
        let mut book = Ledger::new(DIV, 3).unwrap();
        assert_eq!(full(&mut book, order(DIV, 1, EX, 351)).gold_net, 42_120);
        assert_eq!(full(&mut book, order(EX, 300, ANNUL, 3)).gold_net, 3_000);
        let last = full(&mut book, order(ANNUL, 3, DIV, 1));
        assert!(last.cycle_closed);
        assert_eq!((last.gold_net, book.closed_gold), (800, 45_920));
        assert_eq!(book.closed, BTreeMap::from([(EX, 51)]));

        assert_eq!(full(&mut book, order(DIV, 1, CHAOS, 24)).gold_net, 3_840);
        let partial = book
            .apply(order(CHAOS, 24, EX, 348), fill(23, 335, 1_560))
            .unwrap();
        assert_eq!(
            (partial.returned, partial.gold_paid, partial.gold_net),
            (1, 41_760, 40_200)
        );
        let better = book
            .apply(order(EX, 330, ANNUL, 3), fill(320, 3, 0))
            .unwrap();
        assert_eq!((better.returned, better.gold_net), (10, 3_000));
        assert_eq!((book.open[EX], book.open[CHAOS]), (15, 1));
        assert_eq!(book.open_gold + 800, 47_840);
        assert!(full(&mut book, order(ANNUL, 3, DIV, 1)).cycle_closed);
        assert_eq!((book.closed_cycles, book.closed_gold), (2, 93_760));
        assert_eq!(book.closed, BTreeMap::from([(EX, 66), (CHAOS, 1)]));
        assert!(book.open.is_empty());

        let o = order(DIV, 1, EX, 380);
        let before = book.balance.clone();
        let cancelled = book.apply(o, Settlement::Close).unwrap();
        assert_eq!(book.balance, before);
        assert_eq!(
            (cancelled.returned, cancelled.gold_net, book.cancelled_gold),
            (1, 45_600, 45_600)
        );
        assert!(!full(&mut book, o).cycle_closed);
        assert_eq!(book.open, BTreeMap::from([(DIV, -1), (EX, 380)]));
        assert_eq!(book.closed, BTreeMap::from([(EX, 66), (CHAOS, 1)]));
        assert_eq!(
            book.balance,
            BTreeMap::from([(DIV, 2), (EX, 446), (CHAOS, 1)])
        );
        assert_eq!(
            (
                book.closed_cycles,
                book.closed_gold,
                book.open_gold,
                book.gold_spent
            ),
            (2, 93_760, 45_600, 184_960)
        );
    }

    #[test]
    fn no_implicit_refund_or_premature_profit() {
        let mut book = Ledger::new(DIV, 3).unwrap();
        let r = book.apply(order(DIV, 3, EX, 900), fill(2, 600, 0)).unwrap();
        assert_eq!((r.returned, r.gold_net), (1, 108_000));
        assert!(!full(&mut book, order(EX, 300, DIV, 1)).cycle_closed);
        assert!(book.closed.is_empty());
        assert!(full(&mut book, order(EX, 290, DIV, 1)).cycle_closed);
        assert_eq!(book.closed, BTreeMap::from([(EX, 10)]));
    }

    #[test]
    fn realised_loss_is_signed_and_excludes_unused_budget() {
        let mut book = Ledger::new(DIV, 3).unwrap();
        full(&mut book, order(DIV, 2, EX, 600));
        assert!(full(&mut book, order(EX, 600, DIV, 1)).cycle_closed);
        assert_eq!(book.balance, BTreeMap::from([(DIV, 2)]));
        assert_eq!(book.closed, BTreeMap::from([(DIV, -1)]));
    }

    #[test]
    fn invalid_or_unfunded_orders_leave_the_ledger_untouched() {
        let mut book = Ledger::new(DIV, 3).unwrap();
        let initial = book.clone();
        let o = order(DIV, 2, EX, 600);
        for s in [
            fill(0, 0, 0),
            fill(3, 600, 0),
            fill(1, 601, 0),
            fill(1, 299, 0),
            fill(1, 300, 36_001),
            fill(2, 600, 1),
        ] {
            assert!(book.apply(o, s).is_err());
        }
        for invalid in [
            order(DIV, 0, EX, 1),
            order(DIV, 1, EX, 0),
            order(DIV, 1, DIV, 1),
            order(DIV, 1, "Unknown", 1),
            order(DIV, 4, EX, 1),
            order(DIV, 1, EX, u64::MAX),
        ] {
            assert!(book.apply(invalid, Settlement::Close).is_err());
        }
        assert_eq!(book, initial);
    }
}
