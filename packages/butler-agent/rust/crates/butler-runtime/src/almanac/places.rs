use std::collections::HashMap;
use std::io;

use super::{invalid_data, iso2, lines};

const DATA: &[u8] = include_bytes!("../../data/places.tsv.gz");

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

fn scan(limit: usize, rank: impl Fn(&str, [&str; 3]) -> Option<Rank>) -> io::Result<Vec<Place>> {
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
                let output = match rank(id, [native, en, ko]) {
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
    scan(limit, |_, names| {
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
    Ok(scan(1, |candidate, _| (candidate == id).then_some(Rank::Prefix))?.pop())
}
