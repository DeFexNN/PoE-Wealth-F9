use super::*;
use windows_sys::Win32::Foundation::SIZE;

pub(super) const X: i32 = 562;
const W: i32 = 160;
const H: i32 = 752;
fn rgb(c: u32) -> u32 {
    ((c & 0xff) << 16) | (c & 0xff00) | (c >> 16)
}
fn amount(v: f64) -> String {
    if v < 0.01 {
        return "<0.01".into();
    }
    let mut s = if v >= 10000. {
        format!("{:.1}k", v / 1000.)
    } else if v >= 1000. {
        format!("{v:.0}")
    } else {
        format!("{v:.2}")
    };
    if s.contains('.') && !s.ends_with('k') {
        while s.ends_with('0') {
            s.pop();
        }
        if s.ends_with('.') {
            s.pop();
        }
    }
    s
}
pub(super) struct Canvas {
    width: i32,
    height: i32,
    dc: HDC,
    bitmap: HBITMAP,
    old: HGDIOBJ,
    font: HFONT,
    small: HFONT,
    bits: *mut u8,
}
impl Canvas {
    pub fn create() -> Result<Self> {
        Self::with_width(W + 243)
    }
    fn bytes(&self) -> usize {
        (self.width * self.height * 4) as usize
    }
    pub fn shop() -> Result<Self> {
        Self::with_width(650)
    }
    fn with_width(width: i32) -> Result<Self> {
        Self::sized(width, H)
    }
    pub fn expedition() -> Result<Self> {
        Self::sized(expedition::WIDTH, expedition::HEIGHT)
    }
    pub fn islands() -> Result<Self> {
        Self::sized(islands::WIDTH, islands::HEIGHT)
    }
    fn sized(width: i32, height: i32) -> Result<Self> {
        unsafe {
            let dc = CreateCompatibleDC(null_mut());
            ensure!(!dc.is_null(), "Rune DC");
            let mut info: BITMAPINFO = zeroed();
            info.bmiHeader.biSize = size_of::<BITMAPINFOHEADER>() as u32;
            info.bmiHeader.biWidth = width;
            info.bmiHeader.biHeight = -height;
            info.bmiHeader.biPlanes = 1;
            info.bmiHeader.biBitCount = 32;
            let mut bits = null_mut();
            let bitmap = CreateDIBSection(dc, &info, DIB_RGB_COLORS, &mut bits, null_mut(), 0);
            let mut c = Self {
                width,
                height,
                dc,
                bitmap,
                old: null_mut(),
                font: null_mut(),
                small: null_mut(),
                bits: bits.cast(),
            };
            ensure!(!bitmap.is_null() && !bits.is_null(), "Rune DIB");
            c.old = SelectObject(dc, bitmap);
            ensure!(!c.old.is_null(), "Rune bitmap selection");
            let make = |h| {
                CreateFontW(
                    h,
                    0,
                    0,
                    0,
                    FW_SEMIBOLD as i32,
                    0,
                    0,
                    0,
                    DEFAULT_CHARSET as u32,
                    0,
                    0,
                    ANTIALIASED_QUALITY as u32,
                    0,
                    windows_sys::w!("Segoe UI"),
                )
            };
            let islands = width == islands::WIDTH && height == islands::HEIGHT;
            c.font = make(if islands { -16 } else { -18 });
            c.small = make(if width == 650 || islands { -13 } else { -14 });
            ensure!(!c.font.is_null() && !c.small.is_null(), "Rune font");
            SelectObject(dc, GetStockObject(DC_PEN));
            SelectObject(dc, GetStockObject(DC_BRUSH));
            SetBkMode(dc, TRANSPARENT as i32);
            Ok(c)
        }
    }
    fn text(&self, text: &str, font: HFONT, x: i32, y: i32, right: i32, color: u32, align: u32) {
        // Face-value Exalted rows have no source label. DrawTextW may read
        // the first WCHAR even for length 0, and an empty Vec has no storage.
        if text.is_empty() {
            return;
        }
        unsafe {
            let s = text
                .encode_utf16()
                .chain(std::iter::once(0))
                .collect::<Vec<_>>();
            let mut rect = RECT {
                left: x,
                top: y - 15,
                right,
                bottom: y + 15,
            };
            let old = SelectObject(self.dc, font);
            SetTextColor(self.dc, rgb(color));
            DrawTextW(
                self.dc,
                s.as_ptr(),
                (s.len() - 1) as i32,
                &mut rect,
                align | DT_SINGLELINE | DT_VCENTER | DT_NOPREFIX,
            );
            SelectObject(self.dc, old);
        }
    }
    pub fn paint(&mut self, rows: &[Row], values: &[Option<Quote>], stale: bool, markers: &[&str]) {
        let max = values.iter().flatten().map(|v| v.total).fold(0.0, f64::max);
        let min = values
            .iter()
            .flatten()
            .map(|v| v.total)
            .fold(f64::INFINITY, f64::min);
        unsafe {
            GdiFlush();
            self.bits.write_bytes(0, self.bytes());
            for (i, (r, entry)) in rows.iter().zip(values).enumerate() {
                let y = r.y as i32;
                let best = min < max && entry.as_ref().is_some_and(|p| p.total == max);
                let (outer, bg, accent, ink) = if best {
                    (0x8ee4a5, 0x103729, 0x8ef0b2, 0xe2ffeb)
                } else if entry.is_none() {
                    (0x65635a, 0x201f20, 0x908c83, 0xb2afa7)
                } else {
                    (0xb39253, 0x181819, 0xeac781, 0xffedc2)
                };
                SetDCPenColor(self.dc, rgb(outer));
                SetDCBrushColor(self.dc, rgb(bg));
                RoundRect(self.dc, 1, y - 16, W - 1, y + 17, 10, 10);
                if let Some(v) = entry {
                    let val = amount(v.total);
                    let label = v.source.label();
                    let tint = match v.source {
                        exchange::Source::Alva(_) => 0x73f6db,
                        exchange::Source::Hour => 0xb5cdf4,
                        exchange::Source::Trade => 0xd4b7ff,
                        _ => 0xf8bb68,
                    };
                    self.text(&label, self.small, 21, y, 54, tint, DT_CENTER);
                    self.text(
                        &val,
                        if val.len() > 6 { self.small } else { self.font },
                        54,
                        y,
                        125,
                        ink,
                        DT_RIGHT,
                    );
                    self.text("ex", self.small, 127, y + 1, 154, accent, DT_CENTER);
                    if best {
                        let points = [
                            POINT { x: 14, y: y - 6 },
                            POINT { x: 19, y },
                            POINT { x: 14, y: y + 6 },
                            POINT { x: 9, y },
                        ];
                        SetDCBrushColor(self.dc, rgb(accent));
                        Polygon(self.dc, points.as_ptr(), 4);
                    }
                    if v.uncertain || (stale && v.source == exchange::Source::Estimate) {
                        self.text("?", self.small, 44, y, 57, 0xf8bb68, DT_CENTER);
                    }
                } else {
                    self.text(
                        markers.get(i).copied().unwrap_or("—"),
                        self.font,
                        1,
                        y,
                        W - 1,
                        ink,
                        DT_CENTER,
                    );
                }
            }
        }
        self.finish();
    }

    pub fn paint_islands(&mut self, rows: &islands::List) {
        let tint = |tier| match tier {
            'S' => 0xff7979,
            'A' => 0xffac60,
            'B' => 0xf6d66e,
            'C' => 0x7ad79f,
            'D' => 0xa8b4c7,
            _ => 0x98a4b6,
        };
        let (verdict, grade) = islands::verdict(rows);
        let w = self.width;
        let centers = &islands::ROW_Y[..rows.len().min(islands::ROW_Y.len())];
        let h = islands::HEADER_Y + centers.last().copied().unwrap_or(0) + 22;
        unsafe {
            GdiFlush();
            self.bits.write_bytes(0, self.bytes());
            SetDCPenColor(self.dc, rgb(0x9d8057));
            SetDCBrushColor(self.dc, rgb(0x10161e));
            RoundRect(self.dc, 0, 0, w, h, 14, 14);
            self.text(
                "ISLAND RUMOURS",
                self.small,
                12,
                islands::HEADER_Y,
                160,
                0xe6c795,
                DT_LEFT,
            );
            self.text(
                verdict,
                self.font,
                156,
                islands::HEADER_Y,
                w - 12,
                tint(grade),
                DT_RIGHT,
            );
            for (&dy, item) in centers.iter().zip(rows) {
                let y = islands::HEADER_Y + dy;
                let (tier, name, hint) = item.map(|v| (v.tier, v.name, v.hint)).unwrap_or((
                    '?',
                    "Не впізнано",
                    "Відведи курсор від тексту",
                ));
                SetDCPenColor(self.dc, rgb(0x343a43));
                MoveToEx(self.dc, 10, y - 20, null_mut());
                LineTo(self.dc, w - 10, y - 20);
                SetDCPenColor(self.dc, rgb(tint(tier)));
                SetDCBrushColor(self.dc, rgb(tint(tier)));
                RoundRect(self.dc, 10, y - 14, 40, y + 15, 8, 8);
                self.text(&tier.to_string(), self.font, 10, y, 40, 0x111621, DT_CENTER);
                self.text(
                    name,
                    self.font,
                    50,
                    y - 8,
                    w - 169,
                    0xfff4df,
                    DT_LEFT | DT_END_ELLIPSIS,
                );
                if let Some(island) = item {
                    self.text(
                        island.clue,
                        self.small,
                        w - 165,
                        y - 8,
                        w - 11,
                        0xd6ba8f,
                        DT_RIGHT | DT_END_ELLIPSIS,
                    );
                }
                self.text(
                    hint,
                    self.small,
                    50,
                    y + 9,
                    w - 9,
                    0xc7d1de,
                    DT_LEFT | DT_END_ELLIPSIS,
                );
            }
        }
        self.finish();
    }
    fn palette(rank: u8) -> (u32, u32) {
        match rank {
            4 => (0xffd576, 0x362511),
            3 => (0x80f5c6, 0x10342d),
            2 => (0x9ed4ff, 0x112a44),
            1 => (0xe1baff, 0x2b1a42),
            _ => (0xbac3d2, 0x171b23),
        }
    }
    pub fn hint(&mut self, a: &expedition::Advice, tier: &str) {
        let (fg, bg) = Self::palette(a.rank);
        unsafe {
            GdiFlush();
            self.bits.write_bytes(0, self.bytes());
            SetDCPenColor(self.dc, rgb(fg));
            SetDCBrushColor(self.dc, rgb(bg));
            RoundRect(self.dc, 0, 0, self.width, self.height, 12, 12);
            if a.rank > 0 {
                SetDCBrushColor(self.dc, rgb(fg));
                RoundRect(self.dc, 7, 7, 34, 43, 8, 8);
                self.text(tier, self.font, 7, 24, 34, bg, DT_CENTER);
            }
            let start = if a.rank > 0 { 39 } else { 7 };
            let font = if a.title.len() > 27 {
                self.small
            } else {
                self.font
            };
            self.text(
                &a.title,
                font,
                start,
                14,
                self.width - 5,
                fg,
                DT_CENTER | DT_END_ELLIPSIS,
            );
            self.text(
                &a.note,
                self.small,
                start,
                35,
                self.width - 5,
                0xf0f0e8,
                DT_CENTER | DT_END_ELLIPSIS,
            );
        }
        self.finish();
    }
    pub fn transfers(&mut self, rs: &[Row], choices: &expedition::Choices) {
        if let Some(a) = expedition::summary(choices) {
            if let Some(first) = rs.first().filter(|r| r.y >= 96) {
                let y = (first.y as i32 - 48).min(117);
                let (fg, bg) = Self::palette(a.rank);
                unsafe {
                    SetDCPenColor(self.dc, rgb(fg));
                    SetDCBrushColor(self.dc, rgb(bg));
                    RoundRect(self.dc, 1, y - 25, self.width - 1, y + 26, 12, 12);
                }
                self.text(
                    &a.title,
                    if a.rank > 0 { self.font } else { self.small },
                    7,
                    y - 10,
                    self.width - 6,
                    fg,
                    DT_CENTER | DT_END_ELLIPSIS,
                );
                self.text(
                    &a.note,
                    self.small,
                    7,
                    y + 11,
                    self.width - 6,
                    0xf1eee5,
                    DT_CENTER | DT_END_ELLIPSIS,
                );
            }
        }
        for (row, slots) in rs.iter().zip(choices) {
            let Some(a) = expedition::recipe(slots) else {
                continue;
            };
            let (fg, bg) = Self::palette(a.rank);
            let y = row.y as i32;
            unsafe {
                SetDCPenColor(self.dc, rgb(if a.rank == 0 { 0x505968 } else { fg }));
                SetDCBrushColor(self.dc, rgb(bg));
                RoundRect(self.dc, W + 4, y - 15, self.width - 1, y + 16, 9, 9);
            }
            self.text(&a.note, self.font, W + 7, y, W + 51, fg, DT_CENTER);
            self.text(
                &a.title,
                if slots.len() > 1 {
                    self.small
                } else {
                    self.font
                },
                W + 54,
                y,
                self.width - 4,
                fg,
                DT_LEFT | DT_END_ELLIPSIS,
            );
        }
        self.finish();
    }
    pub fn confirmation(&mut self, rate: f64) {
        self.message(&format!("Alva   {} ex / 1", amount(rate)));
    }
    pub fn message(&mut self, s: &str) {
        unsafe {
            GdiFlush();
            self.bits.write_bytes(0, self.bytes());
            SetDCPenColor(self.dc, rgb(0x68dabb));
            SetDCBrushColor(self.dc, rgb(0x102f29));
            RoundRect(self.dc, 1, 1, W - 1, 35, 10, 10);
        }
        self.text(s, self.small, 4, 18, W - 4, 0xaff7db, DT_CENTER);
        self.finish();
    }

    pub fn shop_paint(&mut self, labels: &[merchant::Label], card: Option<&merchant::Card>) {
        unsafe {
            GdiFlush();
            self.bits.write_bytes(0, self.bytes());
            for tag in labels {
                let x = tag.x;
                let y = tag.y;
                let right = x + tag.width;
                SetDCPenColor(self.dc, rgb(tag.color));
                SetDCBrushColor(self.dc, rgb(0x101419));
                RoundRect(self.dc, x, y, right, y + 18, 6, 6);
                self.text(
                    &tag.text,
                    self.small,
                    x + 1,
                    y + 8,
                    right - 1,
                    tag.color,
                    DT_CENTER,
                );
            }
            if let Some(c) = card {
                // Entirely below the grid. Never cover a cell or its age badge.
                SetDCPenColor(self.dc, rgb(0x957446));
                SetDCBrushColor(self.dc, rgb(0x101419));
                RoundRect(self.dc, 17, 678, 647, 750, 12, 12);
                self.text(
                    &c.title,
                    self.small,
                    31,
                    691,
                    632,
                    0xe2cfad,
                    DT_LEFT | DT_END_ELLIPSIS,
                );
                self.text(
                    &c.action,
                    self.font,
                    31,
                    713,
                    632,
                    c.color,
                    DT_LEFT | DT_END_ELLIPSIS,
                );
                self.text(
                    &c.detail,
                    self.small,
                    31,
                    735,
                    632,
                    0xc6d7e9,
                    DT_LEFT | DT_END_ELLIPSIS,
                );
            }
        }
        self.finish();
    }
    fn finish(&mut self) {
        unsafe {
            GdiFlush();
            for px in std::slice::from_raw_parts_mut(self.bits, self.bytes()).chunks_exact_mut(4) {
                px[3] = if px[..3] == [0, 0, 0] { 0 } else { 255 };
            }
        }
    }
    #[cfg(test)]
    pub fn snapshot(&self, frame: &RgbaImage) -> RgbaImage {
        let mut result = image::RgbaImage::from_pixel(
            (X + self.width + 12) as u32,
            frame.height(),
            image::Rgba([14, 18, 25, 255]),
        );
        image::imageops::overlay(&mut result, frame, 0, 0);
        self.composite(&mut result, X, 0);
        result
    }
    #[cfg(test)]
    pub fn composite(&self, result: &mut RgbaImage, left: i32, top: i32) {
        let px = unsafe { std::slice::from_raw_parts(self.bits, self.bytes()) };
        for (i, p) in px.chunks_exact(4).enumerate() {
            let y = i as i32 / self.width + top;
            let x = left + i as i32 % self.width;
            if p[3] != 0 && (y as u32) < result.height() && (x as u32) < result.width() {
                result.put_pixel(x as u32, y as u32, image::Rgba([p[2], p[1], p[0], 255]));
            }
        }
    }
}
impl Drop for Canvas {
    fn drop(&mut self) {
        unsafe {
            if !self.old.is_null() {
                SelectObject(self.dc, self.old);
            }
            DeleteDC(self.dc);
            for handle in [self.bitmap, self.font, self.small] {
                if !handle.is_null() {
                    DeleteObject(handle);
                }
            }
        }
    }
}

/// Click-through, never activates and never changes game focus.
pub(super) struct Window(pub HWND);
impl Window {
    pub fn create() -> Result<Self> {
        let w = unsafe {
            CreateWindowExW(
                WS_EX_LAYERED
                    | WS_EX_TRANSPARENT
                    | WS_EX_TOPMOST
                    | WS_EX_NOACTIVATE
                    | WS_EX_TOOLWINDOW,
                windows_sys::w!("STATIC"),
                windows_sys::w!("PoE Wealth · Runeshape"),
                WS_POPUP,
                0,
                0,
                W,
                H,
                null_mut(),
                null_mut(),
                null_mut(),
                std::ptr::null(),
            )
        };
        ensure!(
            !w.is_null(),
            "Rune window: {}",
            std::io::Error::last_os_error()
        );
        Ok(Self(w))
    }
    pub fn hide(&self) {
        unsafe {
            ShowWindow(self.0, SW_HIDE);
        }
    }
    pub fn update(&self, pt: POINT, canvas: &Canvas) -> Result<()> {
        self.update_at(
            POINT {
                x: pt.x + X,
                y: pt.y,
            },
            canvas,
        )
    }
    pub fn update_at(&self, target: POINT, canvas: &Canvas) -> Result<()> {
        let blend = BLENDFUNCTION {
            BlendOp: AC_SRC_OVER as u8,
            BlendFlags: 0,
            SourceConstantAlpha: 255,
            AlphaFormat: AC_SRC_ALPHA as u8,
        };
        let size = SIZE {
            cx: canvas.width,
            cy: canvas.height,
        };
        let zero = POINT { x: 0, y: 0 };
        unsafe {
            ensure!(
                UpdateLayeredWindow(
                    self.0,
                    null_mut(),
                    &target,
                    &size,
                    canvas.dc,
                    &zero,
                    0,
                    &blend,
                    ULW_ALPHA
                ) != 0,
                "UpdateLayeredWindow: {}",
                std::io::Error::last_os_error()
            );
        }
        Ok(())
    }
    pub fn show(&self) -> Result<()> {
        unsafe {
            ensure!(
                SetWindowPos(
                    self.0,
                    HWND_TOPMOST,
                    0,
                    0,
                    0,
                    0,
                    SWP_NOACTIVATE | SWP_NOMOVE | SWP_NOSIZE | SWP_SHOWWINDOW
                ) != 0,
                "Rune overlay"
            );
        }
        Ok(())
    }
}
impl Drop for Window {
    fn drop(&mut self) {
        unsafe {
            DestroyWindow(self.0);
        }
    }
}
