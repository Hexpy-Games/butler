use std::io;

use chrono::NaiveDate;

use super::{invalid_data, iso2, lines};

const DATA: &[u8] = include_bytes!("../../data/holidays.tsv.gz");

pub struct Holiday {
    pub public: bool,
    pub native: String,
    pub en: Option<String>,
    pub ko: Option<String>,
}

pub fn on(country: &str, date: NaiveDate) -> io::Result<Vec<Holiday>> {
    let mut holidays = Vec::new();
    for line in lines(DATA) {
        let line = line?;
        let fields = line.split('\t').collect::<Vec<_>>();
        let [code, day, kind @ ("public" | "observance"), native, en, ko] = fields.as_slice()
        else {
            return Err(invalid_data());
        };
        if !iso2(code) || day.len() != 10 || native.is_empty() {
            return Err(invalid_data());
        }
        let day = NaiveDate::parse_from_str(day, "%Y-%m-%d").map_err(|_| invalid_data())?;
        if (*code, day) > (country, date) {
            break;
        }
        if (*code, day) == (country, date) {
            holidays.push(Holiday {
                public: *kind == "public",
                native: (*native).to_owned(),
                en: (!en.is_empty()).then(|| (*en).to_owned()),
                ko: (!ko.is_empty()).then(|| (*ko).to_owned()),
            });
        }
    }
    holidays.sort_by_key(|holiday| !holiday.public);
    Ok(holidays)
}
