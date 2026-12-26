use super::*;
use windows_sys::Win32::{
    Foundation::GlobalFree,
    System::{DataExchange::*, Memory::*},
};
const TEXT: u32 = 13;

struct Lock;
impl Lock {
    fn open(w: HWND) -> Option<Self> {
        (unsafe { OpenClipboard(w) } != 0).then(|| Self)
    }
    fn text(&self) -> Option<String> {
        let bytes = self.bytes(TEXT, 100_000)?;
        let words = bytes
            .chunks_exact(2)
            .map(|p| u16::from_le_bytes([p[0], p[1]]))
            .take_while(|&w| w != 0)
            .collect::<Vec<_>>();
        String::from_utf16(&words)
            .ok()
            .map(|s| s.trim_start_matches('\u{feff}').trim().replace('\r', ""))
    }
    fn bytes(&self, fmt: u32, limit: usize) -> Option<Vec<u8>> {
        unsafe {
            let h = GetClipboardData(fmt);
            if h.is_null() {
                return None;
            }
            let n = GlobalSize(h);
            if n == 0 || n > limit {
                return None;
            }
            let ptr = GlobalLock(h);
            if ptr.is_null() {
                return None;
            }
            let bytes = std::slice::from_raw_parts(ptr.cast::<u8>(), n).to_vec();
            GlobalUnlock(h);
            Some(bytes)
        }
    }
}
impl Drop for Lock {
    fn drop(&mut self) {
        unsafe {
            CloseClipboard();
        }
    }
}

fn seq() -> u32 {
    unsafe { GetClipboardSequenceNumber() }
}

// In-memory only. Only freshly copied, validated PoE tooltips reach the report.
// Never overwrite a clipboard change made by another application during the pass.
pub(super) struct Buffer {
    previous: Vec<(u32, Vec<u8>)>,
    expected: u32,
    changed: bool,
    last_item: Option<String>,
    host: HWND,
}
impl Buffer {
    pub(super) fn start() -> Result<Self> {
        unsafe {
            let host = CreateWindowExW(
                0,
                windows_sys::w!("STATIC"),
                std::ptr::null(),
                0,
                0,
                0,
                0,
                0,
                HWND_MESSAGE,
                null_mut(),
                null_mut(),
                std::ptr::null(),
            );
            ensure!(!host.is_null(), "Не створено вікно буфера обміну");
            let mut b = Self {
                previous: vec![],
                expected: seq(),
                changed: false,
                last_item: None,
                host,
            };
            let lock = (0..20)
                .find_map(|n| {
                    if n > 0 {
                        sleep(Duration::from_millis(10));
                    }
                    Lock::open(host)
                })
                .context("Буфер зайнято, повтори F9.")?;
            for fmt in [
                TEXT,
                8,
                17,
                15,
                RegisterClipboardFormatW(windows_sys::w!("PNG")),
                RegisterClipboardFormatW(windows_sys::w!("HTML Format")),
                RegisterClipboardFormatW(windows_sys::w!("Rich Text Format")),
                RegisterClipboardFormatW(windows_sys::w!("Preferred DropEffect")),
            ] {
                if fmt == 0 || IsClipboardFormatAvailable(fmt) == 0 {
                    continue;
                }
                if let Some(bytes) = lock.bytes(fmt, 64 * 1024 * 1024) {
                    b.previous.push((fmt, bytes));
                }
            }
            ensure!(
                CountClipboardFormats() == 0 || !b.previous.is_empty(),
                "Спеціальний формат буфера. Вибери швидкий скан або скопіюй текст."
            );
            b.expected = seq();
            Ok(b)
        }
    }
    pub(super) fn copy(
        &mut self,
        live: &Live,
        tab: usize,
        cell: u8,
    ) -> Result<Option<details::Item>> {
        // Clipboard managers may republish CF_UNICODETEXT in another
        // process. Confirm such a result with a fresh copy of this cell.
        let mut candidate = None;
        for _ in 0..3 {
            live.check()?;
            if !self.sync_echo() {
                return Ok(None);
            }
            live.check()?;
            let Some((item, from_game)) = self.read_copy(live, tab, cell)? else {
                return Ok(None);
            };
            if accept(from_game, candidate.as_deref(), &item.raw) {
                return Ok(Some(item));
            }
            candidate = Some(item.raw);
            live.wait(35)?;
        }
        Ok(None)
    }
    // A delayed echo from the preceding slot is a new baseline, never
    // evidence for the current slot. Leave unrelated clipboard data alone.
    fn sync_echo(&mut self) -> bool {
        for _ in 0..6 {
            if seq() == self.expected {
                return true;
            }
            if let Some(lock) = Lock::open(self.host) {
                if self
                    .last_item
                    .as_deref()
                    .is_some_and(|last| lock.text().as_deref() == Some(last))
                {
                    self.expected = seq();
                    return true;
                }
            }
            sleep(Duration::from_millis(8));
        }
        // The clipboard changed outside the current copy. Preserve that
        // newer content for restoration instead of restoring an older one.
        // If it cannot be backed up, skip the slot without sending Ctrl+C.
        let Ok(next) = Self::start() else {
            return false;
        };
        self.changed = false;
        *self = next;
        true
    }
    fn read_copy(
        &mut self,
        live: &Live,
        tab: usize,
        cell: u8,
    ) -> Result<Option<(details::Item, bool)>> {
        if seq() != self.expected {
            return Ok(None);
        }
        let key = |vk, flags| INPUT {
            r#type: INPUT_KEYBOARD,
            Anonymous: INPUT_0 {
                ki: KEYBDINPUT {
                    wVk: vk,
                    wScan: 0,
                    dwFlags: flags,
                    time: 0,
                    dwExtraInfo: 0,
                },
            },
        };
        let keys = [
            key(VK_CONTROL, 0),
            key(VK_C, 0),
            key(VK_C, KEYEVENTF_KEYUP),
            key(VK_CONTROL, KEYEVENTF_KEYUP),
        ];
        unsafe {
            if WindowFromPoint(cursor()?) != live.w {
                return Ok(None);
            }
            ensure!(!held(VK_C), "Затиснута C");
            let n = SendInput(4, keys.as_ptr(), size_of::<INPUT>() as i32);
            if n > 0 && n < 4 {
                SendInput(2, keys[2..].as_ptr(), size_of::<INPUT>() as i32);
            }
            ensure!(n == 4, "Не вдалося скопіювати предмет.");
        }
        for _ in 0..30 {
            sleep(Duration::from_millis(8));
            if foreground() != Some(live.w) {
                bail!("Фокус змінився")
            }
            if self.expected == seq() {
                continue;
            }
            let Some(lock) = Lock::open(self.host) else {
                continue;
            };
            let owner = unsafe { GetClipboardOwner() };
            let from_game = if !owner.is_null() {
                let (mut pid, mut other) = (0, 0);
                unsafe {
                    GetWindowThreadProcessId(owner, &mut other);
                    GetWindowThreadProcessId(live.w, &mut pid);
                }
                pid != 0 && other == pid
            } else {
                false
            };
            let Some(raw) = lock.text() else {
                continue;
            };
            let Some(item) = details::Item::parse(tab, cell, &raw) else {
                if from_game && (raw.starts_with("Item Class: ") || raw.starts_with("Rarity: ")) {
                    self.expected = seq();
                    self.changed = true;
                    self.last_item = Some(raw);
                    return Ok(None);
                }
                continue;
            };
            self.expected = seq();
            self.changed = true;
            self.last_item = Some(raw);
            return Ok(Some((item, from_game)));
        }
        // Never parse a late write for a different slot. The caller will
        // retry here before moving on and again before leaving the tab.
        Ok(None)
    }
}
fn accept(from_game: bool, previous: Option<&str>, current: &str) -> bool {
    from_game || previous == Some(current)
}
#[cfg(test)]
#[test]
fn clipboard_proxy_requires_confirmation() {
    assert!(accept(true, None, "A"));
    assert!(!accept(false, None, "A"));
    assert!(!accept(false, Some("B"), "A"));
    assert!(accept(false, Some("A"), "A"));
    assert!(details::Item::parse(0, 1, "arbitrary text").is_none());
}
impl Drop for Buffer {
    fn drop(&mut self) {
        if self.changed && self.expected != seq() {
            if let Some(lock) = Lock::open(self.host) {
                if self
                    .last_item
                    .as_deref()
                    .is_some_and(|s| lock.text().as_deref() == Some(s))
                {
                    self.expected = seq();
                }
            }
        }
        if self.changed && self.expected == seq() {
            for _ in 0..12 {
                if let Some(_g) = Lock::open(self.host) {
                    unsafe {
                        if seq() != self.expected || EmptyClipboard() == 0 {
                            break;
                        }
                        for (fmt, bytes) in &self.previous {
                            let h = GlobalAlloc(GMEM_MOVEABLE, bytes.len());
                            if h.is_null() {
                                continue;
                            }
                            let p = GlobalLock(h);
                            if !p.is_null() {
                                std::ptr::copy_nonoverlapping(
                                    bytes.as_ptr(),
                                    p.cast(),
                                    bytes.len(),
                                );
                                GlobalUnlock(h);
                                if !SetClipboardData(*fmt, h).is_null() {
                                    continue;
                                }
                            }
                            GlobalFree(h);
                        }
                    }
                    break;
                }
                sleep(Duration::from_millis(10));
            }
        }
        unsafe {
            DestroyWindow(self.host);
        }
    }
}
