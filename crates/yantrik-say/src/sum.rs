//! Plain sums, exactly (#1987): decimals as whole numbers with a scale, so that `0.1 + 0.2` is `0.3` and an answer
//! that is not exact is no answer. No functions, no units, no currency.

/// A decimal number as `m / 10^s`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Dec {
    m: i128,
    s: u32,
}

/// The most digits a number said may have: a sum of two of them cannot overflow.
const MAX_DIGITS: usize = 15;

impl Dec {
    /// `12`, `0.5`, `1200`: digits, one optional point with digits on both sides, no sign, no separators, no leading zero.
    pub fn parse(word: &str) -> Option<Dec> {
        let (whole, frac) = word.split_once('.').map_or((word, ""), |(w, f)| (w, f));
        let digits = |t: &str| !t.is_empty() && t.bytes().all(|b| b.is_ascii_digit());
        if !digits(whole) || (word.contains('.') && !digits(frac)) || word.matches('.').count() > 1
        {
            return None;
        }
        if whole.len() > 1 && whole.starts_with('0') || whole.len() + frac.len() > MAX_DIGITS {
            return None;
        }
        // Exactly three digits after the point: "1.200" is a thousand and two hundred as often as one and a fifth.
        if frac.len() == 3 {
            return None;
        }
        Some(Dec {
            m: format!("{whole}{frac}").parse().ok()?,
            s: frac.len() as u32,
        })
    }

    /// `18%`: a number and a percent sign.
    pub fn parse_percent(word: &str) -> Option<Dec> {
        Dec::parse(word.strip_suffix('%')?)
    }

    pub fn is_whole(&self) -> bool {
        self.s == 0
    }

    pub fn whole(&self) -> Option<i128> {
        (self.s == 0).then_some(self.m)
    }

    fn pow(n: u32) -> Option<i128> {
        10i128.checked_pow(n)
    }

    pub fn plus(self, o: Dec) -> Option<Dec> {
        let s = self.s.max(o.s);
        let a = self.m.checked_mul(Dec::pow(s - self.s)?)?;
        let b = o.m.checked_mul(Dec::pow(s - o.s)?)?;
        Some(Dec {
            m: a.checked_add(b)?,
            s,
        })
    }

    pub fn times(self, o: Dec) -> Option<Dec> {
        Some(Dec {
            m: self.m.checked_mul(o.m)?,
            s: self.s.checked_add(o.s)?,
        })
    }

    /// Only when the quotient has at most 12 decimals exactly. Never by zero.
    pub fn over(self, o: Dec) -> Option<Dec> {
        if o.m == 0 {
            return None;
        }
        let num = self.m.checked_mul(Dec::pow(o.s)?)?;
        let den = o.m.checked_mul(Dec::pow(self.s)?)?;
        (0..=12).find_map(|k| {
            let n = num.checked_mul(Dec::pow(k)?)?;
            (n % den == 0).then(|| Dec { m: n / den, s: k })
        })
    }

    /// `p` percent of `self`.
    pub fn percent_of(self, p: Dec) -> Option<Dec> {
        p.times(self)?.over(Dec { m: 100, s: 0 })
    }
}

impl std::fmt::Display for Dec {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        let (mut m, mut s) = (self.m, self.s);
        while s > 0 && m % 10 == 0 {
            m /= 10;
            s -= 1;
        }
        let digits = m.to_string();
        if s == 0 {
            return write!(f, "{digits}");
        }
        let padded = format!("{digits:0>width$}", width = s as usize + 1);
        let (w, fr) = padded.split_at(padded.len() - s as usize);
        write!(f, "{w}.{fr}")
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn d(s: &str) -> Dec {
        Dec::parse(s).unwrap()
    }

    #[test]
    fn decimals_are_exact() {
        assert_eq!(d("0.1").plus(d("0.2")).unwrap().to_string(), "0.3");
        assert_eq!(d("3").times(d("0.1")).unwrap().to_string(), "0.3");
        assert_eq!(d("7").over(d("2")).unwrap().to_string(), "3.5");
        assert_eq!(
            d("240")
                .percent_of(Dec::parse_percent("18%").unwrap())
                .unwrap()
                .to_string(),
            "43.2"
        );
        assert_eq!(d("2.5").times(d("2")).unwrap().to_string(), "5");
        assert_eq!(d("0.05").to_string(), "0.05");
    }

    #[test]
    fn what_is_not_exact_is_no_answer() {
        assert_eq!(d("10").over(d("3")), None);
        assert_eq!(d("10").over(d("0")), None);
        for no in [
            "1,200",
            "1e3",
            "0x10",
            "+5",
            "-5",
            ".5",
            "5.",
            "007",
            "1.2.3",
            "",
            "99999999999999999999",
        ] {
            assert_eq!(Dec::parse(no), None, "{no}");
        }
    }
}
