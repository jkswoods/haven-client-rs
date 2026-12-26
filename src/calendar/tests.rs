use super::*;
use crate::protocol::{commands, drain, CommandReceiver};
use crate::widgets::dialog::harness::Dialog;
use time::macros::date;

fn fixture() -> (App, CommandReceiver) {
    let ch = json!({"code":"dates","is_calendar":true,"id":16});
    let (tx, rx) = commands();
    let mut app = App {
        active: ch.clone(),
        channels: vec![ch],
        connected: true,
        identity: json!({"id":1}),
        tx: Some(tx),
        ..Default::default()
    };
    let mut m = Month::new("dates".into(), None);
    m.date = date!(2028 - 02 - 29);
    m.loaded = true;
    m.can_post = true;
    app.calendar.month = Some(m);
    (app, rx)
}
fn sample() -> Value {
    json!({"id":8,"title":"Co-op evening","createdBy":2,"startsAt":"2028-02-29T00:00:00.000Z","endsAt":"2028-02-29T23:59:59.999Z","allDay":true,"mine":"maybe"})
}
#[test]
fn calendar_months_cross_years_and_all_day_ranges_keep_their_dates() {
    assert_eq!(
        dates::shift(date!(2026 - 12 - 13), 1),
        date!(2027 - 01 - 01)
    );
    assert_eq!(
        dates::shift(date!(2027 - 01 - 01), -1),
        date!(2026 - 12 - 01)
    );
    assert_eq!(dates::start(date!(2028 - 02 - 14)), date!(2028 - 01 - 31));
    let e = Event::parse(&sample()).unwrap();
    assert!(e.covers(date!(2028 - 02 - 29)) && !e.covers(date!(2028 - 03 - 01)));
    let mut draft = Editor::edit(&e);
    assert_eq!(draft.payload("dates").unwrap()["startsAt"], "2028-02-29");
    draft.finish = "2028-04-01".into();
    assert!(draft.payload("dates").is_err());
    draft.all_day = false;
    draft.finish = "2028-02-29".into();
    draft.from = "23:00".into();
    draft.to = "08:00".into();
    assert!(draft.payload("dates").is_err());
    draft.to = "23:30".into();
    let mut wire = draft.payload("dates").unwrap();
    assert!(s(&wire, "startsAt").ends_with('Z'));
    wire["id"] = json!(4);
    let timed = Event::parse(&wire).unwrap();
    assert_eq!(dates::clock(timed.begin), "23:00");
}
#[test]
fn a_broadcast_keeps_my_answer_and_acknowledgements_cannot_reopen_another_calendar() {
    let (mut app, mut rx) = fixture();
    let mut m = app.calendar.month.take().unwrap();
    m.put(Event::parse(&sample()).unwrap());
    assert!(!m.can_edit(&app, Some(8)));
    m.ask(&app, Request::Delete(8), None);
    assert!(drain(&mut rx).next().is_none());
    m.ask(&app, Request::Rsvp(8), Some("going"));
    let cmd = drain(&mut rx).next().unwrap().1;
    assert_eq!(cmd[1], "calendar-rsvp");
    let id = cmd[0].as_u64().unwrap();
    app.calendar.month = Some(m);
    let mut public = sample();
    public.as_object_mut().unwrap().remove("mine");
    app.packet(
        "calendar-changed",
        &json!({"channelCode":"dates","event":public}),
    );
    assert_eq!(
        app.calendar.month.as_ref().unwrap().event(8).unwrap().raw["mine"],
        "maybe"
    );
    app.calendar.leave();
    assert!(!app
        .calendar
        .response(id, &json!({"ok":true,"event":sample()})));
    assert!(app.calendar.month.is_none());
}
#[test]
fn the_month_grid_and_editor_submit_one_event_without_using_the_chat_composer() {
    for size in [eg::vec2(520., 480.), eg::vec2(1280., 800.)] {
        let (app, mut rx) = fixture();
        let mut window = Dialog::new(app, size, |app, ctx, p| {
            eg::Area::new("test-calendar".into())
                .fixed_pos(eg::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_size(ctx.content_rect().size());
                    app.calendar_area(ui, p);
                });
        });
        window.click("New event");
        let editor = window
            .item
            .calendar
            .month
            .as_mut()
            .unwrap()
            .editor
            .as_mut()
            .unwrap();
        editor.title = "Raid night".into();
        editor.all_day = true;
        window.click("Save event");
        let sent: Vec<_> = drain(&mut rx).collect();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].1[1], "calendar-create");
        assert_eq!(sent[0].1[2]["startsAt"], "2028-02-29");
        assert_eq!(sent[0].1[2]["code"], "dates");
    }
}

#[test]
#[ignore = "disposable Haven 4.33 calendar, two accounts and HAVEN_TEST_FEATURES=1"]
fn calendar_round_trip() {
    use crate::loopback::{feature_room, until};
    fn ask(app: &mut App, request: Request, answer: Option<&str>) {
        let mut m = app
            .calendar
            .month
            .take()
            .unwrap_or_else(|| Month::new(s(&app.active, "code").into(), None));
        m.ask(app, request, answer);
        assert!(m.pending.is_some(), "{}", m.error);
        app.calendar.month = Some(m);
        until(app, "calendar acknowledgement", |c| {
            c.calendar
                .month
                .as_ref()
                .is_some_and(|m| m.pending.is_none())
        });
        let m = app.calendar.month.as_ref().unwrap();
        assert!(m.error.is_empty(), "{}", m.error);
    }
    let mut host = feature_room("HAVEN_TEST_LOGIN", "events");
    let mut guest = feature_room("HAVEN_TEST_SECOND", "events");
    ask(&mut host, Request::List, None);
    let title = format!("Weekend practice {}", std::process::id());
    let month = host.calendar.month.as_mut().unwrap();
    month.editor = Some(Editor {
        title: title.clone(),
        all_day: true,
        ..Editor::new(month.date)
    });
    ask(&mut host, Request::Save(None), None);
    let month = host.calendar.month.as_mut().unwrap();
    let event = month
        .events
        .iter()
        .find(|v| v.raw["title"] == title)
        .unwrap();
    let id = event.id;
    assert!(event.all_day);
    let mut edit = Editor::edit(event);
    edit.location = "Courtyard".into();
    month.editor = Some(edit);
    ask(&mut host, Request::Save(Some(id)), None);
    ask(&mut guest, Request::List, None);
    assert_eq!(
        guest
            .calendar
            .month
            .as_ref()
            .unwrap()
            .event(id)
            .unwrap()
            .raw["location"],
        "Courtyard"
    );
    ask(&mut guest, Request::Rsvp(id), Some("going"));
    assert_eq!(
        guest
            .calendar
            .month
            .as_ref()
            .unwrap()
            .event(id)
            .unwrap()
            .raw["mine"],
        "going"
    );
    host.calendar.month.as_mut().unwrap().selected = Some(id);
    ask(&mut host, Request::Details(id), None);
    let month = host.calendar.month.as_mut().unwrap();
    assert!(!month.people.is_empty());
    month.deleting = true;
    ask(&mut host, Request::Delete(id), None);
    ask(&mut guest, Request::List, None);
    assert!(guest.calendar.month.as_ref().unwrap().event(id).is_none());
}

#[test]
fn every_week_fits_under_its_weekdays_and_the_selected_agenda_is_reachable() {
    for size in [
        eg::vec2(520., 480.),
        eg::vec2(1040., 700.),
        eg::vec2(750., 395.),
    ] {
        let (mut app, _rx) = fixture();
        app.calendar
            .month
            .as_mut()
            .unwrap()
            .put(Event::parse(&sample()).unwrap());
        let mut view = Dialog::new(app, size, |app, ctx, p| {
            eg::Area::new("calendar".into())
                .fixed_pos(eg::Pos2::ZERO)
                .show(ctx, |ui| {
                    ui.set_min_size(ctx.content_rect().size());
                    app.calendar_area(ui, p);
                });
        });
        let weekday = view.matches("Tu")[0];
        let first = view.matches("1")[0];
        let leap = view
            .matches("29")
            .into_iter()
            .next_back()
            .expect("February 29 visible");
        assert!(
            (weekday.center().x - first.center().x).abs() < 2.
                && (weekday.center().x - leap.center().x).abs() < 2.,
            "{size:?} weekday {weekday:?} first {first:?} leap {leap:?}"
        );
        assert!(first.top() > weekday.bottom() && leap.top() > first.bottom());
        let agenda = view.matches("Co-op evening")[0];
        if size.x > 672. {
            assert!(agenda.left() > view.matches("Su")[0].right());
        } else {
            assert!(agenda.top() > leap.bottom());
        }
        view.click("Co-op evening");
        assert_eq!(view.item.calendar.month.as_ref().unwrap().selected, Some(8));
    }
}
