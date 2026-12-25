use super::*;
use crate::{theme::bold, R};
use time::{
    macros::format_description, Date, Duration as Span, OffsetDateTime as Stamp, PrimitiveDateTime,
    Time, UtcOffset,
};

const STYLES: &[(char, &str)] = &[
    ('f', "Date & time"),
    ('F', "Full date & time"),
    ('t', "Time"),
    ('T', "Time with seconds"),
    ('d', "Short date"),
    ('D', "Long date"),
    ('R', "Relative"),
];
pub(crate) fn local(t: Stamp) -> Stamp {
    UtcOffset::local_offset_at(t)
        .ok()
        .and_then(|offset| t.checked_to_offset(offset))
        .unwrap_or(t)
}
pub(crate) fn wall(date: Date, time: Time) -> Option<Stamp> {
    let t = PrimitiveDateTime::new(date, time);
    let first = local(t.assume_utc()).offset();
    let guess = t.assume_offset(first);
    let back = local(guess);
    let check = local(t.assume_offset(back.offset()));
    (check.date() == date && check.time() == time).then_some(check)
}
pub(crate) fn day(text: &str) -> Option<Date> {
    let mut p = text.split('-');
    let y = p.next()?.parse().ok()?;
    let m = p.next()?.parse::<u8>().ok()?.try_into().ok()?;
    let d = p.next()?.parse().ok()?;
    if p.next().is_some() || !(1970..=9998).contains(&y) {
        return None;
    }
    Date::from_calendar_date(y, m, d).ok()
}
pub(crate) fn hour(text: &str) -> Option<Time> {
    let mut text = text.to_ascii_lowercase().replace([' ', '.'], "");
    let pm = text.ends_with("pm");
    let meridian = pm || text.ends_with("am");
    if meridian {
        text.truncate(text.len() - 2);
    }
    let mut parts = text.split(':');
    let mut h = parts.next()?.parse::<u8>().ok()?;
    let m = parts.next().unwrap_or("0").parse().ok()?;
    if parts.next().is_some() {
        return None;
    }
    if meridian {
        if !(1..=12).contains(&h) {
            return None;
        }
        h = h % 12 + if pm { 12 } else { 0 };
    }
    Time::from_hms(h, m, 0).ok()
}
fn stamp(input: &str, now: Stamp) -> Option<(Stamp, char)> {
    if (9..=12).contains(&input.len()) && input.bytes().all(|b| b.is_ascii_digit()) {
        return Some((Stamp::from_unix_timestamp(input.parse().ok()?).ok()?, 'f'));
    }
    let stripped = input.strip_prefix('+').unwrap_or(input);
    if let Some(n @ 1..=5) = stripped.find(|c: char| !c.is_ascii_digit()) {
        let quantity = stripped[..n].parse::<i64>().ok()?;
        let delta = match stripped[n..].trim().to_lowercase().as_str() {
            "m" | "min" | "mins" | "minute" | "minutes" => Some(Span::minutes(quantity)),
            "h" | "hr" | "hrs" | "hour" | "hours" => Some(Span::hours(quantity)),
            "d" | "day" | "days" => Some(Span::days(quantity)),
            "w" | "week" | "weeks" => Some(Span::weeks(quantity)),
            _ => None,
        };
        if let Some(v) = delta {
            return Some((now.checked_add(v)?, 'f'));
        }
    }
    let now = local(now);
    let mut input = input.trim();
    let (first, tail) = input.split_once(' ').unwrap_or((input, ""));
    let date = match first.to_lowercase().as_str() {
        "today" => Some(now.date()),
        "tomorrow" => Some(now.date().next_day()?),
        d if d.contains('-') => Some(day(d)?),
        _ => None,
    };
    if date.is_some() {
        input = tail.trim();
    }
    if input.is_empty() {
        return Some((wall(date?, Time::MIDNIGHT)?, 'D'));
    }
    let tm = hour(input)?;
    let date = date.unwrap_or(if tm < now.time() {
        now.date().next_day()?
    } else {
        now.date()
    });
    Some((wall(date, tm)?, 'f'))
}
pub(super) fn expression(arg: &str, now: Stamp) -> Option<String> {
    let (arg, style) = arg
        .trim()
        .rsplit_once(' ')
        .and_then(|(a, b)| {
            (b.len() == 1 && STYLES.iter().any(|v| b.starts_with(v.0)))
                .then(|| (a.trim(), Some(b.chars().next().unwrap())))
        })
        .unwrap_or((arg.trim(), None));
    let (t, fallback) = stamp(arg, now)?;
    Some(format!(
        "<t:{}:{}>",
        t.unix_timestamp(),
        style.unwrap_or(fallback)
    ))
}
fn format(t: Stamp, style: char) -> String {
    let t = local(t);
    let clock = format!("{:02}:{:02}", t.hour(), t.minute());
    let date = format!("{} {} {}", t.day(), t.month(), t.year());
    match style {
        'R' => {
            let delta = (t - Stamp::now_utc()).whole_seconds();
            let n = delta.unsigned_abs();
            let (number, unit) = match n {
                0..=3 => return "now".into(),
                4..=59 => (n, "second"),
                60..=3599 => (n / 60, "minute"),
                3600..=86399 => (n / 3600, "hour"),
                _ => (n / 86400, "day"),
            };
            let words = format!("{number} {unit}{}", if number == 1 { "" } else { "s" });
            if delta > 0 {
                format!("in {words}")
            } else {
                format!("{words} ago")
            }
        }
        't' => clock,
        'T' => format!("{clock}:{:02}", t.second()),
        'd' => t.date().to_string(),
        'D' => date,
        'F' => format!("{}, {date} at {clock}", t.weekday()),
        _ => format!("{date} at {clock}"),
    }
}
pub(crate) fn render(raw: &str) -> Option<String> {
    let v = raw.strip_prefix("<t:")?.strip_suffix('>')?;
    let (unix, style) = v.split_once(':').unwrap_or((v, "f"));
    let time = Stamp::from_unix_timestamp(unix.parse().ok()?).ok()?;
    Some(format(time, style.chars().next()?))
}

pub(super) struct Clock {
    date: String,
    hour: String,
    style: char,
}
impl Default for Clock {
    fn default() -> Self {
        Self::new(60)
    }
}
impl Clock {
    pub fn new(minutes: i64) -> Self {
        Self::from(Stamp::now_utc() + Span::minutes(minutes))
    }
    pub fn from(t: Stamp) -> Self {
        let t = local(t);
        Self {
            date: t.date().to_string(),
            hour: t
                .format(format_description!("[hour]:[minute]"))
                .unwrap_or_default(),
            style: 'f',
        }
    }
    pub fn value(&self) -> Option<Stamp> {
        wall(day(self.date.trim())?, hour(self.hour.trim())?)
    }
    pub fn fields(&mut self, ui: &mut eg::Ui, p: Palette) {
        ui.horizontal_wrapped(|ui| {
            let label = if UtcOffset::current_local_offset().is_ok() {
                "Local time"
            } else {
                "UTC"
            };
            ui.label(label);
            ui.edit(
                eg::TextEdit::singleline(&mut self.date)
                    .desired_width(110.)
                    .margin(7)
                    .char_limit(10)
                    .hint_text("YYYY-MM-DD"),
            );
            ui.edit(
                eg::TextEdit::singleline(&mut self.hour)
                    .desired_width(72.)
                    .margin(7)
                    .char_limit(8)
                    .hint_text("HH:MM"),
            );
        });
        ui.horizontal_wrapped(|ui| {
            for (label, minutes) in [("In 15 min", 15), ("In 1 hour", 60), ("Tomorrow", 1440)] {
                if w::hand(ui.button(label)).clicked() {
                    let style = self.style;
                    *self = Self::new(minutes);
                    self.style = style;
                }
            }
        });
        if self.value().is_none() {
            ui.colored_label(p.danger, "Enter a valid date and time.");
        }
    }
    pub fn ui(&mut self, ui: &mut eg::Ui, p: Palette, app: &mut App) -> bool {
        self.fields(ui, p);
        let time = self.value();
        ui.add_space(6.);
        ui.label(bold("Display as", 15.));
        for &(style, name) in STYLES {
            ui.horizontal_wrapped(|ui| {
                w::hand(ui.radio_value(&mut self.style, style, name));
                if let Some(t) = time {
                    ui.label(R::new(format(t, style)).color(p.secondary).size(13.));
                }
            });
        }
        ui.add_space(8.);
        if let Some(time) = time {
            if w::labeled(ui, p, i::CLOCK, "Insert timestamp", true, 185., 35.).clicked() {
                app.insert_option(
                    ui.ctx(),
                    &format!("<t:{}:{}>", time.unix_timestamp(), self.style),
                );
                return true;
            }
        }
        false
    }
}
#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn offsets_explicit_dates_local_times_and_styles() {
        let now = Stamp::from_unix_timestamp(1800000000).unwrap();
        assert_eq!(
            expression("+90m R", now).as_deref(),
            Some("<t:1800005400:R>")
        );
        assert_eq!(
            expression("1800000000", now).as_deref(),
            Some("<t:1800000000:f>")
        );
        assert!(expression("2025-02-29", now).is_none());
        let raw = expression("2028-02-29 8:30pm T", now).unwrap();
        assert_eq!(render(&raw).as_deref(), Some("20:30:00"));
        assert!(expression("tomorrow 29:99", now).is_none());
        assert!(expression("nonsense", now).is_none());
    }
}
