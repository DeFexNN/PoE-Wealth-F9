//! Session-only receipts. A proposed step is never a fill.
use super::*;
use arb::ledger::{Ledger, Order, Receipt, Settlement};

#[derive(Clone, Copy)]
struct Draft {
    order: Order,
    spent: u64,
    received: u64,
    refund: u64,
    cancelled: bool,
}

impl Draft {
    fn new(order: Order) -> Self {
        Self {
            order,
            spent: 0,
            received: 0,
            refund: 0,
            cancelled: false,
        }
    }

    fn edit(&mut self, ui: &mut egui::Ui) {
        let order = &mut self.order;
        let old = (order.from, order.give, order.to, order.want);
        ui.horizontal_wrapped(|ui| {
            ui.strong("Ордер");
            ui.label("Віддаю");
            ui.add(egui::DragValue::new(&mut order.give));
            currency(ui, "journal_from", &mut order.from);
            ui.label("Хочу");
            ui.add(egui::DragValue::new(&mut order.want));
            currency(ui, "journal_to", &mut order.to);
            if let Ok(gold) = order.gold() {
                ui.colored_label(
                    ACCENT_GOLD,
                    format!("≈ {} gold за довідником", number(gold)),
                );
            }
        });
        if old != (order.from, order.give, order.to, order.want) {
            *self = Self::new(*order);
        }
        ui.horizontal_wrapped(|ui| {
            ui.strong("Факт");
            ui.checkbox(&mut self.cancelled, "Закрито без обміну");
            if !self.cancelled {
                ui.label("Витрачено");
                ui.add(egui::DragValue::new(&mut self.spent));
                ui.label("Отримано");
                ui.add(egui::DragValue::new(&mut self.received));
                ui.label("Повернуто gold");
                ui.add(egui::DragValue::new(&mut self.refund));
                if ui.small_button("Як в ордері").clicked() {
                    self.spent = self.order.give;
                    self.received = self.order.want;
                    self.refund = 0;
                }
            }
        });
    }

    fn settlement(self) -> Result<Settlement, Name> {
        if self.cancelled {
            return Ok(Settlement::Close);
        }
        if self.spent == 0 || self.received == 0 {
            return Err("Вкажи фактичні числа з гри після завершення ордера.");
        }
        Ok(Settlement::Filled {
            spent: self.spent,
            received: self.received,
            gold_refund: self.refund,
        })
    }
}

struct Entry {
    draft: Draft,
    receipt: Receipt,
    after: Ledger,
}

impl Entry {
    fn show(&self, ui: &mut egui::Ui, index: usize) {
        let d = self.draft;
        let r = self.receipt;
        let (spent, received) = if d.cancelled {
            (0, 0)
        } else {
            (d.spent, d.received)
        };
        let status = if d.cancelled {
            "Без обміну"
        } else if r.cycle_closed {
            "Цикл закрито"
        } else if received < d.order.want {
            "Частково"
        } else {
            "Виконано"
        };
        let Order {
            from,
            to,
            give,
            want,
        } = d.order;
        let summary = format!(
            "#{index}  {} {from} → {} {to}  ·  повернуто {} {from}  ·  ≈ {} gold  ·  {status}",
            number(spent),
            number(received),
            number(r.returned),
            number(r.gold_net)
        );
        ui.label(summary).on_hover_text(format!(
            "Ордер {} {from} → {} {to}\n≈ {} gold за довідником · повернуто {} gold",
            number(give),
            number(want),
            number(r.gold_paid),
            number(r.gold_paid - r.gold_net)
        ));
    }
}

#[derive(Default)]
pub(super) struct Journal {
    expanded: bool,
    focus: bool,
    reset: bool,
    draft: Option<Draft>,
    start: Option<(Name, u64)>,
    entries: Vec<Entry>,
}

impl Journal {
    pub(super) fn prepare(&mut self, step: &Step) {
        self.draft = Some(Draft::new(Order {
            from: step.quote.from,
            to: step.quote.to,
            give: step.spent,
            want: step.received,
        }));
        self.expanded = true;
        self.focus = true;
        self.reset = false;
    }

    fn preview(&self, start: (Name, u64), draft: Draft) -> Result<Entry, Name> {
        let settlement = draft.settlement()?;
        let mut after = match self.entries.last() {
            Some(last) => last.after.clone(),
            None => Ledger::new(start.0, start.1)?,
        };
        let receipt = after.apply(draft.order, settlement)?;
        Ok(Entry {
            draft,
            receipt,
            after,
        })
    }

    pub(super) fn show(&mut self, ui: &mut egui::Ui, query: &Query) {
        card().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            self.panel(ui, query);
        });
    }

    fn panel(&mut self, ui: &mut egui::Ui, query: &Query) {
        let start = self.start.unwrap_or((query.from, query.amount));
        let (base, amount) = start;
        let header = ui.horizontal_wrapped(|ui| {
            let arrow = if self.expanded { "−" } else { "+" };
            if ui
                .button(format!("{arrow} Журнал виконання · {}", self.entries.len()))
                .clicked()
            {
                self.expanded = !self.expanded;
            }
            ui.label(format!("Старт {} {base}", number(amount)));
            if let Some(last) = self.entries.last() {
                let l = &last.after;
                ui.label(format!("Закритих циклів {}", l.closed_cycles));
                ui.colored_label(
                    ACCENT_GOLD,
                    format!("Витрати ≈ {} gold", number(l.gold_spent)),
                );
            }
            ui.weak("До зміни ліги або закриття програми");
        });
        if !self.expanded {
            return;
        }
        if std::mem::take(&mut self.focus) {
            header.response.scroll_to_me(Some(egui::Align::Min));
        }
        if let Some(last) = self.entries.last() {
            let l = &last.after;
            ui.horizontal_wrapped(|ui| {
                ui.strong("Баланс");
                for (name, value) in l.balance.iter().filter(|(_, v)| **v != 0) {
                    ui.label(format!("{} {name}", number(value)));
                }
            });
            for (caption, changes, gold) in [
                ("Закриті цикли", &l.closed, l.closed_gold),
                ("Відкритий цикл", &l.open, l.open_gold),
            ] {
                if gold == 0 && changes.is_empty() {
                    continue;
                }
                ui.horizontal_wrapped(|ui| {
                    ui.label(caption);
                    if changes.is_empty() {
                        ui.label("Без зміни валют");
                    }
                    for (name, &value) in changes {
                        let (color, sign) = if value > 0 {
                            (ACCENT_GREEN, "+")
                        } else {
                            (ACCENT_RED, "−")
                        };
                        ui.colored_label(
                            color,
                            format!("{sign}{} {name}", number(value.unsigned_abs())),
                        );
                    }
                    ui.colored_label(ACCENT_GOLD, format!("≈ {} gold", number(gold)));
                });
            }
            if l.cancelled_gold > 0 {
                ui.weak(format!(
                    "За скасовані ордери ≈ {} gold",
                    number(l.cancelled_gold)
                ));
            }
            if start != (query.from, query.amount) {
                ui.colored_label(
                    ACCENT_AMBER,
                    "Бюджет журналу зафіксовано. Для іншого старту створи нову сесію.",
                );
            }
        }
        self.order_form(ui, start, query);
        if !self.entries.is_empty() {
            self.history(ui);
        }
    }

    fn order_form(&mut self, ui: &mut egui::Ui, start: (Name, u64), query: &Query) {
        let base = start.0;
        let draft = self.draft.get_or_insert_with(|| {
            let to = if base != query.to {
                query.to
            } else if base == EX {
                DIV
            } else {
                EX
            };
            Draft::new(Order {
                from: base,
                to,
                give: 0,
                want: 0,
            })
        });
        draft.edit(ui);
        let draft = *draft;
        let result = self.preview(start, draft);
        ui.horizontal_wrapped(|ui| {
            let submit = ui
                .add_enabled(
                    result.is_ok(),
                    egui::Button::new("Записати факт").fill(POE2_ACCENT_DIM),
                )
                .clicked();
            match result {
                Ok(entry) if submit => {
                    self.entries.push(entry);
                    self.start = Some(start);
                    self.draft = None;
                    self.reset = false;
                }
                Ok(entry) => {
                    let r = entry.receipt;
                    ui.label(format!(
                        "Повернення {} {} · витрати ≈ {} gold",
                        number(r.returned),
                        draft.order.from,
                        number(r.gold_net)
                    ));
                }
                Err(message) => {
                    ui.colored_label(TEXT_SECONDARY, message);
                }
            }
        });
    }

    fn history(&mut self, ui: &mut egui::Ui) {
        ui.horizontal_wrapped(|ui| {
            if ui.small_button("Скасувати останній запис").clicked() {
                self.draft = self.entries.pop().map(|e| e.draft);
                if self.entries.is_empty() {
                    self.start = None;
                }
                self.reset = false;
            }
            if self.reset {
                if ui.small_button("Очистити журнал").clicked() {
                    *self = Self {
                        expanded: true,
                        ..Self::default()
                    };
                }
                if ui.small_button("Залишити").clicked() {
                    self.reset = false;
                }
            } else if ui.small_button("Нова сесія").clicked() {
                self.reset = true;
            }
        });
        egui::ScrollArea::vertical()
            .id_salt("journal_entries")
            .max_height(122.0)
            .show(ui, |ui| {
                for (i, entry) in self.entries.iter().enumerate().rev() {
                    entry.show(ui, i + 1);
                }
            });
    }
}

#[test]
fn preparing_and_previewing_a_step_do_not_record_a_fill() {
    let query = Query {
        from: DIV,
        to: EX,
        amount: 2,
        manual_only: true,
        ..Query::default()
    };
    let quote = Manual {
        from: DIV,
        to: EX,
        give: 1,
        want: 300,
        stock: 600,
        time: 200,
    };
    let route = arb::analyse(&Snapshot::default(), &query, &[quote], 201)
        .direct
        .unwrap();
    let mut journal = Journal::default();
    journal.prepare(&route.steps[0]);
    let mut draft = journal.draft.unwrap();
    assert!(journal.expanded && draft.settlement().is_err());
    assert_eq!((draft.order.give, draft.order.want), (2, 600));
    draft.spent = 1;
    draft.received = 300;
    let preview = journal.preview((DIV, 2), draft).unwrap();
    assert_eq!(preview.receipt.returned, 1);
    assert_eq!(preview.after.balance[EX], 300);
    assert!(journal.entries.is_empty() && journal.start.is_none());
}
