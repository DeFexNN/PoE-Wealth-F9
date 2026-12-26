use super::*;
use crate::exchange_routes::{f7, Name, ScanMode, ANNUL, DIV, EX};
use crate::tracker::TrackerHandle;
use std::collections::BTreeSet;

mod depth;

const CHAOS: &str = "Chaos Orb";
const CORE: [&str; 7] = [
    DIV,
    CHAOS,
    EX,
    ANNUL,
    "Vaal Orb",
    "Orb of Chance",
    "Greater Exalted Orb",
];
const EXTRA: [&str; 18] = [
    "Orb of Transmutation",
    "Greater Orb of Transmutation",
    "Perfect Orb of Transmutation",
    "Orb of Augmentation",
    "Greater Orb of Augmentation",
    "Perfect Orb of Augmentation",
    "Regal Orb",
    "Greater Regal Orb",
    "Perfect Regal Orb",
    "Greater Chaos Orb",
    "Perfect Chaos Orb",
    "Perfect Exalted Orb",
    "Orb of Alchemy",
    "Artificer's Orb",
    "Fracturing Orb",
    "Hinekora's Lock",
    "Mirror of Kalandra",
    "Cryptic Key",
];

// Keep each I Want group together. The bool marks currency pairs for depth capture.
fn plan<'a>(mode: ScanMode, runes: &'a [String], items: &[Name]) -> Vec<(&'a str, Name, bool)> {
    if mode == ScanMode::Items {
        if items.is_empty() {
            return Vec::new();
        }
        let mut jobs = Vec::with_capacity(6 + 6 * items.len());
        // Read both sides independently. Group by I Want so the menu is
        // changed at most once per target, even for a full selection.
        for want in f7::ITEM_MARKETS {
            for have in f7::ITEM_MARKETS.into_iter().chain(items.iter().copied()) {
                if have != want {
                    jobs.push((have, want, true));
                }
            }
        }
        for &want in items {
            for have in f7::ITEM_MARKETS {
                jobs.push((have, want, true));
            }
        }
        return jobs;
    }
    if matches!(mode, ScanMode::Quick) {
        return vec![
            (DIV, EX, true),
            (CHAOS, EX, true),
            (EX, ANNUL, true),
            (ANNUL, DIV, true),
            (EX, DIV, true),
            (DIV, CHAOS, true),
        ];
    }
    let mut jobs: Vec<(&'a str, &'static str, bool)> = Vec::new();
    if matches!(mode, ScanMode::Currency | ScanMode::Combined) {
        for want in [EX, ANNUL, DIV, CHAOS, CORE[4], CORE[5], CORE[6]] {
            for have in CORE {
                if have != want {
                    jobs.push((have, want, true));
                }
            }
        }
    }
    if matches!(mode, ScanMode::Combined) {
        for name in EXTRA {
            jobs.push((name, EX, true));
        }
    }
    if matches!(mode, ScanMode::AllToEx) {
        for &name in crate::exchange_routes::currencies().keys() {
            if name != EX && name.len() <= 80 && !name.chars().any(char::is_control) {
                jobs.push((name, EX, true));
            }
        }
    }
    if matches!(mode, ScanMode::Combined | ScanMode::Runes) {
        jobs.extend(runes.iter().map(|name| (name.as_str(), EX, false)));
    }
    jobs
}

fn catalogue(table: &Poe2PriceTable, league: &str) -> Vec<String> {
    let mut names = BTreeSet::new();
    for (id, name) in include_str!("exchange.tsv")
        .lines()
        .filter_map(|s| s.split_once('\t'))
    {
        if [
            "SoulCores/Rune",
            "SoulCores/Emergent",
            "Currency/CurrencyVerisiumAlloy",
        ]
        .iter()
        .any(|p| id.starts_with(p))
        {
            names.insert(name.to_string());
        }
    }
    if table.league.eq_ignore_ascii_case(league) {
        for p in table.by_name.values() {
            if p.category == "Rune" || (p.category == "Verisium" && p.name.ends_with(" Alloy")) {
                names.insert(p.name.clone());
            }
        }
    }
    let mut names: Vec<_> = names
        .into_iter()
        .filter(|s| {
            !s.is_empty()
                && s.len() <= 64
                && s.bytes()
                    .all(|c| c.is_ascii_alphabetic() || b"' -".contains(&c))
        })
        .collect();
    names.sort_by_key(|s| {
        (
            s != "Runic Alloy",
            !s.ends_with(" Alloy"),
            s.contains("Rune of"),
            s.contains('\''),
        )
    });
    names
}

#[derive(Clone, Copy, PartialEq, Debug)]
enum Observation {
    Price(f64),
    NoStock,
    Unconfirmed,
}

struct Scan<'a> {
    live: Live<'a>,
    ctrl: &'a RuneOverlay,
    handle: &'a TrackerHandle,
    keys: &'a mut watch::Hotkey,
    league: &'a str,
    ocr: &'a OcrEngine,
    names: &'a [String],
    panel: Option<POINT>,
}
impl Scan<'_> {
    fn guard(&mut self) -> Result<()> {
        self.live.check()?;
        let (toggle, stop, _) = self.keys.poll(true, true, false);
        if toggle {
            self.ctrl.toggle(false);
        }
        ensure!(
            !stop && !toggle && self.ctrl.enabled() && !held(VK_F9),
            "Зупинено"
        );
        let state = self.handle.state.lock();
        ensure!(
            state.config.poe2_league == self.league
                && state
                    .screenshot_consent
                    .as_ref()
                    .is_some_and(|c| c.screen_capture_allowed),
            "Змінилася ліга або дозвіл на зйомку"
        );
        Ok(())
    }
    fn wait(&mut self, ms: u64) -> Result<()> {
        for _ in 0..ms.div_ceil(20) {
            self.live.wait(20)?;
            self.guard()?;
        }
        Ok(())
    }
    fn screen(&mut self) -> Result<RgbaImage> {
        self.guard()?;
        grab_rect(self.live.base, 1090, 960)
    }
    fn main(&mut self) -> Result<Option<Vec<Row>>> {
        self.guard()?;
        let Some((pt, fields)) = alva::capture(self.live.w) else {
            return Ok(None);
        };
        if let Some(p) = self.panel {
            ensure!(close(p, pt), "Вікно Alva змістилося");
        } else {
            self.panel = Some(pt);
        }
        Ok(Some(fields))
    }
    fn click(&mut self, (x, y): (i32, i32), popup: bool) -> Result<()> {
        self.guard()?;
        if popup {
            ensure!(picker::visible(&self.screen()?), "Закрито список валют");
        } else {
            ensure!(self.main()?.is_some(), "Немає Currency Exchange");
        }
        // Hovering the result briefly covers the selector with the item tooltip.
        // Verify immediately before moving, then guard focus/cursor until click.
        let pt = self.live.move_to(x.try_into()?, y.try_into()?)?;
        self.wait(40)?;
        let mouse = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dwFlags: flags,
                    ..unsafe { zeroed() }
                },
            },
        };
        let events = [mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)];
        self.guard()?;
        unsafe {
            ensure!(WindowFromPoint(pt) == self.live.w, "Гру перекрито");
            let n = SendInput(2, events.as_ptr(), size_of::<INPUT>() as i32);
            if n == 1 {
                SendInput(1, &events[1], size_of::<INPUT>() as i32);
            }
            ensure!(n == 2, "Клік не прийнято");
        }
        self.wait(60)?;
        self.live
            .move_to(picker::PARK.0 as u32, picker::PARK.1 as u32)?;
        Ok(())
    }
    fn text(&mut self, name: &str) -> Result<()> {
        self.click(picker::SEARCH, true)?;
        self.wait(40)?;
        ensure!(picker::visible(&self.screen()?), "Немає поля пошуку");
        let key = |vk, scan, flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: scan,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let mut events = vec![
            key(VK_CONTROL, 0, 0),
            key(VK_A, 0, 0),
            key(VK_A, 0, KEYEVENTF_KEYUP),
            key(VK_CONTROL, 0, KEYEVENTF_KEYUP),
        ];
        for c in name.to_ascii_lowercase().encode_utf16() {
            events.push(key(0, c, KEYEVENTF_UNICODE));
            events.push(key(0, c, KEYEVENTF_UNICODE | KEYEVENTF_KEYUP));
        }
        self.guard()?;
        unsafe {
            let n = SendInput(
                events.len() as u32,
                events.as_ptr(),
                size_of::<INPUT>() as i32,
            ) as usize;
            if (1..4).contains(&n) {
                SendInput(2, events[2..].as_ptr(), size_of::<INPUT>() as i32);
            }
            if n > 4 && n % 2 == 1 {
                SendInput(1, &events[n], size_of::<INPUT>() as i32);
            }
            ensure!(n == events.len(), "Не вдалося ввести назву в пошук");
        }
        self.wait(160)
    }
    fn select(&mut self, name: &str, want: bool) -> Result<bool> {
        if !picker::visible(&self.screen()?) {
            ensure!(self.main()?.is_some(), "Відкрий Alva → Currency Exchange");
            let a = self.panel.context("Alva")?;
            self.click(
                (
                    a.x - self.live.base.x + if want { -143 } else { 355 },
                    a.y - self.live.base.y + 109,
                ),
                false,
            )?;
            for _ in 0..10 {
                if picker::visible(&self.screen()?) {
                    break;
                }
                self.wait(70)?;
            }
        }
        // The search frame can appear before the sidebar finishes fading in.
        // Do not click or type until the sidebar labels confirm the selector.
        for attempt in 0..6 {
            self.wait(100)?;
            if picker::confirm(&self.screen()?, self.ocr)? {
                break;
            }
            ensure!(attempt < 5, "Не розпізнано All / Owned / Currency");
        }
        self.click(picker::ALL, true)?;
        self.text(name)?;
        for attempt in 0..2 {
            let img = self.screen()?;
            let candidates = picker::results(&img, self.ocr)?;
            if let Some(point) = picker::choose(&candidates, name, self.names) {
                self.click(point, true)?;
                for _ in 0..15 {
                    self.wait(80)?;
                    if self.main()?.is_some() {
                        return Ok(true);
                    }
                }
                bail!("Після вибору {name} немає Market Ratio");
            }
            if attempt == 0 {
                self.wait(200)?;
            }
        }
        Ok(false)
    }
    // Some(true) means both selectors already show the required pair.
    fn target(&mut self, have: &str, want: &str) -> Result<Option<bool>> {
        // A previous failed search can leave a selector open. Finish on its
        // actual side before switching to the next I Want group.
        if self.main()?.is_none() {
            let screen = self.screen()?;
            ensure!(
                picker::confirm(&screen, self.ocr)?,
                "Відкрий Currency Exchange"
            );
            if picker::wants(&screen) {
                if !self.select(want, true)? {
                    return Ok(None);
                }
            } else if !self.select(have, false)? {
                let alternate = if have == DIV { CHAOS } else { DIV };
                if !self.select(alternate, false)? {
                    return Ok(None);
                }
            }
        }
        let main = self.main()?.context("Відкрий Currency Exchange")?;
        let labels = recognize(self.ocr, &main)?;
        let [current, other, _] = labels.as_slice() else {
            bail!("Немає Market Ratio")
        };
        if picker::matches(current, want, self.names) {
            return Ok(Some(picker::matches(other, have, self.names)));
        }
        // Some selectors hide the currency already set on the other side.
        if picker::matches(other, want, self.names) {
            let bridge = CORE
                .into_iter()
                .find(|&n| n != want && !picker::matches(current, n, self.names))
                .context("Не знайдено проміжний вибір I Have")?;
            if !self.select(bridge, false)? {
                return Ok(None);
            }
        }
        if !self.select(want, true)? {
            return Ok(None);
        }
        for _ in 0..3 {
            self.wait(160)?;
            let main = self.main()?.context("Currency Exchange")?;
            let labels = recognize(self.ocr, &main)?;
            if let [current, other, _] = labels.as_slice() {
                if picker::matches(current, want, self.names) {
                    return Ok(Some(picker::matches(other, have, self.names)));
                }
            }
        }
        Ok(None)
    }
    fn market_rate(&self, row: &Row, word: &str) -> Result<Option<f64>> {
        let first = alva::ratio(&alva::market_text(row, word));
        if first.is_some() || normalize(word) == "nostock" {
            return Ok(first);
        }
        let mut alt = row.clone();
        for px in &mut alt.mask {
            *px = if *px < 128 { 0 } else { 255 };
        }
        let retry = recognize(self.ocr, &[alt])?;
        match alva::ratio(&alva::market_text(row, &retry[0])) {
            None => depth::short_rate(row, self.ocr),
            rate => Ok(rate),
        }
    }
    fn quote(&mut self, name: &str, target: &str) -> Result<Observation> {
        let mut prior = Observation::Unconfirmed;
        for _ in 0..6 {
            self.wait(180)?;
            let fields = self.main()?.context("Вікно Alva закрито")?;
            let raw = recognize(self.ocr, &fields)?;
            let [want, have, market] = raw.as_slice() else {
                bail!("Немає Market Ratio")
            };
            let now = if picker::matches(want, target, self.names)
                && picker::matches(have, name, self.names)
            {
                if normalize(market) == "nostock" {
                    Observation::NoStock
                } else {
                    self.market_rate(&fields[2], market)?
                        .map_or(Observation::Unconfirmed, Observation::Price)
                }
            } else {
                Observation::Unconfirmed
            };
            if now != Observation::Unconfirmed && now == prior {
                self.guard()?;
                return Ok(now);
            }
            prior = now;
        }
        Ok(Observation::Unconfirmed)
    }
}

#[allow(clippy::too_many_arguments)]
pub(super) fn run(
    w: HWND,
    ctrl: &RuneOverlay,
    handle: &TrackerHandle,
    keys: &mut watch::Hotkey,
    ocr: &OcrEngine,
    league: &str,
    prices: &Poe2PriceTable,
    rates: &mut exchange::Rates,
    mode: ScanMode,
    mut progress: impl FnMut(usize, usize, String) -> Result<()>,
) -> Result<(usize, usize)> {
    let mut rc: RECT = unsafe { zeroed() };
    ensure!(
        unsafe { GetClientRect(w, &mut rc) } != 0 && rc.right == 1920 && rc.bottom == 1080,
        "F7 потребує 1920×1080"
    );
    ensure!(!league.is_empty(), "Обери лігу");
    let items = if mode == ScanMode::Items {
        f7::items(league)
    } else {
        Vec::new()
    };
    let runes = catalogue(prices, league);
    let jobs = plan(mode, &runes, &items);
    ensure!(
        mode != ScanMode::Items || !jobs.is_empty(),
        "Обери предмети для цієї ліги у вкладці Арбітраж"
    );
    let total = jobs.len();
    let mut names = runes.clone();
    names.extend(CORE.into_iter().chain(EXTRA).map(String::from));
    if matches!(mode, ScanMode::AllToEx | ScanMode::Items) {
        // Test clipped names against the whole catalogue, not just the selection.
        names.extend(
            crate::exchange_routes::currencies()
                .keys()
                .map(|n| n.to_string()),
        );
        names.sort();
        names.dedup();
    }
    let live = Live {
        w,
        base: origin(w)?,
        before: cursor()?,
        last: None,
        clip: None,
        report: Default::default(),
        enabled: &ctrl.allowed,
    };
    let mut scan = Scan {
        live,
        ctrl,
        handle,
        keys,
        league,
        ocr,
        names: &names,
        panel: None,
    };
    let dir = exchange::directory(league);
    let path = dir.join("last-scan.tsv");
    let mut log = String::from("time_utc\tname\tex_per_unit\tstatus\twant\twant_per_unit\n");
    let mut saved = 0;
    let outcome = (|| -> Result<()> {
        // Clear hover highlights that can cover the title or Market Ratio.
        scan.guard()?;
        scan.live
            .move_to(picker::PARK.0 as u32, picker::PARK.1 as u32)?;
        scan.wait(150)?;
        let mut group = None;
        let mut ready = false;
        let mut misses = 0;
        for (i, &(have, want, currency)) in jobs.iter().enumerate() {
            progress(
                i + 1,
                total,
                format!(
                    "Alva · {}/{total} · {have} → {want} · збережено {saved}",
                    i + 1
                ),
            )?;
            scan.guard()?;
            let mut selected = false;
            if group != Some(want) {
                let target = scan.target(have, want)?;
                ready = target.is_some();
                selected = target == Some(true);
                group = Some(want);
            }
            let (price, status) = if !ready {
                (String::new(), "want_not_found")
            } else if !selected && !scan.select(have, false)? {
                misses += 1;
                (String::new(), "not_found")
            } else {
                misses = 0;
                let mut observation = scan.quote(have, want)?;
                let mut depth_ok = true;
                if currency {
                    if let Observation::Price(rate) = observation {
                        depth_ok = scan.depth(have, want, Some(rate))?;
                        // A moving best price can invalidate the entire tooltip.
                        // Retry the same selected pair, including both labels.
                        if !depth_ok {
                            observation = scan.quote(have, want)?;
                            if let Observation::Price(next) = observation {
                                depth_ok = scan.depth(have, want, Some(next))?;
                            }
                        }
                    }
                }
                match observation {
                    Observation::Price(rate) => {
                        if want == EX {
                            rates.observe(have.to_owned(), rate, chrono::Utc::now().timestamp());
                            rates.checkpoint(&dir)?;
                        }
                        saved += 1;
                        (
                            rate.to_string(),
                            if depth_ok { "saved" } else { "top_only" },
                        )
                    }
                    Observation::NoStock => {
                        if want == EX {
                            rates.no_stock(have, &dir)?;
                        }
                        if currency {
                            scan.depth(have, want, None)?;
                        }
                        (String::new(), "no_stock")
                    }
                    Observation::Unconfirmed => (String::new(), "unconfirmed"),
                }
            };
            let ex = if want == EX { price.as_str() } else { "" };
            writeln!(
                log,
                "{}\t{have}\t{ex}\t{status}\t{want}\t{price}",
                chrono::Utc::now().to_rfc3339()
            )?;
            crate::config::atomic_write_cache_bytes(&path, log.as_bytes())?;
            ensure!(misses < 6 || saved > 0, "Пошук не бачить результатів");
        }
        Ok(())
    })();
    if let Err(e) = outcome {
        writeln!(log, "{}\t\t\tstopped {e}", chrono::Utc::now().to_rfc3339())?;
        crate::config::atomic_write_cache_bytes(&path, log.as_bytes())?;
        bail!("Збережено {saved}/{total} · {e}");
    }
    Ok((saved, total))
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn item_plan_has_two_sides_per_market_and_six_currency_conversions() {
        assert!(plan(ScanMode::Items, &[], &[]).is_empty());
        for items in [
            &["Omen of Chance"][..],
            &["Iron Rune", "Omen of Chance"][..],
        ] {
            let jobs = plan(ScanMode::Items, &[], items);
            assert_eq!(jobs.len(), 6 + items.len() * 6);
            let set = jobs.iter().copied().collect::<BTreeSet<_>>();
            assert_eq!(set.len(), jobs.len());
            for have in f7::ITEM_MARKETS {
                for want in f7::ITEM_MARKETS.into_iter().chain(items.iter().copied()) {
                    if have != want {
                        assert!(set.contains(&(have, want, true)));
                        assert!(set.contains(&(want, have, true)));
                    }
                }
            }
            let mut targets: Vec<_> = jobs.iter().map(|j| j.1).collect();
            targets.dedup();
            assert_eq!(targets.len(), items.len() + f7::ITEM_MARKETS.len());
        }
    }
    #[test]
    fn modes_are_directional_and_disjoint() {
        let runes = catalogue(&Poe2PriceTable::default(), "");
        let main = plan(ScanMode::Currency, &runes, &[]);
        assert_eq!(main.len(), 42);
        assert_eq!(main.iter().collect::<BTreeSet<_>>().len(), 42);
        assert!(main
            .iter()
            .all(|(a, b, c)| *c && a != b && CORE.contains(a) && CORE.contains(b)));
        let quick = plan(ScanMode::Quick, &runes, &[]);
        assert_eq!(quick.len(), 6);
        assert!(quick.iter().all(|pair| main.contains(pair)));
        let all = plan(ScanMode::AllToEx, &runes, &[]);
        assert_eq!(all.len() + 1, crate::exchange_routes::currencies().len());
        assert!(all.iter().all(|&(a, b, c)| a != EX && b == EX && c));
        let combined = plan(ScanMode::Combined, &runes, &[]);
        assert_eq!(&combined[..42], &main);
        assert_eq!(
            &combined[42 + EXTRA.len()..],
            &plan(ScanMode::Runes, &runes, &[])
        );
        assert!(combined[42..].iter().all(|(_, to, _)| *to == EX));
    }
    #[test]
    fn all_names() {
        let v = catalogue(&Poe2PriceTable::default(), "");
        assert_eq!(v[0], "Runic Alloy");
        assert_eq!(v.iter().filter(|s| s.ends_with(" Alloy")).count(), 13);
        assert!(v.len() >= 166, "{}", v.len());
        assert!(v.contains(&"Perfect Iron Rune".to_string()));
        assert!(v.contains(&"Lesser Iron Rune".to_string()));
    }
}
