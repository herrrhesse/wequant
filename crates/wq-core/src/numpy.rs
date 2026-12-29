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

    /// Every value counts once whatever the length: whole numbers add up without rounding.
    #[test]
    fn a_sum_leaves_no_value_out() {
        for n in (0..=300).chain([5_000]) {
            let values: Vec<f64> = (1..=n).map(f64::from).collect();
            assert_eq!(sum(&values), f64::from(n * (n + 1) / 2), "{n} values");
        }
    }
}
