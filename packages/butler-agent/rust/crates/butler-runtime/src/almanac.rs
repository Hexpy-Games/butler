//! Bundled place and holiday data, read on demand.
pub mod holidays;
pub mod places;
pub use holidays::on;
pub use places::{Place, PlaceLabel, find, for_zone, search};

use std::io::{self, BufRead, BufReader};

fn lines(bytes: &[u8]) -> impl Iterator<Item = io::Result<String>> + '_ {
    BufReader::new(flate2::read::GzDecoder::new(bytes)).lines()
}

fn invalid_data() -> io::Error {
    io::Error::new(io::ErrorKind::InvalidData, "Invalid bundled almanac row")
}

fn iso2(code: &str) -> bool {
    code.len() == 2 && code.bytes().all(|byte| byte.is_ascii_uppercase())
}
