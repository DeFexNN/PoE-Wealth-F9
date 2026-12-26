# PoE Wealth F9 і порт на Linux

Гілка `f9-running` містить вихідний код PoE Wealth v1.3.11 з локальними змінами для сканування сховку на F9, підказки Merchant на F8 та сканування Alva на F7. Ліцензія [MIT](../LICENSE) і кредит оригінальному автору збережені. Вихідна версія походить із [dwea0935/PoE-Wealth](https://github.com/dwea0935/PoE-Wealth/tree/v1.3.11).

Цю гілку відновлено зі збереженого патча після встановлення збірки від 02:21. Точна копія запущеного EXE доступна в [релізі](https://github.com/DeFexNN/PoE-Wealth-F9/releases/tag/f9-windows-20261226). Побітову відповідність повторної збірки з цього патча не перевірено. Гілка `f9` містить пізніші локальні правки.

Базова програма має підтримку Linux і звичайного імпорту скриншотів. Автоматичний F9 у цій версії запускається під Windows.

| Файл | Що в ньому |
| --- | --- |
| [four_tabs.rs](../crates/poe-backend/src/poe2_screenshot/four_tabs.rs) | Порядок обходу вкладок, перевірка кадрів, модель серії й повторне відтворення зі скриншотів |
| [four_tabs/win.rs](../crates/poe-backend/src/poe2_screenshot/four_tabs/win.rs) | Windows-реалізація хоткею, пошуку вікна, захоплення кадру та перемикання вкладок |
| [win/clip.rs](../crates/poe-backend/src/poe2_screenshot/four_tabs/win/clip.rs) | Читання підказок предметів через буфер обміну |
| [platform_io.rs](../crates/poe-backend/src/poe2_screenshot/platform_io.rs) | Наявне платформне захоплення області, зокрема через Linux desktop portal |
| [poe2_screenshot/mod.rs](../crates/poe-backend/src/poe2_screenshot/mod.rs) | Увімкнення модуля F9 лише під Windows |
| [win/runes/](../crates/poe-backend/src/poe2_screenshot/four_tabs/win/runes) | Окремі інтеграції Windows для OCR, F7, F8 та ігрових підказок |

Для порту можна спочатку відокремити логіку F9 від `win` і перевірити її на послідовності скриншотів. Після цього під’єднати захоплення вікна, глобальний хоткей, перемикання вкладок і буфер обміну для цільового середовища X11 або Wayland. Поточне калібрування очікує англійський клієнт, 1920×1080 і чотири вкладки Normal 12×12.

Вимоги до середовища дивись у [README](../README.md#linux). Команди з кореня репозиторію для перевірки базової збірки на Linux:

```sh
cargo build --locked --release -p poe-wealth
cargo test --locked --lib -p poe-backend
```

Для тестів, що потребують реальних кадрів, використовуй власні скриншоти. Профіль гравця, кеші, бази, локальні скриншоти відсутні у вихідному коді.
