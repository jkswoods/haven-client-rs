use super::*;
use crate::media::artwork::Cache;
const IMAGE: &[u8] = include_bytes!("../../../../assets/icon.png");
const URL: &str = "https://example.org/cover.png?token=do-not-record";
const TTL: Duration = Duration::from_secs(3600);

fn test_disk(name: &str) -> Disk {
    let root = crate::configuration().join(format!("art-test-{name}"));
    fs::create_dir_all(&root).unwrap();
    Disk::new(root, 2 * (IMAGE.len() as u64 + HEADER))
}
fn viewer() -> Scope {
    Scope::new("https://example.org", "viewer").unwrap()
}

#[cfg(unix)]
#[test]
fn cache_operations_do_not_follow_a_replaced_directory() {
    let external = test_disk("outside");
    let link = crate::configuration().join("art-test-directory-link");
    let disk = Disk::new(link.clone(), external.limit);
    let user = viewer();
    let outside = user.slot(&external, URL, 0);
    outside.store(IMAGE, TTL).unwrap();
    std::os::unix::fs::symlink(&external.root, &link).unwrap();
    let slot = user.slot(&disk, URL, 0);
    assert!(slot.read().is_none());
    assert!(slot.store(IMAGE, TTL).is_err());
    assert!(disk.usage().is_err());
    assert!(disk.begin_clear());
    assert!(disk.clear().is_err());
    assert_eq!(outside.read().as_deref(), Some(IMAGE));
    fs::remove_file(link).unwrap();
    assert!(external.begin_clear());
    external.clear().unwrap();
}

#[test]
fn the_clear_button_reports_usage_and_clears_the_test_cache() {
    use crate::{eg, media::artwork::CacheControls, widgets::dialog::harness::Dialog};
    let before = DISK.generation();
    let user = viewer();
    let slot = user.slot(&DISK, URL, before);
    slot.store(IMAGE, TTL).unwrap();
    let mut screen = Dialog::new(
        CacheControls::default(),
        eg::vec2(520., 480.),
        |state, ctx, p| {
            eg::Window::new("Link previews").show(ctx, |ui| {
                ui.set_width(375.);
                state.show(ui, p);
            });
        },
    );
    let wait = |screen: &mut Dialog<CacheControls>| {
        let start = std::time::Instant::now();
        while !screen.visible("Clear cache") || screen.item.task.is_some() {
            assert!(start.elapsed() < Duration::from_secs(4));
            std::thread::yield_now();
        }
    };
    wait(&mut screen);
    assert_eq!(screen.item.usage, Some(IMAGE.len() as u64 + HEADER));
    screen.click("Clear cache");
    wait(&mut screen);
    assert_eq!(screen.item.usage, Some(0));
    assert!(screen
        .item
        .notice
        .as_deref()
        .is_some_and(|s| s.starts_with("Cleared ")));
    assert_eq!(DISK.generation(), before + 2);
    assert!(slot.read().is_none());
}

#[test]
fn offline_relaunch_reuses_artwork_for_the_same_server_and_account_only() {
    let disk = test_disk("restart");
    let user = viewer();
    let slot = || user.slot(&disk, URL, disk.generation());
    Cache::default()
        .load(URL, 48, Some(slot()), || Ok((IMAGE.to_vec(), TTL)))
        .unwrap();
    let restart = Disk::new(disk.root.clone(), disk.limit);
    let bigger = Cache::default()
        .load(URL, 128, Some(user.slot(&restart, URL, 0)), || {
            panic!("unnecessary download")
        })
        .unwrap();
    assert!(bigger[0].0.size[0] > 48);
    assert!(Scope::new("", "account").is_none());
    for other in [
        Scope::new("https://another.example.org", "viewer"),
        Scope::new("https://example.org", "other"),
    ] {
        assert!(other.unwrap().slot(&restart, URL, 0).read().is_none());
    }
    let files = scan(&disk.root).unwrap();
    assert_eq!(files.len(), 1);
    assert_eq!(fs::read(disk.root.join(&slot().name)).unwrap()[8..], *IMAGE);
    assert!(disk.begin_clear());
    assert_eq!(disk.clear().unwrap(), IMAGE.len() as u64 + HEADER);
    assert!(slot().read().is_none());
}

#[test]
fn cache_limit_protects_recent_images_and_clear_invalidates_in_flight_writes() {
    let disk = test_disk("limit");
    let user = viewer();
    let a = user.slot(&disk, "a", 0);
    let b = user.slot(&disk, "b", 0);
    let c = user.slot(&disk, "c", 0);
    a.store(IMAGE, TTL).unwrap();
    b.store(IMAGE, TTL).unwrap();
    // Deterministic LRU order even on filesystems with coarse timestamps.
    disk.files
        .lock()
        .unwrap()
        .as_mut()
        .unwrap()
        .get_mut(&b.name)
        .unwrap()
        .1 = UNIX_EPOCH;
    assert_eq!(a.read().as_deref(), Some(IMAGE));
    c.store(IMAGE, TTL).unwrap();
    assert!(b.read().is_none() && a.read().is_some() && c.read().is_some());
    assert_eq!(scan(&disk.root).unwrap().len(), 2);
    assert_eq!(disk.usage().unwrap(), disk.limit);
    let keep = disk.root.join("keep.txt");
    fs::write(&keep, b"unrelated").unwrap();
    assert!(disk.begin_clear());
    assert!(!disk.begin_clear());
    let during = user.slot(&disk, "d", disk.generation());
    assert!(a.read().is_none());
    assert_eq!(disk.clear().unwrap(), disk.limit);
    assert_eq!(disk.usage().unwrap(), 0);
    a.store(IMAGE, TTL).unwrap();
    during.store(IMAGE, TTL).unwrap();
    assert!(scan(&disk.root).unwrap().is_empty());
    assert_eq!(fs::read(&keep).unwrap(), b"unrelated");
    fs::remove_file(keep).unwrap();
    user.slot(&disk, "e", disk.generation())
        .store(IMAGE, TTL)
        .unwrap();
    assert_eq!(scan(&disk.root).unwrap().len(), 1);
    assert!(disk.begin_clear());
    disk.clear().unwrap();
}

#[test]
fn corrupt_or_expired_artwork_falls_back_and_undecodable_responses_never_persist() {
    let disk = test_disk("corrupt");
    let user = viewer();
    let slot = || user.slot(&disk, URL, 0);
    let path = disk.root.join(&slot().name);
    assert!(Cache::default()
        .load(URL, 64, Some(slot()), || Ok((
            b"<html>offline".to_vec(),
            TTL
        )))
        .is_err());
    assert!(!path.exists());
    slot().store(IMAGE, TTL).unwrap();
    let mut contents = fs::read(&path).unwrap();
    contents[8..].fill(0);
    fs::write(&path, contents).unwrap();
    Cache::default()
        .load(URL, 64, Some(slot()), || Ok((IMAGE.to_vec(), TTL)))
        .unwrap();
    assert_eq!(slot().read().as_deref(), Some(IMAGE));
    let mut file = OpenOptions::new().write(true).open(path).unwrap();
    file.write_all(&[0; 8]).unwrap();
    drop(file);
    assert!(slot().read().is_none());
    assert!(disk.begin_clear());
    disk.clear().unwrap();
}

#[test]
fn honour_proxy_cache_control_and_keep_no_store_out_of_both_source_caches() {
    let mut headers = ureq::http::HeaderMap::new();
    assert_eq!(lifetime(&headers), Duration::from_secs(WEEK));
    headers.insert("cache-control", "private, max-age=3600".parse().unwrap());
    assert!(lifetime(&headers).is_zero());
    headers.insert("cache-control", "public, max-age=3600".parse().unwrap());
    headers.insert("age", "30".parse().unwrap());
    assert_eq!(lifetime(&headers), Duration::from_secs(3570));
    headers.append("cache-control", "No-Store".parse().unwrap());
    let ttl = lifetime(&headers);
    assert!(ttl.is_zero());
    let disk = test_disk("directives");
    let user = viewer();
    let cache = Cache::default();
    cache
        .load(URL, 64, Some(user.slot(&disk, URL, 0)), || {
            Ok((IMAGE.to_vec(), ttl))
        })
        .unwrap();
    assert!(cache
        .load(URL, 192, None, || Err("not stored".into()))
        .is_err());
    assert!(scan(&disk.root).unwrap().is_empty());
}
