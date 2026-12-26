//! Passive 1080p Remnant and Runeshape helper. No game input or network I/O.
use super::*;
mod paper;
mod vision;
use vision::identify;

pub(super) type Choices = Vec<Vec<(i32, &'static str)>>;
pub(super) use paper::choices;
#[cfg(test)]
mod tests;

#[derive(Debug)]
struct Slot {
    marked: bool,
    empty: bool,
    name: Option<&'static str>,
}
#[derive(Debug)]
struct Bar {
    x: i32,
    y: i32,
    slots: Vec<Slot>,
}

// Guide q9pklrJoU80, 09:46–10:18. Priority is independent of reward price.
fn rank(name: &str) -> u8 {
    match name {
        "Opulent" => 4,
        "Power" => 3,
        "Bond" | "Death" => 2,
        "Rebirth" => 1,
        _ => 0,
    }
}
fn tier(r: u8) -> &'static str {
    match r {
        4 => "S",
        3 => "A",
        2 => "B",
        1 => "C",
        _ => "",
    }
}
#[derive(Debug, PartialEq, Eq, Clone)]
pub(super) struct Advice {
    pub rank: u8,
    pub title: String,
    pub note: String,
}

/// Best transfer among visible rows, independently of the best sale price.
pub(super) fn summary(choices: &Choices) -> Option<Advice> {
    let best = choices.iter().flatten().map(|(_, n)| rank(n)).max()?;
    let mut names = Vec::new();
    for (_, name) in choices.iter().flatten() {
        if rank(name) == best && !names.contains(name) {
            names.push(*name);
        }
    }
    let (title, note) = match best {
        0 => (
            "Передача · серед розпізнаних немає топ-5".into(),
            "На старті перевір інші рецепти або Liquid Verisium",
        ),
        4 => (
            "S   Opulent · бери першою".into(),
            "Рідкість монстрів · повтор не посилює ефект",
        ),
        3 => (
            "A   Power · бери на старті".into(),
            "Посилює інші руни · повтор не посилює ефект",
        ),
        2 => (
            format!("B   {} · бери на старті", names.join(" / ")),
            "Обери руну, якої ще немає в ланцюжку",
        ),
        _ => (
            "C   Rebirth · запасний вибір".into(),
            "Відродження монстрів · повтор не посилює ефект",
        ),
    };
    Some(Advice {
        rank: best,
        title,
        note: note.into(),
    })
}
pub(super) fn recipe(list: &[(i32, &str)]) -> Option<Advice> {
    let best = list.iter().map(|(_, n)| rank(n)).max()?;
    let title = list
        .iter()
        .map(|(s, n)| format!("#{s} {n}"))
        .collect::<Vec<_>>()
        .join(" + ");
    Some(Advice {
        rank: best,
        title,
        note: if best > 0 {
            format!("{}  →", tier(best))
        } else {
            "→".into()
        },
    })
}

impl Bar {
    fn advice(&self) -> Option<Advice> {
        let n = self.slots.len();
        let mut marked = vec![];
        let mut local = vec![];
        let mut best = 0;
        let mut unknown = false;
        let mut unfilled = false;
        for (i, slot) in self.slots.iter().enumerate() {
            if slot.marked {
                let name = match slot.name {
                    Some(name) => {
                        best = best.max(rank(name));
                        name
                    }
                    None if slot.empty => {
                        unfilled = true;
                        "вибір"
                    }
                    None => {
                        unknown = true;
                        "?"
                    }
                };
                marked.push(format!("#{} {name}", i + 1));
            } else if let Some(name) = slot.name.filter(|s| rank(s) > 0) {
                local.push(name);
            }
        }
        if marked.is_empty() && local.is_empty() && n < 7 {
            return None;
        }
        local.sort_by_key(|s| std::cmp::Reverse(rank(s)));
        let title = if marked.is_empty() {
            "Передачу не видно".into()
        } else {
            format!("Далі  {}", marked.join(" + "))
        };
        let action = if best > 0 {
            if best == 4 {
                "першою"
            } else {
                "на старт"
            }
        } else if n >= 7 || local.contains(&"Opulent") {
            "на фінал"
        } else if unknown {
            "перевір слот"
        } else if unfilled {
            "відкрий список"
        } else if !local.is_empty() {
            "локально"
        } else {
            "слабкий старт"
        };
        let extra = local
            .first()
            .map(|s| {
                if marked.is_empty() {
                    format!(" · {s}")
                } else {
                    format!(" · {s} лише тут")
                }
            })
            .unwrap_or_default();
        let note = format!("{n} сл. · {action}{extra}");
        Some(Advice {
            rank: best,
            title,
            note,
        })
    }
}

pub(super) const WIDTH: i32 = 308;
pub(super) const HEIGHT: i32 = 50;
fn layout(bars: &[Bar]) -> Vec<(i32, i32, Advice)> {
    let mut out = vec![];
    let mut tips: Vec<_> = bars
        .iter()
        .filter_map(|b| b.advice().map(|a| (b, a)))
        .collect();
    tips.sort_by_key(|(_, a)| std::cmp::Reverse(a.rank));
    for (bar, a) in tips {
        let x = (bar.x - WIDTH / 2).clamp(3, 1920 - WIDTH - 3);
        for y in [bar.y + 31, bar.y - HEIGHT - 39] {
            if y < 2 || y + HEIGHT > 910 {
                continue;
            }
            let intersects = bars.iter().any(|b| {
                let radius = b.slots.len() as i32 * 29 + 40;
                x < b.x + radius
                    && x + WIDTH > b.x - radius
                    && y < b.y + 29
                    && y + HEIGHT > b.y - 35
            }) || out
                .iter()
                .any(|(u, v, _)| i32::abs(x - *u) < WIDTH && i32::abs(y - *v) < HEIGHT);
            if !intersects {
                out.push((x, y, a));
                break;
            }
        }
        if out.len() >= 8 {
            break;
        }
    }
    out
}
struct Tile {
    window: draw::Window,
    canvas: draw::Canvas,
    last: Option<(i32, i32, Advice)>,
}
#[derive(Default)]
pub(super) struct Hud {
    tiles: Vec<Tile>,
}
impl Hud {
    fn trim(&mut self, keep: usize) {
        for t in self.tiles.iter_mut().skip(keep) {
            if t.last.take().is_some() {
                t.window.hide();
            }
        }
    }
    pub fn hide(&mut self) {
        self.trim(0);
    }
    pub fn tick(&mut self, game: Option<HWND>) -> bool {
        // An inaccessible screen or a missing GDI resource must never stop prices.
        let active = game.is_some_and(|w| self.update(w).unwrap_or(false));
        if !active {
            self.hide();
        }
        active
    }
    fn update(&mut self, w: HWND) -> Result<bool> {
        let mut rc: RECT = unsafe { zeroed() };
        if unsafe { GetClientRect(w, &mut rc) } == 0 || (rc.right, rc.bottom) != (1920, 1080) {
            return Ok(false);
        }
        let pt = origin(w)?;
        let probe = POINT {
            x: pt.x + 1269,
            y: pt.y + 923,
        };
        if unsafe { WindowFromPoint(probe) } != w
            || !vision::counter(&grab_rect(probe, 47, 28)?)
            || foreground() != Some(w)
        {
            return Ok(false);
        }
        let im = grab_rect(pt, 1920, 930)?;
        let tips = layout(&vision::read(&im));
        if foreground() != Some(w) || !close(origin(w)?, pt) {
            return Ok(false);
        }
        self.trim(tips.len());
        for (i, (x, y, tip)) in tips.into_iter().enumerate() {
            if self.tiles.len() <= i {
                self.tiles.push(Tile {
                    window: draw::Window::create()?,
                    canvas: draw::Canvas::expedition()?,
                    last: None,
                });
            }
            let tile = &mut self.tiles[i];
            let next = (pt.x + x, pt.y + y, tip);
            if Some(&next) == tile.last.as_ref() {
                continue;
            }
            tile.canvas.hint(&next.2, tier(next.2.rank));
            tile.window.update_at(
                POINT {
                    x: next.0,
                    y: next.1,
                },
                &tile.canvas,
            )?;
            tile.window.show()?;
            tile.last = Some(next);
        }
        Ok(true)
    }
}
