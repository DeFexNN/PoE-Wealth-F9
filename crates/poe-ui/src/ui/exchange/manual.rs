use super::*;

pub(super) struct Editor {
    pub open: bool,
    pub rows: Vec<Manual>,
    draft: Manual,
    no_stock: bool,
    editing: Option<usize>,
}
impl Default for Editor {
    fn default() -> Self {
        Self {
            open: false,
            rows: vec![],
            draft: Manual {
                from: DIV,
                to: EX,
                give: 1,
                want: 1,
                stock: 0,
                time: 0,
            },
            no_stock: false,
            editing: None,
        }
    }
}
impl Editor {
    pub fn prepare(&mut self, from: Name, to: Name) {
        self.open = true;
        self.editing = None;
        self.no_stock = false;
        self.draft = Manual {
            from,
            to,
            give: 1,
            want: 1,
            stock: 0,
            time: 0,
        };
    }
    fn save(&mut self, now: i64) {
        let mut m = self.draft;
        m.time = now;
        if self.no_stock {
            m.stock = 0
        }
        if let Some(i) = self.editing.take() {
            self.rows.remove(i);
        }
        // Market Ratio lists one row per price. Reentering the same ratio replaces
        // its stock, including equivalent ratios such as 2:6 and 1:3.
        self.rows.retain(|r| {
            r.from != m.from
                || r.to != m.to
                || (r.stock > 0 && m.stock > 0 && r.give * m.want != m.give * r.want)
        });
        self.rows.push(m);
        self.draft.stock = 0;
        self.no_stock = false;
    }
    pub fn show(&mut self, ui: &mut egui::Ui, now: i64) {
        if !self.open {
            return;
        }
        card().show(ui,|ui|{
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui|{
                ui.strong("Alva   /   Market Ratio");
                ui.label("Вводь кожен Ratio / Stock окремо. Зворотний напрямок перевір у грі.");
                if ui.small_button("Згорнути").clicked(){self.open=false}
            });
            let m=&mut self.draft;
            ui.horizontal_wrapped(|ui|{
                ui.label("I Have");
                currency(ui,"give",&mut m.from);
                ui.add(egui::DragValue::new(&mut m.give).range(1..=LIMIT));
                if ui.button("⇄").on_hover_text("Поміняти валюти й очистити цифри").clicked(){
                    std::mem::swap(&mut m.from,&mut m.to);
                    m.give=1;m.want=1;m.stock=0;self.no_stock=false;self.editing=None;
                }
                ui.label("I Want");
                currency(ui,"want",&mut m.to);
                ui.add(egui::DragValue::new(&mut m.want).range(1..=LIMIT));
                ui.label("Stock у I Want");
                ui.add_enabled(!self.no_stock,egui::DragValue::new(&mut m.stock).range(0..=LIMIT));
                ui.checkbox(&mut self.no_stock,"No Stock");
            });
            let ok=m.from!=m.to && (self.no_stock||m.stock>0) && (self.rows.len()<128 || self.editing.is_some());
            ui.horizontal_wrapped(|ui|{
                let label=if self.no_stock{"Заблокувати напрямок"}else if self.editing.is_some(){"Оновити рівень"}else{"Додати рівень"};
                if ui.add_enabled(ok,egui::Button::new(label).fill(POE2_ACCENT_DIM)).clicked(){self.save(now)}
                if self.editing.is_some() && ui.button("Скасувати").clicked(){
                    self.prepare(self.draft.from,self.draft.to);
                }
                ui.small("15 хв · до 128 рівнів на сесію. Однаковий курс замінює запас. No Stock прибирає всі рівні пари в цьому напрямку.");
            });
            let mut remove=None;
            egui::ScrollArea::vertical().id_salt("manual_rows").max_height(152.).show(ui,|ui|{
                for (i,m) in self.rows.iter().enumerate(){
                    ui.push_id(i,|ui|ui.horizontal_wrapped(|ui|{
                        ui.colored_label(TEXT_SECONDARY,time(m.time));
                        if !m.fresh(now){ui.colored_label(ACCENT_AMBER,"Застаріло");}
                        if m.stock==0{
                            ui.label(format!("{} → {}   ·   No Stock",m.from,m.to));
                        }else{
                            ui.label(format!("{} {} → {} {}   ·   запас {} {}",number(m.give),m.from,number(m.want),m.to,number(m.stock),m.to));
                        }
                        if ui.small_button("Змінити").clicked(){
                            self.editing=Some(i);self.no_stock=m.stock==0;self.draft=*m;
                        }
                        if ui.small_button("Прибрати").on_hover_text("Після видалення останнього рівня знову дозволені оцінки GGG / F7").clicked(){remove=Some(i)}
                    }));
                }
            });
            if let Some(i)=remove{self.rows.remove(i);self.editing=None;}
        });
    }
}
