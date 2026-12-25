use super::*;
use std::sync::Arc;

fn draft() -> Pending {
    Pending::Batch(vec![
        Part {
            file: Pending::Disk("coast.png".into()),
            spoiler: true,
            tags: "sea, Sea,   blue sky ".into(),
        },
        Part {
            file: Pending::Disk("map.pdf".into()),
            spoiler: false,
            tags: "travel".into(),
        },
    ])
}
#[test]
fn tags_stay_with_their_own_upload_and_spoilers_are_per_line() {
    let limits = Limits::default();
    let file = draft();
    limits.check(&file, false).unwrap();
    assert!(limits.check(&file, true).is_err());
    let result = assemble(&file, limits, |item| {
        Ok(match item.name().as_str() {
            "coast.png" => "/uploads/coast.png".into(),
            "map.pdf" => "[file:map.pdf](/uploads/map.pdf|1 KB)".into(),
            _ => unreachable!(),
        })
    })
    .unwrap();
    assert_eq!(
        result.lines,
        "spoiler-img:/uploads/coast.png\n[file:map.pdf](/uploads/map.pdf|1 KB)"
    );
    assert_eq!(
        result.tags,
        vec![
            json!({"url":"/uploads/coast.png","tags":["sea","blue sky"]}),
            json!({"url":"/uploads/map.pdf","tags":["travel"]})
        ]
    );
    let mut count = 0;
    let failure = assemble(&file, limits, |_| {
        count += 1;
        if count == 1 {
            Ok("/uploads/coast.png".into())
        } else {
            Err("Denied".into())
        }
    });
    assert!(matches!(failure,Err(msg) if msg.contains("2 of 2")));
}
#[test]
fn server_caps_are_rechecked_after_staging_and_selection_is_atomic() {
    let mut f = Files::default();
    f.configure(&json!({"max_upload_mb":4,"max_upload_mb_effective":"50","max_attachments":"2","max_tags_per_attachment":2,"max_tag_len":"8"}));
    assert_eq!(f.limits.bytes(), LIMIT);
    f.append(vec![Pending::Pasted(Arc::from([1]))]).unwrap();
    assert!(f
        .append(vec![Pending::Disk("a".into()), Pending::Disk("b".into())])
        .is_err());
    assert_eq!(f.pending.as_ref().unwrap().count(), 1);
    f.append(vec![Pending::Disk("b".into())]).unwrap();
    assert_eq!(f.selected, 1);
    f.setting(&json!({"key":"max_attachments","value":"1"}));
    assert!(f.limits.check(f.pending.as_ref().unwrap(), false).is_err());
    f.remove_selected();
    assert!(matches!(f.pending, Some(Pending::Pasted(_))));
    assert!(f.limits.tags("three, tags, here").is_err());
    assert!(f.limits.tags("bad<tag").is_err());
    assert!(f.limits.tags("long word").is_err());
}
#[test]
fn editing_one_image_and_changing_rooms_preserves_siblings_and_metadata() {
    let mut app = App {
        active: json!({"code":"a"}),
        ..Default::default()
    };
    let mut pending = draft();
    let old = pending.clone();
    pending.replace_at(
        0,
        Pending::Edited {
            bytes: Arc::from([1, 2]),
            jpeg: true,
        },
    );
    assert!(!pending.same_source(&old));
    assert!(pending.at(1).same_source(old.at(1)));
    app.files.pending = Some(pending.clone());
    app.select(json!({"code":"b"}));
    assert!(app.files.pending.is_none());
    app.select(json!({"code":"a"}));
    assert!(app.files.pending.as_ref().unwrap().same_source(&pending));
    app.files.remove_selected();
    let item = app.files.pending.as_ref().unwrap();
    assert!(item.has_tags());
    assert_eq!(item.name(), "map.pdf");
}
#[test]
fn cancellation_stops_before_http_and_voice_notes_do_not_merge() {
    let mut f = Files {
        pending: Some(Pending::Note(Arc::from([1, 2]))),
        ..Default::default()
    };
    assert!(f.append(vec![Pending::Disk("readme".into())]).is_err());
    let dropped = Weak::new();
    let file = Pending::Pasted(Arc::from([1, 2]));
    assert!(
        matches!(transfer("","",&file,None,f.limits,dropped),Err(reason) if reason.contains("cancelled"))
    );
    let mut item = draft();
    if let Pending::Batch(ref mut parts) = item {
        parts[1].spoiler = true;
    }
    assert!(f.limits.check(&item, false).is_err());
}
