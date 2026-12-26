use super::*;

// English 1080p Merchant, Shop selected, single green tab "5". No other
// Inventory, Stash or Earnings panel is eligible, even if the grid is full.
pub(super) const PROBE: (i32, i32, i32, i32) = (184, 58, 206, 101);
pub(super) const GRID: (i32, i32, i32, i32) = (17, 161, 630, 630);
pub(super) const TOP: i32 = 120;

pub(super) fn matches(img: &RgbaImage) -> bool {
    let (x, y, w, h) = PROBE;
    if img.dimensions() != (w as u32, h as u32) {
        return false;
    }
    // Row masks of the title, active tab label and number. Sample only
    // game pixels above the overlay status and away from the cursor.
    let error = |left: i32, top: i32, width: i32, step: i32, min: u8, rows: &[u64]| {
        rows.iter()
            .enumerate()
            .map(|(j, mask)| {
                let bits = (0..width).fold(0u64, |b, i| {
                    let r =
                        img.get_pixel((left - x + i * step) as u32, (top - y) as u32 + j as u32)[0];
                    b | (((r > min) as u64) << i)
                });
                (bits ^ mask).count_ones()
            })
            .sum::<u32>()
    };
    error(
        330,
        139,
        8,
        1,
        166,
        &[0, 63, 31, 3, 3, 15, 56, 48, 48, 48, 48, 56, 28, 3, 0],
    ) < 12
        && error(
            190,
            101,
            50,
            1,
            160,
            &[
                0,
                114688,
                100224,
                102080,
                101472,
                3437854556256,
                17527631479008,
                13612969198016,
                26815735367552,
                26815735369472,
                26813583691264,
                26813587885056,
                26807145434112,
                13613106564704,
                8662888318912,
            ],
        ) < 46
        && error(
            273,
            62,
            54,
            2,
            140,
            &[
                18014398509481467,
                18014398509481467,
                18014398509481467,
                6753093075143923,
                6682760517999859,
                15549222553902323,
                15544824515779827,
                15264449050697059,
                15405122114493803,
                14842236586630507,
                15121512539610475,
                13990115075153359,
                14556913301446031,
                14556913309834655,
                15682812910492061,
                15630000995764701,
            ],
        ) < 65
}

pub(super) fn capture(w: HWND) -> Option<POINT> {
    let base = origin(w).ok()?;
    let (x, y, width, height) = PROBE;
    let p = POINT {
        x: base.x + x,
        y: base.y + y,
    };
    if unsafe { WindowFromPoint(p) } != w || !matches(&grab_rect(p, width, height).ok()?) {
        return None;
    }
    Some(base)
}

pub(super) fn grid(frame: &RgbaImage) -> [bool; 144] {
    // The label occupies only the top 21 px. Exclude that band so CAPTUREBLT
    // cannot mistake the overlay for an item after a sale or move.
    std::array::from_fn(|n| {
        let x = (n % 12 * 105 / 2) as u32;
        let y = (n / 12 * 105).div_ceil(2) as u32;
        let mut colored = 0;
        let mut lit = 0;
        for dy in (24..49).step_by(2) {
            for dx in (4..49).step_by(2) {
                let [r, g, b, _] = frame.get_pixel(x + dx, y + dy).0;
                let max = r.max(g).max(b);
                if max >= 17 {
                    lit += 1;
                    if max - r.min(g).min(b) > 10 {
                        colored += 1;
                    }
                }
            }
        }
        lit >= 175 && colored >= 32
    })
}

const FRESH: u32 = 0x9ce6ce;
const WARM: u32 = 0xffcc72;
const OLD: u32 = 0xff8177;
const INFO: u32 = 0xc6d7e9;
pub(super) fn age(seconds: i64) -> (String, u32) {
    let minutes = seconds.max(0) / 60;
    let hours = minutes / 60;
    let days = hours / 24;
    let value = match minutes {
        0 => "<1хв".to_string(),
        1..=59 => format!("{minutes}хв"),
        _ if hours < 24 => format!("{hours}г{:02}", minutes % 60),
        _ if days < 10 => format!("{days}д{:02}г", hours % 24),
        _ => format!("{days}д"),
    };
    (
        value,
        match hours {
            0..=11 => FRESH,
            12..=23 => WARM,
            _ => OLD,
        },
    )
}

#[derive(PartialEq, Eq, Debug)]
pub(in super::super) struct Label {
    pub x: i32,
    pub y: i32,
    pub width: i32,
    pub text: String,
    pub color: u32,
}
pub(super) fn hint(registered: bool) -> Label {
    Label {
        x: 25,
        y: 16,
        width: 140,
        text: if registered {
            "F8 · ціна лота"
        } else {
            "F8 недоступна"
        }
        .into(),
        color: if registered { FRESH } else { WARM },
    }
}

pub(super) fn paint(
    book: Option<&Book>,
    cells: &[bool; 144],
    time: i64,
    loading: bool,
    failed: bool,
) -> Vec<Label> {
    let mut labels = Vec::new();
    let mut covered = 0;
    if let Some(book) = book {
        for lot in &book.lots {
            if !lot.cells().all(|i| cells[i]) {
                continue;
            }
            let (text, color) = age(time - lot.since());
            let width = match text.chars().count() {
                0..=3 => 31,
                4 => 37,
                _ => 44,
            };
            labels.push(Label {
                x: GRID.0 + 105 * lot.x as i32 / 2 + 3,
                y: GRID.1 - TOP + (105 * lot.y as i32 + 1) / 2 + 3,
                width,
                text,
                color,
            });
            covered += lot.cells().count();
        }
    }
    let extra = cells.iter().filter(|v| **v).count().saturating_sub(covered);
    let stamp = book
        .and_then(|b| chrono::DateTime::from_timestamp(b.updated, 0))
        .map(|t| t.with_timezone(&chrono::Local).format("%H:%M").to_string())
        .unwrap_or_default();
    let (msg, color) = match book {
        None if failed => ("Trade недоступний".to_owned(), OLD),
        None => ("Trade · завантаження…".to_owned(), INFO),
        Some(b) => {
            let count = format!("{}/{}", labels.len(), b.lots.len());
            if failed {
                (format!("Кеш {stamp} · {count}"), WARM)
            } else if loading {
                (format!("Trade · {count} · оновлюю…"), INFO)
            } else if extra != 0 || labels.len() != b.lots.len() {
                (format!("Trade · {count} · є зміни"), WARM)
            } else {
                (format!("Trade · {count} · {stamp}"), INFO)
            }
        }
    };
    labels.push(Label {
        x: 412,
        y: 16,
        width: 215,
        text: msg,
        color,
    });
    labels
}
