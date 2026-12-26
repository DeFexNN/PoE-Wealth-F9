use super::*;
use arb::f7;
use arb::items::{self as market, Item, Side};
use results::name;

#[derive(Clone, Copy, PartialEq, Eq, Default)]
enum Sort {
    #[default]
    Opportunities,
    Gap,
    Price,
    Volume,
}
impl Sort {
    fn title(self) -> Name {
        match self {
            Self::Opportunities => "Спершу знахідки",
            Self::Gap => "Розрив GGG",
            Self::Price => "Найдорожчі",
            Self::Volume => "Обсяг",
        }
    }
}
struct Filters {
    group: Name,
    search: String,
    min_div: f64,
    min_units: u64,
    min_gap: f64,
    sort: Sort,
    plus: bool,
    stock: bool,
    queue: bool,
    budget: bool,
}
impl Default for Filters {
    fn default() -> Self {
        Self {
            group: "Усі",
            search: String::new(),
            min_div: 0.5,
            min_units: 0,
            min_gap: 0.,
            sort: Sort::default(),
            plus: false,
            stock: false,
            queue: false,
            budget: false,
        }
    }
}
impl Filters {
    fn filter<'a>(&self, rows: &'a [Item], queue: &[Name]) -> Vec<&'a Item> {
        let s = self.search.trim().to_lowercase();
        let mut list: Vec<_> = rows
            .iter()
            .filter(|r| {
                (self.group == "Усі" || r.category == self.group)
                    && (s.is_empty() || r.name.to_lowercase().contains(&s))
                    && (self.min_div <= 0.
                        || r.positive()
                        || r.reference.unwrap_or_default() >= self.min_div
                        || (!s.is_empty() && r.reference.is_none())
                        || (self.queue && queue.contains(&r.name))
                        || r.available > 0 && r.reference.is_none())
                    && r.units >= self.min_units
                    && r.spread() >= self.min_gap
                    && (!self.plus || r.positive())
                    && (!self.stock || r.available > 0)
                    && (!self.queue || queue.contains(&r.name))
                    && (!self.budget || r.affordable == Some(true) || r.best.is_some())
            })
            .collect();
        list.sort_unstable_by(|a, b| {
            let price = || {
                b.reference
                    .unwrap_or_default()
                    .total_cmp(&a.reference.unwrap_or_default())
            };
            let gap = || b.spread().total_cmp(&a.spread());
            match self.sort {
                Sort::Price => price(),
                Sort::Volume => b.units.cmp(&a.units),
                Sort::Gap => gap(),
                Sort::Opportunities => b
                    .positive()
                    .cmp(&a.positive())
                    .then_with(|| match (&a.best, &b.best) {
                        (Some(x), Some(y)) if a.positive() && b.positive() => {
                            y.profit.cmp(&x.profit).then(x.gold.cmp(&y.gold))
                        }
                        _ => std::cmp::Ordering::Equal,
                    })
                    .then_with(|| {
                        b.discount
                            .is_some_and(|d| d.1 > 0.)
                            .cmp(&a.discount.is_some_and(|d| d.1 > 0.))
                    })
                    .then_with(|| b.signal().total_cmp(&a.signal())),
            }
            .then_with(price)
            .then(a.name.cmp(b.name))
        });
        list
    }
    fn draw(&mut self, ui: &mut egui::Ui) -> bool {
        let mut changed = false;
        ui.horizontal_wrapped(|ui| {
            for group in ["Усі", "Omens", "Runes", "Idols", "Soul Cores"] {
                changed |= ui.selectable_value(&mut self.group, group, group).changed();
            }
            let other = &arb::classes::CATEGORIES[4..];
            egui::ComboBox::from_id_salt("other_families")
                .selected_text(if other.contains(&self.group) {
                    self.group
                } else {
                    "Ще групи"
                })
                .width(144.)
                .show_ui(ui, |ui| {
                    for &g in other {
                        changed |= ui.selectable_value(&mut self.group, g, g).changed();
                    }
                });
            ui.separator();
            changed |= ui
                .add(
                    egui::TextEdit::singleline(&mut self.search)
                        .desired_width(175.)
                        .hint_text("Назва предмета"),
                )
                .changed();
            egui::ComboBox::from_id_salt("opportunity_order")
                .selected_text(self.sort.title())
                .width(142.)
                .show_ui(ui, |ui| {
                    for s in [Sort::Opportunities, Sort::Gap, Sort::Price, Sort::Volume] {
                        changed |= ui.selectable_value(&mut self.sort, s, s.title()).changed();
                    }
                });
            if ui.small_button("Без фільтрів").clicked() {
                *self = Self {
                    min_div: 0.,
                    ..Default::default()
                };
                changed = true;
            }
        });
        ui.horizontal_wrapped(|ui|{
            ui.label("Від");
            changed|=ui.add(egui::DragValue::new(&mut self.min_div).range(0.0..=1e8).speed(0.1).suffix(" Div")).on_hover_text("Медіана оцінок у Divine. Нуль показує також позиції без історії. Вигідні за Stock цикли не приховуємо.").changed();
            ui.label("Обсяг від");
            changed|=ui.add(egui::DragValue::new(&mut self.min_units).range(0..=1_000_000_000).suffix(" шт/год")).changed();
            ui.label("Розрив від");
            changed|=ui.add(egui::DragValue::new(&mut self.min_gap).range(0.0..=1e8).suffix("%")).changed();
            changed|=ui.checkbox(&mut self.budget,"До бюджету ≈").on_hover_text("Ціна однієї штуки за Stock або середньою ціною GGG. Для порівняння з іншою валютою беремо середній курс за годину.").changed();
            changed|=ui.checkbox(&mut self.stock,"Є Stock").changed();
            changed|=ui.checkbox(&mut self.plus,"Плюс / залишок").changed();
            changed|=ui.checkbox(&mut self.queue,"У черзі").changed();
        });
        changed
    }
}

pub(super) struct Panel {
    filters: Filters,
    page: usize,
    batch: usize,
    pub(super) detail: Option<Name>,
    cache: Option<(Query, Vec<Manual>, i64, bool)>,
    rows: Vec<Item>,
}
impl Default for Panel {
    fn default() -> Self {
        Self {
            filters: Default::default(),
            page: 0,
            batch: 5,
            detail: None,
            cache: None,
            rows: vec![],
        }
    }
}
fn price(v: f64) -> String {
    if v >= 10000. {
        return number(v.round() as u64);
    }
    if v < 0.0001 {
        return format!("{v:.2e}");
    }
    format!("{v:.4}")
        .trim_end_matches('0')
        .trim_end_matches('.')
        .to_owned()
}
fn side_text(s: Side, buying: bool, base: Name) -> String {
    let source = |s| match s {
        Source::Manual(t) => format!("ручний {}", time(t)),
        Source::Book(t) => format!("F7 {}", time(t)),
        _ => String::new(),
    };
    match s {
        Side::Missing => "Немає даних".into(),
        Side::Expired(t) => format!("Застаріло · {}", time(t)),
        Side::Empty(src) => format!("No Stock · {}", source(src)),
        Side::Unknown(t) => format!("Stock невідомий · {}", time(t)),
        Side::Stock { top, capacity } => {
            let v = if buying {
                top.rate().recip()
            } else {
                top.rate()
            };
            format!(
                "≈ {} {}  ·  Stock {} {}  ·  {}",
                price(v),
                name(base),
                number(capacity),
                if buying { "шт." } else { name(base) },
                source(top.source)
            )
        }
    }
}
fn detail(ui: &mut egui::Ui, r: &Item, view: &mut results::View<'_>) -> bool {
    let mut close = false;
    card().show(ui,|ui|{
        ui.set_min_width(ui.available_width());
        ui.horizontal_wrapped(|ui|{
            ui.heading(r.name);ui.colored_label(POE2_ACCENT,r.category);
            ui.small("Ціна за одиницю · Stock усіх зчитаних рівнів у I Want");
            close=ui.small_button("Згорнути").clicked();
        });
        if let Some((at,v))=r.fallback{
            ui.label(format!("Орієнтир із кешу PoE Wealth   ≈ {} Divine  ·  {}  ·  без глибини",price(v),time(at)));
        }
        egui::ScrollArea::horizontal().id_salt(("market_details",r.name)).show(ui,|ui|{
            egui::Grid::new("quotes").striped(true).spacing([16.,6.]).show(ui,|ui|{
                for h in ["Ринок","GGG · за шт. × обсяг","Купівля предмета","Продаж предмета","Спред"]{ui.strong(h);}ui.end_row();
                for m in &r.markets{
                    ui.label(name(m.base));
                    ui.label(m.history.map_or("—".into(),|h|format!("{} × {}",price(h.unit()),number(h.units)))).on_hover_text(m.normalized.map_or("Немає перерахунку".into(),|v|format!("≈ {} Divine за годинним курсом",price(v))));
                    for (s,buy) in [(m.buy,true),(m.sell,false)]{
                        ui.horizontal(|ui|{
                            ui.label(side_text(s,buy,m.base));
                            if ui.small_button("Ввести").clicked(){
                                let (a,b)=if buy{(m.base,r.name)}else{(r.name,m.base)};
                                view.editor.prepare(a,b);*view.focus_editor=true;
                            }
                        });
                    }
                    ui.label(match m.buy.price().zip(m.sell.price()){
                        Some((a,b))=>format!("{:.1}%",100.*(1.-a*b)),None=>"невідомий".into()
                    });ui.end_row();
                }
            });
        });
        if let Some((base,d))=r.discount.filter(|x|x.1>0.){
            ui.colored_label(ACCENT_AMBER,format!("Верхня ціна купівлі в {} нижча за середню GGG на {:.1}%. Перевір співвідношення для цілої кількості та попит.",name(base),d));
        }
        if let Some(route)=&r.best{
            if r.limited {ui.small("Пошук обсягу обмежено 256 меншими заявками.");}
            ui.push_id(r.name,|ui|view.route(ui,1,route,None));
        }else{
            ui.label("Цикл недоступний. Перевір обидва напрямки, курси валют, бюджет, кроки, Stock і gold.");
        }
    });
    close
}

const PAGE: usize = 10;
impl Panel {
    pub fn invalidate(&mut self) {
        self.cache = None;
    }
    pub fn show(
        &mut self,
        ui: &mut egui::Ui,
        league: &str,
        now: i64,
        view: &mut results::View<'_>,
    ) {
        let book = view.book;
        let p = view.query;
        let manual = &view.editor.rows;
        if self
            .cache
            .as_ref()
            .is_none_or(|(prev, rows, expiry, stale)| {
                prev != p || manual != rows || now >= *expiry || book.stale(now) != *stale
            })
        {
            self.rows = market::screen(book, p, manual, now);
            self.cache = Some((
                p.clone(),
                manual.clone(),
                book.next_expiry(manual, now),
                book.stale(now),
            ));
        }
        let mut queue = f7::items(league);
        let mut commit = false;
        let mut clear = false;
        card().show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                ui.heading("Ринки предметів");
                ui.colored_label(
                    TEXT_SECONDARY,
                    format!(
                        "{} назв  ·  у кількох валютах {}  ·  зі Stock {}",
                        self.rows.len(),
                        self.rows.iter().filter(|r| r.difference.is_some()).count(),
                        self.rows.iter().filter(|r| r.available > 0).count()
                    ),
                );
                ui.colored_label(
                    ACCENT_GREEN,
                    format!(
                        "З плюсом або залишком {}",
                        self.rows.iter().filter(|r| r.positive()).count()
                    ),
                );
            });
            if self.filters.draw(ui) {
                self.page = 0;
                self.detail = None;
            }
        });
        let rows = self.filters.filter(&self.rows, &queue);
        let pages = rows.len().div_ceil(PAGE).max(1);
        self.page = self.page.min(pages - 1);
        let from = PAGE * self.page;
        let visible = &rows[from..(from + PAGE).min(rows.len())];
        ui.horizontal_wrapped(|ui|{
            ui.label("Для F7");
            ui.add(egui::DragValue::new(&mut self.batch).range(1..=f7::ITEM_LIMIT).suffix(" шт."));
            let n=self.batch.min(rows.len().saturating_sub(from));
            if ui.add_enabled(n>0,egui::Button::new(format!("Вибрати {n} зі списку"))).on_hover_text("Замінити чергу, починаючи з першого рядка цієї сторінки. Скани запускаються тільки клавішею F7 у грі.").clicked(){
                queue=rows.iter().skip(from).take(n).map(|r|r.name).collect();
                commit=true;
            }
            if ui.add_enabled(!queue.is_empty(),egui::Button::new("Очистити чергу")).clicked(){queue.clear();clear=true;}
            ui.separator();
            let count=queue.len();
            let active=f7::mode()==arb::ScanMode::Items;
            ui.colored_label(if active{ACCENT_GREEN}else{TEXT_SECONDARY},format!("Черга {count}/{}  ·  {} напрямків",f7::ITEM_LIMIT,if count==0 {0}else{6+6*count})).on_hover_text(queue.join("\n"));
            if !active && count>0 && ui.button("Вибрати режим F7").clicked(){commit=true;}
            if active && count>0{ui.small("F7 у Currency Exchange для скану");}
        });
        ui.small("У колонках GGG показані середні ціни за штуку й кількість за годину. Розрив після перерахунку в Divine лише підказує, що перевірити. Зелений результат потребує Stock на всіх кроках.");
        if let Some(r) = self
            .detail
            .and_then(|item| rows.iter().find(|x| x.name == item))
        {
            if detail(ui, r, view) {
                self.detail = None;
            }
        }
        if rows.is_empty() {
            ui.label("Збігів немає. Зменш мінімальні обсяги або натисни «Без фільтрів».");
        } else {
            ui.horizontal(|ui| {
                if ui
                    .add_enabled(self.page > 0, egui::Button::new("‹ Назад"))
                    .clicked()
                {
                    self.page -= 1;
                    self.detail = None;
                }
                ui.label(format!(
                    "{} / {pages}    ·    {} збігів",
                    self.page + 1,
                    rows.len()
                ));
                if ui
                    .add_enabled(self.page + 1 < pages, egui::Button::new("Далі ›"))
                    .clicked()
                {
                    self.page += 1;
                    self.detail = None;
                }
            });
            egui::ScrollArea::horizontal().id_salt("item_prices").show(ui,|ui|{
                egui::Grid::new("market_items").striped(true).spacing([17.,8.]).min_row_height(25.).show(ui,|ui|{
                    for caption in ["F7","Предмет  ·  деталі","Група","Divine × шт","Chaos × шт","Ex × шт","Розрив GGG","За Stock"]{
                        ui.strong(caption);
                    }
                    ui.end_row();
                    for &r in visible{
                        let mut selected=queue.contains(&r.name);
                        if ui.add_enabled(selected||queue.len()<f7::ITEM_LIMIT,egui::Checkbox::without_text(&mut selected)).changed(){
                            if selected{queue.push(r.name);}else{queue.retain(|&n|n!=r.name);}
                            commit=true;
                        }
                        let focus=self.detail==Some(r.name);
                        let reference=if let Some((t,v))=r.fallback{format!("Орієнтир PoE Wealth  ·  {}  ·  ≈ {} Divine",time(t),price(v))}
                            else if let Some(v)=r.reference{format!("Медіана оцінок GGG ≈ {} Divine  ·  {} шт.",price(v),number(r.units))}
                            else{"Немає орієнтира в Divine".into()};
                        if ui.selectable_label(focus,RichText::new(r.name).color(ACCENT_GOLD)).on_hover_text(reference).clicked(){
                            self.detail=(!focus).then_some(r.name);
                        }
                        ui.colored_label(TEXT_SECONDARY,r.category);
                        for m in r.markets {
                            if let Some(h)=m.history{
                                ui.colored_label(if h.units<5{ACCENT_AMBER}else{TEXT_PRIMARY},format!("{} × {}",price(h.unit()),number(h.units)))
                                .on_hover_text(m.normalized.map_or_else(||"Немає курсу в Divine".into(),|v|format!("≈ {} Divine за штуку за годинним курсом GGG",price(v))));
                            } else {ui.label("—");}
                        }
                        if let Some((lo,hi,pct))=r.difference{
                            ui.colored_label(ACCENT_AMBER,format!("{pct:.1}%")).on_hover_text(format!("Середня ціна в {} нижча, у {} вища. Невідомо, чи є такі ордери зараз.",name(lo),name(hi)));
                        }else if let Some((at,v))=r.fallback {
                            ui.label(format!("≈ {} Div*",price(v))).on_hover_text(format!("Кеш PoE Wealth · {}",time(at)));
                        }else{ui.label("—");}
                        if let Some(route)=&r.best{
                            let mut result=format!("{:+} {}",route.profit,name(p.from));
                            for s in route.steps.iter().skip(1).filter(|s|s.left>0){
                                let label=if s.quote.from==r.name{"шт."}else{name(s.quote.from)};
                                result.push_str(&format!(" +{} {}",number(s.left),label));
                            }
                            ui.colored_label(if route.positive(){ACCENT_GREEN}else{TEXT_SECONDARY},result).on_hover_text(format!("{} gold  ·  Натисни назву для кроків",number(route.gold)));
                        }else if let Some((base,d))=r.discount.filter(|x|x.1>0.){
                            ui.colored_label(ACCENT_AMBER,format!("−{d:.1}% у {}",name(base))).on_hover_text("Ціна купівлі нижча за середню GGG. Немає повного циклу за поточних умов.");
                        }else{ui.label(format!("{}/6",r.available)).on_hover_text("Напрямки зі Stock. Відкрий назву для ручного вводу.");}
                        ui.end_row();
                    }
                });
            });
        }
        if commit || clear {
            f7::set_items(league, &queue);
            if queue.is_empty() {
                if f7::mode() == arb::ScanMode::Items {
                    f7::set_mode(arb::ScanMode::Quick);
                }
            } else {
                f7::set_mode(arb::ScanMode::Items);
            }
        }
    }
}
