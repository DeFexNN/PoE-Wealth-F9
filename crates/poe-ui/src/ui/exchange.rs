//! Local, read-only planner. No access to orders, inventory, clipboard or game input.
use super::*;
use poe_backend::exchange_routes::{
    self as arb, Manual, Name, Query, Report, Route, Snapshot, Source, Step, ANNUL, DIV, EX, LIMIT,
};
use std::sync::{
    mpsc::{self, Receiver, TryRecvError},
    Arc,
};
mod items;
mod journal;
mod manual;
mod results;
#[cfg(test)]
mod tests;

fn card() -> egui::Frame {
    egui::Frame::new()
        .fill(BG_CARD)
        .stroke(Stroke::new(1_f32, BORDER_STRONG))
        .corner_radius(7)
        .inner_margin(Margin::symmetric(13, 9))
}
fn number(n: impl std::fmt::Display) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.char_indices() {
        if i > 0
            && c.is_ascii_digit()
            && (s.len() - i) % 3 == 0
            && s.as_bytes()[i - 1].is_ascii_digit()
        {
            out.push(' ')
        }
        out.push(c)
    }
    out
}
fn time(ts: i64) -> String {
    chrono::DateTime::<Utc>::from_timestamp(ts, 0)
        .map(|d| d.with_timezone(&Local).format("%d.%m %H:%M:%S").to_string())
        .unwrap_or_default()
}
fn currency(ui: &mut egui::Ui, id: &str, value: &mut Name) {
    const TOP: [Name; 7] = [
        DIV,
        EX,
        ANNUL,
        "Chaos Orb",
        "Vaal Orb",
        "Orb of Chance",
        "Greater Exalted Orb",
    ];
    let key = ui.make_persistent_id((id, "search"));
    egui::ComboBox::from_id_salt(id)
        .width(184.)
        .height(310.)
        .selected_text(*value)
        .truncate()
        .show_ui(ui, |ui| {
            let mut text = ui.data_mut(|d| d.get_temp::<String>(key).unwrap_or_default());
            let r = ui.add(
                egui::TextEdit::singleline(&mut text)
                    .hint_text("Пошук валюти")
                    .desired_width(240.),
            );
            let filter = text.to_ascii_lowercase();
            let choices = TOP
                .into_iter()
                .chain(
                    arb::currencies()
                        .keys()
                        .copied()
                        .filter(|n| !TOP.contains(n)),
                )
                .filter(|n| n.to_ascii_lowercase().contains(&filter))
                .collect::<Vec<_>>();
            egui::ScrollArea::vertical()
                .max_height(242.)
                .id_salt(id)
                .show_rows(
                    ui,
                    ui.spacing().interact_size.y,
                    choices.len(),
                    |ui, range| {
                        for &name in &choices[range] {
                            if ui.selectable_value(value, name, name).clicked() {
                                text.clear();
                                ui.close_menu();
                            }
                        }
                    },
                );
            if choices.is_empty() {
                ui.label("Збігів немає");
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                if let Some(first) = choices.first() {
                    *value = first;
                    text.clear();
                    ui.close_menu()
                }
            }
            ui.data_mut(|d| d.insert_temp(key, text));
        });
}

#[derive(Default)]
pub(super) struct ExchangeUi {
    league: String,
    query: Query,
    target: Option<Name>,
    via: Option<Name>,
    gold: u64,
    book: Arc<Snapshot>,
    loading: Option<Receiver<Snapshot>>,
    attempt: Option<i64>,
    refreshed: i64,
    editor: manual::Editor,
    journal: journal::Journal,
    results: Option<Report>,
    last: Option<(Query, Vec<Manual>, bool)>,
    expiry: i64,
    calculating: Option<Receiver<Report>>,
    show_all: bool,
    focus_editor: bool,
    revision: u64,
    show_scans: bool,
    seen_stock: bool,
    item_mode: bool,
    items: items::Panel,
}
impl ExchangeUi {
    fn refresh(&mut self, now: i64) {
        if self.loading.is_some() {
            return;
        }
        let (tx, rx) = mpsc::channel();
        let league = self.league.clone();
        self.revision = arb::f7::revision();
        self.loading = Some(rx);
        self.attempt = Some(arb::current_hour(now));
        std::thread::spawn(move || {
            let _ = tx.send(arb::load(&league));
        });
    }
    fn poll(&mut self, now: i64) {
        if let Some(rx) = &self.loading {
            let next = match rx.try_recv() {
                Ok(book) => Some(book),
                Err(TryRecvError::Empty) => None,
                Err(TryRecvError::Disconnected) => {
                    let mut book = Snapshot::default();
                    book.warning = Some("Завантаження перервано".into());
                    Some(book)
                }
            };
            if let Some(book) = next {
                if !self.seen_stock
                    && book
                        .scans
                        .iter()
                        .any(|p| p.fresh(now) && !p.levels.is_empty())
                {
                    self.query.stock_only = true;
                    self.seen_stock = true;
                }
                self.book = Arc::new(book);
                self.items.invalidate();
                self.loading = None;
                self.refreshed = now;
                self.last = None;
            }
        }
        if self.attempt != Some(arb::current_hour(now)) || self.revision != arb::f7::revision() {
            self.refresh(now)
        }
    }
    fn calculate(&mut self, now: i64) {
        let stale = self.book.stale(now);
        let changed = now >= self.expiry
            || self
                .last
                .as_ref()
                .is_none_or(|(q, m, s)| *q != self.query || *m != self.editor.rows || stale != *s);
        if changed {
            self.results = None
        }
        if let Some(rx) = &self.calculating {
            match rx.try_recv() {
                Err(TryRecvError::Empty) => return,
                Ok(r) if !changed => self.results = Some(r),
                _ => {}
            }
            self.calculating = None;
        }
        if self.results.is_some() {
            return;
        }
        let book = self.book.clone();
        self.expiry = book.next_expiry(&self.editor.rows, now);
        let query = self.query.clone();
        let rows = self.editor.rows.clone();
        self.last = Some((query.clone(), rows.clone(), stale));
        let (tx, rx) = mpsc::channel();
        self.calculating = Some(rx);
        std::thread::spawn(move || {
            let _ = tx.send(arb::analyse(&book, &query, &rows, now));
        });
    }
    fn controls(&mut self, ui: &mut egui::Ui, now: i64) {
        let p = &mut self.query;
        ui.horizontal_wrapped(|ui| {
            let cycle = self.target.is_none();
            if ui
                .selectable_label(cycle && !self.item_mode, "Цикли")
                .clicked()
            {
                self.item_mode = false;
                self.target = None;
            }
            if ui
                .selectable_label(!cycle && !self.item_mode, "Обмін")
                .clicked()
                && cycle
            {
                self.item_mode = false;
                self.target = Some(if p.from == EX { DIV } else { EX });
            }
            if ui.selectable_label(self.item_mode, "Предмети").clicked() {
                self.item_mode = true;
                self.target = None;
            }
            ui.separator();
            ui.label("Бюджет");
            ui.add(egui::DragValue::new(&mut p.amount).range(1..=LIMIT));
            if self.item_mode {
                if !arb::items::BASES.contains(&p.from) {
                    p.from = DIV;
                }
                for base in arb::items::BASES {
                    ui.selectable_value(&mut p.from, base, results::name(base));
                }
            } else {
                currency(ui, "budget", &mut p.from);
            }
            if let Some(to) = self.target.as_mut() {
                if ui.button("⇄").clicked() {
                    std::mem::swap(&mut p.from, to)
                }
                currency(ui, "output", to);
                if *to == p.from {
                    ui.colored_label(ACCENT_AMBER, "Однакова валюта · цикл");
                }
            } else {
                ui.strong(format!("→ … → {}", p.from));
            }
            p.to = self.target.unwrap_or(p.from);
            if self.item_mode {
                p.via = None;
                return;
            }
            ui.separator();
            let mut via = self.via.is_some();
            if ui.checkbox(&mut via, "Через").changed() {
                self.via = via.then_some(ANNUL)
            }
            if let Some(v) = &mut self.via {
                currency(ui, "intermediate", v)
            }
            p.via = self.via;
        });
        ui.horizontal_wrapped(|ui|{
            ui.label("До");
            ui.add(egui::DragValue::new(&mut p.max_steps).range(2..=4).suffix(" кроків"));
            ui.label("Вільні слоти");
            ui.add(egui::DragValue::new(&mut p.free_slots).range(0..=10).suffix(" / 10"))
                .on_hover_text("Вкажи вручну. Використовується один слот послідовно після збору кожного результату.");
            ui.separator();
            let mut gold=p.max_gold.is_some();
            ui.checkbox(&mut gold,"Ліміт gold");
            if gold{ui.add(egui::DragValue::new(&mut self.gold).range(0..=1_000_000_000_000_u64).speed(100.));}
            p.max_gold=gold.then_some(self.gold);
            ui.separator();
            ui.checkbox(&mut p.manual_only,"Тільки ручні");
            if self.item_mode {
                ui.label("Цикли лише зі Stock");
            } else {
                ui.add_enabled(!p.manual_only,egui::Checkbox::new(&mut p.stock_only,"Лише зі Stock")).on_hover_text("Тільки зчитані F7 рівні та ручні курси зі Stock без погодинних оцінок.");
            }
            ui.checkbox(&mut p.sweep_intermediate,"До запасу").on_hover_text("На проміжних кроках використовувати весь доступний обсяг. Вимкни, щоб залишати лише мінімальні заявки для досягнення цілі.");
            let label=format!("Ввести курс  ·  {}",self.editor.rows.len());
            if ui.selectable_label(self.editor.open,label).clicked(){
                self.editor.open=!self.editor.open;
            }
            if !self.item_mode && p.from==p.to{ui.checkbox(&mut self.show_all,"Показати й без плюса");}
        });
        if !self.item_mode && !p.manual_only && !p.stock_only {
            ui.horizontal_wrapped(|ui|{
                ui.colored_label(TEXT_SECONDARY,"Модель GGG");
                ui.label("Знижка на крок");
                let mut pct=p.haircut_bps as f64/100.;
                ui.add(egui::DragValue::new(&mut pct).speed(0.1).range(0.0..=50.).suffix("%"))
                    .on_hover_text("Запас на невідомий спред. Віднімається від погодинного курсу в кожен бік. До F7 та ручних цін не застосовується.");
                p.haircut_bps=(pct*100.).round() as u32;
                ui.label("Ліміт від обсягу за годину");
                ui.add(egui::DragValue::new(&mut p.volume_pct).range(1..=100).suffix("%"));
                ui.small("Беремо менше з цього ліміту та мінімального Stock за годину.");
            });
        }
        if p.free_slots == 0 {
            ui.colored_label(ACCENT_AMBER, "Вільних слотів немає. Плани призупинено.");
        }
        if self.editor.rows.iter().any(|m| !m.fresh(now)) {
            ui.colored_label(
                ACCENT_AMBER,
                "Є ручні рівні старші за 15 хв. Вони вимкнені, середнє GGG їх не заміщає.",
            );
        }
    }
    fn scans(&mut self, ui: &mut egui::Ui, now: i64) {
        use arb::ScanMode::*;
        let data = &self.book.scans;
        let fresh = data.iter().filter(|m| m.fresh(now)).count();
        let depth = data
            .iter()
            .filter(|m| m.fresh(now) && !m.levels.is_empty())
            .count();
        ui.horizontal_wrapped(|ui| {
            ui.colored_label(POE2_ACCENT, "F7 · Exchange");
            let mut mode = arb::f7::mode();
            for (choice, label) in [
                (Combined, "Валюти + руни"),
                (Currency, "42 напрямки"),
                (Quick, "Швидкі 6"),
                (AllToEx, "Усі → Ex"),
                (Runes, "Руни й сплави"),
            ] {
                if ui.selectable_value(&mut mode, choice, label).changed() {
                    arb::f7::set_mode(mode);
                }
            }
            let count = arb::f7::items(&self.league).len();
            if ui
                .selectable_label(mode == Items, format!("Предмети · {count}"))
                .clicked()
            {
                self.item_mode = true;
                self.target = None;
                if count > 0 {
                    arb::f7::set_mode(Items);
                }
            }
            ui.separator();
            if ui
                .selectable_label(
                    self.show_scans,
                    format!("Рівні Stock   {depth} із {fresh} свіжих"),
                )
                .clicked()
            {
                self.show_scans = !self.show_scans
            }
            if fresh < data.len() {
                ui.colored_label(ACCENT_AMBER, format!("Застаріли  {}", data.len() - fresh));
            }
        });
        if !self.show_scans {
            return;
        }
        ui.small("Market Ratio зчитується двічі. До 5 рівнів на напрямок, термін 15 хв. Рядок < і непідтверджений Stock пропускаються. Режим F7 діє до перезапуску.");
        egui::ScrollArea::vertical()
            .id_salt("scan_levels")
            .max_height(180.)
            .show(ui, |ui| {
                for pair in data {
                    ui.horizontal_wrapped(|ui| {
                        ui.colored_label(
                            if pair.fresh(now) {
                                TEXT_SECONDARY
                            } else {
                                ACCENT_AMBER
                            },
                            time(pair.at),
                        );
                        ui.strong(format!("{} → {}", pair.have, pair.want));
                        let reverse = data.iter().find(|other| other.have == pair.want && other.want == pair.have && other.fresh(now));
                        if let Some((forward, back)) = pair.top.filter(|_| pair.fresh(now)).zip(reverse.and_then(|other| other.top)) {
                            ui.small(format!("Спред ≈ {:.2}%", 100. * (1. - forward * back)))
                                .on_hover_text("Різниця між верхніми цінами двох напрямків у % від ціни купівлі. Знято в різні моменти. Без округлення, gold і глибини.");
                        } else {
                            ui.small("Спред невідомий");
                        }
                        if pair.levels.is_empty() {
                            ui.label(pair.top.map_or_else(
                                || "No Stock".into(),
                                |t| format!("{} за 1 · запас не підтверджено", t),
                            ));
                        } else {
                            if let (Some(top), Some(&[give,want,_])) = (pair.top, pair.levels.first()) {
                                if (top - want as f64 / give as f64).abs() > 0.0000001 {
                                    ui.colored_label(ACCENT_AMBER, "Верхній Stock не зчитано, взято гірші рівні");
                                }
                            }
                            for &[give, want, stock] in &pair.levels {
                                ui.label(format!(
                                    "{give} → {want}  ×  {} {}",
                                    number(stock),
                                    pair.want
                                ));
                            }
                        }
                    });
                }
            });
    }
    pub(super) fn show(&mut self, ui: &mut egui::Ui, league: &str) {
        if self.league != league {
            *self = Self {
                league: league.to_owned(),
                ..Default::default()
            };
        }
        let now = Utc::now().timestamp();
        self.poll(now);
        egui::ScrollArea::vertical().id_salt("arbitrage").auto_shrink([false,false]).show(ui,|ui|{
            ui.spacing_mut().item_spacing.y=7.;
            ui.horizontal_wrapped(|ui|{
                ui.label(RichText::new("Арбітраж").strong().size(23.));
                ui.colored_label(POE2_ACCENT,&self.league);
                if ui.add_enabled(self.loading.is_none(),egui::Button::new("Оновити курси")).clicked(){self.refresh(now)}
                if self.loading.is_some(){ui.spinner();}
                if self.refreshed!=0{ui.small(format!("Перевірено {}  ·  місцевий час",time(self.refreshed)));}
            });
            if self.book.end>0{
                ui.horizontal_wrapped(|ui|{
                    ui.colored_label(TEXT_SECONDARY,format!("GGG  ·  виконані угоди {} — {}   /   {} пар   /   отримано {}",time(self.book.end-arb::HOUR),time(self.book.end),number(self.book.traded_pairs),time(self.book.fetched_at)));
                    if self.book.skipped>0{ui.small(format!("Без довідника пропущено {}",self.book.skipped));}
                    if self.book.stale(now){ui.colored_label(ACCENT_RED,"Зведення застаріло й виключене.");}
                });
            }
            if let Some(w)=&self.book.warning{ui.colored_label(ACCENT_AMBER,w);}
            ui.colored_label(ACCENT_AMBER,"GGG дає погодинне зведення. Спред і глибина з нього невідомі. Перед кожним кроком звір Ratio / Stock і чергу в грі.");
            self.scans(ui,now);
            card().show(ui,|ui|{ui.set_min_width(ui.available_width());self.controls(ui,now)});
            self.editor.show(ui,now);
            if self.focus_editor{
                ui.scroll_to_cursor(Some(egui::Align::BOTTOM));self.focus_editor=false;
            }
            self.journal.show(ui,&self.query);
            ui.colored_label(TEXT_SECONDARY,"Лише прогноз. Виконання й прибуток не гарантовані. Gold сплачується при створенні ордера й втрачається при Close Order. Один слот послідовно.");
            if self.item_mode {
                let mut view=results::View{query:&self.query,book:&self.book,editor:&mut self.editor,journal:&mut self.journal,focus_editor:&mut self.focus_editor};
                self.items.show(ui,&self.league,now,&mut view);
                return;
            }
            self.calculate(now);
            if let Some(r)=&self.results{
                let mut view=results::View{query:&self.query,book:&self.book,editor:&mut self.editor,journal:&mut self.journal,focus_editor:&mut self.focus_editor};
                view.show(ui,r,self.show_all);
            }else{ui.horizontal(|ui|{ui.spinner();ui.label("Розрахунок маршрутів…");});}
        });
        let active = self.loading.is_some() || self.calculating.is_some();
        ui.ctx()
            .request_repaint_after(Duration::from_millis(if active { 80 } else { 1000 }));
    }
}
