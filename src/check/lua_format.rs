//! What a constant `string.format` format says about its arguments.

/// What an argument has to be.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Conversion {
    Any,
    Text,
    Number,
}

/// What each argument has to be, or the part of the format that is invalid.
pub fn read(format: &[u8]) -> Result<Vec<Conversion>, &[u8]> {
    let mut values = Vec::new();
    let mut rest = format;
    while let Some(start) = rest.iter().position(|byte| *byte == b'%') {
        let conversion = &rest[start..];
        let skip = |from: usize, is: fn(&u8) -> bool| {
            from + conversion.get(from..).unwrap_or_default().iter().take_while(|byte| is(byte)).count()
        };
        if conversion.get(1) == Some(&b'%') {
            rest = &conversion[2..];
            continue;
        }
        let mut stop = skip(skip(1, |byte| b"-+ #0".contains(byte)), u8::is_ascii_digit);
        stop += usize::from(conversion.get(stop) == Some(&b'.'));
        stop = skip(stop, u8::is_ascii_digit);
        values.push(match conversion.get(stop) {
            Some(b's' | b'p') => Conversion::Any,
            Some(b'q') => Conversion::Text,
            Some(kind) if b"diouxXeEfFgGaAc".contains(kind) => Conversion::Number,
            _ => return Err(&conversion[..conversion.len().min(stop + 1)]),
        });
        rest = &conversion[stop + 1..];
    }
    Ok(values)
}
