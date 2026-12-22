//! numpy's sum, bit for bit: the order it adds floats in decides the last bit of a weight or of a week's volume.

/// np.sum of values lying next to each other.
pub(crate) fn sum(values: &[f64]) -> f64 {
    0.0 + pairwise(values)
}

/// numpy's pairwise sum of values: from -0.0 one by one below 8 of them; up to 128, eight running sums over blocks of
/// 8, combined in pairs, then the rest one by one; more are halved at a multiple of 8.
pub(crate) fn pairwise(values: &[f64]) -> f64 {
    let n = values.len();
    if n < 8 {
        return values.iter().fold(-0.0, |total, &v| total + v);
    }
    if n > 128 {
        let (first, second) = values.split_at(n / 2 - n / 2 % 8);
        return pairwise(first) + pairwise(second);
    }
    let whole = n - n % 8;
    let mut r: [f64; 8] = values[..8].try_into().expect("eight values");
    for block in values[8..whole].as_chunks::<8>().0 {
        for (total, &v) in r.iter_mut().zip(block) {
            *total += v;
        }
    }
    let head = ((r[0] + r[1]) + (r[2] + r[3])) + ((r[4] + r[5]) + (r[6] + r[7]));
    values[whole..].iter().fold(head, |total, &v| total + v)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// np.sum for every length up to 40, around each multiple where the halving changes and at the size of a market
    /// (tools/diff/section_fixtures.py, SUM_LENGTHS), on values no order adds exactly.
    #[test]
    fn a_sum_is_numpy_s_bit_for_bit() {
        let path = concat!(env!("CARGO_MANIFEST_DIR"), "/tests/section-fixtures/sums.json");
        let text = std::fs::read_to_string(path)
            .expect("the section fixture: generate it with `uv run python -m tools.fixtures section`");
        let cases: Vec<(Vec<u64>, u64)> = serde_json::from_str(&text).unwrap();
        for (values, python) in &cases {
            let values: Vec<f64> = values.iter().map(|&bits| f64::from_bits(bits)).collect();
            let (found, python) = (sum(&values), f64::from_bits(*python));
            assert_eq!(found.to_bits(), python.to_bits(), "{} values", values.len());
        }
        assert!(
            cases.iter().any(|(values, _)| values.len() > 5_000),
            "a market's stocks"
        );
    }
}
