use super::*;
mod clip;
pub(super) mod runes;
use std::{
    mem::{size_of, zeroed},
    ptr::null_mut,
    sync::{
        atomic::{AtomicBool, Ordering},
        Arc,
    },
};
use windows_sys::Win32::{
    Foundation::{HWND, POINT, RECT},
    Graphics::Gdi::*,
    System::Diagnostics::Debug::MessageBeep,
    UI::{HiDpi::*, Input::KeyboardAndMouse::*, WindowsAndMessaging::*},
};

const WIDTH: i32 = 710;
const HEIGHT: i32 = 805;
const KEY: i32 = 0x5045;

fn foreground() -> Option<HWND> {
    unsafe {
        let w = GetForegroundWindow();
        if w.is_null() || IsIconic(w) != 0 {
            return None;
        }
        let mut buf = [0u16; 64];
        let n = GetWindowTextW(w, buf.as_mut_ptr(), buf.len() as i32);
        (buf[..n as usize]
            .iter()
            .copied()
            .eq("Path of Exile 2".encode_utf16()))
        .then_some(w)
    }
}

fn origin(w: HWND) -> Result<POINT> {
    unsafe {
        let mut rect: RECT = zeroed();
        let mut pt = POINT { x: 0, y: 0 };
        ensure!(
            GetClientRect(w, &mut rect) != 0
                && rect.right >= WIDTH
                && rect.bottom >= HEIGHT
                && ClientToScreen(w, &mut pt) != 0,
            "Не вдалося визначити межі гри."
        );
        Ok(pt)
    }
}

fn cursor() -> Result<POINT> {
    unsafe {
        let mut p = POINT { x: 0, y: 0 };
        ensure!(GetCursorPos(&mut p) != 0, "Курсор недоступний.");
        Ok(p)
    }
}

fn close(a: POINT, b: POINT) -> bool {
    a.x.abs_diff(b.x) <= 2 && a.y.abs_diff(b.y) <= 2
}
fn held(v: u16) -> bool {
    unsafe { GetAsyncKeyState(v.into()) < 0 }
}

struct Live<'a> {
    w: HWND,
    base: POINT,
    before: POINT,
    last: Option<POINT>,
    enabled: &'a AtomicBool,
    clip: Option<clip::Buffer>,
    report: details::Report,
}
impl Drop for Live<'_> {
    fn drop(&mut self) {
        if let Some(last) = self.last {
            if foreground() == Some(self.w) && cursor().is_ok_and(|p| close(last, p)) {
                unsafe {
                    SetCursorPos(self.before.x, self.before.y);
                }
            }
        }
    }
}
impl Live<'_> {
    // Tooltip and overlay fades can outlive a cursor move. A missing
    // header is inconclusive. A different visible tab is a hard stop.
    fn confirm_tab(&mut self, expected: Header, hover: Option<usize>) -> Result<()> {
        for _ in 0..32 {
            if let Some(actual) = detect_with_hover(&self.read()?, hover) {
                ensure!(actual == expected, "Вкладку змінено. Скан зупинено.");
                return Ok(());
            }
            self.wait(80)?;
        }
        bail!(
            "Stash закрито або заголовок вкладки {} перекрито.",
            expected.active + 1
        )
    }
    fn check(&self) -> Result<()> {
        ensure!(
            self.enabled.load(Ordering::Acquire)
                && foreground() == Some(self.w)
                && ![
                    VK_ESCAPE, VK_LBUTTON, VK_RBUTTON, VK_SHIFT, VK_CONTROL, VK_MENU, VK_LWIN,
                    VK_RWIN
                ]
                .into_iter()
                .any(held),
            "Сканування зупинено. Змінився фокус або натиснуто клавішу."
        );
        let pt = origin(self.w)?;
        ensure!(
            pt.x == self.base.x && pt.y == self.base.y,
            "Вікно переміщено."
        );
        if let Some(p) = self.last {
            ensure!(
                close(cursor()?, p),
                "Курсор переміщено. Сканування зупинено."
            );
        }
        Ok(())
    }
    // Only item hovers may shift within a slot. Clicks keep the exact,
    // independently validated tab coordinate.
    fn hover_item(&mut self, x: u32, y: u32) -> Result<bool> {
        for attempt in 0..14 {
            if attempt > 0 {
                self.wait(60)?;
            }
            self.check()?;
            let pos = slot_point(x, y, |cx, cy| unsafe {
                WindowFromPoint(POINT {
                    x: self.base.x + cx as i32,
                    y: self.base.y + cy as i32,
                }) == self.w
            });
            if let Some((cx, cy)) = pos {
                self.move_to(cx, cy)?;
                self.wait(58)?;
                if unsafe { WindowFromPoint(cursor()?) } == self.w {
                    return Ok(true);
                }
            }
        }
        Ok(false)
    }
    fn move_to(&mut self, x: u32, y: u32) -> Result<POINT> {
        self.check()?;
        let p = POINT {
            x: self.base.x + x as i32,
            y: self.base.y + y as i32,
        };
        for _ in 0..12 {
            if unsafe { WindowFromPoint(p) } == self.w {
                break;
            }
            self.wait(60)?;
        }
        unsafe {
            ensure!(
                WindowFromPoint(p) == self.w && SetCursorPos(p.x, p.y) != 0,
                "Вікно гри перекрите."
            );
        }
        self.last = Some(p);
        Ok(p)
    }
}

fn slot_point(x: u32, y: u32, mut visible: impl FnMut(u32, u32) -> bool) -> Option<(u32, u32)> {
    const OFFSETS: [(i32, i32); 9] = [
        (0, 0),
        (-16, -16),
        (16, -16),
        (-16, 16),
        (16, 16),
        (0, -16),
        (0, 16),
        (-16, 0),
        (16, 0),
    ];
    OFFSETS
        .into_iter()
        .map(|(dx, dy)| (x.saturating_add_signed(dx), y.saturating_add_signed(dy)))
        .find(|&(a, b)| visible(a, b))
}
#[cfg(test)]
#[test]
fn item_hover_never_crosses_slot() {
    assert_eq!(slot_point(569, 415, |_, _| true), Some((569, 415)));
    assert_eq!(slot_point(569, 415, |_, _| false), None);
    assert_eq!(
        slot_point(569, 415, |x, y| x > 569 && y > 415),
        Some((585, 431))
    );
    assert!(slot_point(569, 415, |x, y| x.abs_diff(569) > 16
        || y.abs_diff(415) > 16)
    .is_none());
}
impl Source for Live<'_> {
    fn inspect(
        &mut self,
        h: Header,
        grid: &RgbaImage,
        progress: &mut impl FnMut(String),
    ) -> Result<()> {
        let Some(mut buffer) = self.clip.take() else {
            return Ok(());
        };
        let tab = h.active;
        let coords = details::occupied(grid);
        self.report.visited[tab] = coords.len();
        let mut retry = Vec::new();
        let mut found = Vec::with_capacity(coords.len());
        for n in 0..coords.len() * 2 {
            let cell = if n < coords.len() {
                coords[n]
            } else if let Some(cell) = retry.pop() {
                cell
            } else {
                break;
            };
            let x = (cell % 12) as u32;
            let y = (cell / 12) as u32;
            progress(format!(
                "Стати · {} / 4 · {} · {} / {}",
                tab + 1,
                details::coord(cell),
                (n + 1).min(coords.len()),
                coords.len()
            ));
            if n % 12 == 0 || n == coords.len() {
                self.move_to(h.x - 135, h.y - 30)?;
                self.wait(95)?;
                self.confirm_tab(h, None)?;
                ensure!(
                    crate::config::load_screenshot_consent()
                        .is_some_and(|c| c.screen_capture_allowed),
                    "Зйомку вимкнено"
                );
            }
            let clear = self.hover_item(
                h.x - 453 + (2 * x + 1) * SIDE / 24,
                h.y + 26 + (2 * y + 1) * SIDE / 24,
            )?;
            let mut item = if clear {
                buffer.copy(self, tab, cell)?
            } else {
                None
            };
            if clear && item.is_none() {
                self.wait(80)?;
                item = buffer.copy(self, tab, cell)?;
            }
            if let Some(it) = item {
                found.push(it)
            } else if n < coords.len() {
                retry.push(cell)
            } else {
                self.report.missed[tab].push(details::coord(cell))
            }
        }
        // A retry may recover the top-left of a multi-cell item last.
        // Restore row-major order before collapsing its other cells.
        found.sort_by_key(|it| it.cell);
        for it in found {
            self.report.add(it);
        }
        self.clip = Some(buffer);
        self.move_to(h.x - 135, h.y - 30)?;
        self.wait(120)?;
        self.confirm_tab(h, None)?;
        Ok(())
    }
    fn read(&mut self) -> Result<RgbaImage> {
        self.check()?;
        let img = grab(self.base)?;
        self.check()?;
        Ok(img)
    }
    fn wait(&self, ms: u64) -> Result<()> {
        for _ in 0..ms.div_ceil(20) {
            sleep(Duration::from_millis(20));
            self.check()?;
        }
        Ok(())
    }
    fn click(&mut self, h: Header, i: usize) -> Result<()> {
        let (x, y) = h.position(i);
        let p = self.move_to(x, y)?;
        self.wait(70)?;
        self.confirm_tab(h, Some(i))?;
        ensure!(
            crate::config::load_screenshot_consent().is_some_and(|c| c.screen_capture_allowed),
            "Зйомку вимкнено."
        );
        let mouse = |flags| INPUT {
            r#type: INPUT_MOUSE,
            Anonymous: INPUT_0 {
                mi: MOUSEINPUT {
                    dx: 0,
                    dy: 0,
                    mouseData: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let events = [mouse(MOUSEEVENTF_LEFTDOWN), mouse(MOUSEEVENTF_LEFTUP)];
        self.check()?;
        unsafe {
            ensure!(WindowFromPoint(p) == self.w, "Вкладку перекрито.");
            let sent = SendInput(2, events.as_ptr(), size_of::<INPUT>() as i32);
            if sent == 1 {
                SendInput(1, &events[1], size_of::<INPUT>() as i32);
            }
            ensure!(
                sent == 2,
                "Windows не прийняла клік. Перевір права запуску гри."
            );
        }
        self.wait(90)?;
        self.move_to(h.x - 135, h.y - 30)?;
        Ok(())
    }
}

// Read just the upper-left portion of the visible game. Only 634x634 stash grids
// leave the worker. Release every GDI object before evaluating the result.
fn grab(pt: POINT) -> Result<RgbaImage> {
    grab_rect(pt, WIDTH, HEIGHT)
}
fn grab_rect(pt: POINT, width: i32, height: i32) -> Result<RgbaImage> {
    unsafe {
        let screen = GetDC(null_mut());
        ensure!(!screen.is_null(), "GetDC");
        let dc = CreateCompatibleDC(screen);
        if dc.is_null() {
            ReleaseDC(null_mut(), screen);
            bail!("CreateCompatibleDC")
        }
        let mut info: BITMAPINFO = zeroed();
        info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
        info.bmiHeader.biWidth = width;
        info.bmiHeader.biHeight = -height;
        info.bmiHeader.biPlanes = 1;
        info.bmiHeader.biBitCount = 32;
        let mut bits = null_mut();
        let bmp = CreateDIBSection(screen, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
        let mut rgba = None;
        if !bmp.is_null() && !bits.is_null() {
            let prev = SelectObject(dc, bmp);
            if !prev.is_null() {
                if BitBlt(
                    dc,
                    0,
                    0,
                    width,
                    height,
                    screen,
                    pt.x,
                    pt.y,
                    SRCCOPY | CAPTUREBLT,
                ) != 0
                    && GdiFlush() != 0
                {
                    let mut buf = std::slice::from_raw_parts(
                        bits.cast::<u8>(),
                        (width * height * 4) as usize,
                    )
                    .to_vec();
                    for p in buf.chunks_exact_mut(4) {
                        p.swap(0, 2);
                        p[3] = 255
                    }
                    rgba = RgbaImage::from_raw(width as u32, height as u32, buf);
                }
                SelectObject(dc, prev);
            }
        }
        if !bmp.is_null() {
            DeleteObject(bmp);
        }
        DeleteDC(dc);
        ReleaseDC(null_mut(), screen);
        rgba.context("Windows не повернула зображення гри.")
    }
}

fn locker(frame: &RgbaImage) -> bool {
    let sig: [u64; 16] = [
        140737484161013,
        140737484161013,
        80989790984757,
        50216149179133,
        50506059701245,
        50369224727549,
        50369224727541,
        46108617169525,
        45970070919793,
        15183778896885,
        50369224727541,
        50231718665205,
        120599925967853,
        120030842506093,
        80732076429869,
        140737458995165,
    ];
    let mut errors = 0;
    for (j, mask) in sig.iter().enumerate() {
        let mut row = 0u64;
        for i in 0..47 {
            if frame.get_pixel(260 + i * 3, 63 + j as u32)[0] > 140 {
                row |= 1 << i;
            }
        }
        errors += (row ^ mask).count_ones();
    }
    errors < 45
}
fn scan_locker(
    w: HWND,
    enabled: &AtomicBool,
    progress: &mut impl FnMut(String),
) -> Result<PathBuf> {
    ensure!(
        crate::config::load_screenshot_consent().is_some_and(|c| c.screen_capture_allowed),
        "Зйомку вимкнено"
    );
    let mut live = Live {
        w,
        base: origin(w)?,
        before: cursor()?,
        last: None,
        clip: None,
        report: Default::default(),
        enabled,
    };
    let mut buffer = clip::Buffer::start()?;
    live.move_to(421, 110)?;
    live.wait(180)?;
    let frame = live.read()?;
    ensure!(locker(&frame), "Відкрий Relic Locker");
    let mut rows = Vec::new();
    let mut missing = Vec::new();
    for cell in 0u8..144 {
        let x = 29 + ((cell % 12) as u32 * 205 + 2) / 4;
        let y = 175 + ((cell / 12) as u32 * 205 + 2) / 4;
        let mut occupied = 0;
        for i in (4..48).step_by(3) {
            for j in (4..48).step_by(3) {
                let [r, g, b, _] = frame.get_pixel(x + i, y + j).0;
                if b.saturating_sub(r) > 14 && b.saturating_sub(g) > 12 {
                    occupied += 1;
                }
            }
        }
        if occupied < 10 {
            continue;
        }
        if cell % 12 == 0 {
            live.move_to(421, 110)?;
            live.wait(80)?;
            ensure!(locker(&live.read()?), "Relic Locker закрито");
        }
        progress(format!("Relic Locker · {}", details::coord(cell)));
        live.move_to(x + 25, y + 25)?;
        live.wait(80)?;
        let mut item = buffer.copy(&live, 0, cell)?;
        if item.is_none() {
            live.wait(100)?;
            item = buffer.copy(&live, 0, cell)?;
        }
        if let Some(it) = item {
            ensure!(
                it.class.contains("Relic") || it.name.contains("Relic"),
                "Очікувалася реліквія"
            );
            rows.push(it);
        } else {
            missing.push(details::coord(cell));
        }
    }
    ensure!(!rows.is_empty(), "Не знайдено реліквій");
    live.move_to(421, 110)?;
    live.wait(100)?;
    ensure!(locker(&live.read()?), "Relic Locker закрито");
    let path = folder().join("Relics").join(
        chrono::Local::now()
            .format("%Y-%m-%d_%H-%M-%S-%3f")
            .to_string(),
    );
    fs::create_dir_all(&path)?;
    imageops::crop_imm(&frame, 29, 175, 615, 615)
        .to_image()
        .save(path.join("locker.png"))?;
    fs::write(
        path.join("cells.json"),
        serde_json::to_vec_pretty(&serde_json::json!({"rows":rows,"missed":missing}))?,
    )?;
    Ok(path)
}

fn capture(
    w: HWND,
    enabled: &AtomicBool,
    deep: bool,
    progress: &mut impl FnMut(String),
) -> Result<(Vec<RgbaImage>, Option<details::Report>)> {
    ensure!(
        crate::config::load_screenshot_consent().is_some_and(|c| c.screen_capture_allowed),
        "Увімкни зйомку екрана."
    );
    let mut live = Live {
        w,
        base: origin(w)?,
        before: cursor()?,
        last: None,
        clip: if deep {
            Some(clip::Buffer::start()?)
        } else {
            None
        },
        report: Default::default(),
        enabled,
    };
    let h =
        detect(&live.read()?).context("Не бачу 4 вкладок Stash. Відкрий сховище при 1920×1080.")?;
    live.move_to(h.x - 135, h.y - 30)?;
    live.wait(100)?;
    let grids = scan(&mut live, progress)?;
    Ok((grids, deep.then(|| std::mem::take(&mut live.report))))
}

/// Run on a dedicated thread. Register F9 only while the game is in front.
/// The stash and relic scan itself runs only on a non-repeating WM_HOTKEY.
pub fn watch(
    enabled: Arc<AtomicBool>,
    deep: Arc<AtomicBool>,
    prices: impl Fn() -> Arc<Poe2PriceTable>,
    apply: impl Fn(Batch) -> Result<String>,
    mut report: impl FnMut(String, Option<PathBuf>, bool),
) {
    unsafe {
        SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
    }
    let mut registered = false;
    let mut conflict = false;
    while Arc::strong_count(&enabled) > 1 {
        let game = if enabled.load(Ordering::Acquire) {
            foreground()
        } else {
            None
        };
        if game.is_some() && !registered {
            registered =
                unsafe { RegisterHotKey(null_mut(), KEY, MOD_NOREPEAT, VK_F9 as u32) } != 0;
            if !registered && !conflict {
                report("F9 зайнята іншою програмою.".into(), None, true)
            }
            if registered && conflict {
                report("F9 готова".into(), None, false)
            }
            conflict = !registered;
        } else if game.is_none() && registered {
            unsafe {
                UnregisterHotKey(null_mut(), KEY);
            }
            registered = false;
        }
        let mut msg: MSG = unsafe { zeroed() };
        let mut trigger = false;
        while unsafe { PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) } != 0 {
            trigger |= msg.wParam == KEY as usize;
        }
        if let Some(w) = game.filter(|_| trigger && registered) {
            if deep.load(Ordering::Acquire) && origin(w).and_then(grab).is_ok_and(|f| locker(&f)) {
                match scan_locker(w, &enabled, &mut |s| report(s, None, false)) {
                    Ok(dir) => {
                        report(format!("Relic Locker · {}", dir.display()), None, false);
                        unsafe {
                            MessageBeep(MB_OK);
                        }
                    }
                    Err(e) => {
                        report(format!("{e:#}"), None, true);
                        unsafe {
                            MessageBeep(MB_ICONWARNING);
                        }
                    }
                }
                continue;
            }
            let log = crate::config::app_data_dir().join("f9-status.txt");
            let mut last = String::from("F9");
            let mut written = None::<std::time::Instant>;
            let record = |s: &str| {
                let line = format!("{} · {s}", chrono::Local::now().format("%F %T"));
                let _ = fs::write(&log, line);
            };
            let result = capture(w, &enabled, deep.load(Ordering::Acquire), &mut |s| {
                last = s.clone();
                if written.is_none_or(|v| v.elapsed() >= Duration::from_secs(1)) {
                    record(&last);
                    written = Some(std::time::Instant::now());
                }
                report(s, None, false)
            })
            .and_then(|(imgs, detail)| {
                report("4/4  ·  Розпізнаю…".into(), None, false);
                save(imgs, detail, &prices(), &folder())
            });
            let result = result.and_then(|(dir, batch)| {
                report("4/4  ·  Зберігаю…".into(), Some(dir.clone()), false);
                Ok((dir, apply(batch)?))
            });
            match result {
                Ok((dir, s)) => {
                    record(&s);
                    report(s, Some(dir), false);
                    unsafe {
                        MessageBeep(MB_OK);
                    }
                }
                Err(e) => {
                    record(&format!("{last} · {e:#}"));
                    report(format!("{e:#}"), None, true);
                    unsafe {
                        MessageBeep(MB_ICONWARNING);
                    }
                }
            }
            while unsafe { PeekMessageW(&mut msg, null_mut(), WM_HOTKEY, WM_HOTKEY, PM_REMOVE) }
                != 0
            {}
        }
        sleep(Duration::from_millis(if registered { 30 } else { 180 }));
    }
    if registered {
        unsafe {
            UnregisterHotKey(null_mut(), KEY);
        }
    }
}
