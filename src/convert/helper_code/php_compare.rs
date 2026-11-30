fn php_compare(left: &str, right: &str) -> std::cmp::Ordering {
    // A numeric string as PHP reads it: its int, its float, and the sign of an int that
    // overflowed into the float.
    fn number(text: &str) -> Option<(Option<i64>, f64, i8)> {
        let bytes = text.as_bytes();
        let space = |byte: &u8| matches!(byte, b' ' | b'\t' | b'\n' | b'\r' | b'\x0B' | b'\x0C');
        let digit = |at: usize| bytes.get(at).is_some_and(u8::is_ascii_digit);
        let start = bytes.iter().take_while(|byte| space(byte)).count();
        let negative = bytes.get(start) == Some(&b'-');
        let mut end = start + usize::from(matches!(bytes.get(start), Some(b'+' | b'-')));
        let mut float = false;
        let mut significant = 0;
        if digit(end) {
            while bytes.get(end) == Some(&b'0') {
                end += 1;
            }
            let first = end;
            while digit(end) {
                end += 1;
            }
            significant = end - first;
        } else if !(bytes.get(end) == Some(&b'.') && digit(end + 1)) {
            return None;
        }
        if bytes.get(end) == Some(&b'.') {
            float = true;
            end += 1;
            while digit(end) {
                end += 1;
            }
        }
        if matches!(bytes.get(end), Some(b'e' | b'E')) {
            let exponent = end + 1 + usize::from(matches!(bytes.get(end + 1), Some(b'+' | b'-')));
            if digit(exponent) {
                float = true;
                end = exponent;
                while digit(end) {
                    end += 1;
                }
            }
        }
        if !bytes[end..].iter().all(space) {
            return None;
        }
        let number = &text[start..end];
        // Nineteen digits meet the limit up to the end of the text, spaces included.
        let limit = b"9223372036854775808".as_slice();
        let tail = &bytes[end - significant..];
        let overflows = significant >= 20
            || (!float && significant == 19 && !(tail < limit || (tail == limit && negative)));
        if overflows {
            let value: f64 = number.parse().unwrap_or(0.0);
            return Some((None, value, if negative { -1 } else { 1 }));
        }
        if float {
            return Some((None, number.parse().unwrap_or(0.0), 0));
        }
        let int: i64 = number.parse().unwrap_or(0);
        Some((Some(int), int as f64, 0))
    }
    let (Some((left_int, x, a)), Some((right_int, y, b))) = (number(left), number(right)) else {
        return left.cmp(right);
    };
    match (left_int, right_int) {
        (Some(l), Some(r)) => return l.cmp(&r),
        (Some(_), None) if b != 0 => return 0.cmp(&b),
        (None, Some(_)) if a != 0 => return a.cmp(&0),
        (None, None) if (a != 0 && a == b && x - y == 0.0) || (x == y && !x.is_finite()) => {
            return left.cmp(right);
        }
        _ => {}
    }
    let difference = x - y;
    if difference > 0.0 {
        std::cmp::Ordering::Greater
    } else if difference < 0.0 {
        std::cmp::Ordering::Less
    } else {
        std::cmp::Ordering::Equal
    }
}
