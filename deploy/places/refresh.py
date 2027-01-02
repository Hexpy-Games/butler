# /// script
# requires-python = ">=3.11"
# dependencies = []
# ///
"""Refresh the bundled place data from the GeoNames dump, and the zone table from zone.tab.

--zones-only writes the zone table without downloading anything.
"""
import argparse
import gzip
import shutil
from io import TextIOWrapper
from pathlib import Path
from tempfile import TemporaryDirectory
from unicodedata import name as unicode_name
from urllib.request import urlopen
from zipfile import ZipFile

BASE = "https://download.geonames.org/export/dump/"
DATA = Path(__file__).resolve().parents[2] / "packages/butler-agent/rust/crates/butler-runtime/data"
OUTPUT = DATA / "places.tsv.gz"
ZONES = DATA / "zones.tsv"
ZONE_TAB = Path("/usr/share/zoneinfo/zone.tab")
EXCLUDED_FEATURES = {"PPLX", "PPLH", "PPLQ", "PPLW"}
# CLDR unitPreferences, temperature category, weather usage.
FAHRENHEIT = {"BS", "BZ", "KY", "PR", "PW", "US"}


def zip_rows(directory, filename):
    with ZipFile(directory / f"{filename}.zip") as archive:
        with TextIOWrapper(archive.open(f"{filename}.txt"), encoding="utf-8") as source:
            for line in source:
                yield line.rstrip("\r\n").split("\t")


def text_rows(path):
    with path.open(encoding="utf-8") as source:
        for line in source:
            if line.strip() and not line.startswith("#"):
                yield line.rstrip("\r\n").split("\t")


def alternate_names(directory, ids, cities):
    names = {}
    city_names = {}
    for row in zip_rows(directory, "alternateNamesV2"):
        _, ident, language, name, preferred, short, colloquial, historic = row[:8]
        if ident not in ids or language not in {"ko", "en"} or colloquial or historic:
            continue
        if language == "ko" and not any(unicode_name(char, "").startswith("HANGUL ") for char in name):
            continue
        key = (ident, language)
        if name and ident in cities:
            city_names.setdefault(key, []).append(name)
        if name and (preferred or not short):
            prior = names.get(key)
            if prior is None or (preferred and not prior[0]):
                names[key] = (preferred, name)
    selected = {key: name for key, (_, name) in names.items()}
    for key, candidates in city_names.items():
        ident, language = key
        name = selected.get(key, cities[ident] if language == "en" else "")
        if name:
            selected[key] = min((candidate for candidate in candidates if name.startswith(candidate)),
                                key=len, default=name)
    return selected


def rows(directory):
    countries = sorted((r[0], r[4], r[16]) for r in text_rows(directory / "countryInfo.txt"))
    regions = sorted((r[0], r[2], r[3]) for r in text_rows(directory / "admin1CodesASCII.txt"))
    cities = sorted(
        (r for r in zip_rows(directory, "cities15000") if r[7] not in EXCLUDED_FEATURES),
        key=lambda r: (-int(r[14]), int(r[0])),
    )
    city_defaults = {r[0]: r[2] for r in cities}
    names = alternate_names(directory, {r[2] for r in countries + regions} | city_defaults.keys(), city_defaults)
    for code, name, ident in countries:
        yield ("C", code, names.get((ident, "en"), name), names.get((ident, "ko"), ""),
               "f" if code in FAHRENHEIT else "c")
    for code, name, ident in regions:
        yield ("R", code, names.get((ident, "en"), name), names.get((ident, "ko"), ""))
    for r in cities:
        ident = r[0]
        yield ("P", ident, r[8], r[10], f"{float(r[4]):.2f}", f"{float(r[5]):.2f}", r[1],
               names.get((ident, "en"), r[2]), names.get((ident, "ko"), ""))


def zones(zone_tab):
    """One `CC<TAB>Zone` line per zone.tab row, sorted by zone."""
    rows = [(r[0], r[2]) for r in text_rows(zone_tab) if not r[0].startswith("#") and len(r) > 2]
    lines = [f"{country}\t{zone}\n" for country, zone in sorted(rows, key=lambda r: r[1])]
    ZONES.write_text("".join(lines), encoding="utf-8", newline="\n")
    print(f"{len(lines)} zones")


def places():
    with TemporaryDirectory() as temporary:
        directory = Path(temporary)
        for filename in ("cities15000.zip", "admin1CodesASCII.txt", "countryInfo.txt", "alternateNamesV2.zip"):
            with urlopen(BASE + filename, timeout=120) as source, (directory / filename).open("wb") as target:
                shutil.copyfileobj(source, target)
        with OUTPUT.open("wb") as target, gzip.GzipFile(filename="", fileobj=target, mode="wb", mtime=0) as output:
            count = 0
            for count, row in enumerate(rows(directory), 1):
                output.write(("\t".join(row) + "\n").encode())
    print(f"{count} rows, {OUTPUT.stat().st_size} bytes")


def main():
    parser = argparse.ArgumentParser()
    parser.add_argument("--zone-tab", type=Path, default=ZONE_TAB)
    parser.add_argument("--zones-only", action="store_true")
    arguments = parser.parse_args()
    zones(arguments.zone_tab)
    if not arguments.zones_only:
        places()


if __name__ == "__main__":
    main()
