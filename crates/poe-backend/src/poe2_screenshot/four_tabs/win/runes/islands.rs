//! Local Island Rumours overlay. One boat reveals a region, the rows are
//! not mutually exclusive rewards. The supplied grades favour loot over XP.
use super::*;
use std::time::Instant;
#[cfg(test)]
mod tests;
mod vision;

pub(super) struct Island {
    pub tier: char,
    pub clue: &'static str,
    pub name: &'static str,
    pub hint: &'static str,
}

const fn island(tier: char, clue: &'static str, name: &'static str, hint: &'static str) -> Island {
    Island {
        tier,
        clue,
        name,
        hint,
    }
}
const ISLANDS: [Island; 20] = [
    island(
        'S',
        "Fallen stars...",
        "Moor of Fallen Skies",
        "Runic Henges · до 10 слотів · Perfect Flux",
    ),
    island(
        'S',
        "Unknown ruins...",
        "Exhumed Ruins",
        "Підірви 3 Leylines для регіону без книги",
    ),
    island(
        'S',
        "Origin of the fall...",
        "Obscure Island",
        "Olroth · Shattered Triskelion → The Aberration",
    ),
    island(
        'A',
        "Endless cliffs...",
        "Craggy Peninsula",
        "Більше Item Rarity та Rogue Exiles",
    ),
    island(
        'A',
        "Sulphite!",
        "Scorched Cay",
        "Більше Rarity · прихований бос",
    ),
    island(
        'A',
        "Cold as ice...",
        "Frigid Bluffs",
        "Заморожені боси · додаткові нагороди",
    ),
    island(
        'A',
        "Stardrinker...",
        "Secluded Temple",
        "Uhtred · шанс на Depleted Mana Rune",
    ),
    island(
        'B',
        "Nothin' to drink...",
        "Stagnant Basin",
        "Нафтові вишки · великі вибухи",
    ),
    island(
        'B',
        "Warm but risky...",
        "Grazed Prairie",
        "Azmeri Spirits · Beyond · більше XP",
    ),
    island(
        'B',
        "It's dry at least...",
        "Sloughed Gully",
        "Посилені монстри · Woodman’s Lockers",
    ),
    island(
        'B',
        "Somethin' fishy...",
        "Barren Atoll",
        "Шукай додаткові Strongboxes",
    ),
    island(
        'B',
        "Bleak and awful...",
        "Bleached Shoals",
        "Особливі скрині · шанс на амулети",
    ),
    island(
        'B',
        "Crazed Chieftain...",
        "The Jade Isles",
        "Шанс отримати Rakiata’s Flow",
    ),
    island(
        'B',
        "Reflective waters...",
        "The Fractured Lake",
        "Дзеркальні рарки · рідкісні бази кілець",
    ),
    island(
        'C',
        "Wild roaming free...",
        "Lush Isle",
        "Досвід · Coalesced Corruption",
    ),
    island(
        'C',
        "End of the circle...",
        "Sprawling Jungle",
        "Бос Medved",
    ),
    island(
        'C',
        "The last to fall...",
        "Mournful Cliffside",
        "Бос Vorana",
    ),
    island(
        'C',
        "A good fellow...",
        "Moment of Zen",
        "Nameless Seer · унікальна річ",
    ),
    island(
        'D',
        "All that glitters...",
        "Castaway",
        "+500–1000% Gold · речі стають золотом",
    ),
    island(
        'D',
        "Almost paradise.",
        "Untainted Paradise",
        "+200–400% XP · без луту з монстрів",
    ),
];

// Shared between recognition and drawing, relative to the header centre.
pub(super) const ROW_Y: [i32; 3] = [38, 77, 119];
pub(super) const HEADER_Y: i32 = 19;
pub(super) const WIDTH: i32 = 396;
pub(super) const HEIGHT: i32 = HEADER_Y + ROW_Y[2] + 22;
pub(super) type List = Vec<Option<&'static Island>>;
pub(super) fn verdict(rows: &[Option<&Island>]) -> (&'static str, char) {
    if rows.is_empty() || rows.iter().any(Option::is_none) {
        return ("Звір написи", '?');
    }
    // The three S-tier outcomes have very different purposes.
    for (clue, reason) in [
        ("Fallen stars...", "Фарм · Perfect Flux"),
        ("Unknown ruins...", "Регіон · 3 Leylines"),
        ("Origin of the fall...", "Заради Olroth"),
    ] {
        if rows.iter().flatten().any(|r| r.clue == clue) {
            return (reason, 'S');
        }
    }
    let best = rows
        .iter()
        .flatten()
        .map(|r| r.tier)
        .min_by_key(|&t| match t {
            'S' => 0,
            'A' => 1,
            'B' => 2,
            'C' => 3,
            _ => 4,
        })
        .unwrap_or('?');
    let label = match best {
        'S' => "Відкривай",
        'A' => "Варто відкрити",
        'B' => "За маршрутом",
        'C' => "За потреби",
        'D' if rows.len() == 1 && rows[0].is_some_and(|v| v.clue == "Almost paradise.") => {
            "Лише для XP"
        }
        'D' if rows.len() == 1 => "Лише для Gold",
        'D' => "Лише XP або Gold",
        _ => "Звір написи",
    };
    (label, best)
}

fn position(x: i32, y: i32) -> (i32, i32) {
    let left = if x <= 960 { x + 204 } else { x - 204 - WIDTH };
    (left, (y - HEADER_Y).clamp(8, 1080 - HEIGHT - 8))
}

struct Display {
    x: i32,
    y: i32,
    panel: vision::Panel,
    rows: List,
    attempt: u8,
    refresh: Instant,
}

#[derive(Default)]
pub(super) struct Hud {
    layer: Option<(draw::Window, draw::Canvas)>,
    last: Option<Display>,
}
impl Hud {
    pub fn hide(&mut self) {
        if self.last.take().is_some() {
            if let Some((win, _)) = &self.layer {
                win.hide();
            }
        }
    }
    pub fn tick(&mut self, game: Option<HWND>, ocr: &mut Option<OcrEngine>) -> bool {
        let visible = game.is_some_and(|w| self.update(w, ocr).unwrap_or(false));
        if !visible {
            self.hide();
        }
        visible
    }
    fn update(&mut self, w: HWND, ocr: &mut Option<OcrEngine>) -> Result<bool> {
        let mut rc: RECT = unsafe { zeroed() };
        if unsafe { GetClientRect(w, &mut rc) } == 0 || (rc.right, rc.bottom) != (1920, 1080) {
            return Ok(false);
        }
        let pt = origin(w)?;
        let at = |x, y| POINT {
            x: pt.x + x,
            y: pt.y + y,
        };
        let probe = at(668, 58);
        if unsafe { WindowFromPoint(probe) } != w
            || !vision::world(&grab_rect(probe, 575, 24)?)
            || foreground() != Some(w)
        {
            return Ok(false);
        }
        // While hovering the same boat, re-read only the parchment. Both
        // position and content may change without moving the world map.
        let current = |x: i32, y: i32| -> Result<Option<vision::Panel>> {
            let crop = grab_rect(at(x - 120, y - 12), 240, 148)?;
            Ok(vision::panel(&crop, 120, 12))
        };
        let mut retry = None;
        if let Some(last) = &self.last {
            if let Some(p) = current(last.x, last.y)?
                .filter(|p| last.panel.origin == (pt.x, pt.y) && p.same(&last.panel))
            {
                if last.attempt >= 2
                    || last.rows.iter().all(Option::is_some)
                    || Instant::now() < last.refresh
                {
                    return Ok(foreground() == Some(w));
                }
                retry = Some((last.x, last.y, p, last.attempt + 1));
            } else {
                self.hide();
            }
        }
        let (x, y, mut panel, attempt) = if let Some(value) = retry {
            value
        } else {
            let frame = grab_rect(at(0, 88), 1920, 992)?;
            let Some((x, local_y, panel)) = vision::locate(&frame) else {
                return Ok(false);
            };
            (x, local_y + 88, panel, 0)
        };
        let mut list = panel.identify(ocr, attempt);
        if let Some(last) = &self.last {
            // Only a retry of an unchanged panel may keep previously read rows.
            for (row, previous) in list.iter_mut().zip(&last.rows) {
                if previous.is_some() {
                    *row = *previous;
                }
            }
        }
        if foreground() != Some(w)
            || !close(origin(w)?, pt)
            || !current(x, y)?.is_some_and(|p| p.same(&panel))
        {
            return Ok(false);
        }
        if self.layer.is_none() {
            self.layer = Some((draw::Window::create()?, draw::Canvas::islands()?));
        }
        if let Some((win, canvas)) = &mut self.layer {
            canvas.paint_islands(&list);
            let (left, top) = position(x, y);
            win.update_at(at(left, top), canvas)?;
            if foreground() != Some(w) {
                return Ok(false);
            }
            win.show()?;
        }
        panel.origin = (pt.x, pt.y);
        self.last = Some(Display {
            x,
            y,
            panel,
            rows: list,
            attempt,
            refresh: Instant::now() + Duration::from_millis(420),
        });
        Ok(true)
    }
}
