"""Refresh the compiled PoE 2 Currency Exchange gold table with Python 3.10+.

Run from the workspace: python scripts/update_exchange_gold.py
Review the diff and rebuild poe-wealth. The app reads fees offline.
"""

import argparse
import datetime
import html
from pathlib import Path
import re
from urllib.request import Request, urlopen

URL = "https://poe2db.tw/us/Currency_Exchange"
SRC = Path(__file__).resolve().parents[1] / "crates/poe-backend/src"
NAMES = SRC / "poe2_screenshot/four_tabs/win/runes/exchange.tsv"
OUT = SRC / "exchange_routes/gold.tsv"

# These are alternate IDs with the same display name as a listed currency.
# Only the active IDs appear in the 1.0 Conquerors of Wraeclast market digest.
SKIP = {
    "Currency/ConquerorsReforgeWeaponLowQuest",
    "Expedition/ExpeditionLogbook",
    "Gems/SkillGemUncutQuest1",
    "Pinnacle/PinnacleKey1",
    "Pinnacle/PinnacleKey2",
    "Pinnacle/PinnacleKey3",
}


def parse_fees(page: str) -> dict[str, int]:
    fees = {}
    for raw, digits in re.findall(
        r"<a\b[^>]*>([^<>]+)</a>\s*<span>([0-9]+)</span>", page
    ):
        name, fee = html.unescape(raw).strip(), int(digits)
        if fee <= 0 or fees.setdefault(name, fee) != fee:
            raise ValueError(f"Ambiguous or invalid fee for {name}")
    return fees


def main() -> None:
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("--html", type=Path, help="Read a saved English PoE2DB page offline")
    args = parser.parse_args()
    if args.html:
        page = args.html.read_text(encoding="utf-8")
    else:
        agent = "PoE-Wealth/1.3.11 (manual PoE 2 Currency Exchange fee table refresh)"
        request = Request(URL, headers={"User-Agent": agent})
        with urlopen(request, timeout=20) as response:
            page = response.read(8 * 1024 * 1024).decode("utf-8")

    fees = parse_fees(page)
    names = {}
    for line in NAMES.read_text(encoding="utf-8").splitlines():
        if line.startswith("#") or not line:
            continue
        item_id, name = line.split("\t")
        if item_id in SKIP:
            continue
        if name in names or item_id in names.values():
            raise ValueError(f"Resolve duplicate F7 mapping for {name} ({item_id})")
        names[name] = item_id

    rows = sorted((item_id, fees[name]) for name, item_id in names.items() if name in fees)
    required = {"Divine Orb", "Exalted Orb", "Chaos Orb"}
    if len(rows) < 0.95 * len(names) or not required <= (names.keys() & fees.keys()):
        raise ValueError("Unexpected source format or low coverage, keeping existing table")
    date = datetime.datetime.now(datetime.timezone.utc).date()
    lines = [
        f"# PoE 2 Currency Exchange gold per requested unit. Source: {URL}",
        f"# Generated {date} UTC with scripts/update_exchange_gold.py using F7 IDs.",
        *(f"{item_id}\t{fee}" for item_id, fee in rows),
    ]
    OUT.write_text("\n".join(lines) + "\n", encoding="utf-8", newline="\n")
    print(f"Wrote {len(rows)} fees to {OUT}")
    print("Missing fees:", sorted(names.keys() - fees.keys()))


if __name__ == "__main__":
    main()
