//! Match only files selected in this dialog to an exact upcoming entry.
//! Check names privately. Until the listener confirms, nothing can play.
use super::*;
use w::dialog as d;

struct Match {
    entry: Entry,
    file: CopyFile,
    include: bool,
}
pub(super) struct Review {
    picked: usize,
    reading: Option<Receiver<Vec<Match>>>,
    matched: Vec<Match>,
}

// Keep punctuation and spaces significant. A second match in either
// direction is ambiguous even if one of the entries already has a file.
fn pairs(queue: &[Entry], paths: Vec<PathBuf>) -> Vec<(Entry, PathBuf)> {
    let mut files = std::collections::HashMap::new();
    for path in paths {
        let Some(name) = path.file_stem().and_then(|n| n.to_str()) else {
            continue;
        };
        files
            .entry(name.to_lowercase())
            .and_modify(|x| *x = None)
            .or_insert(Some(path));
    }
    let mut seen = std::collections::HashMap::new();
    for entry in queue {
        *seen.entry(entry.title.to_lowercase()).or_insert(0) += 1;
    }
    queue
        .iter()
        .filter_map(|entry| {
            let name = entry.title.to_lowercase();
            if seen[&name] != 1 || name == "untitled track" {
                return None;
            }
            Some((entry.clone(), files.remove(&name)??))
        })
        .collect()
}

impl Copies {
    pub(in super::super) fn match_files(
        &mut self,
        ctx: &eg::Context,
        upcoming: &[Entry],
    ) -> &'static str {
        if !self.can_add() {
            return "Wait for the current choice or forget a file first.";
        }
        let Some(paths) = rfd::FileDialog::new()
            .set_title("Match my files to upcoming tracks")
            .add_filter("My audio", FORMATS)
            .pick_files()
        else {
            return "";
        };
        self.prepare(ctx, upcoming, paths)
    }

    fn prepare(
        &mut self,
        ctx: &eg::Context,
        upcoming: &[Entry],
        paths: Vec<PathBuf>,
    ) -> &'static str {
        let picked = paths.len();
        if picked > 128 {
            return "Select up to 128 files at a time.";
        }
        let choices: Vec<_> = pairs(upcoming, paths)
            .into_iter()
            .filter(|(e, _)| !self.has(e))
            .take(SLOTS - self.choices.len())
            .collect();
        if choices.is_empty() {
            return "No unique matches. Choose a file beside each track instead.";
        }
        let (tx, rx) = mpsc::sync_channel(1);
        let wake = ctx.clone();
        self.review = Some(Review {
            picked,
            reading: Some(rx),
            matched: Vec::new(),
        });
        let _ = std::thread::Builder::new()
            .name("listen-match".into())
            .spawn(move || {
                let files = choices
                    .into_iter()
                    .filter_map(|(entry, path)| {
                        Some(Match {
                            entry,
                            file: CopyFile::open(path).ok()?,
                            include: true,
                        })
                    })
                    .collect();
                let _ = tx.send(files);
                wake.request_repaint();
            });
        ""
    }

    pub(in super::super) fn cancel_review(&mut self) -> bool {
        self.review.take().is_some()
    }

    pub(in super::super) fn reviewing(&self) -> bool {
        self.review.is_some()
    }

    pub(in super::super) fn review_files(
        &mut self,
        ui: &mut eg::Ui,
        p: Palette,
        upcoming: &[Entry],
        enabled: bool,
    ) {
        let Some(review) = &mut self.review else {
            return;
        };
        if let Some(reader) = &review.reading {
            match reader.try_recv() {
                Err(TryRecvError::Empty) => (),
                result => {
                    review.reading = None;
                    review.matched = result.unwrap_or_default();
                }
            }
        }
        ui.label(bold("Match my files", 16.));
        if review.reading.is_some() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label("Checking your selection…");
            });
        } else if review.matched.is_empty() {
            d::hint(
                ui,
                p,
                "Couldn’t open the matches. Choose regular audio files up to 20 MiB each.",
            );
        } else {
            d::hint(ui,p,&format!("Matched {} of {} files by title. Selected tracks play only on this device when they come up in this call.",review.matched.len(),review.picked));
            for row in &mut review.matched {
                ui.push_id(&row.entry.id, |ui| {
                    w::hand(ui.checkbox(&mut row.include, &row.entry.title));
                });
            }
            if review.matched.len() < review.picked {
                d::hint(ui,p,"The rest were skipped. Check for duplicate names, unsupported files or the 12-file limit.");
            }
        }
        let selected = review.matched.iter().any(|m| m.include);
        let mut apply = false;
        let mut cancel = false;
        ui.horizontal_wrapped(|ui| {
            if !review.matched.is_empty() {
                apply =
                    w::hand(ui.add_enabled(enabled && selected, eg::Button::new("Use selected")))
                        .clicked();
            }
            cancel = w::hand(ui.button("Cancel")).clicked();
        });
        if cancel {
            self.cancel_review();
        }
        if apply && enabled {
            if let Some(review) = self.review.take() {
                for m in review.matched {
                    if m.include
                        && upcoming.contains(&m.entry)
                        && self.can_add()
                        && !self.has(&m.entry)
                    {
                        self.choices.push((m.entry, m.file));
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::widgets::dialog::harness::Dialog;
    fn entry(id: usize, title: &str) -> Entry {
        Entry {
            id: id.to_string(),
            title: title.into(),
            who: "Ada".into(),
            owner: 8,
            upload: None,
        }
    }
    #[test]
    fn only_unambiguous_full_stems_from_the_selection_match() {
        let rows = [
            "Rain",
            "road",
            "ROAD",
            "A.B",
            "Moon 2",
            "Untitled track",
            "A",
        ]
        .into_iter()
        .enumerate()
        .map(|(n, x)| entry(n, x))
        .collect::<Vec<_>>();
        let files = [
            "one/Rain.mp3",
            "two/rain.wav",
            "ROAD.wav",
            "recordings/a.b.OGG",
            "Moon-2.wav",
            "Untitled track.mp3",
        ]
        .into_iter()
        .map(PathBuf::from)
        .collect();
        let matches = pairs(&rows, files);
        assert_eq!(matches.len(), 1);
        assert_eq!(matches[0].0.id, "3");
        assert_eq!(matches[0].1, PathBuf::from("recordings/a.b.OGG"));
    }
    fn reviewing() -> Queue {
        let mut q = Queue {
            open: true,
            current: Some(entry(1, "First")),
            matching: true,
            next: vec![entry(2, "Arrive"), entry(3, "Depart")],
            ..Default::default()
        };
        // Existing non-musical fixture files. No audio device or playback.
        assert_eq!(
            q.copies.prepare(
                &eg::Context::default(),
                &q.next,
                vec![
                    "assets/sounds/depart.wav".into(),
                    "assets/sounds/arrive.wav".into()
                ]
            ),
            ""
        );
        assert!(q.copies.reviewing() && !q.copies.can_add());
        q
    }
    #[test]
    fn private_review_never_plays_or_acts_on_the_room() {
        for size in [eg::vec2(520., 480.), eg::vec2(1280., 800.)] {
            let mut screen = Dialog::new(
                (reviewing(), Controls::default(), Instant::now()),
                size,
                |(q, a, now), ctx, p| {
                    assert!(q
                        .draw(
                            ctx,
                            p,
                            Rights {
                                user: 8,
                                manage: true
                            },
                            a,
                            *now,
                            &Default::default(),
                        )
                        .is_none());
                },
            );
            let t = Instant::now();
            while !screen.visible("Use selected") {
                assert!(t.elapsed().as_secs() < 3);
                std::thread::yield_now();
            }
            let q = &screen.item.0;
            assert!(q.copies.choices.is_empty() && !q.following && q.pending.is_none());
            assert!(!screen.visible("arrive.wav") && !screen.visible("Skip for all"));
            screen.click("Depart");
            screen.click("Use selected");
            let q = &screen.item.0;
            assert!(!q.copies.reviewing() && q.copies.has(&q.next[0]) && !q.copies.has(&q.next[1]));
            assert!(q.copies.can_add() && !q.following && q.pending.is_none());
        }
    }
    #[test]
    fn a_changed_queue_cannot_approve_a_pending_selection() {
        let mut q = reviewing();
        let audio = Controls::default();
        q.receive(
            "testroom",
            "music-queue-update",
            &json!({"channelCode":"testroom","queue":[{"id":"2","title":"Replacement"}]}),
            &audio,
        );
        assert!(!q.copies.reviewing() && q.copies.choices.is_empty());
        let mut q = reviewing();
        audio.deaf.store(true, Relaxed);
        q.tick(&audio, &eg::Context::default());
        assert!(!q.copies.reviewing() && q.copies.choices.is_empty());
    }
}
