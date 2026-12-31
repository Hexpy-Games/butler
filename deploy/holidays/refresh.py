# /// script
# requires-python = ">=3.11"
# dependencies = ["holidays==0.111"]
# ///
"""Refresh the bundled countrywide holidays."""
import gzip
import os
from datetime import date
from pathlib import Path

from holidays import OPTIONAL, PUBLIC, UNOFFICIAL, country_holidays, list_supported_countries
from holidays.constants import HOLIDAY_NAME_DELIMITER

OUTPUT = Path(__file__).resolve().parents[2] / "packages/butler-agent/rust/crates/butler-runtime/data/holidays.tsv.gz"


def calendar(entity, years, category, language):
    # Keep generation order to align localized names on dates with multiple holidays.
    # The package's date values sort names alphabetically in each language.
    inserted = {}

    class OrderedCalendar(entity):
        def __setitem__(self, day, name):
            super().__setitem__(day, name)
            inserted.setdefault(day, []).extend(name.split(HOLIDAY_NAME_DELIMITER))

    holidays = OrderedCalendar(years=years, categories=category, language=language, expand=False)
    return {
        day: [name for name in dict.fromkeys(inserted[day]) if name in holidays.get_list(day)]
        for day in holidays
    }


def country_rows(code, years):
    country = country_holidays(code, language="und")
    languages = country.supported_languages
    en = next((lang for lang in sorted(languages) if lang.startswith("en_")), None)
    en = "en_US" if "en_US" in languages else en
    ko = "ko" if "ko" in languages else None
    rows = {}
    for category in (PUBLIC, UNOFFICIAL, OPTIONAL):
        if category not in country.supported_categories:
            continue
        args = (type(country), years, category)
        native = calendar(*args, country.default_language or "und")
        english = calendar(*args, en) if en else {}
        korean = calendar(*args, ko) if ko else {}
        for day, names in native.items():
            for name, en_name, ko_name in zip(
                names, english.get(day, [""] * len(names)), korean.get(day, [""] * len(names)), strict=True
            ):
                rows.setdefault((day, name), ("public" if category == PUBLIC else "observance", en_name, ko_name))
    for (day, name), (category, en_name, ko_name) in sorted(rows.items()):
        yield (code, day.isoformat(), category, name, en_name, ko_name)


def main():
    # Keep the upstream fallback for calendars without a default language unlocalized.
    os.environ["LANGUAGE"] = "C"
    year = date.today().year
    years = range(year, year + 3)
    with OUTPUT.open("wb") as target, gzip.GzipFile(filename="", fileobj=target, mode="wb", mtime=0) as output:
        count = 0
        for code in sorted(list_supported_countries(include_aliases=False)):
            for row in country_rows(code, years):
                output.write(("\t".join(row) + "\n").encode())
                count += 1
    print(f"{count} rows, {OUTPUT.stat().st_size} bytes")


if __name__ == "__main__":
    main()
