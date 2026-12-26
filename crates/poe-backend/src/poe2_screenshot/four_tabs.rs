//! F9 runs one local stash pass. Rune prices use a separate foreground-only menu detector.
use super::{
    default_screenshots_dir, parse_poe2_stash_screenshot_bytes, Poe2PriceTable,
    ScreenshotParseResult,
};
use crate::db::Poe2VirtualItem;
use anyhow::{bail, ensure, Context, Result};
use image::{imageops, RgbaImage};
use std::fmt::Write;
use std::{
    fs,
    path::{Path, PathBuf},
    thread::sleep,
    time::Duration,
};
pub mod details;
pub mod market;
mod win;

pub use win::{runes::RuneOverlay, watch};
const SIDE: u32 = 634;
const TABS: [u32; 4] = [227, 166, 106, 45];

#[derive(Clone, Copy, Debug, Eq, PartialEq)]
struct Header {
    // Top left pixel of the gold + sign, in physical client pixels.
    x: u32,
    y: u32,
    active: usize,
}

impl Header {
    fn position(&self, i: usize) -> (u32, u32) {
        (self.x - TABS[i], self.y + 12)
    }
    fn grid(&self, frame: &RgbaImage) -> RgbaImage {
        imageops::crop_imm(frame, self.x - 453, self.y + 26, SIDE, SIDE).to_image()
    }
}

// Match the + shape, the upper frame, four tab bottoms and the selected tab.
// The strip shifts slightly between cropped screen captures. Do not click a
// guessed position in a different menu or when another layout is visible.
fn detect(im: &RgbaImage) -> Option<Header> {
    detect_with_hover(im, None)
}

fn detect_with_hover(im: &RgbaImage, hover: Option<usize>) -> Option<Header> {
    let rgb = |x, y| im.get_pixel(x, y).0;
    let gold = |x, y| {
        let [r, g, b, _] = rgb(x, y);
        r >= 200 && g >= 140 && b >= 70 && r > g && g > b
    };
    for y in 70..=140u32.min(im.height().saturating_sub(SIDE + 26)) {
        for x in 453..=530u32.min(im.width().saturating_sub(SIDE - 453)) {
            if !gold(x, y)
                || gold(x - 1, y)
                || gold(x, y - 1)
                || !gold(x + 3, y + 1)
                || !gold(x + 1, y + 16)
                || !gold(x - 6, y + 8)
                || !gold(x + 9, y + 9)
                || gold(x - 5, y + 2)
                || gold(x + 8, y + 14)
            {
                continue;
            }
            if [x - 385, x - 230, x - 90, x + 40, x + 130]
                .iter()
                .filter(|&&u| {
                    let [r, g, b, _] = rgb(u, y + 26);
                    (68..=115).contains(&r) && r > g && g > b
                })
                .count()
                < 4
            {
                continue;
            }
            let mut active = None;
            let mut valid = true;
            for (i, d) in TABS.iter().enumerate() {
                // Hover can temporarily brighten the inactive destination.
                // Never ignore the selected tab when confirming the result.
                if Some(i) == hover {
                    continue;
                }
                let mut reds = [-10i32, -5, 0, 5, 10]
                    .map(|dx| rgb((x - d).wrapping_add_signed(dx), y + 24)[0]);
                reds.sort_unstable();
                match reds[2] {
                    60..=126 if active.is_none() => active = Some(i),
                    12..=53 => (),
                    _ => valid = false,
                }
            }
            if valid {
                if let Some(active) = active {
                    return Some(Header { x, y, active });
                }
            }
        }
    }
    None
}

trait Source {
    fn inspect(
        &mut self,
        _h: Header,
        _grid: &RgbaImage,
        _status: &mut impl FnMut(String),
    ) -> Result<()> {
        Ok(())
    }
    fn read(&mut self) -> Result<RgbaImage>;
    fn click(&mut self, header: Header, tab: usize) -> Result<()>;
    fn wait(&self, ms: u64) -> Result<()> {
        sleep(Duration::from_millis(ms));
        Ok(())
    }
}

fn scan(source: &mut impl Source, status: &mut impl FnMut(String)) -> Result<Vec<RgbaImage>> {
    let start = detect(&source.read()?)
        .context("Відкрий Stash 1–4 у грі при 1920×1080. Заголовок не знайдено.")?;
    let mut images = Vec::with_capacity(4);
    let mut current = start;
    for i in 0..4 {
        status(format!("Знімаю вкладку {} з 4…", i + 1));
        if current.active != i {
            source.click(current, i)?;
        }
        let target = Header { active: i, ..start };
        let mut ready = false;
        // Wait for the actual selection, then allow inventory textures to load.
        for _ in 0..20 {
            source.wait(90)?;
            if detect(&source.read()?) == Some(target) {
                ready = true;
                break;
            }
        }
        ensure!(ready, "Вкладка {} не відкрилася. Серію скасовано.", i + 1);
        source.wait(330)?;
        let frame = source.read()?;
        ensure!(
            detect(&frame) == Some(target),
            "Змінилася вкладка або закрито Stash."
        );
        let grid = target.grid(&frame);
        source.inspect(target, &grid, status)?;
        images.push(grid);
        current = target;
    }
    Ok(images)
}

pub fn folder() -> PathBuf {
    default_screenshots_dir().join("PoE-Wealth-F9")
}

pub fn latest() -> Option<PathBuf> {
    fs::read_dir(folder())
        .ok()?
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .is_some_and(|s| s.to_string_lossy().starts_with("20"))
                && p.join("summary.txt").is_file()
        })
        .max()
}

pub const NAMES: [&str; 4] = ["Currency", "items", "maps", "Gear"];
#[derive(Debug, Default)]
pub struct Batch {
    pub report: Option<details::Report>,
    pub league: String,
    pub stamp: String,
    pub grids: [(Vec<Poe2VirtualItem>, bool); 4],
}
impl Batch {
    fn new(stamp: String, prices: &Poe2PriceTable) -> Self {
        Self {
            report: None,
            stamp,
            league: prices.league.clone(),
            grids: std::array::from_fn(|_| (Vec::new(), true)),
        }
    }
    fn collect(&mut self, i: usize, r: &ScreenshotParseResult) {
        if r.quality_warning.is_some() || r.slots.is_empty() {
            return;
        }
        let (items, merge) = &mut self.grids[i];
        *merge = r.slots.len() != r.detected_slot_count;
        for s in &r.slots {
            if s.quantity == 0 || s.name.trim().is_empty() {
                *merge = true;
                continue;
            }
            items.push(Poe2VirtualItem {
                id: 0,
                tab_id: String::new(),
                league: self.league.clone(),
                sub_tab: String::new(),
                name: s.name.clone(),
                category: s.category.clone(),
                quantity: s.quantity,
                icon: s.icon.clone(),
                confidence: s.match_confidence,
            });
        }
    }
    pub fn label(&self) -> String {
        self.grids
            .iter()
            .enumerate()
            .map(|(i, (items, merge))| {
                let count = if items.is_empty() {
                    "знімок".into()
                } else if *merge {
                    format!("{}*", items.len())
                } else {
                    items.len().to_string()
                };
                format!("{} {count}", NAMES[i])
            })
            .collect::<Vec<_>>()
            .join("   ")
    }
}

/// Recover the last completed series, including captures made by the first F9 build.
/// Read only the four image files and use the local icon cache, never trust TSV prices.
pub fn restore(dir: &Path, prices: &Poe2PriceTable) -> Result<Batch> {
    let stamp = dir
        .file_name()
        .and_then(|s| s.to_str())
        .context("Некоректна назва серії")?;
    let summary = fs::read_to_string(dir.join("summary.txt"))?;
    ensure!(
        summary.lines().next()
            == Some(format!("PoE Wealth F9 · {stamp} · {}", prices.league).as_str()),
        "Остання серія з іншої ліги"
    );
    let mut batch = Batch::new(stamp.to_string(), prices);
    if dir.join("details.json").is_file() {
        let rpt = details::Report::load(dir)?;
        ensure!(
            rpt.stamp == stamp && rpt.league == prices.league,
            "Невідповідна серія"
        );
        rpt.bind(&mut batch, prices);
        batch.report = Some(rpt);
        return Ok(batch);
    }
    for i in 0..4 {
        let name = format!("{}.png", i + 1);
        let data = fs::read(dir.join(&name))?;
        let parsed =
            parse_poe2_stash_screenshot_bytes(&data, "", "Normal 12x12", "", &name, prices)?;
        batch.collect(i, &parsed);
    }
    Ok(batch)
}

fn save(
    images: Vec<RgbaImage>,
    mut details: Option<details::Report>,
    prices: &Poe2PriceTable,
    base: &Path,
) -> Result<(PathBuf, Batch)> {
    ensure!(images.len() == 4, "Неповна серія");
    fs::create_dir_all(base)?;
    let ts = chrono::Local::now()
        .format("%Y-%m-%d_%H-%M-%S-%3f")
        .to_string();
    let tmp = base.join(format!(".partial-{ts}"));
    let path = base.join(&ts);
    fs::create_dir(&tmp)?;
    let mut summary = format!(
        "PoE Wealth F9 · {ts} · {}\nРозпізнано клітинок / знайдено. Карти й спорядження перевіряй на PNG.\n",
        prices.league
    );
    let mut items =
        String::from("\u{feff}Tab\tColumn\tRow\tName\tQuantity\tConfidence\tCheckQty\tUnitEx\n");
    let mut batch = Batch::new(ts.clone(), prices);
    for (i, grid) in images.iter().enumerate() {
        let n = i + 1;
        let name = format!("{n}.png");
        let file = tmp.join(&name);
        grid.save(&file)?;
        if details
            .as_ref()
            .is_some_and(|r| r.rows.iter().any(|x| x.tab == i))
        {
            continue;
        }
        let bytes = fs::read(file)?;
        match parse_poe2_stash_screenshot_bytes(
            &bytes,
            &n.to_string(),
            "Normal 12x12",
            "",
            &name,
            prices,
        ) {
            Ok(r) => {
                batch.collect(i, &r);
                let count = format!("{}/{}", r.slots.len(), r.detected_slot_count);
                writeln!(
                    summary,
                    "{n}.png    {count}    {}",
                    r.quality_warning.unwrap_or_default()
                )?;
                for slot in r.slots {
                    let [x, y, u, v] = slot.norm_rect;
                    let coord = |a: f32, b: f32| ((a + b) * 6.).floor().clamp(0., 11.) as u8;
                    writeln!(
                        items,
                        "{n}\t{}\t{}\t{}\t{}\t{:.0}%\t{}\t{:.3}",
                        (b'A' + coord(x, u)) as char,
                        1 + coord(y, v),
                        slot.name,
                        slot.quantity,
                        slot.match_confidence * 100.,
                        slot.qty_uncertain,
                        slot.unit_exalted
                    )?;
                }
            }
            Err(e) => {
                writeln!(summary, "{n}.png    {e}")?;
            }
        }
    }
    if let Some(mut rpt) = details.take() {
        ensure!(
            !rpt.rows.is_empty(),
            "Не вдалося отримати жодного предмета. Попередній скан збережено."
        );
        rpt.stamp = ts;
        rpt.league = prices.league.clone();
        let prev = latest().and_then(|d| details::Report::load(&d).ok());
        rpt.plan(prices, prev.as_ref());
        rpt.bind(&mut batch, prices);
        rpt.write(&tmp)?;
        batch.report = Some(rpt);
    } else {
        fs::write(tmp.join("items.tsv"), items)?;
        fs::write(tmp.join("summary.txt"), summary)?;
    }
    fs::rename(tmp, &path)?;
    Ok((path, batch))
}

/// Replays saved frames with exactly the same tab validation and parser as F9.
/// Test driver never opens a window, sends input or reads the desktop.
pub fn replay(src: &Path, dest: &Path, league: &str) -> Result<()> {
    struct Replay {
        frames: Vec<RgbaImage>,
        active: usize,
        clicks: Vec<usize>,
    }
    impl Source for Replay {
        fn read(&mut self) -> Result<RgbaImage> {
            Ok(self.frames[self.active].clone())
        }
        fn click(&mut self, h: Header, i: usize) -> Result<()> {
            ensure!(self.active == h.active, "unexpected active tab");
            let (x, y) = h.position(i);
            ensure!(
                (x as i32 - [242, 303, 363, 424][i]).abs() <= 2 && (108..=112).contains(&y),
                "incorrect tab coordinates"
            );
            self.clicks.push(i);
            self.active = i;
            Ok(())
        }
        fn wait(&self, _: u64) -> Result<()> {
            Ok(())
        }
    }
    let mut frames = Vec::new();
    for i in 0..4 {
        let img = image::open(src.join(format!("{}.png", i + 1)))?.into_rgba8();
        let h = detect(&img).context(format!("no header on tab {}", i + 1))?;
        ensure!(h.active == i, "tab mismatch");
        let mut viewport = RgbaImage::new(710, 805);
        imageops::replace(&mut viewport, &img, 469 - h.x as i64, 98 - h.y as i64);
        frames.push(viewport);
    }
    let mut mock = Replay {
        frames,
        active: 2,
        clicks: vec![],
    };
    let imgs = scan(&mut mock, &mut |_| {})?;
    ensure!(mock.clicks == [0, 1, 2, 3], "wrong order");
    let prices = Poe2PriceTable::load_any_cached(league).unwrap_or_default();
    save(imgs, None, &prices, dest)?;
    mock.frames[1] = mock.frames[0].clone();
    mock.active = 0;
    mock.clicks.clear();
    ensure!(
        scan(&mut mock, &mut |_| {}).is_err() && mock.clicks == [1],
        "stuck tab accepted"
    );
    mock.frames[0] = RgbaImage::new(710, 805);
    mock.active = 0;
    mock.clicks.clear();
    ensure!(
        scan(&mut mock, &mut |_| {}).is_err() && mock.clicks.is_empty(),
        "clicked outside stash"
    );
    Ok(())
}
