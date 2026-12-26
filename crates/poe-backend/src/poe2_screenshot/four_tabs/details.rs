use super::*;
use serde::{Deserialize, Serialize};
use std::collections::HashMap;

#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Report {
    pub stamp: String,
    pub league: String,
    pub rows: Vec<Item>,
    pub missed: [Vec<String>; 4],
    pub visited: [usize; 4],
}
#[derive(Debug, Clone, Default, Serialize, Deserialize)]
pub struct Item {
    pub tab: usize,
    pub cell: u8,
    pub name: String,
    pub base: String,
    pub class: String,
    pub rarity: String,
    pub raw: String,
    pub quantity: u32,
    pub price: f64,
    pub source: String,
    pub listings: u32,
    pub samples: usize,
    pub checked: i64,
    pub query: Option<serde_json::Value>,
    pub broad: bool,
    #[serde(default)]
    pub from_image: bool,
    #[serde(default)]
    pub trade_id: String,
}
pub fn coord(c: u8) -> String {
    format!("{}{}", (b'A' + c % 12) as char, 1 + c / 12)
}
pub fn field<'a>(raw: &'a str, key: &str) -> Option<&'a str> {
    raw.lines()
        .find_map(|l| l.trim().strip_prefix(key).map(str::trim))
}
pub fn number(s: &str) -> Option<f64> {
    s.split(|c: char| !c.is_ascii_digit() && c != '.')
        .find(|a| !a.is_empty())?
        .parse()
        .ok()
}
impl Item {
    pub fn parse(tab: usize, cell: u8, text: &str) -> Option<Self> {
        if text.len() > 48000 || text.contains('\0') || text.contains('\t') {
            return None;
        }
        let raw = text.trim().trim_start_matches('\u{feff}').replace('\r', "");
        let (head, _) = raw.split_once("\n--------")?;
        let mut ls = head.lines().map(str::trim);
        let first = ls.next()?;
        let (class, rl) = match first.strip_prefix("Item Class: ") {
            Some(c) => (c, ls.next()?),
            None => ("", first),
        };
        let rarity = rl.strip_prefix("Rarity: ")?;
        let names = ls.filter(|s| !s.is_empty()).collect::<Vec<_>>();
        if !(1..=2).contains(&names.len())
            || names.iter().any(|s| s.len() > 180)
            || rarity.len() > 50
            || class.len() > 90
        {
            return None;
        }
        let mut base = *names.last()?;
        if rarity == "Magic" {
            for line in raw.lines().filter(|l| l.starts_with("{ ")) {
                if let Some(affix) = line.split('"').nth(1) {
                    if line.starts_with("{ Prefix Modifier ") {
                        base = base
                            .strip_prefix(affix)
                            .and_then(|s| s.strip_prefix(' '))
                            .unwrap_or(base);
                    } else if line.starts_with("{ Suffix Modifier ") {
                        base = base
                            .strip_suffix(affix)
                            .and_then(|s| s.strip_suffix(' '))
                            .unwrap_or(base);
                    }
                }
            }
        }
        let base = base.to_owned();
        let name = if rarity == "Unique" {
            names[0].to_string()
        } else {
            names.join(" · ")
        };
        let quantity = match field(&raw, "Stack Size:") {
            Some(s) => s
                .split('/')
                .next()?
                .trim()
                .replace(|c: char| c == ',' || c.is_whitespace(), "")
                .parse::<u32>()
                .ok()?
                .max(1),
            None => 1,
        };
        Some(Self {
            tab,
            cell,
            name,
            base,
            class: class.into(),
            rarity: rarity.into(),
            quantity,
            raw,
            ..Default::default()
        })
    }
    pub fn map_tier(&self) -> Option<u32> {
        field(&self.raw, "Waystone Tier:")
            .or_else(|| field(&self.raw, "Map Tier:"))
            .or_else(|| self.base.split_once("Waystone (Tier ").map(|v| v.1))
            .and_then(number)
            .map(|n| n as u32)
            .filter(|n| (1..=30).contains(n))
    }
    pub fn is_tablet(&self) -> bool {
        self.class.contains("Tablet") || self.base.contains("Tablet")
    }
    pub fn tablet_uses(&self) -> Option<u32> {
        if !self.is_tablet() {
            return None;
        }
        self.raw.lines().find_map(|l| {
            let n = l
                .strip_suffix(" uses remaining")
                .or_else(|| l.strip_suffix(" use remaining"))?;
            n.trim().parse().ok()
        })
    }
    pub fn size(&self) -> (u8, u8) {
        // A few bases use a different footprint from other items in their
        // class. Match their base, never a user-visible affix or rare name.
        match self.base.as_str() {
            "Runic Fork" | "Runemastered Runic Fork" | "Venerable Starlit Ore" => return (2, 3),
            "Revered Starlit Ore" | "Warding Starlit Ore" => return (2, 4),
            "Urn Relic" | "Sanctified Relic" | "Divine Vessel" => return (1, 2),
            "Amphora Relic" => return (1, 3),
            "Vase Relic" => return (1, 4),
            "Seal Relic" | "Head of the King" => return (2, 1),
            "Coffer Relic"
            | "Shattered Triskelion"
            | "Starlit Ore"
            | "Origin Core"
            | "Origin Cradle"
            | "Coalesced Essence"
            | "The Triskelion Reforged" => return (2, 2),
            "Tapestry Relic" => return (3, 1),
            "Incense Relic" => return (4, 1),
            _ => {}
        }
        match self.class.to_ascii_lowercase().as_str() {
            "crossbows" | "bows" | "quarterstaves" | "warstaves" | "two hand maces"
            | "two hand swords" | "two hand axes" | "tower shields" => (2, 4),
            "spears" | "staves" | "fishing rods" => (1, 4),
            "body armours" | "quivers" | "one hand maces" | "one hand axes" | "shields"
            | "sceptres" | "foci" | "one hand swords" | "flails" | "targes" | "crest shields" => {
                (2, 3)
            }
            "gloves" | "helmets" | "boots" | "traps" | "bucklers" | "talismans" | "claws" => (2, 2),
            "belts" => (2, 1),
            "daggers" | "wands" => (1, 3),
            "life flasks" | "mana flasks" | "flasks" => (1, 2),
            _ => (1, 1),
        }
    }
    pub fn title(&self) -> String {
        if self.map_tier().is_some()
            || self.is_tablet()
            || field(&self.raw, "Area Level:").is_some()
            || self.class == "Wombgifts"
            || self.rarity == "Gem"
            || matches!(self.rarity.as_str(), "Rare" | "Magic" | "Unique" | "Normal")
        {
            format!("{}  [{}]", self.name, coord(self.cell))
        } else {
            self.name.clone()
        }
    }
    pub fn price_label(&self) -> String {
        if self.price > 0. {
            format!("≈ {:.2} ex", self.price * self.quantity as f64)
        } else {
            "—".into()
        }
    }
    pub fn url(&self, league: &str) -> Option<String> {
        use base64::Engine;
        use std::io::Write;
        if !self.trade_id.is_empty()
            && self.trade_id.len() <= 4096
            && self
                .trade_id
                .bytes()
                .all(|c| c.is_ascii_alphanumeric() || c == b'-' || c == b'_')
        {
            return Some(format!(
                "https://www.pathofexile.com/trade2/search/poe2/{}/{}",
                urlencoding::encode(league),
                self.trade_id
            ));
        }
        let mut e = flate2::write::GzEncoder::new(Vec::new(), flate2::Compression::default());
        let relaxed = self
            .broad
            .then(|| super::market::query(self, true))
            .flatten();
        let q = relaxed.as_ref().or(self.query.as_ref())?;
        // The Trade search ID encodes the filters alone, without the
        // outer POST envelope or its sort field.
        e.write_all(q.get("query")?.to_string().as_bytes()).ok()?;
        let q = base64::engine::general_purpose::URL_SAFE_NO_PAD.encode(e.finish().ok()?);
        Some(format!(
            "https://www.pathofexile.com/trade2/search/poe2/{}/{q}",
            urlencoding::encode(league)
        ))
    }
}

// Identical stacks in adjacent cells are still two stacks. Only collapse a
// repeated equipment tooltip inside the bounds of the first instance.
impl Report {
    pub fn add(&mut self, item: Item) {
        if self
            .rows
            .iter()
            .rev()
            .take_while(|r| r.tab == item.tab)
            .any(|r| {
                let (w, h) = r.size();
                let x = r.cell % 12;
                let y = r.cell / 12;
                (x..x + w).contains(&(item.cell % 12))
                    && (y..y + h).contains(&(item.cell / 12))
                    && item.raw == r.raw
            })
        {
            return;
        }
        self.rows.push(item);
    }
    pub fn refresh_catalog(&mut self, table: &Poe2PriceTable) {
        if table.league != self.league {
            return;
        }
        for item in &mut self.rows {
            if item.source != "PoE Wealth" || item.checked >= table.fetched_at.timestamp() {
                continue;
            }
            if let Some(v) = table
                .by_name
                .get(&item.name.to_ascii_lowercase())
                .filter(|v| v.exalted_value > 0.)
            {
                item.price = if item.name == "Exalted Orb" {
                    1.
                } else {
                    v.exalted_value
                };
                item.checked = table.fetched_at.timestamp();
            }
        }
    }
    pub fn plan(&mut self, prices: &Poe2PriceTable, prev: Option<&Report>) {
        let now = chrono::Utc::now().timestamp();
        for r in &mut self.rows {
            if let Some(v) = prices
                .by_name
                .get(&r.name.to_ascii_lowercase())
                .filter(|p| p.exalted_value > 0.)
            {
                r.price = if r.name == "Exalted Orb" {
                    1.
                } else {
                    v.exalted_value
                };
                r.source = "PoE Wealth".into();
                r.checked = prices.fetched_at.timestamp();
                if r.rarity != "Unique" {
                    continue;
                }
            }
            r.query = super::market::query(r, false);
            if r.query.is_none() {
                if r.price == 0. {
                    r.source = "Немає котирування".into()
                }
                continue;
            }
            if let Some(v) = prev.filter(|p| p.league == self.league).and_then(|p| {
                p.rows.iter().find(|x| {
                    x.price > 0.
                        && x.samples > 0
                        && x.query == r.query
                        && x.raw == r.raw
                        && (0..1800).contains(&(now - x.checked))
                })
            }) {
                r.price = v.price;
                r.source = v.source.clone();
                r.checked = v.checked;
                r.samples = v.samples;
                r.listings = v.listings;
                r.broad = v.broad;
                r.trade_id = v.trade_id.clone();
            } else if r.price == 0. {
                r.source = "У черзі Trade".into()
            }
        }
    }
    pub fn bind(&self, batch: &mut Batch, prices: &Poe2PriceTable) {
        for i in 0..4 {
            let mut grid = Vec::new();
            for r in self.rows.iter().filter(|a| a.tab == i) {
                let entry = prices.by_name.get(&r.name.to_ascii_lowercase());
                let cat = entry.map(|e| e.category.as_str()).unwrap_or(&r.class);
                grid.push(Poe2VirtualItem {
                    id: 0,
                    tab_id: String::new(),
                    league: self.league.clone(),
                    sub_tab: String::new(),
                    name: r.title(),
                    category: if cat.is_empty() {
                        r.rarity.clone()
                    } else {
                        cat.into()
                    },
                    quantity: r.quantity,
                    icon: prices.icon_for(&r.name).unwrap_or_default().into(),
                    confidence: 1.,
                });
            }
            if !grid.is_empty() {
                batch.grids[i] = (grid, !self.missed[i].is_empty());
            }
        }
    }
    pub fn rates(&self) -> HashMap<(String, String), f64> {
        self.rows
            .iter()
            .filter(|r| r.tab < 4 && r.price > 0. && r.price.is_finite())
            .map(|r| ((NAMES[r.tab].to_ascii_lowercase(), r.title()), r.price))
            .collect()
    }
    pub fn write(&self, dir: &Path) -> Result<()> {
        let mut t=String::from("\u{feff}Tab\tColumn\tRow\tName\tQuantity\tConfidence\tCheckQty\tUnitEx\tSource\tListings\tSamples\tClass\tRarity\tStats\n");
        let mut sum = format!(
            "PoE Wealth F9 · {} · {}\nCtrl+C · кількість предметів, клітинок і пропусків\n",
            self.stamp, self.league
        );
        for i in 0..4 {
            let n = self.rows.iter().filter(|r| r.tab == i).count();
            writeln!(
                sum,
                "{}  {n} предметів · {} клітинок · пропущено {}  {}",
                NAMES[i],
                self.visited[i],
                self.missed[i].len(),
                self.missed[i].join(", ")
            )?;
        }
        for r in &self.rows {
            if r.from_image {
                writeln!(
                    sum,
                    "{} {} · {} × {} (звірено за PNG)",
                    NAMES[r.tab],
                    coord(r.cell),
                    r.name,
                    r.quantity
                )?;
            }
            let val = if r.price > 0. {
                format!("{:.4}", r.price)
            } else {
                String::new()
            };
            writeln!(
                t,
                "{}\t{}\t{}\t{}\t{}\t{}\tfalse\t{}\t{}\t{}\t{}\t{}\t{}\t{}",
                r.tab + 1,
                (b'A' + r.cell % 12) as char,
                1 + r.cell / 12,
                r.name,
                r.quantity,
                if r.from_image { "PNG" } else { "100%" },
                val,
                r.source,
                r.listings,
                r.samples,
                r.class,
                r.rarity,
                r.raw.replace('\n', " | ")
            )?;
        }
        writeln!(
            sum,
            "Оцінено {}/{} · сума ≈ {:.2} ex. Пропозиції продажу, оцінка за одиницю в items.tsv.",
            self.rows.iter().filter(|r| r.price > 0.).count(),
            self.rows.len(),
            self.rows
                .iter()
                .map(|r| r.price * r.quantity as f64)
                .sum::<f64>()
        )?;
        for (name, bytes) in [
            ("details.json", serde_json::to_vec_pretty(self)?),
            ("items.tsv", t.into_bytes()),
            ("summary.txt", sum.into_bytes()),
        ] {
            let tmp = dir.join(format!("{name}.new"));
            fs::write(&tmp, bytes)?;
            fs::rename(tmp, dir.join(name))?;
        }
        Ok(())
    }
    pub fn load(dir: &Path) -> Result<Self> {
        let p = dir.join("details.json");
        ensure!(
            fs::metadata(&p)?.len() <= 40_000_000,
            "Завеликий файл серії"
        );
        let v: Self = serde_json::from_slice(&fs::read(p)?)?;
        ensure!(
            v.rows.len() <= 576
                && v.rows.iter().all(|r| r.cell < 144
                    && r.tab < 4
                    && r.quantity > 0
                    && r.price.is_finite()
                    && r.price >= 0.),
            "Некоректна серія"
        );
        // Old F9 reports included one row per square for tower shields.
        // Replay original tooltip text, retaining the first row's metadata.
        let mut report = v;
        for item in std::mem::take(&mut report.rows) {
            report.add(item);
        }
        Ok(report)
    }
}

// Include dim red equipment corners and dark fragments omitted by the normal
// icon matcher. The empty grid has a near-black neutral background.
pub fn occupied(grid: &RgbaImage) -> Vec<u8> {
    (0..144u8)
        .filter(|&cell| {
            let x = cell as u32 % 12 * SIDE / 12;
            let y = cell as u32 / 12 * SIDE / 12;
            let mut count = 0;
            let mut corners = 0;
            let mut navy = 0;
            for dy in (5..48).step_by(2) {
                for dx in (5..48).step_by(2) {
                    let [r, g, b, _] = grid.get_pixel(x + dx, y + dy).0;
                    if b >= 22 && b < 45 && r < 10 && g < 10 {
                        navy += 1
                    }
                    if (b >= 21 && b.saturating_sub(g) >= 11 && b.saturating_sub(r) >= 13)
                        || (r >= 23 && r.saturating_sub(g) >= 15 && r.saturating_sub(b) >= 15)
                        || r.max(g).max(b) > 60
                    {
                        count += 1;
                        if (dx < 11 || dx > 41) && (dy < 11 || dy > 41) {
                            corners += 1
                        }
                    }
                }
            }
            count >= 55 && (navy > 16 || corners >= 21 || count >= 390)
        })
        .collect()
}
