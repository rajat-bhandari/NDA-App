//! Dates are always printed with the month in words, so nobody has to guess
//! whether 04/05 is April or May.

const MONTHS: [&str; 12] = [
    "January", "February", "March", "April", "May", "June", "July", "August", "September",
    "October", "November", "December",
];

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Date {
    pub year: i32,
    pub month: u32,
    pub day: u32,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum DateError {
    /// 04/05/2026: could be April or May.
    Ambiguous,
    Unreadable,
}

impl Date {
    pub fn new(year: i32, month: u32, day: u32) -> Option<Self> {
        let leap = (year % 4 == 0 && year % 100 != 0) || year % 400 == 0;
        let last = match month {
            1 | 3 | 5 | 7 | 8 | 10 | 12 => 31,
            4 | 6 | 9 | 11 => 30,
            2 => 28 + leap as u32,
            _ => return None,
        };
        ((2000..=2100).contains(&year) && (1..=last).contains(&day)).then_some(Self { year, month, day })
    }

    pub fn words(self) -> String {
        format!("{} {} {}", self.day, MONTHS[self.month as usize - 1], self.year)
    }

    pub fn iso(self) -> String {
        format!("{:04}-{:02}-{:02}", self.year, self.month, self.day)
    }

    pub fn parse(text: &str) -> Result<Self, DateError> {
        let lower = text.trim().to_lowercase();
        // Split into runs of digits and runs of letters.
        let mut parts: Vec<String> = Vec::new();
        let mut prev = ' ';
        for c in lower.chars() {
            let same = (c.is_ascii_digit() && prev.is_ascii_digit()) || (c.is_alphabetic() && prev.is_alphabetic());
            if c.is_ascii_digit() || c.is_alphabetic() {
                if same {
                    parts.last_mut().unwrap().push(c);
                } else {
                    parts.push(c.to_string());
                }
            } else if !matches!(c, ' ' | '/' | '-' | '.' | ',' | '\'' | '’') {
                return Err(DateError::Unreadable);
            }
            prev = c;
        }
        parts.retain(|p| !matches!(p.as_str(), "st" | "nd" | "rd" | "th" | "of"));
        let [a, b, c] = parts.as_slice() else { return Err(DateError::Unreadable) };
        let num = |s: &str| s.parse::<u32>().ok();
        let month = |s: &str| {
            (s.chars().count() >= 3).then(|| MONTHS.iter().position(|m| m.to_lowercase().starts_with(s)))
                .flatten()
                .or((s == "sept").then_some(8))
                .map(|m| m as u32 + 1)
        };
        let make = |y: &str, m: u32, d: u32| {
            if y.len() != 4 {
                return Err(DateError::Unreadable);
            }
            Date::new(num(y).unwrap_or(0) as i32, m, d).ok_or(DateError::Unreadable)
        };
        if let (Some(d), Some(m)) = (num(a), month(b)) {
            if a.len() == 4 {
                return make(a, m, num(c).unwrap_or(0)); // 2026 April 10
            }
            return make(c, m, d); // 10 April 2026
        }
        if let (Some(m), Some(d)) = (month(a), num(b)) {
            return make(c, m, d); // April 10, 2026
        }
        let (Some(x), Some(y), Some(z)) = (num(a), num(b), num(c)) else { return Err(DateError::Unreadable) };
        if a.len() == 4 {
            return make(a, y, z); // 2026-04-10
        }
        match (x, y) {
            _ if x == y => make(c, x, y),
            (13.., _) => make(c, y, x),
            (_, 13..) => make(c, x, y),
            _ if make(c, x, y).is_ok() => Err(DateError::Ambiguous),
            _ => Err(DateError::Unreadable),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn reads_common_ways_of_writing_a_date() {
        let want = Date::new(2026, 4, 10).unwrap();
        for s in ["2026-04-10", "10 April 2026", "10-Apr-2026", "April 10, 2026", "10th April, 2026", " 10 APR 2026 ", "2026 April 10"] {
            assert_eq!(Date::parse(s), Ok(want), "{s}");
        }
        assert_eq!(Date::parse("25/12/2026").unwrap().iso(), "2026-12-25");
        assert_eq!(Date::parse("12/25/2026").unwrap().iso(), "2026-12-25");
        assert_eq!(Date::parse("5.5.2026").unwrap().words(), "5 May 2026");
        assert_eq!(Date::parse("1 Sept 2026").unwrap().month, 9);
    }

    #[test]
    fn refuses_to_guess() {
        assert_eq!(Date::parse("04/05/2026"), Err(DateError::Ambiguous));
        for s in ["", "tomorrow", "31 April 2026", "29 Feb 2026", "10/04/26", "10 Ma 2026", "1 2", "99999999999/1/2026", "0/0/2026", "10 April 1026"] {
            assert_eq!(Date::parse(s), Err(DateError::Unreadable), "{s}");
        }
        assert!(Date::parse("29 Feb 2028").is_ok());
    }
}
