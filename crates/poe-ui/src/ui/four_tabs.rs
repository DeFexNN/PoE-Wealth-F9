use super::*;
use crate::poe2_screenshot::four_tabs as batch;
use parking_lot::Mutex;
use std::path::PathBuf;
use std::sync::{
    atomic::{AtomicBool, Ordering},
    Arc,
};

#[derive(Clone)]
pub(super) struct Controller {
    armed: bool,
    deep: Arc<AtomicBool>,
    runes: Arc<batch::RuneOverlay>,
    show_stats: Option<bool>,
    show_image: Option<String>,
    preview: Option<(PathBuf, egui::TextureHandle)>,
    enabled: Arc<AtomicBool>,
    panel: Arc<Mutex<Panel>>,
}
struct Panel {
    last: Option<PathBuf>,
    status: String,
    failed: bool,
}

impl Controller {
    fn start(handle: TrackerHandle) -> Self {
        let runes = batch::RuneOverlay::start(handle.clone());
        let panel = Arc::new(Mutex::new(Panel {
            last: batch::latest(),
            status: "Відкрий Stash у грі та натисни F9".into(),
            failed: false,
        }));
        let enabled = Arc::new(AtomicBool::new(true));
        let flag = enabled.clone();
        let deep = Arc::new(AtomicBool::new(true));
        let deep_flag = deep.clone();
        let view = panel.clone();
        std::thread::spawn(move || {
            let prices = || {
                let snapshot = handle.state.lock().poe2_prices.clone();
                if snapshot.icons_by_name.is_empty() {
                    if let Some(cached) =
                        crate::poe2_pricing::Poe2PriceTable::load_any_cached(&snapshot.league)
                    {
                        return Arc::new(cached);
                    }
                }
                snapshot
            };
            let apply = |data: batch::Batch| -> anyhow::Result<String> {
                let (tx, rx) = std::sync::mpsc::channel();
                handle
                    .cmd_tx
                    .send(TrackerCommand::ApplyFourTabs(Box::new(data), tx))
                    .map_err(|_| anyhow::anyhow!("Сервіс сховища недоступний"))?;
                rx.recv_timeout(Duration::from_secs(15))?
            };
            let report = |status: String, dir: Option<PathBuf>, failed: bool| {
                let mut v = view.lock();
                if dir.is_some() {
                    v.last = dir;
                }
                v.status = status;
                v.failed = failed;
                drop(v);
                handle.request_repaint();
            };
            let last = view.lock().last.clone();
            if let Some(dir) = last {
                report("Перевіряю останню серію…".into(), None, false);
                match batch::restore(&dir, &prices()).and_then(&apply) {
                    Ok(msg) => report(msg, Some(dir), false),
                    Err(e) => report(format!("{e:#}"), None, true),
                }
            }
            batch::watch(flag, deep_flag, prices, apply, report)
        });
        Self {
            armed: true,
            deep,
            runes,
            show_stats: None,
            show_image: None,
            preview: None,
            enabled,
            panel,
        }
    }
}
impl Controller {
    pub(super) fn show_grid(
        &mut self,
        ui: &mut egui::Ui,
        tab: &crate::db::Poe2VirtualTab,
        empty: bool,
        state: &TrackerState,
        search: &str,
        category: &str,
    ) -> bool {
        let Some(i) = batch::NAMES
            .iter()
            .position(|n| tab.name.eq_ignore_ascii_case(n))
        else {
            return false;
        };
        if self.show_image.as_ref() != Some(&tab.id) && self.show_stats.unwrap_or(i >= 2) {
            if let Some(rpt) = state.f9_report.as_ref().filter(|r| {
                r.league == state.config.poe2_league && r.rows.iter().any(|r| r.tab == i)
            }) {
                self.draw_stats(ui, rpt, i, search, category);
                return true;
            }
        }
        if !(empty && i == 3) && self.show_image.as_ref() != Some(&tab.id) {
            return false;
        }
        let Some(dir) = self.panel.lock().last.clone() else {
            return false;
        };
        let path = dir.join(format!("{}.png", i + 1));
        if self.preview.as_ref().is_none_or(|(p, _)| *p != path) {
            let Ok(im) = image::open(&path) else {
                return false;
            };
            let pixels = im.into_rgba8();
            let img = egui::ColorImage::from_rgba_unmultiplied(
                [pixels.width() as usize, pixels.height() as usize],
                pixels.as_raw(),
            );
            self.preview = Some((
                path,
                ui.ctx()
                    .load_texture("f9-grid", img, egui::TextureOptions::LINEAR),
            ));
        }
        if let Some((_, tex)) = &self.preview {
            ui.vertical_centered(|ui| {
                if i == 3 && empty {
                    ui.label("Спорядження видно на знімку. Моди та ціни не визначено.");
                }
                let side = ui
                    .available_height()
                    .min(ui.available_width())
                    .clamp(64., 634.);
                ui.image((tex.id(), Vec2::splat(side)));
            });
            return true;
        }
        false
    }
}
impl Controller {
    fn draw_stats(
        &self,
        ui: &mut egui::Ui,
        rpt: &batch::details::Report,
        tab: usize,
        search: &str,
        category: &str,
    ) {
        let filter = search.trim().to_lowercase();
        let mut rows = rpt
            .rows
            .iter()
            .filter(|r| {
                r.tab == tab
                    && (filter.is_empty() || r.raw.to_lowercase().contains(&filter))
                    && (category.is_empty()
                        || super::poe2_ui::poe2_category_matches_filter(&r.class, category)
                        || super::poe2_ui::poe2_category_matches_filter(&r.rarity, category))
            })
            .collect::<Vec<_>>();
        rows.sort_by(|a, b| {
            (b.price * b.quantity as f64).total_cmp(&(a.price * a.quantity as f64))
        });
        ui.horizontal_wrapped(|ui| {
            ui.strong(format!("{} предметів", rows.len()));
            ui.label("Натисни на назву для всіх модів. Ціна за стос у Exalted Orb.");
            if !rpt.missed[tab].is_empty() {
                ui.colored_label(
                    POE2_ACCENT,
                    format!("Пропуски · {}", rpt.missed[tab].join(", ")),
                );
            }
        });
        ui.add_space(5.);
        egui::ScrollArea::vertical().id_salt(("f9-rows",tab)).auto_shrink([false,false]).show(ui,|ui|{
            for r in rows{
                let key=batch::details::coord(r.cell);
                let col=match r.rarity.as_str(){
                    "Rare"=>egui::Color32::from_rgb(248,214,115),
                    "Magic"=>egui::Color32::from_rgb(145,176,248),
                    "Unique"=>POE2_ACCENT,
                    _=>egui::Color32::from_rgb(217,226,240)
                };
                let label=format!("{}   {}   ×{}",key,r.name,r.quantity);
                let id=ui.make_persistent_id(("f9-details",&rpt.stamp,tab,r.cell));
                let open=ui.data(|d|d.get_temp::<bool>(id).unwrap_or(false));
                ui.horizontal(|ui|{
                    let w=(ui.available_width()-350.).max(135.);
                    if ui.add_sized([w,26.],egui::Button::new(egui::RichText::new(label).color(col)).frame(false).truncate()).on_hover_text(&r.raw).clicked(){ui.data_mut(|d|d.insert_temp(id,!open))}
                    ui.add_sized([96.,24.],egui::Label::new(egui::RichText::new(r.price_label()).strong().color(POE2_ACCENT)));
                    let src=if r.samples>0{format!("{} · {}",r.source,r.samples)}else{r.source.clone()};
                    let note=if r.samples>0{format!("{} різних продавців у вибірці з {} пропозицій. Медіана найдешевших лотів. За одиницю ≈ {:.3} ex",r.samples,r.listings,r.price)}else if r.price>0.{format!("Ціна PoE Wealth за одиницю ≈ {:.3} ex",r.price)}else{"Без оцінки. До суми не додано.".into()};
                    ui.add_sized([154.,24.],egui::Label::new(src)).on_hover_text(note);
                    if let Some(link)=r.url(&rpt.league){ui.hyperlink_to("Trade ↗",link);}
                });
                if open{
                    ui.indent(id,|ui|{
                        if ui.small_button("Копіювати стати").clicked(){ui.ctx().copy_text(r.raw.clone())}
                        ui.label(&r.raw);
                    });
                }
                ui.separator();
            }
        });
    }
}
impl PoeWealthApp {
    pub(super) fn sync_four_tabs(&mut self, state: &TrackerState) {
        let allowed = self.game_mode == GameMode::Poe2
            && state
                .screenshot_consent
                .as_ref()
                .is_some_and(|c| c.screen_capture_allowed);
        if allowed && self.poe2_ui.batch.is_none() {
            self.poe2_ui.batch = Some(Controller::start(self.handle.clone()));
        }
        if let Some(c) = &self.poe2_ui.batch {
            c.enabled.store(allowed && c.armed, Ordering::Release);
            c.runes.allowed.store(allowed, Ordering::Release);
        }
    }

    pub(super) fn four_tabs_bar(&mut self, ui: &mut egui::Ui, state: &TrackerState) {
        if !state
            .screenshot_consent
            .as_ref()
            .is_some_and(|c| c.screen_capture_allowed)
        {
            ui.label("Для F9 спочатку дозволь «Зняти область» у PoE Wealth.");
            return;
        }
        let Some(c) = &mut self.poe2_ui.batch else {
            return;
        };
        let target = state
            .poe2_tabs
            .iter()
            .find(|t| Some(&t.id) == self.poe2_ui.selected_tab_id.as_ref())
            .or_else(|| state.poe2_tabs.first());
        let frame = egui::Frame::new()
            .fill(BG_CARD_ALT)
            .inner_margin(9)
            .corner_radius(5);
        let hint = "F9 перемикає вкладки та записує результат у базу. Esc перериває скан. Після перезапуску F9 увімкнена.";
        let partial = "* Частковий результат. Оновлено впізнані предмети, попередні невпізнані записи збережено. Якщо збігів немає, доступний лише знімок.";
        frame.show(ui, |ui| {
            ui.set_min_width(ui.available_width());
            ui.horizontal_wrapped(|ui| {
                let label = RichText::new("F9   •   Автозапис 1–4")
                    .strong()
                    .color(POE2_ACCENT);
                if ui
                    .checkbox(&mut c.armed, label)
                    .on_hover_text(hint)
                    .changed()
                {
                    c.enabled.store(c.armed, Ordering::Release);
                }
                let mut active=c.runes.enabled();
                let last=c.runes.status();
                let help=format!("Runeshape Combinations · сума в ex за весь рядок. Зелений ромб позначає найбільшу суму.\nF7 у Currency Exchange — курси валют, руни й сплави. Режим обирається в Арбітражі. Esc зупиняє. Рухає мишу, не виставляє заявок. Автоматизація може порушувати правила GGG.\n0m–59m — скільки хвилин тому зчитано Market Ratio в Alva. Вибери I Want → Exalted Orb, I Have → предмет і зачекай 2 секунди.\n1h — прямі угоди за завершену годину GGG. ~ — резервна оцінка PoE Wealth. ? — перевір назву або давність оцінки.\nT — медіана цін Skill і Support на Trade. Для Skill Level 20 беремо лише рівень 20, для Skill без рівня — орієнтир за рівнями 1–19. Знак ? також позначає малу вибірку. Пошук і Черга показують перебіг перевірки, Ліміт — час до повтору. Кеш — попередня ціна до 24 годин.\nExpedition · стрілка показує передачу з позначеного слота. На старті шукай S Opulent, A Power, B Bond або Death, C Rebirth. «Лише тут» діє на один Remnant. Дублікати не додаються.\nUncharted Waters · наведи на корабель. Картка показує острови в порядку Island Rumours. S–D — пріоритет для фарму, ? — текст не розпізнано.\nРозпізнавання локальне, коли гра на передньому плані. Ctrl+F8 перемикає ціни, руни та острови.\n{last}");
                if ui.checkbox(&mut active,"Ціни рун + Expedition · Ctrl+F8 · Alva F7").on_hover_text(help).changed(){
                    c.runes.toggle(active);
                }
                if active && last.contains("OCR") {ui.colored_label(ACCENT_RED,&last);}
                let mut shop = c.runes.shop_enabled();
                if c.runes.shop_configured() && ui.checkbox(&mut shop, "Merchant · вік лотів · F8")
                    .on_hover_text(format!("Shop → 5 · за часом індексації Trade.\nНаведи курсор на предмет і натисни F8 для порівняння цін на Trade.\nПорада з’явиться під сіткою. Ціна не змінюється автоматично.\nБірюзовий до 12 год, жовтий від 12 год, червоний від доби.\nЗатисни Alt у грі, щоб сховати.\n{}", c.runes.shop_status())).changed() {
                    c.runes.shop_toggle(shop);
                }
                let mut full=c.deep.load(Ordering::Acquire);
                if ui.checkbox(&mut full,"Стати + Trade").on_hover_text("F9 наводить курсор на предмети та копіює їх через Ctrl+C. До Trade надходять лише фільтри пошуку. Вимкни для швидких скрінів.").changed(){
                    c.deep.store(full,Ordering::Release);
                }
                ui.separator();
                let p = c.panel.lock();
                let color = if p.failed { ACCENT_RED } else { TEXT_PRIMARY };
                ui.colored_label(color, if c.armed { &p.status } else { "Пауза" })
                    .on_hover_text(partial);
                if let Some(dir) = &p.last {
                    if let Some(rpt)=state.f9_report.as_ref().filter(|r|r.league==state.config.poe2_league){
                        let got=rpt.rows.iter().filter(|r|r.price>0.).count();
                        let pending=rpt.rows.iter().filter(|r|matches!(r.source.as_str(),"У черзі Trade"|"Пауза Trade"|"Trade недоступний")).count();
                        ui.label(format!("Ціни {got}/{}  ·  черга {pending}",rpt.rows.len())).on_hover_text("Ціни продажу орієнтовні. Запити виконуються у фоні з лімітами Trade.");
                        if pending>0{
                            let wait=self.handle.trade_search_limiter.snapshot().waiting_secs.max(self.handle.trade_fetch_limiter.snapshot().waiting_secs).max(batch::market::restored_wait());
                            if wait>2.0 {
                                ui.label(format!("Trade · очікування {:.0} с",wait.ceil()));
                                ui.ctx().request_repaint_after(std::time::Duration::from_secs(1));
                            }
                        }
                        if let Some(t)=target{
                            let def=batch::NAMES[2..].iter().any(|s|s.eq_ignore_ascii_case(&t.name));
                            let show=c.show_stats.unwrap_or(def) && c.show_image.as_ref()!=Some(&t.id);
                            if ui.selectable_label(show,"Стати").clicked(){
                                c.show_stats=Some(!show);
                                c.show_image=None;
                                self.poe2_ui.filter_to_selected_tab=true;
                            }
                        }
                    }
                    ui.separator();
                    if ui
                        .button("Остання серія")
                        .on_hover_text(dir.display().to_string())
                        .clicked()
                    {
                        let _ = std::process::Command::new("explorer.exe").arg(dir).spawn();
                    }
                    if let Some(t) = target
                        .filter(|t| batch::NAMES.iter().any(|n| t.name.eq_ignore_ascii_case(n)))
                    {
                        let on = c.show_image.as_ref() == Some(&t.id);
                        if ui
                            .selectable_label(on, format!("Знімок «{}»", t.name))
                            .clicked()
                        {
                            c.show_image = (!on).then(|| t.id.clone());
                            self.poe2_ui.filter_to_selected_tab = true;
                        }
                    }
                }
            });
        });
        ui.add_space(6.);
    }
}

#[test]
fn f9_panel_requires_permission_and_poe2() {
    let mut app = super::tests::make_test_app();
    let mut state = app.handle.state.lock().clone();
    app.game_mode = GameMode::Poe2;
    app.sync_four_tabs(&state);
    assert!(app.poe2_ui.batch.is_none());
    let enabled = Arc::new(AtomicBool::new(false));
    app.poe2_ui.batch = Some(Controller {
        enabled: enabled.clone(),
        armed: true,
        deep: Arc::new(AtomicBool::new(true)),
        runes: Arc::new(batch::RuneOverlay::default()),
        show_stats: None,
        show_image: None,
        preview: None,
        panel: Arc::new(Mutex::new(Panel {
            last: Some("test".into()),
            status: "Ready".into(),
            failed: false,
        })),
    });
    state.screenshot_consent = Some(crate::config::ScreenshotConsent {
        schema_version: 1,
        accepted: true,
        statement: crate::config::SCREENSHOT_CONSENT_PHRASE.into(),
        accepted_at: String::new(),
        app_version: String::new(),
        scope: String::new(),
        screen_capture_allowed: true,
    });
    app.sync_four_tabs(&state);
    assert!(enabled.load(Ordering::Acquire));
    let runes = app.poe2_ui.batch.as_ref().unwrap().runes.clone();
    assert!(runes.allowed.load(Ordering::Acquire));
    let ctx = egui::Context::default();
    install_crisp_fonts(&ctx);
    let out = ctx.run(
        egui::RawInput {
            screen_rect: Some(egui::Rect::from_min_size(
                egui::Pos2::ZERO,
                Vec2::new(1480., 940.),
            )),
            ..Default::default()
        },
        |ctx| {
            egui::CentralPanel::default().show(ctx, |ui| app.render_poe2_inventory(ui, &state));
        },
    );
    assert!(out
        .shapes
        .iter()
        .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("F9"))));
    assert!(out
        .shapes
        .iter()
        .any(|s| matches!(&s.shape,egui::Shape::Text(t) if t.galley.text().contains("Ctrl+F8"))));
    if let Some(path) = std::env::var_os("F9_TEST_STATS") {
        let report = batch::details::Report::load(&PathBuf::from(path)).unwrap();
        state.config.poe2_league = report.league.clone();
        state.poe2_tabs = Arc::new(
            batch::NAMES
                .iter()
                .enumerate()
                .map(|(i, name)| crate::db::Poe2VirtualTab {
                    id: format!("f9_{i}"),
                    league: report.league.clone(),
                    name: name.to_string(),
                    tab_kind: "Normal 12x12".to_string(),
                    sort_order: i as i64,
                    included: true,
                    last_scanned_at: None,
                })
                .collect(),
        );
        state.f9_report = Some(Arc::new(report));
        app.poe2_ui.selected_tab_id = Some("f9_3".into());
        app.poe2_ui.filter_to_selected_tab = true;
        app.poe2_ui.stash_category = "All".into();
        app.poe2_ui.stash_search = "projectile skills".into();
        let screen = ctx.run(
            egui::RawInput {
                screen_rect: Some(egui::Rect::from_min_size(
                    egui::Pos2::ZERO,
                    Vec2::new(1480., 940.),
                )),
                ..Default::default()
            },
            |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| app.render_poe2_inventory(ui, &state));
            },
        );
        let labels = screen
            .shapes
            .iter()
            .filter_map(|s| match &s.shape {
                egui::Shape::Text(t) => Some(t.galley.text()),
                _ => None,
            })
            .collect::<Vec<_>>();
        assert!(
            labels.iter().any(|s| s.contains("Blackfire Crossbow")),
            "{labels:?}"
        );
        assert!(!labels.iter().any(|s| s.contains("Knightly Mitts")));
        assert!(labels.iter().any(|s| s.contains("Trade ↗")));
        println!("F9 live stats fixture · rendered Gear and filtered on a modifier");
    }
    app.game_mode = GameMode::Poe1;
    app.sync_four_tabs(&state);
    assert!(!enabled.load(Ordering::Acquire));
    assert!(!runes.allowed.load(Ordering::Acquire));
    app.game_mode = GameMode::Poe2;
    state.screenshot_consent = None;
    app.sync_four_tabs(&state);
    assert!(!enabled.load(Ordering::Acquire));
    assert!(!runes.allowed.load(Ordering::Acquire));
}
