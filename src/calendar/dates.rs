//! A timed event denotes a UTC instant. An all-day event denotes calendar
//! dates in every time zone, with the last date included by Haven.
use super::*;
use crate::composer::timestamps::{day, hour, local, wall};
use time::format_description::well_known::Rfc3339;
pub(super) fn first(date: Date) -> Date {
    date.replace_day(1).unwrap()
}
pub(super) fn start(date: Date) -> Date {
    let first = first(date);
    first - Span::days(i64::from(first.weekday().number_days_from_monday()))
}
pub(super) fn shift(month: Date, delta: i64) -> Date {
    first(first(month) + Span::days(if delta < 0 { -1 } else { 32 }))
}
pub(super) fn today() -> Date {
    local(Stamp::now_utc()).date()
}
pub(super) fn range(month: Date, code: &str) -> Value {
    let start = start(month).midnight().assume_utc();
    json!({"code":code,"from":start.format(&Rfc3339).ok(),"to":(start+Span::days(42)).format(&Rfc3339).ok()})
}
pub(super) fn clock(t: Stamp) -> String {
    format!("{:02}:{:02}", t.hour(), t.minute())
}

#[derive(Clone)]
pub(super) struct Event {
    pub id: i64,
    pub raw: Value,
    pub begin: Stamp,
    pub end: Stamp,
    pub all_day: bool,
}
impl Event {
    pub fn parse(raw: &Value) -> Option<Self> {
        let id = raw["id"].as_i64().filter(|v| *v > 0)?;
        let all_day = flag(raw, "allDay");
        let parse = |key: &str| {
            let stamp = time_ui::date(s(raw, key))?;
            let t = if all_day { stamp } else { local(stamp) };
            (1969..=2200).contains(&t.year()).then_some(t)
        };
        let begin = parse("startsAt")?;
        let end = parse("endsAt")?;
        (end >= begin && end - begin <= Span::days(32) && !s(raw, "title").is_empty()).then(|| {
            Self {
                id,
                raw: raw.clone(),
                begin,
                end,
                all_day,
            }
        })
    }
    pub fn covers(&self, date: Date) -> bool {
        self.begin.date() <= date
            && (self.end.date() > date
                || self.end.date() == date
                    && (self.all_day
                        || self.end.time() != time::Time::MIDNIGHT
                        || self.end == self.begin))
    }
    pub fn label(&self) -> String {
        let first = self.begin.date();
        let last = self.end.date();
        if self.all_day {
            if first == last {
                format!("{first} · All day")
            } else {
                format!("{first} – {last} · All day")
            }
        } else if first == last {
            format!("{first} · {} – {}", clock(self.begin), clock(self.end))
        } else {
            format!("{first} {} – {last} {}", clock(self.begin), clock(self.end))
        }
    }
}

#[derive(Clone, Default)]
pub(super) struct Editor {
    pub id: Option<i64>,
    pub title: String,
    pub location: String,
    pub description: String,
    pub color: Value,
    pub start: String,
    pub finish: String,
    pub from: String,
    pub to: String,
    pub all_day: bool,
    pub uncertain: bool,
}
impl Editor {
    pub fn new(day: Date) -> Self {
        Self {
            start: day.to_string(),
            finish: day.to_string(),
            from: "19:00".into(),
            to: "20:00".into(),
            ..Default::default()
        }
    }
    pub fn edit(e: &Event) -> Self {
        Self {
            id: Some(e.id),
            title: s(&e.raw, "title").into(),
            location: s(&e.raw, "location").into(),
            description: s(&e.raw, "description").into(),
            start: e.begin.date().to_string(),
            finish: e.end.date().to_string(),
            from: clock(e.begin),
            to: clock(e.end),
            all_day: e.all_day,
            color: e.raw["color"].clone(),
            uncertain: false,
        }
    }
    pub fn payload(&self, code: &str) -> Result<Value, &'static str> {
        if self.title.trim().is_empty() {
            return Err("Enter a title.");
        }
        if self.title.trim().encode_utf16().count() > 100
            || self.location.encode_utf16().count() > 200
            || self.description.encode_utf16().count() > 2000
        {
            return Err("Use up to 100 characters for the title, 200 for the location and 2,000 for the description.");
        }
        let parse = |v: &str| {
            day(v.trim())
                .filter(|d| (1970..2200).contains(&d.year()))
                .ok_or("Use a valid date in YYYY-MM-DD format.")
        };
        let start = parse(&self.start)?;
        let end = if self.finish.trim().is_empty() {
            start
        } else {
            parse(&self.finish)?
        };
        let (starts, ends) = if self.all_day {
            if end < start || end - start >= Span::days(31) {
                return Err("Select between one and 31 days.");
            }
            (start.to_string(), end.to_string())
        } else {
            let timed = |date: Date, text: &str| {
                hour(text.trim())
                    .and_then(|t| wall(date, t))
                    .ok_or("Use a valid local time such as 19:30.")
            };
            let from = timed(start, &self.from)?;
            let to = timed(end, &self.to)?;
            if to < from || to - from > Span::days(31) {
                return Err("End after the start and within 31 days.");
            }
            let wire = |t: Stamp| {
                t.to_offset(time::UtcOffset::UTC)
                    .format(&Rfc3339)
                    .map_err(|_| "Invalid date.")
            };
            (wire(from)?, wire(to)?)
        };
        let mut payload = json!({"title":self.title.trim(),"description":self.description.trim(),"location":self.location.trim(),"allDay":self.all_day,"startsAt":starts,"endsAt":ends,"color":self.color});
        if let Some(id) = self.id {
            payload["id"] = json!(id);
        } else {
            payload["code"] = json!(code);
        }
        Ok(payload)
    }
}
