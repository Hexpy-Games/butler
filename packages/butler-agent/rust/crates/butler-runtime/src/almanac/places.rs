use std::collections::HashMap;
use std::io;

use butler_platform::time_zone::baseline_zones;
use unicode_normalization::UnicodeNormalization;

use super::{invalid_data, iso2, lines};

const DATA: &[u8] = include_bytes!("../../data/places.tsv.gz");
/// `CC<TAB>Zone` lines from the zone database's zone.tab, sorted by zone.
const ZONES: &str = include_str!("../../data/zones.tsv");

pub struct Place {
    pub id: String,
    pub country: String,
    pub lat: f64,
    pub lon: f64,
    pub fahrenheit: bool,
    pub en: PlaceLabel,
    pub ko: PlaceLabel,
}

pub struct PlaceLabel {
    pub name: String,
    pub region: String,
    pub country: String,
}

enum Rank {
    Prefix,
    Substring,
}

/// `rank` is given a place's country code, id and native, English and Korean names.
fn scan(
    limit: usize,
    rank: impl Fn(&str, &str, [&str; 3]) -> Option<Rank>,
) -> io::Result<Vec<Place>> {
    let mut prefixes = Vec::new();
    let mut substrings = Vec::new();
    let mut countries = HashMap::new();
    let mut regions = HashMap::new();
    for line in lines(DATA) {
        let line = line?;
        let fields = line.split('\t').collect::<Vec<_>>();
        match fields.as_slice() {
            ["C", code, en, ko, unit @ ("c" | "f")] if iso2(code) && !en.is_empty() => {
                countries.insert((*code).to_owned(), (bilingual(en, ko), *unit == "f"));
            }
            ["R", code, en, ko]
                if code
                    .split_once('.')
                    .is_some_and(|(country, admin)| iso2(country) && !admin.is_empty())
                    && !en.is_empty() =>
            {
                regions.insert((*code).to_owned(), bilingual(en, ko));
            }
            ["P", id, code, admin, lat, lon, native, en, ko]
                if !id.is_empty()
                    && id.bytes().all(|byte| byte.is_ascii_digit())
                    && !native.is_empty()
                    && !en.is_empty() =>
            {
                let (country, fahrenheit) = countries.get(*code).ok_or_else(invalid_data)?;
                let lat = coordinate(lat, 90.0)?;
                let lon = coordinate(lon, 180.0)?;
                let output = match rank(code, id, [native, en, ko]) {
                    Some(Rank::Prefix) => &mut prefixes,
                    Some(Rank::Substring) if substrings.len() < limit => &mut substrings,
                    _ => continue,
                };
                let region = regions.get(&format!("{code}.{admin}"));
                let names = bilingual(en, ko);
                output.push(Place {
                    id: (*id).to_owned(),
                    country: (*code).to_owned(),
                    lat,
                    lon,
                    fahrenheit: *fahrenheit,
                    en: label(&names, region, country, 0),
                    ko: label(&names, region, country, 1),
                });
                if prefixes.len() == limit {
                    return Ok(prefixes);
                }
            }
            _ => return Err(invalid_data()),
        }
    }
    prefixes.extend(substrings.into_iter().take(limit - prefixes.len()));
    Ok(prefixes)
}

fn coordinate(value: &str, bound: f64) -> io::Result<f64> {
    value
        .parse::<f64>()
        .ok()
        .filter(|number| (-bound..=bound).contains(number))
        .ok_or_else(invalid_data)
}

fn bilingual(en: &str, ko: &str) -> [String; 2] {
    [
        en.to_owned(),
        if ko.is_empty() { en } else { ko }.to_owned(),
    ]
}

fn label(
    name: &[String; 2],
    region: Option<&[String; 2]>,
    country: &[String; 2],
    language: usize,
) -> PlaceLabel {
    PlaceLabel {
        name: name[language].clone(),
        region: region
            .map(|names| names[language].clone())
            .unwrap_or_default(),
        country: country[language].clone(),
    }
}

fn compact(value: &str) -> String {
    value.chars().filter(|c| !c.is_whitespace()).collect()
}

pub fn search(query: &str, limit: usize) -> io::Result<Vec<Place>> {
    let query = query.trim().to_lowercase();
    if query.is_empty() || limit == 0 {
        return Ok(Vec::new());
    }
    let compact_query = compact(&query);
    scan(limit, |_, _, names| {
        let mut substring = false;
        for name in names {
            let name = name.to_lowercase();
            let compact_name = compact(&name);
            if name.starts_with(&query) || compact_name.starts_with(&compact_query) {
                return Some(Rank::Prefix);
            }
            substring |= name.contains(&query) || compact_name.contains(&compact_query);
        }
        substring.then_some(Rank::Substring)
    })
}

pub fn find(id: &str) -> io::Result<Option<Place>> {
    Ok(scan(1, |_, candidate, _| {
        (candidate == id).then_some(Rank::Prefix)
    })?
    .pop())
}

/// The city the IANA `zone` is named after, when the zone's country has a
/// city of that name (the most populous one, as the places are sorted).
pub fn for_zone(zone: &str) -> io::Result<Option<Place>> {
    let Some((country, zone)) = zone_row(zone)? else {
        return Ok(None);
    };
    let city = fold(zone.rsplit('/').next().unwrap_or(zone));
    Ok(scan(1, |code, _, [native, en, _]| {
        (code == country && (fold(native) == city || fold(en) == city)).then_some(Rank::Prefix)
    })?
    .pop())
}

/// The country and name of the zone.tab row for `zone`: the row of that name,
/// else the only row that is the same zone under another name.
fn zone_row(zone: &str) -> io::Result<Option<(&'static str, &'static str)>> {
    let rows = ZONES
        .lines()
        .map(|line| {
            line.split_once('\t')
                .filter(|(country, name)| iso2(country) && !name.is_empty())
                .ok_or_else(invalid_data)
        })
        .collect::<io::Result<Vec<_>>>()?;
    if let Some(row) = rows.iter().find(|(_, name)| *name == zone) {
        return Ok(Some(*row));
    }
    let canonical = baseline_zones()?
        .into_iter()
        .map(|entry| (entry.name, entry.canonical))
        .collect::<HashMap<_, _>>();
    let Some(wanted) = canonical.get(zone) else {
        return Ok(None);
    };
    let mut same = rows
        .into_iter()
        .filter(|(_, name)| canonical.get(name) == Some(wanted));
    Ok(match (same.next(), same.next()) {
        (Some(row), None) => Some(row),
        _ => None,
    })
}

/// A name's letters and digits, decomposed and in lower case.
fn fold(name: &str) -> String {
    name.nfd()
        .flat_map(char::to_lowercase)
        .filter(|c| c.is_alphanumeric())
        .collect()
}
