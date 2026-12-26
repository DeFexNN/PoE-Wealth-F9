use super::*;

pub(super) struct View<'a> {
    pub query: &'a Query,
    pub book: &'a Snapshot,
    pub editor: &'a mut manual::Editor,
    pub journal: &'a mut journal::Journal,
    pub focus_editor: &'a mut bool,
}
fn delta(n: i64) -> String {
    if n > 0 {
        format!("+{}", number(n))
    } else {
        number(n)
    }
}
fn rate(n: f64) -> String {
    if n < 0.0001 {
        format!("{n:.4e}")
    } else {
        format!("{n:.6}")
            .trim_end_matches('0')
            .trim_end_matches('.')
            .to_string()
    }
}
fn name(n: Name) -> Name {
    match n {
        DIV => "Divine",
        EX => "Ex",
        ANNUL => "Annul",
        "Chaos Orb" => "Chaos",
        "Orb of Chance" => "Chance",
        "Vaal Orb" => "Vaal",
        "Greater Exalted Orb" => "Greater Ex",
        other => other,
    }
}
impl View<'_> {
    pub fn show(&mut self, ui: &mut egui::Ui, r: &Report, all: bool) {
        let cycle = self.query.from == self.query.to;
        ui.horizontal_wrapped(|ui| {
            ui.strong(if cycle {
                "Цикли"
            } else {
                "Маршрути"
            });
            ui.label(format!(
                "{} напрямків  ·  {} з F7  ·  перевірено {}  ·  бракує обсягу або gold для {}",
                number(r.directions),
                r.observed,
                number(r.checked),
                number(r.excluded)
            ));
            if cycle {
                ui.colored_label(
                    ACCENT_GREEN,
                    format!("З плюсом або залишком  {}", number(r.positive)),
                );
            }
            ui.small("До 12 результатів");
        });
        if r.limited_search {
            ui.colored_label(ACCENT_AMBER,"Для окремих циклів перебрано лише 256 менших обсягів. Можливі кращі розміри заявки.");
        }
        if self.query.free_slots == 0 {
            return;
        }
        if !cycle {
            if let Some(d) = &r.direct {
                self.route(ui, 0, d, None)
            } else {
                ui.colored_label(
                    ACCENT_AMBER,
                    "Прямий обмін недоступний для цього бюджету або запасу. Різницю не обчислено.",
                );
            }
        }
        if r.routes.is_empty() {
            ui.label("Немає завершеного шляху за заданих умов. Перевір напрямки, запаси, обмеження gold та кількість кроків.");
        } else if cycle && r.positive == 0 && !all {
            ui.label("У межах заданого бюджету не знайдено циклу з плюсом. Інші результати доступні через «Показати й без плюса».");
        }
        for (i, route) in r.routes.iter().enumerate() {
            if !cycle || all || route.positive() {
                self.route(ui, i + 1, route, r.direct.as_ref())
            }
        }
    }
    fn route(&mut self, ui: &mut egui::Ui, index: usize, r: &Route, direct: Option<&Route>) {
        let p = self.query;
        let first = &r.steps[0];
        let path = std::iter::once(name(p.from))
            .chain(r.steps.iter().map(|s| name(s.quote.to)))
            .collect::<Vec<_>>()
            .join("  →  ");
        let extra = r
            .steps
            .iter()
            .skip(1)
            .filter(|s| s.left != 0)
            .map(|s| format!("{} {}", number(s.left), name(s.quote.from)))
            .collect::<Vec<_>>()
            .join(" + ");
        let mixed = r
            .steps
            .iter()
            .any(|s| matches!(s.quote.source, Source::Hourly | Source::Alva(_)));
        let scanned = r
            .steps
            .iter()
            .any(|s| matches!(s.quote.source, Source::Book(_)));
        let id = ui.make_persistent_id(("route", index, p.from, p.to));
        let mut expanded = ui
            .data_mut(|d| d.get_temp::<bool>(id))
            .unwrap_or(index <= 1);
        card()
            .fill(if index == 1 { BG_CARD } else { BG_CARD_ALT })
            .show(ui, |ui| {
                ui.set_min_width(ui.available_width());
                ui.horizontal_wrapped(|ui| {
                    if ui
                        .small_button(if expanded {
                            "Згорнути"
                        } else {
                            "Кроки"
                        })
                        .clicked()
                    {
                        expanded = !expanded;
                        ui.data_mut(|d| d.insert_temp(id, expanded));
                    }
                    ui.colored_label(
                        POE2_ACCENT,
                        if index == 0 {
                            "Прямий".to_owned()
                        } else {
                            format!("#{index}")
                        },
                    );
                    ui.label(RichText::new(path).size(16.).strong());
                    ui.colored_label(
                        if mixed { ACCENT_AMBER } else { TEXT_SECONDARY },
                        if mixed {
                            "Є оцінка GGG"
                        } else if scanned {
                            "Stock із Alva"
                        } else {
                            "Ручні рівні"
                        },
                    );
                    if r.depth_limited {
                        ui.colored_label(ACCENT_AMBER, "Обмежено запасом");
                    }
                    if r.gold_limited {
                        ui.colored_label(ACCENT_AMBER, "Обмежено gold");
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    if r.cycle {
                        let c = match r.profit.cmp(&0) {
                            std::cmp::Ordering::Greater => ACCENT_GREEN,
                            std::cmp::Ordering::Less => ACCENT_RED,
                            _ => TEXT_PRIMARY,
                        };
                        ui.colored_label(
                            c,
                            RichText::new(format!(
                                "Прибуток  {} {}",
                                delta(r.profit),
                                name(p.from)
                            ))
                            .strong(),
                        );
                        ui.label(format!(
                            "Після циклу  {} {}",
                            number(r.returned),
                            name(p.from)
                        ));
                    } else {
                        ui.strong(format!("Отримаєш ≈ {} {}", number(r.output), name(p.to)));
                        if let Some(d) = direct {
                            let diff = r.output as i64 - d.output as i64;
                            ui.colored_label(
                                if diff > 0 {
                                    ACCENT_GREEN
                                } else {
                                    TEXT_SECONDARY
                                },
                                format!(
                                    "До прямого  {} {}  /  {} gold",
                                    delta(diff),
                                    name(p.to),
                                    delta(r.gold as i64 - d.gold as i64)
                                ),
                            );
                        }
                    }
                    if !extra.is_empty() {
                        ui.colored_label(ACCENT_GREEN, format!("Залишки  {extra}"));
                    }
                    if first.left > 0 {
                        ui.label(format!(
                            "Не витрачено  {} {}",
                            number(first.left),
                            name(p.from)
                        ));
                    }
                    ui.colored_label(
                        ACCENT_GOLD,
                        RichText::new(format!("{} gold", number(r.gold))).strong(),
                    );
                });
                if expanded {
                    for (i, s) in r.steps.iter().enumerate() {
                        ui.separator();
                        self.step(ui, i + 1, s);
                    }
                }
            });
    }
    fn step(&mut self, ui: &mut egui::Ui, index: usize, s: &Step) {
        let q = s.quote;
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!(
                "{index}.  I Have  {} {}    →    I Want  {} {}",
                number(s.spent),
                q.from,
                number(s.received),
                q.to
            ));
            ui.label(format!(
                "З {} лишиться {} {}",
                number(s.available),
                number(s.left),
                name(q.from)
            ));
            ui.colored_label(ACCENT_GOLD, format!("{} gold", number(s.gold)));
            ui.label(format!("Ліміт  {} {}", number(s.capacity), name(q.to)));
            if s.depth_limited {
                ui.colored_label(ACCENT_AMBER, "Частково");
            }
            if ui.small_button("Уточнити в Alva").clicked() {
                self.editor.prepare(q.from, q.to);
                *self.focus_editor = true;
            }
        });
        for f in &s.fills {
            let q = f.quote;
            let info = match q.source {
                Source::Hourly => format!("GGG до {}", time(self.book.end)),
                Source::Alva(at) => {
                    format!("F7  {}  ·  запас GGG до {}", time(at), time(self.book.end))
                }
                Source::Manual(at) => format!("Вручну  {}", time(at)),
                Source::Book(at) => format!("Alva F7  {}", time(at)),
            };
            ui.horizontal_wrapped(|ui| {
                ui.colored_label(TEXT_SECONDARY, info);
                let price = q
                    .manual_ratio
                    .map_or(q.rate(), |(g, w)| w as f64 / g as f64);
                ui.label(format!(
                    "1 {} ≈ {} {}",
                    name(q.from),
                    rate(price),
                    name(q.to)
                ));
                let effective = f.received as f64 / f.spent as f64;
                if effective < price * 0.9999 {
                    ui.colored_label(
                        ACCENT_AMBER,
                        format!("Після округлення ≈ {}", rate(effective)),
                    );
                }
                if let Some(v) = q.volume {
                    ui.small(format!(
                        "min Stock {}  ·  обсяг/год {}  ·  ліміт {}",
                        number(q.stock),
                        number(v),
                        number(q.cap)
                    ));
                } else {
                    ui.small(format!("Stock {} {}", number(q.stock), name(q.to)));
                }
                if s.fills.len() > 1 {
                    ui.label(format!(
                        "{} {} → {} {}  ·  {} gold",
                        number(f.spent),
                        name(q.from),
                        number(f.received),
                        name(q.to),
                        number(f.gold)
                    ));
                }
                if ui
                    .small_button("У журнал")
                    .on_hover_text("Лише підставити план. Фактичне виконання вкажи окремо.")
                    .clicked()
                {
                    self.journal.prepare(&Step {
                        quote: q,
                        spent: f.spent,
                        received: f.received,
                        gold: f.gold,
                        ..s.clone()
                    });
                }
            });
        }
        let (asked, upfront) = s.full_request();
        if asked > s.received as u128 {
            ui.colored_label(TEXT_SECONDARY,format!("Заявка на весь залишок за першим курсом запитала б {} {} і коштувала б {} gold при створенні. План вище враховує менший обсяг.",number(asked),name(q.to),number(upfront)));
        }
    }
}
