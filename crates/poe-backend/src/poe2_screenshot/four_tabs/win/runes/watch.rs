use super::*;
use crate::tracker::{TrackerCommand, TrackerHandle};
use parking_lot::Mutex;
use std::time::Instant;

const HOTKEY: i32 = 0x5255;
const PROBE_X: i32 = 202;
const PROBE_Y: i32 = 96;
const PROBE_W: i32 = 183;
const PROBE_H: i32 = 56;

// Text band of "Runeshape Combinations" on the English 1080p parchment.
// Probe a small strip before capturing the actual reward column.
pub(super) fn title(probe: &RgbaImage) -> bool {
    if probe.width() != PROBE_W as u32 || probe.height() != PROBE_H as u32 {
        return false;
    }
    let mut dark = [0u32; PROBE_H as usize];
    let mut light = [0u32; PROBE_H as usize];
    for (y, line) in probe.rows().enumerate() {
        for p in line {
            let [r, g, b, _] = p.0;
            if r < 94 && r > 35 && r > b && g > b {
                dark[y] += 1;
            }
            if r > 126 && r > b && (12..76).contains(&r.saturating_sub(b)) {
                light[y] += 1;
            }
        }
    }
    (10..PROBE_H as usize - 10).any(|y| {
        dark[y - 9] < 12
            && light[y - 9] > 145
            && dark[y - 4] < 36
            && (42..=100).contains(&dark[y])
            && (49..=103).contains(&dark[y + 3])
            && (52..=105).contains(&dark[y + 6])
            && dark[y + 9] < 18
            && light[y + 9] > 130
    })
}

fn same(a: &[Row], b: &[Row]) -> bool {
    a.len() == b.len()
        && a.iter().zip(b).all(|(x, y)| {
            x.y == y.y
                && x.left == y.left
                && x.mask
                    .iter()
                    .zip(&y.mask)
                    .filter(|(v, w)| (**v < 158) != (**w < 158))
                    .take(20)
                    .count()
                    < 20
        })
}

fn prefs() -> PathBuf {
    crate::config::app_data_dir().join("rune-overlay-off")
}
pub struct RuneOverlay {
    pub(super) shop: merchant::Settings,
    on: AtomicBool,
    pub allowed: AtomicBool,
    status: Mutex<String>,
}
impl Default for RuneOverlay {
    fn default() -> Self {
        Self {
            shop: merchant::Settings::default(),
            on: AtomicBool::new(!prefs().exists()),
            allowed: AtomicBool::new(false),
            status: Mutex::new(String::new()),
        }
    }
}
impl RuneOverlay {
    pub fn enabled(&self) -> bool {
        self.on.load(Ordering::Acquire)
    }
    pub fn toggle(&self, value: bool) {
        self.on.store(value, Ordering::Release);
        let res = if value {
            fs::remove_file(prefs()).or_else(|e| {
                if e.kind() == std::io::ErrorKind::NotFound {
                    Ok(())
                } else {
                    Err(e)
                }
            })
        } else {
            fs::write(prefs(), b"off")
        };
        if res.is_err() {
            *self.status.lock() = "Не вдалося зберегти налаштування рун".into();
        }
    }
    pub fn status(&self) -> String {
        self.status.lock().clone()
    }
    pub fn start(handle: TrackerHandle) -> Arc<Self> {
        let shared = Arc::new(Self::default());
        let weak = Arc::downgrade(&shared);
        std::thread::spawn(move || {
            if let Err(e) = watch(weak.clone(), &handle) {
                if let Some(ctrl) = weak.upgrade() {
                    *ctrl.status.lock() = format!("Руни · {e:#}");
                    handle.request_repaint();
                }
            }
        });
        shared
    }
    fn show_status(&self, h: &TrackerHandle, info: String) {
        let mut previous = self.status.lock();
        if *previous != info {
            *previous = info;
            drop(previous);
            h.request_repaint();
        }
    }
}
pub(super) struct Hotkey(bool, bool, bool);
impl Hotkey {
    pub(super) fn poll(
        &mut self,
        active: bool,
        scan: bool,
        shop: bool,
    ) -> (bool, bool, Option<POINT>) {
        unsafe {
            if active && !self.0 {
                self.0 =
                    RegisterHotKey(null_mut(), HOTKEY, MOD_CONTROL | MOD_NOREPEAT, VK_F8 as u32)
                        != 0;
            }
            if !active && self.0 {
                UnregisterHotKey(null_mut(), HOTKEY);
                self.0 = false;
            }
            if active && scan && !self.1 {
                self.1 = RegisterHotKey(null_mut(), HOTKEY + 1, MOD_NOREPEAT, VK_F7 as u32) != 0;
            } else if (!active || !scan) && self.1 {
                UnregisterHotKey(null_mut(), HOTKEY + 1);
                self.1 = false;
            }
            if active && shop && !self.2 {
                self.2 = RegisterHotKey(null_mut(), HOTKEY + 2, MOD_NOREPEAT, VK_F8 as u32) != 0;
            } else if (!active || !shop) && self.2 {
                UnregisterHotKey(null_mut(), HOTKEY + 2);
                self.2 = false;
            }
            let mut msg: MSG = zeroed();
            let mut quote = None;
            let mut clicked = false;
            let mut start = false;
            while PeekMessageW(&mut msg, null_mut(), 0, 0, PM_REMOVE) != 0 {
                if msg.message == WM_HOTKEY && msg.wParam == HOTKEY as usize {
                    clicked = true;
                } else if msg.message == WM_HOTKEY && msg.wParam == (HOTKEY + 1) as usize {
                    start = true;
                } else if msg.message == WM_HOTKEY && msg.wParam == (HOTKEY + 2) as usize && self.2
                {
                    // Use the pointer at key-down, even if it has moved while the loop slept.
                    quote = Some(msg.pt);
                } else {
                    TranslateMessage(&msg);
                    DispatchMessageW(&msg);
                }
            }
            (
                clicked && active && self.0,
                start && active && self.1,
                quote,
            )
        }
    }
}
impl Drop for Hotkey {
    fn drop(&mut self) {
        if self.2 {
            unsafe {
                UnregisterHotKey(null_mut(), HOTKEY + 2);
            }
        }
        if self.1 {
            unsafe {
                UnregisterHotKey(null_mut(), HOTKEY + 1);
            }
        }
        if self.0 {
            unsafe {
                UnregisterHotKey(null_mut(), HOTKEY);
            }
        }
    }
}

fn menu(w: HWND) -> Result<Option<(POINT, Vec<Row>, expedition::Choices)>> {
    let pt = origin(w)?;
    let p = POINT {
        x: pt.x + PROBE_X,
        y: pt.y + PROBE_Y,
    };
    if unsafe { WindowFromPoint(p) } != w
        || !title(&grab_rect(p, PROBE_W, PROBE_H)?)
        || foreground() != Some(w)
    {
        return Ok(None);
    }
    let frame = grab_rect(pt, RIGHT as i32, 752)?;
    let found = rows(&frame);
    if found.is_empty()
        || !title(
            &imageops::crop_imm(
                &frame,
                PROBE_X as u32,
                PROBE_Y as u32,
                PROBE_W as u32,
                PROBE_H as u32,
            )
            .to_image(),
        )
    {
        return Ok(None);
    }
    let choices = expedition::choices(&frame, &found);
    Ok(Some((pt, found, choices)))
}

fn watch(control: std::sync::Weak<RuneOverlay>, handle: &TrackerHandle) -> Result<()> {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let _apartment = Apartment::init()?;
    let mut ocr = None;
    let mut key = Hotkey(false, false, false);
    let mut shop = merchant::Shop::default();
    let mut helper = expedition::Hud::default();
    let mut islands = islands::Hud::default();
    let mut last_choices = vec![];
    let mut canvas = draw::Canvas::create()?;
    let window = draw::Window::create()?;
    let mut prior: Vec<Row> = vec![];
    let mut last_lines = Vec::new();
    let mut gems = gems::Market::default();
    let mut last_table = None;
    let mut last_pt = POINT { x: 0, y: 0 };
    let mut refresh = None::<Instant>;
    let mut rates = exchange::Rates::default();
    let mut next_probe = Instant::now();
    let mut pending_quote = None;
    let mut last_league = String::new();
    let mut badge = false;
    let empty = Poe2PriceTable::default();
    let mut visible = false;
    while let Some(ctrl) = control.upgrade() {
        let allowed = ctrl.allowed.load(Ordering::Acquire);
        let game = if allowed { foreground() } else { None };
        let (toggle, scan, quote) = key.poll(
            game.is_some(),
            ctrl.enabled(),
            shop.visible && ctrl.shop_enabled(),
        );
        shop.tick(game.filter(|_| !scan), &ctrl, handle, quote, key.2);
        if toggle {
            ctrl.toggle(!ctrl.enabled());
            handle.request_repaint();
        }
        if let Some(w) = game.filter(|_| ctrl.enabled()) {
            let now = chrono::Utc::now().timestamp();
            let (league, prices) = {
                let state = handle.state.lock();
                (state.config.poe2_league.clone(), state.poe2_prices.clone())
            };
            if league != last_league {
                gems.switch(&league, now);
                rates.switch(&league);
                rates.restore(&exchange::directory(&league), now);
                pending_quote = None;
                last_league = league.clone();
            }
            rates.poll(now);
            gems.poll(now);
            if scan && !toggle {
                helper.hide();
                islands.hide();
                gems.pause();
                window.hide();
                visible = false;
                badge = false;
                pending_quote = None;
                prior.clear();
                if ocr.is_none() {
                    ocr = Some(engine().context("Установи англійське OCR у Windows")?);
                }
                // Warm all traded directions from the same closed hour while
                // the independent foreground OCR pass is running.
                let hour = crate::exchange_routes::current_hour(now);
                std::thread::spawn(move || {
                    let _ = crate::currency_exchange::load_hour(hour);
                });
                let result = batch::run(
                    w,
                    &ctrl,
                    handle,
                    &mut key,
                    ocr.as_ref().unwrap(),
                    &league,
                    &prices,
                    &mut rates,
                    crate::exchange_routes::f7::mode(),
                    |count, total, info| {
                        ctrl.show_status(handle, info);
                        canvas.message(&format!("F7   {count}/{total}"));
                        let pt = origin(w)?;
                        window.update_at(
                            POINT {
                                x: pt.x + 10,
                                y: pt.y + 290,
                            },
                            &canvas,
                        )?;
                        if foreground() == Some(w) {
                            window.show()?;
                        }
                        Ok(())
                    },
                );
                window.hide();
                crate::exchange_routes::f7::notify();
                let (short, long) = match result {
                    Ok((n, all)) => (
                        format!("Alva   {n}/{all}"),
                        format!("Alva · збережено {n}/{all} · last-scan.tsv"),
                    ),
                    Err(e) => ("F7 · Стоп".into(), format!("Alva · {e:#}")),
                };
                ctrl.show_status(handle, long);
                if foreground() == Some(w) {
                    canvas.message(&short);
                    let pt = origin(w)?;
                    window.update_at(
                        POINT {
                            x: pt.x + 10,
                            y: pt.y + 290,
                        },
                        &canvas,
                    )?;
                    window.show()?;
                    badge = true;
                    next_probe = Instant::now() + Duration::from_secs(3);
                }
                continue;
            }
            if !visible && Instant::now() >= next_probe {
                next_probe = Instant::now() + Duration::from_millis(750);
                let mut confirmed = false;
                if let Some((anchor, fields)) = alva::capture(w) {
                    if ocr.is_none() {
                        ocr = Some(engine().context("Установи англійське OCR у Windows")?);
                    }
                    let catalog = if prices.league.eq_ignore_ascii_case(&league) {
                        prices.as_ref()
                    } else {
                        &empty
                    };
                    let pair =
                        recognize(ocr.as_ref().unwrap(), &fields)
                            .ok()
                            .and_then(|mut raw| {
                                raw[2] = alva::market_text(&fields[2], &raw[2]);
                                alva::read(&raw, catalog)
                            });
                    // During pair selection the label can update before the ratio does.
                    // Require two matching observations from the same foreground window.
                    if let Some((name, rate)) = &pair {
                        if pending_quote.as_ref() == Some(&(w, *rate, name.clone()))
                            && foreground() == Some(w)
                            && ctrl.enabled()
                            && ctrl.allowed.load(Ordering::Acquire)
                        {
                            if let Err(e) = rates.remember(name, *rate, now) {
                                ctrl.show_status(handle, format!("Alva · запис не вдався · {e}"));
                                sleep(Duration::from_millis(500));
                                continue;
                            }
                            canvas.confirmation(*rate);
                            window.update_at(
                                POINT {
                                    x: anchor.x + 520,
                                    y: anchor.y + 91,
                                },
                                &canvas,
                            )?;
                            if foreground() == Some(w) {
                                window.show()?;
                                badge = true;
                                confirmed = true;
                            }
                            ctrl.show_status(
                                handle,
                                format!(
                                    "Alva · 1 {name} = {rate} ex · {}",
                                    chrono::Local::now().format("%H:%M")
                                ),
                            );
                        }
                    }
                    pending_quote = pair.map(|(name, rate)| (w, rate, name));
                    next_probe = Instant::now() + Duration::from_millis(380);
                } else {
                    pending_quote = None;
                }
                if badge && !confirmed {
                    window.hide();
                    badge = false;
                }
            }
        } else {
            pending_quote = None;
            if badge {
                window.hide();
                badge = false;
            }
        }
        let view = game.filter(|_| ctrl.enabled()).and_then(|w| {
            menu(w)
                .ok()
                .flatten()
                .map(|(pt, rs, choices)| (w, pt, rs, choices))
        });
        let Some((w, pt, rs, choices)) = view else {
            // A tooltip or one bad frame can obscure the title. Finish the one
            // in-flight quote while PoE stays active; no more start until visible.
            if game.is_none() || !ctrl.enabled() {
                gems.pause();
            }
            if visible {
                window.hide();
                visible = false;
            }
            prior.clear();
            let free = game.filter(|_| ctrl.enabled() && !shop.visible && !badge);
            let hovering = islands.tick(free, &mut ocr);
            let active = helper.tick(free.filter(|_| !hovering)) || hovering;
            sleep(Duration::from_millis(if active {
                95
            } else if game.is_some() {
                230
            } else {
                350
            }));
            continue;
        };
        helper.hide();
        islands.hide();
        if badge {
            window.hide();
            badge = false;
            pending_quote = None;
        }
        let (prices, league, consent) = {
            let s = handle.state.lock();
            (
                s.poe2_prices.clone(),
                s.config.poe2_league.clone(),
                s.screenshot_consent
                    .as_ref()
                    .is_some_and(|c| c.screen_capture_allowed),
            )
        };
        let now = chrono::Utc::now();
        let usable = prices.league.eq_ignore_ascii_case(&league) && !prices.by_name.is_empty();
        let age = (now - prices.fetched_at).num_minutes();
        if (!usable || age >= 25) && refresh.is_none_or(|t| t.elapsed() >= Duration::from_secs(90))
        {
            handle.send(TrackerCommand::RefreshPoe2Prices { force: false });
            refresh = Some(Instant::now());
        }
        if !consent || league != last_league {
            gems.pause();
            window.hide();
            visible = false;
            prior.clear();
            ctrl.show_status(handle, "Руни · очікую прайс ліги".into());
            sleep(Duration::from_millis(400));
            continue;
        }
        let table = (
            league,
            prices.fetched_at.timestamp(),
            age >= 30,
            rates.revision,
            gems.revision,
            now.timestamp() / 60,
        );
        let unchanged = same(&rs, &prior) && close(pt, last_pt);
        if unchanged && choices == last_choices && last_table.as_ref() == Some(&table) {
            sleep(Duration::from_millis(110));
            continue;
        }
        if visible && !unchanged {
            window.hide();
            visible = false;
        }
        if ocr.is_none() {
            ocr = Some(engine().context("Установи англійське OCR у Windows")?);
        }
        if !unchanged {
            last_lines = match recognize(ocr.as_ref().unwrap(), &rs) {
                Ok(lines) => lines,
                Err(e) => {
                    ctrl.show_status(handle, format!("Руни · OCR · {e}"));
                    sleep(Duration::from_millis(600));
                    continue;
                }
            };
        }
        // A scroll, a different panel or alt-tab during OCR invalidates this frame.
        if foreground() != Some(w)
            || !ctrl.enabled()
            || !ctrl.allowed.load(Ordering::Acquire)
            || !menu(w)
                .ok()
                .flatten()
                .is_some_and(|(p, v, c)| close(pt, p) && same(&v, &rs) && choices == c)
        {
            prior.clear();
            window.hide();
            visible = false;
            sleep(Duration::from_millis(70));
            continue;
        }
        let catalog = if usable { prices.as_ref() } else { &empty };
        let mut values = evaluate(&last_lines, catalog, &rates, now.timestamp());
        let markers = gems.apply(
            &last_lines,
            &mut values,
            catalog,
            now.timestamp(),
            &ctrl.shop.seller,
            &handle.trade_search_limiter,
            &handle.trade_fetch_limiter,
        );
        let known = values.iter().flatten().count();
        let high = values
            .iter()
            .flatten()
            .max_by(|a, b| a.total.total_cmp(&b.total))
            .map(|q| {
                format!(
                    " · {} × {} ≈ {:.2} ex {}",
                    q.amount,
                    q.name,
                    q.total,
                    q.source.label()
                )
            })
            .unwrap_or_default();
        canvas.paint(&rs, &values, age >= 30, &markers);
        canvas.transfers(&rs, &choices);
        window.update(pt, &canvas)?;
        if foreground() == Some(w) {
            window.show()?;
            visible = true;
            let note = if key.0 {
                ""
            } else {
                " · Ctrl+F8 зайнято"
            };
            ctrl.show_status(handle, format!("Руни · {known}/{}{high}{note}", rs.len()));
            prior = rs;
            last_choices = choices;
            last_pt = pt;
            last_table = Some(table);
        }
        sleep(Duration::from_millis(110));
    }
    Ok(())
}
