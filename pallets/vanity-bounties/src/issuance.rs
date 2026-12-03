//! Monetary rules for the Vanite testnet. All ledger amounts are atomic units.
pub const DECIMALS: u8 = 8;
pub const COIN: u64 = 10u64.pow(DECIMALS as u32);
pub const INITIAL_SUBSIDY: u64 = 50 * COIN;
pub const HALVING_INTERVAL: u64 = 2_100_000;
pub const SUPPLY_CEILING: u64 = 210_000_000 * COIN;

pub const fn subsidy(height: u64) -> u64 {
    if height == 0 {
        return 0;
    }
    let era = (height - 1) / HALVING_INTERVAL;
    if era >= u64::BITS as u64 {
        return 0;
    }
    INITIAL_SUBSIDY >> era
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn all_eras_match_integer_halving_and_the_lifetime_supply() {
        assert_eq!(subsidy(0), 0);
        let mut total = 0;
        let mut expected = 5_000_000_000;
        for era in 0..33 {
            let first = 1 + era * HALVING_INTERVAL;
            let last = first + HALVING_INTERVAL - 1;
            assert_eq!(subsidy(first), expected);
            assert_eq!(subsidy(last), expected);
            total += expected * HALVING_INTERVAL;
            expected /= 2;
        }
        assert_eq!(total, 20_999_999_976_900_000);
        assert_eq!(SUPPLY_CEILING - total, 23_100_000);
        assert_eq!(subsidy(69_300_000), 1);
        assert_eq!(subsidy(69_300_001), 0);
        assert_eq!(subsidy(u64::MAX), 0);
    }
}
