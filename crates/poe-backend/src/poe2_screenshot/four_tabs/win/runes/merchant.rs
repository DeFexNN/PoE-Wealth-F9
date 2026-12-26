//! Ages for the owner's Merchant shop. No input simulation or clipboard access.
use super::*;
use crate::tracker::TrackerHandle;
use serde::{Deserialize, Serialize};
use std::{sync::mpsc, time::Instant};
mod quote;
mod review;
#[cfg(test)]
mod tests;
mod trade;
mod view;
pub(super) use quote::Card;
pub(super) use view::Label;

const TAB: &str = "5";
const TTL: i64 = 15 * 60;
fn now() -> i64 {
    chrono::Utc::now().timestamp()
}
fn dir() -> PathBuf {
    crate::config::app_data_dir().join("Merchant")
}
fn snapshot() -> PathBuf {
    dir().join("shop-5.json")
}

#[derive(Clone, Debug, Serialize, Deserialize)]
struct Lot {
    // Public item payload from the last owner search, never written to the cache.
    #[serde(skip)]
    recent: Option<(Instant, Arc<serde_json::Value>)>,
    #[serde(default)]
    id: String,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    first_index: Option<i64>,
    x: u8,
    y: u8,
    w: u8,
    h: u8,
    indexed: i64,
    name: String,
    price: String,
}
impl Lot {
    fn same_listing(&self, other: &Self) -> bool {
        !self.id.is_empty()
            && self.id == other.id
            && self.price == other.price
            && self.name == other.name
            && (self.x, self.y, self.w, self.h) == (other.x, other.y, other.w, other.h)
    }
    fn since(&self) -> i64 {
        self.first_index
            .filter(|t| *t > 0 && *t < self.indexed)
            .unwrap_or(self.indexed)
    }
    fn cells(&self) -> impl Iterator<Item = usize> + '_ {
        (self.y..self.y + self.h)
            .flat_map(move |y| (self.x..self.x + self.w).map(move |x| usize::from(12 * y + x)))
    }
}
#[derive(Debug, Serialize, Deserialize)]
struct Book {
    seller: String,
    league: String,
    updated: i64,
    lots: Vec<Lot>,
}
impl Book {
    // Trade can re-index a newly unlocked listing without the seller editing
    // anything. Never carry time across different items just because they
    // occupy the same cell, or across a known price change or disappearance.
    fn continue_from(&mut self, old: &Self) {
        if self.seller != old.seller || self.league != old.league || self.updated < old.updated {
            return;
        }
        for lot in &mut self.lots {
            if lot.id.is_empty() {
                continue;
            }
            if let Some(prev) = old.lots.iter().find(|p| {
                p.id == lot.id
                    && p.price == lot.price
                    && p.name == lot.name
                    && p.since() < lot.since()
            }) {
                lot.first_index = Some(prev.since());
            }
        }
        self.lots.sort_by_key(Lot::since);
    }
    fn validate(&self, seller: &str, league: &str) -> Result<()> {
        ensure!(
            self.seller == seller && self.league == league && self.lots.len() <= 144,
            "Merchant scope"
        );
        let mut used = [false; 144];
        for l in &self.lots {
            ensure!(
                l.w > 0 && l.h > 0 && l.w <= 12 && l.h <= 12 && l.x <= 12 - l.w && l.y <= 12 - l.h,
                "Merchant bounds"
            );
            ensure!(
                l.indexed > 0 && l.indexed <= self.updated.saturating_add(120),
                "Merchant time"
            );
            for n in l.cells() {
                ensure!(!used[n], "Merchant overlap");
                used[n] = true;
            }
        }
        Ok(())
    }
    fn fresh(&self, t: i64) -> bool {
        (0..TTL).contains(&t.saturating_sub(self.updated))
    }
}

pub(super) struct Settings {
    pub(super) seller: String,
    on: AtomicBool,
    status: parking_lot::Mutex<String>,
}
impl Default for Settings {
    fn default() -> Self {
        let seller = fs::read_to_string(dir().join("seller.txt"))
            .unwrap_or_default()
            .trim()
            .trim_start_matches('\u{feff}')
            .to_owned();
        let valid = seller.split_once('#').is_some_and(|(name, code)| {
            !name.is_empty() && code.len() == 4 && code.bytes().all(|b| b.is_ascii_digit())
        });
        Self {
            seller: if valid { seller } else { String::new() },
            on: AtomicBool::new(valid && !dir().join("off").exists()),
            status: Default::default(),
        }
    }
}
impl watch::RuneOverlay {
    pub fn shop_enabled(&self) -> bool {
        self.shop.on.load(Ordering::Acquire)
    }
    pub fn shop_configured(&self) -> bool {
        !self.shop.seller.is_empty()
    }
    pub fn shop_toggle(&self, value: bool) {
        self.shop
            .on
            .store(value && self.shop_configured(), Ordering::Release);
        let path = dir().join("off");
        let res = if value && path.exists() {
            fs::remove_file(path)
        } else if !value {
            fs::write(path, b"off")
        } else {
            Ok(())
        };
        if res.is_err() {
            *self.shop.status.lock() = "Не вдалося зберегти налаштування Merchant".into();
        }
    }
    pub fn shop_status(&self) -> String {
        self.shop.status.lock().clone()
    }
}

struct Job<T> {
    rx: mpsc::Receiver<Result<T>>,
    cancel: Arc<AtomicBool>,
}
impl<T> Drop for Job<T> {
    fn drop(&mut self) {
        self.cancel.store(true, Ordering::Release);
    }
}
fn start(h: &TrackerHandle, seller: String, league: String) -> Result<Job<Book>> {
    let search = h.trade_search_limiter.clone();
    let fetch = h.trade_fetch_limiter.clone();
    let (tx, rx) = mpsc::channel();
    let flag = Arc::new(AtomicBool::new(false));
    let cancel = flag.clone();
    std::thread::Builder::new()
        .name("merchant-trade".into())
        .spawn(move || {
            let result = (|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                rt.block_on(trade::fetch(&seller, &league, &search, &fetch, &flag))
            })();
            let _ = tx.send(result);
        })?;
    Ok(Job { rx, cancel })
}

#[derive(Default)]
pub(super) struct Shop {
    layer: Option<(draw::Window, draw::Canvas)>,
    labels: Vec<Label>,
    shown: Option<POINT>,
    probe: Option<Instant>,
    pub(super) visible: bool,
    league: String,
    job: Option<Job<Book>>,
    review: review::Review,
    last_card: Option<Card>,
    book: Option<Book>,
    next: i64,
    floor: i64,
    failed: bool,
    layout: Option<[bool; 144]>,
    last_verified: Option<i64>,
}
impl Shop {
    fn hide(&mut self) {
        self.review = Default::default();
        if self.shown.take().is_some() {
            if let Some((win, _)) = &self.layer {
                win.hide();
            }
        }
    }
    fn poll(&mut self, ctrl: &watch::RuneOverlay, h: &TrackerHandle, t: i64) {
        let Some(job) = &self.job else { return };
        let result = match job.rx.try_recv() {
            Err(mpsc::TryRecvError::Empty) => return,
            Err(_) => Err(anyhow::anyhow!("Merchant worker")),
            Ok(res) => res,
        };
        self.job = None;
        self.failed = result.is_err();
        let message = match result {
            Ok(mut book) => {
                if let Some(old) = &self.book {
                    book.continue_from(old);
                }
                let n = book.lots.len();
                let saved = serde_json::to_vec(&book).is_ok_and(|bytes| {
                    crate::config::atomic_write_cache_bytes(&snapshot(), &bytes).is_ok()
                });
                let extra = if saved {
                    ""
                } else {
                    " · кеш не записаний"
                };
                self.book = Some(book);
                format!(
                    "Trade · {n} лотів · {}{extra}",
                    chrono::Local::now().format("%H:%M")
                )
            }
            Err(e) => {
                let pause = h
                    .trade_search_limiter
                    .snapshot()
                    .waiting_secs
                    .max(h.trade_fetch_limiter.snapshot().waiting_secs);
                self.floor = self.floor.max(t + 60).max(t + pause.ceil() as i64 + 1);
                self.next = self.floor;
                format!("Trade · {e}")
            }
        };
        *ctrl.shop.status.lock() = message;
        h.request_repaint();
    }
    pub(super) fn tick(
        &mut self,
        game: Option<HWND>,
        ctrl: &watch::RuneOverlay,
        h: &TrackerHandle,
        press: Option<POINT>,
        registered: bool,
    ) {
        if !ctrl.shop_enabled() || !ctrl.allowed.load(Ordering::Acquire) {
            self.job = None;
            self.visible = false;
            self.hide();
            self.next = 0;
            return;
        }
        let t = now();
        let league = h.state.lock().config.poe2_league.clone();
        if self.league != league {
            *self = Self::default();
            self.league = league;
            self.book = crate::http_util::read_cache_json_sync::<Book>(&snapshot())
                .filter(|b| b.updated <= t && b.validate(&ctrl.shop.seller, &self.league).is_ok());
        }
        self.poll(ctrl, h, t);
        let active = game.filter(|_| !self.league.is_empty() && !held(VK_MENU));
        if !self.visible
            && self
                .probe
                .is_some_and(|last| last.elapsed() < Duration::from_millis(450))
        {
            return;
        }
        self.probe = Some(Instant::now());
        let Some((w, pt)) = active.and_then(|w| view::capture(w).map(|pt| (w, pt))) else {
            self.hide();
            self.visible = false;
            return;
        };
        if !self.visible {
            self.next = self.next.min(t);
        }
        self.visible = true;
        if let Some(p) = press {
            self.review.select(quote::cell(p.x - pt.x, p.y - pt.y));
        }
        if let Err(e) = self.render(w, pt, t, ctrl, h, registered) {
            self.hide();
            *ctrl.shop.status.lock() = format!("Merchant · {e}");
        }
    }
    fn render(
        &mut self,
        w: HWND,
        pt: POINT,
        t: i64,
        ctrl: &watch::RuneOverlay,
        h: &TrackerHandle,
        registered: bool,
    ) -> Result<()> {
        let (x, y, width, height) = view::GRID;
        let pos = POINT {
            x: pt.x + x,
            y: pt.y + y,
        };
        let cells = view::grid(&grab_rect(pos, width, height)?);
        if self.layout != Some(cells) {
            // Tooltips temporarily obscure slots. Only schedule a layout
            // refresh when the pointer is outside the inventory.
            let clear = cursor().is_ok_and(|p| {
                !(pos.x..pos.x + width).contains(&p.x) || !(pos.y..pos.y + height).contains(&p.y)
            });
            if clear && self.layout.is_some() && self.book.is_some() {
                self.next = self.next.min(t + 8);
            }
            if clear {
                self.layout = Some(cells);
            }
        }
        if self.job.is_none() && t >= self.floor.max(self.next) {
            self.floor = t + 45;
            self.next = t + 180;
            self.job = Some(start(h, ctrl.shop.seller.clone(), self.league.clone())?);
        }
        let book = self.book.as_ref().filter(|b| b.fresh(t));
        let mut labels = view::paint(book, &cells, t, self.job.is_some(), self.failed);
        labels.push(view::hint(registered));
        if self.review.tick(book, &cells, t, self.job.is_some(), h) {
            self.next = t;
        }
        let card = self.review.card();
        let target = POINT {
            x: pt.x,
            y: pt.y + view::TOP,
        };
        if self
            .shown
            .is_some_and(|p| p.x == target.x && p.y == target.y)
            && self.labels == labels
            && self.last_card.as_ref() == card
        {
            return Ok(());
        }
        if self.layer.is_none() {
            self.layer = Some((draw::Window::create()?, draw::Canvas::shop()?));
        }
        let (win, canvas) = self.layer.as_mut().unwrap();
        canvas.shop_paint(&labels, card);
        self.last_card = card.cloned();
        win.update_at(target, canvas)?;
        if foreground() != Some(w) || !ctrl.shop_enabled() || !ctrl.allowed.load(Ordering::Acquire)
        {
            self.hide();
            return Ok(());
        }
        if self.shown.is_none() {
            win.show()?;
        }
        self.shown = Some(target);
        // One local diagnostic after actually presenting a fresh result.
        // Never save pixels, chat or pointer coordinates.
        if let Some(b) = book
            .filter(|b| !self.failed && self.job.is_none() && self.last_verified != Some(b.updated))
        {
            let msg = format!(
                "Shop {TAB} · {} / {} · Trade {} · shown {t}",
                labels.len() - 2,
                b.lots.len(),
                b.updated
            );
            let _ = crate::config::atomic_write_cache_bytes(
                &dir().join("last-view.txt"),
                msg.as_bytes(),
            );
            self.last_verified = Some(b.updated);
        }
        self.labels = labels;
        Ok(())
    }
}
