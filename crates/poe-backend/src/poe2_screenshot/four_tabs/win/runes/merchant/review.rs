use super::*;

fn wait_seconds(h: &TrackerHandle) -> u64 {
    h.trade_search_limiter
        .snapshot()
        .waiting_secs
        .max(h.trade_fetch_limiter.snapshot().waiting_secs)
        .ceil() as u64
}

fn start(lot: Lot, book: &Book, h: &TrackerHandle) -> Result<Job<Card>> {
    let search = h.trade_search_limiter.clone();
    let fetch = h.trade_fetch_limiter.clone();
    let prices = h.state.lock().poe2_prices.clone();
    let league = book.league.clone();
    let seller = book.seller.clone();
    let (tx, rx) = mpsc::channel();
    let cancel = Arc::new(AtomicBool::new(false));
    let flag = cancel.clone();
    std::thread::Builder::new()
        .name("merchant-f8".into())
        .spawn(move || {
            let result = (|| {
                let rt = tokio::runtime::Builder::new_current_thread()
                    .enable_all()
                    .build()?;
                rt.block_on(quote::check(
                    &lot, &seller, &league, &prices, &search, &fetch, &flag,
                ))
            })();
            let _ = tx.send(result);
        })?;
    Ok(Job { rx, cancel })
}

// One request at a time. Dropping the receiver also isolates a late reply
// when the user chooses another item, leaves the shop or changes leagues.
#[derive(Default)]
pub(super) struct Review {
    waiting: Option<usize>,
    selected: Option<Lot>,
    job: Option<Job<Card>>,
    display: Option<Card>,
    until: Option<Instant>,
    complete: bool,
}
impl Review {
    pub(super) fn card(&self) -> Option<&Card> {
        self.display.as_ref()
    }
    pub(super) fn select(&mut self, slot: Option<usize>) {
        if (self.job.is_some() || self.complete)
            && self
                .selected
                .as_ref()
                .is_some_and(|l| l.cells().any(|c| Some(c) == slot))
        {
            if self.complete {
                self.until = Some(Instant::now() + Duration::from_secs(22));
            }
            return;
        }
        *self = Self::default();
        self.waiting = slot;
        if slot.is_none() {
            self.message(
                "Наведи на предмет",
                "Натисни F8 над будь-якою клітинкою лота",
            );
        } else {
            self.message("Звіряю вкладку з Trade…", "Чекаю на список лотів");
        }
    }
    fn message(&mut self, action: &str, detail: &str) {
        self.display = Some(Card::note("Merchant   /   F8".into(), action, detail));
        self.until = Some(Instant::now() + Duration::from_secs(18));
    }
    pub(super) fn tick(
        &mut self,
        book: Option<&Book>,
        cells: &[bool; 144],
        t: i64,
        loading: bool,
        h: &TrackerHandle,
    ) -> bool {
        if self.until.is_some_and(|u| Instant::now() >= u) {
            *self = Self::default();
            return false;
        }
        if let Some(slot) = self.waiting {
            if book.is_none() && loading {
                return false;
            }
            self.waiting = None;
            let Some(book) = book else {
                self.message(
                    "Немає свіжих даних Trade",
                    "Оновлюю лоти. Натисни F8 ще раз після оновлення",
                );
                return true;
            };
            let Some(lot) = book.lots.iter().find(|l| l.cells().any(|c| c == slot)) else {
                self.message(
                    "Лот не знайдено",
                    "Перевір, чи є мітка часу на предметі. Нові лоти з’являються із затримкою",
                );
                return cells[slot];
            };
            if !cells[slot] {
                self.message(
                    "Клітинка порожня або перекрита",
                    "Наведи курсор на видиму частину предмета й натисни F8",
                );
                return false;
            }
            let wait = wait_seconds(h);
            if wait > 5 {
                self.display = Some(quote::paused(lot, t, wait));
                self.selected = Some(lot.clone());
                return false;
            }
            let Ok(job) = start(lot.clone(), book, h) else {
                self.message("Не вдалося запустити перевірку", "Повтори F8");
                return false;
            };
            self.selected = Some(lot.clone());
            self.job = Some(job);
            self.until = None;
            self.display = Some(Card::note(
                quote::title(lot, t),
                "Порівнюю ціни на Trade…",
                "Можна відвести курсор. F8 на іншому лоті змінить вибір",
            ));
        }
        let Some(lot) = self.selected.as_ref() else {
            return false;
        };
        if !book.is_some_and(|b| b.lots.iter().any(|l| lot.same_listing(l))) {
            *self = Self::default();
            self.message(
                "Лот оновився",
                "Перевір актуальну ціну повторним натисканням F8",
            );
            return false;
        }
        let Some(job) = &self.job else { return false };
        let result = match job.rx.try_recv() {
            Ok(r) => r,
            Err(mpsc::TryRecvError::Empty) => {
                let wait = wait_seconds(h);
                if wait > 5 {
                    self.job = None;
                    self.display = Some(quote::paused(lot, t, wait));
                    self.until = Some(Instant::now() + Duration::from_secs(22));
                }
                return false;
            }
            Err(_) => Err(anyhow::anyhow!("Trade worker")),
        };
        self.job = None;
        self.until = Some(Instant::now() + Duration::from_secs(22));
        let mut refresh = false;
        self.display = Some(match result {
            Ok(card) => {
                self.complete = true;
                card
            }
            Err(e) if e.to_string().contains("429") => {
                quote::paused(lot, t, wait_seconds(h).max(1))
            }
            Err(e) => {
                let message = e.to_string();
                let reason = match message.as_str() {
                    "Лот змінився" => {
                        refresh = true;
                        "Лот змінено або знято. Оновлюю вкладку"
                    }
                    "Стос предметів" => {
                        "Ціна стосується стосу. Перевір співвідношення вручну"
                    }
                    "Без надійних фільтрів" => {
                        "Для цього предмета не вдалося підібрати точні фільтри"
                    }
                    "Курс застарів" => {
                        h.send(crate::tracker::TrackerCommand::RefreshPoe2Prices { force: false });
                        "Оновлюю курс валют. Повтори F8 трохи пізніше"
                    }
                    _ => "Не вдалося отримати дані Trade. Повтори F8 пізніше",
                };
                Card::note(quote::title(lot, t), "Без рекомендації", reason)
            }
        });
        refresh
    }
}
