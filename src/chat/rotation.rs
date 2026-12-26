//! Codes are links which a server owner can replace. Follow a rotation
//! only when the old and new lists establish one unambiguous room identity.
//! A stale socket event or a matching name alone never moves a draft.
use super::*;
use std::collections::HashSet;
fn unique(rooms: &[Value]) -> (HashMap<i64, Option<&str>>, HashSet<&str>) {
    let mut ids = HashMap::new();
    let mut codes = HashSet::new();
    let mut repeats = HashSet::new();
    for ch in rooms {
        let code = s(ch, "code");
        if !codes.insert(code) {
            repeats.insert(code);
        }
        let Some(id) = ch["id"].as_i64().filter(|v| *v > 0) else {
            continue;
        };
        let valid = !flag(ch, "is_dm")
            && !flag(ch, "is_group")
            && !flag(ch, "encrypted")
            && code.len() == 8
            && code.bytes().all(|c| c.is_ascii_hexdigit());
        ids.entry(id)
            .and_modify(|v| *v = None)
            .or_insert(valid.then_some(code));
    }
    ids.retain(|_, v| v.is_some_and(|code| !repeats.contains(code)));
    (ids, codes)
}
fn changes(previous: &[Value], incoming: &[Value]) -> Vec<(i64, String, String)> {
    if previous.is_empty()
        || incoming.is_empty()
        || previous.len() == incoming.len()
            && previous
                .iter()
                .zip(incoming)
                .all(|(a, b)| a["code"] == b["code"] && a["id"] == b["id"])
    {
        return Vec::new();
    }
    let (before, old_codes) = unique(previous);
    let (after, new_codes) = unique(incoming);
    before
        .into_iter()
        .filter_map(|(id, code)| {
            let from = code?;
            let to = after.get(&id).copied().flatten()?;
            (from != to && !new_codes.contains(from) && !old_codes.contains(to))
                .then(|| (id, from.to_owned(), to.to_owned()))
        })
        .collect()
}
fn rekey<T>(map: &mut HashMap<String, T>, old: &str, new: &str) {
    if let Some(value) = map.remove(old) {
        map.insert(new.into(), value);
    }
}
impl App {
    pub(super) fn rotate_drafts(&mut self, rooms: &[Value]) -> bool {
        let mut refresh = false;
        for (id, old, new) in changes(&self.channels, rooms) {
            if self.nav.pending == old {
                self.nav.pending.clone_from(&new);
            }
            if self.active["id"] == id && self.active["code"] == old {
                // Cancel any outstanding HTTP result before changing its target.
                // Re-enter through select() for fresh history and permissions.
                self.return_upload();
                self.active["code"] = json!(new);
                refresh = true;
            }
            rekey(&mut self.nav.drafts, &old, &new);
            rekey(&mut self.nav.places, &old, &new);
            rekey(&mut self.files.attachments, &old, &new);
            self.options.rotate_draft(&old, &new);
            self.outbox.rotate_draft(id, &old, &new);
            self.discussions.rotate_drafts(&old, &new);
            self.calendar.rotate_draft(&old, &new);
        }
        refresh
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn room(id: i64, code: &str) -> Value {
        json!({"id":id,"name":"Shared name","code":code})
    }
    #[test]
    fn code_changes_follow_a_unique_nondirect_id_only() {
        let a = room(7, "aa000001");
        let b = room(7, "bb000002");
        let old = std::slice::from_ref(&a);
        let new = std::slice::from_ref(&b);
        assert_eq!(
            changes(old, new),
            [(7, "aa000001".into(), "bb000002".into())]
        );
        for rejected in [
            vec![room(8, "bb000002")],
            vec![room(7, "bad")],
            vec![b.clone(), room(8, "aa000001")],
            vec![b.clone(), room(7, "ee000005")],
            vec![b.clone(), room(8, "bb000002")],
            vec![json!({"id":7,"code":"bb000002","is_dm":1})],
        ] {
            assert!(changes(old, &rejected).is_empty());
            assert!(changes(&rejected, old).is_empty());
        }
    }
    #[test]
    fn current_and_background_drafts_survive_a_bulk_code_change_without_sending() {
        let (tx, mut rx) = crate::protocol::commands();
        let mut app = App {
            active: room(7, "aa000001"),
            channels: vec![room(7, "aa000001"), room(8, "aa000002")],
            connected: true,
            tx: Some(tx),
            identity: json!({"id":5}),
            draft: "Unsent".into(),
            ..Default::default()
        };
        app.nav.drafts.insert("aa000002".into(), "For later".into());
        app.joined(&json!([room(8, "cc000002"), room(7, "cc000001")]), false);
        assert_eq!(app.active["code"], "cc000001");
        assert_eq!(app.draft, "Unsent");
        assert_eq!(app.nav.drafts["cc000002"], "For later");
        assert!(!app.nav.drafts.contains_key("aa000002"));
        while let Ok((event, _)) = rx.try_recv() {
            assert_ne!(event, "send-message");
        }
    }
}
