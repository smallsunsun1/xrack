use std::fmt::{self, Write};

// A finite f64 needs at most 309 integer places and 1074 fractional
// places in decimal notation, including when storing an exact low word.
const MAX_DECIMAL_PLACES: usize = 2048;

pub(super) fn may_need_exact_coordinates(commands: &str) -> bool {
    commands
        .as_bytes()
        .split(|&byte| !byte.is_ascii_digit() && byte != b'.')
        .any(|number| number.len() >= 16)
}

pub(super) fn write_path_number(output: &mut String, value: f64, remainder: f64) -> fmt::Result {
    if remainder == 0.0 {
        return if value.abs() >= 4_503_599_627_370_496.0 {
            // At this magnitude every finite f64 is an integer. A shortest
            // round-trip spelling can choose a nearby integer instead.
            write!(output, "{value:.0}")
        } else {
            write!(output, "{value}")
        };
    }
    let exact = Decimal::from_float(value)
        .zip(Decimal::from_float(remainder))
        .and_then(|(high, low)| high.add(low))
        .ok_or(fmt::Error)?;
    exact.write(output)
}

pub(super) fn path_number_remainder(spelling: &str, rounded: f64) -> f64 {
    if spelling.len() < 16 || rounded == 0.0 {
        return 0.0;
    }
    let mantissa = spelling.split(['E', 'e']).next().unwrap_or_default();
    let significant_digits = mantissa
        .trim_start_matches(['-', '+', '0', '.'])
        .bytes()
        .filter(u8::is_ascii_digit)
        .count();
    if significant_digits <= 17 && rounded.abs() < 4_503_599_627_370_496.0 {
        return 0.0;
    }

    // Subtract the exact binary64 value in decimal before converting the
    // low word. Parsing the whole spelling a second time would round it away.
    let mut difference = String::new();
    Decimal::parse(spelling)
        .zip(Decimal::from_float(-rounded))
        .and_then(|(source, value)| source.add(value))
        .and_then(|value| value.write(&mut difference).ok())
        .and_then(|()| difference.parse::<f64>().ok())
        .unwrap_or(0.0)
}

struct Decimal {
    negative: bool,
    digits: Vec<u8>,
    exponent: i32,
}

impl Decimal {
    fn parse(text: &str) -> Option<Self> {
        let (mantissa, exponent) = text
            .split_once(['e', 'E'])
            .map_or(Some((text, 0)), |(mantissa, exponent)| {
                Some((mantissa, exponent.parse::<i32>().ok()?))
            })?;
        if mantissa.len() > MAX_DECIMAL_PLACES
            || exponent.unsigned_abs() as usize > MAX_DECIMAL_PLACES
        {
            return None;
        }
        let negative = mantissa.starts_with('-');
        let mantissa = mantissa.trim_start_matches(['-', '+']);
        let (integer, fraction) = mantissa.split_once('.').unwrap_or((mantissa, ""));
        let mut digits: Vec<u8> = fraction
            .bytes()
            .rev()
            .chain(integer.bytes().rev())
            .map(|digit| digit - b'0')
            .collect();
        trim_zeroes(&mut digits);
        Some(Self {
            negative,
            digits,
            exponent: exponent - fraction.len() as i32,
        })
    }

    fn from_float(value: f64) -> Option<Self> {
        if !value.is_finite() {
            return None;
        }
        if value == 0.0 {
            return Self::parse("0");
        }
        let bits = value.abs().to_bits();
        let exponent_field = (bits >> 52) as i32;
        let mut significand = bits & ((1_u64 << 52) - 1);
        if exponent_field != 0 {
            significand |= 1_u64 << 52;
        }
        let exponent = exponent_field.max(1) - 1075 + significand.trailing_zeros() as i32;
        // A dyadic value with exponent -n has an exact decimal spelling
        // with at most n fractional places.
        let places = (-exponent).max(0) as usize;
        Self::parse(&format!("{value:.places$}"))
    }

    fn add(mut self, mut other: Self) -> Option<Self> {
        let exponent = self.exponent.min(other.exponent);
        self.align(exponent)?;
        other.align(exponent)?;
        let subtract = self.negative != other.negative;
        if subtract
            && self
                .digits
                .len()
                .cmp(&other.digits.len())
                .then_with(|| self.digits.iter().rev().cmp(other.digits.iter().rev()))
                .is_lt()
        {
            std::mem::swap(&mut self, &mut other);
        }
        let sign = if subtract { -1 } else { 1 };
        self.digits
            .resize(self.digits.len().max(other.digits.len()), 0);
        let mut carry = 0_i16;
        for (index, digit) in self.digits.iter_mut().enumerate() {
            let rhs = i16::from(other.digits.get(index).copied().unwrap_or(0));
            let value = i16::from(*digit) + sign * rhs + carry;
            *digit = value.rem_euclid(10) as u8;
            carry = value.div_euclid(10);
        }
        if carry > 0 {
            self.digits.push(carry as u8);
        }
        trim_zeroes(&mut self.digits);
        Some(self)
    }

    fn align(&mut self, exponent: i32) -> Option<()> {
        let zeroes = (self.exponent - exponent) as usize;
        if self.digits.len() + zeroes > MAX_DECIMAL_PLACES {
            return None;
        }
        if !self.digits.is_empty() {
            self.digits.splice(..0, std::iter::repeat_n(0, zeroes));
        }
        self.exponent = exponent;
        Some(())
    }

    fn write(&self, output: &mut String) -> fmt::Result {
        if self.digits.is_empty() {
            return output.write_char('0');
        }
        if self.negative {
            output.write_char('-')?;
        }
        let integer_places = self.digits.len() as i32 + self.exponent;
        if integer_places <= 0 {
            output.push_str("0.");
            output.extend(std::iter::repeat_n('0', (-integer_places) as usize));
        }
        for (index, &digit) in self.digits.iter().rev().enumerate() {
            if integer_places > 0 && index == integer_places as usize {
                output.write_char('.')?;
            }
            output.write_char(char::from(b'0' + digit))?;
        }
        output.extend(std::iter::repeat_n('0', self.exponent.max(0) as usize));
        Ok(())
    }
}

fn trim_zeroes(digits: &mut Vec<u8>) {
    while digits.last() == Some(&0) {
        digits.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn arc_start_spelling_round_trips_both_parts_of_the_coordinate() {
        for (value, remainder) in [
            (1e17, -1.0),
            (-1e17, 1e-280),
            (4_503_599_627_370_496.0, 0.5),
        ] {
            let mut source = String::new();
            write_path_number(&mut source, value, remainder).unwrap();
            let rounded = source.parse::<f64>().unwrap();
            assert_eq!(rounded, value);
            assert_eq!(path_number_remainder(&source, rounded), remainder);
        }
    }
}
