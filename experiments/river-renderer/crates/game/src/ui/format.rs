//! Zahlen in deutscher Schreibweise.

/// Ganze Jahre mit Tausenderpunkten, abgerundet wie Godots `_fmt(int(…))`.
pub fn years(year: f64) -> String {
    let digits = format!("{}", year.max(0.0) as u64);
    let mut out = String::new();
    for (k, c) in digits.chars().enumerate() {
        if k > 0 && (digits.len() - k).is_multiple_of(3) {
            out.push('.');
        }
        out.push(c);
    }
    out
}

pub fn decimal(value: f32, places: usize) -> String {
    format!("{value:.places$}").replace('.', ",")
}

/// Pinselradius: ab 3 ganze Zahlen, darunter eine Nachkommastelle.
pub fn radius(value: f32) -> String {
    decimal(value, if value < 2.95 { 1 } else { 0 })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn numbers_read_german() {
        assert_eq!([0.0, 999.9, 1000.0, 1_234_567.0].map(years), ["0", "999", "1.000", "1.234.567"]);
        assert_eq!((decimal(1.25, 2), radius(0.6), radius(12.0)), ("1,25".into(), "0,6".into(), "12".into()));
    }
}
