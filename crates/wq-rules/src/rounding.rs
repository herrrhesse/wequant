//! Exact half-up rounding, the exchanges' rule for limit prices and fees.

/// numerator / denominator rounded half up (denominator > 0). Floor division, as Python's // and polars' do, so a
/// negative numerator rounds as the Python version rounds it.
pub fn round_half_up(numerator: i128, denominator: i128) -> i128 {
    (2 * numerator + denominator).div_euclid(2 * denominator)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_half_rounds_up_and_less_than_a_half_down() {
        assert_eq!(round_half_up(5, 2), 3);
        assert_eq!(round_half_up(7, 2), 4);
        assert_eq!(round_half_up(149, 100), 1);
        assert_eq!(round_half_up(150, 100), 2);
    }

    #[test]
    fn a_negative_half_rounds_towards_plus_infinity() {
        assert_eq!(round_half_up(-5, 2), -2);
        assert_eq!(round_half_up(-7, 2), -3);
    }
}
