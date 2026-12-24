// Included in the previous tag's install module only on the disposable Linux runner.
// Exercise that client's real update selection, verification, staging and recovery.
#[test]
#[ignore = "downloads two published Linux clients and runs their health checks"]
fn previous_client_upgrade() {
    use std::sync::atomic::AtomicU64;

    let previous = env!("CARGO_PKG_VERSION");
    let expected = std::env::var("HAVEN_VERIFY_RELEASE").unwrap();
    let progress = AtomicU64::new(0);
    let old = super::release::smoke_previous()
        .download(&progress)
        .unwrap();
    let update = super::release::check(true)
        .unwrap()
        .expect("upgrade available");
    assert_eq!(update.version.to_string(), expected);
    let new = update.download(&progress).unwrap();
    let health = |path: &Path, version: &str| {
        Command::new(path)
            .args(["--update-health-check", version])
            .status()
            .is_ok_and(|status| status.success())
    };

    let home = Stage::create(&std::env::temp_dir()).unwrap();
    let (exe, _) = prepare(&home, &old.bytes).unwrap();
    let installed = target(&exe).unwrap();
    assert!(health(&installed, previous));
    let mut stage = Stage::create(&home.dir).unwrap();
    let (next, test) = prepare(&stage, &new.bytes).unwrap();
    assert!(health(&test, &expected));
    assert!(replace(&mut stage, &installed, &next, |_| false).is_err());
    assert!(health(&installed, previous));
    replace(&mut stage, &installed, &next, |path| {
        health(path, &expected)
    })
    .unwrap();
    assert!(health(&installed, &expected));
    println!("Verified {previous} to {expected}, including recovery after a failed launch");
}
