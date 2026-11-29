// STD-7: this source also runs verbatim in the standalone Rust backend.
pub fn rv_parse_i64(text: &str) -> Result<i64, &'static str> {
    text.parse::<i64>().map_err(|e| match e.kind() {
        std::num::IntErrorKind::Empty => "cannot parse integer from empty string",
        std::num::IntErrorKind::PosOverflow => "number too large to fit in target type",
        std::num::IntErrorKind::NegOverflow => "number too small to fit in target type",
        _ => "invalid digit found in string",
    })
}

pub fn rv_parse_f64(text: &str) -> Result<f64, &'static str> {
    if text.is_empty() {
        return Err("cannot parse float from empty string");
    }
    let unsigned = text.strip_prefix(['+', '-']).unwrap_or(text);
    let special = ["inf", "infinity", "nan"]
        .iter()
        .any(|word| unsigned.eq_ignore_ascii_case(word));
    if !special {
        let mantissa = unsigned.split(['e', 'E']).next().unwrap_or("");
        if !mantissa.as_bytes().first().is_some_and(u8::is_ascii_digit)
            || !mantissa.as_bytes().last().is_some_and(u8::is_ascii_digit)
        {
            return Err("invalid float literal");
        }
    }
    let value = text.parse::<f64>().map_err(|_| "invalid float literal")?;
    if value.is_infinite() && !special {
        return Err("float overflow");
    }
    Ok(value)
}
