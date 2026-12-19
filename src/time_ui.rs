use time::{
    format_description::well_known::Rfc3339, macros::format_description, OffsetDateTime,
    PrimitiveDateTime, UtcOffset,
};
fn date(input: &str) -> Option<OffsetDateTime> {
    if let Ok(x) = OffsetDateTime::parse(input, &Rfc3339) {
        return Some(x);
    }
    PrimitiveDateTime::parse(
        input,
        format_description!("[year]-[month]-[day] [hour]:[minute]:[second]"),
    )
    .ok()
    .map(|v| v.assume_utc())
}
pub fn iso(input: &str) -> String {
    date(input)
        .and_then(|d| d.format(&Rfc3339).ok())
        .unwrap_or_else(|| input.into())
}
pub fn local(input: &str) -> String {
    let Some(d) = date(input) else {
        return input.into();
    };
    let offset = UtcOffset::local_offset_at(d).unwrap_or(UtcOffset::UTC);
    let t = d.to_offset(offset);
    if t.date() == OffsetDateTime::now_utc().to_offset(offset).date() {
        format!("{:02}:{:02}", t.hour(), t.minute())
    } else {
        format!(
            "{} {} · {:02}:{:02}",
            t.day(),
            &t.month().to_string()[..3],
            t.hour(),
            t.minute()
        )
    }
}
