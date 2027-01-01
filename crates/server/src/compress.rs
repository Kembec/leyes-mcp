//! Compression of what leaves over HTTP: where the server runs, bytes out are what is paid for.

use std::io::{self, Write};

use flate2::write::GzEncoder;
use flate2::Compression;

/// A body up to this size fits in a network packet anyway.
pub const MOST_PLAIN: usize = 1024;

/// Whether `Accept-Encoding` names gzip and does not refuse it with a weight of zero.
pub fn accepts_gzip(accepted: &str) -> bool {
    accepted.split(',').any(|item| {
        let mut parts = item.split(';').map(str::trim);
        let named = parts.next().is_some_and(|name| name.eq_ignore_ascii_case("gzip"));
        let weight = parts.find_map(|p| p.strip_prefix("q=")).and_then(|q| q.parse::<f32>().ok());
        named && weight != Some(0.0)
    })
}

pub fn gzip(body: &[u8]) -> io::Result<Vec<u8>> {
    let mut encoder = GzEncoder::new(Vec::with_capacity(body.len() / 2), Compression::default());
    encoder.write_all(body)?;
    encoder.finish()
}

#[cfg(test)]
mod tests {
    use super::accepts_gzip;

    #[test]
    fn reads_the_accepted_encodings() {
        for yes in ["gzip", "br, gzip", "GZIP;q=0.5, br", "deflate,gzip;q=1.0"] {
            assert!(accepts_gzip(yes), "{yes}");
        }
        for no in ["", "br", "identity", "gzip;q=0", "gzip; q=0.000, br", "xgzip"] {
            assert!(!accepts_gzip(no), "{no}");
        }
    }
}
