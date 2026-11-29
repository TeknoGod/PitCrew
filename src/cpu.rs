//! Rough CPU generation detection from the marketing name. Returns None when unsure.

pub fn intel_gen(name: &str) -> Option<u32> {
    let n = name.to_lowercase();
    if n.contains("core(tm) ultra") || n.contains("core ultra") { return Some(15); }
    for p in ["i3-", "i5-", "i7-", "i9-"] {
        if let Some(pos) = n.find(p) {
            let digits: String = n[pos + 3..].chars().take_while(|c| c.is_ascii_digit()).collect();
            return match digits.len() {
                3 => Some(1),
                4 => digits[..1].parse().ok(),
                5 => digits[..2].parse().ok(),
                _ => None,
            };
        }
    }
    None
}

/// Ryzen "series" = first digit of the 4-digit model (1000..9000).
pub fn ryzen_series(name: &str) -> Option<u32> {
    let n = name.to_lowercase();
    let pos = n.find("ryzen")?;
    for tok in n[pos..].split_whitespace() {
        let digits: String = tok.chars().take_while(|c| c.is_ascii_digit()).collect();
        if digits.len() == 4 { return digits[..1].parse().ok(); }
    }
    None
}

/// Intel 12th gen+ uses P/E-core hybrid designs, where Windows 11's scheduler support matters.
pub fn is_intel_hybrid(name: &str) -> bool { intel_gen(name).map_or(false, |g| g >= 12) }

/// CPUs old enough that they are slow-ish and not officially supported by Windows 11.
pub fn is_old_cpu(name: &str) -> bool {
    intel_gen(name).map_or(false, |g| g <= 7) || ryzen_series(name).map_or(false, |s| s <= 2)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn gens() {
        assert_eq!(intel_gen("Intel(R) Core(TM) i7-8700K CPU @ 3.70GHz"), Some(8));
        assert_eq!(intel_gen("12th Gen Intel(R) Core(TM) i5-12400"), Some(12));
        assert_eq!(intel_gen("Intel(R) Core(TM) i7-4790 CPU"), Some(4));
        assert_eq!(intel_gen("Intel(R) Core(TM) i7-13700K"), Some(13));
        assert_eq!(intel_gen("Intel(R) Core(TM) Ultra 7 155H"), Some(15));
        assert_eq!(ryzen_series("AMD Ryzen 5 3600 6-Core Processor"), Some(3));
        assert_eq!(ryzen_series("AMD Ryzen 7 5800X3D 8-Core"), Some(5));
        assert_eq!(ryzen_series("AMD Ryzen 9 7950X 16-Core"), Some(7));
        assert!(is_old_cpu("Intel(R) Core(TM) i5-7400 CPU @ 3.00GHz"));
        assert!(!is_old_cpu("AMD Ryzen 5 5600"));
    }
}
