use super::*;
use minisign_verify::PublicKey;
use serde::Deserialize;
use std::{io::Write, os::windows::io::AsHandle, process::Stdio, sync::mpsc};

const TAG: &str = "1.2.3-beta.10";

#[derive(Deserialize)]
struct Fixture {
    key: String,
    setup: String,
    json: String,
}

fn fixture() -> (PublicKey, Vec<u8>, String) {
    let f: Fixture = serde_json::from_str(include_str!("test-release.json")).unwrap();
    (
        PublicKey::from_base64(&f.key).unwrap(),
        f.json.into_bytes(),
        f.setup,
    )
}

#[test]
fn manifest_restricts_release_and_verifies_installer_bytes() {
    let (key, json, setup) = fixture();
    let tag = version(TAG).unwrap();
    assert!(manifest::parse_key("").is_err());
    assert!(manifest::parse_key("unconfigured").is_err());
    let release = manifest::parse(&json, &tag).unwrap();
    assert!(
        release
            .verify_setup(setup.as_bytes(), &key, || Ok(()))
            .is_ok()
    );
    assert!(
        release
            .verify_setup(b"different bytes".as_slice(), &key, || Ok(()))
            .is_err()
    );
    assert!(
        release
            .verify_setup(setup.as_bytes(), &key, || bail!("cancelled"))
            .is_err()
    );
    assert!(manifest::parse(&json, &version("1.2.3").unwrap()).is_err());
    let bad_url = std::str::from_utf8(&json)
        .unwrap()
        .replace("github.com", "other.invalid");
    assert!(manifest::parse(bad_url.as_bytes(), &tag).is_err());
    let mut altered: serde_json::Value = serde_json::from_slice(&json).unwrap();
    altered["platforms"]["windows-x86_64-nsis"]["signature"] = "invalid".into();
    assert!(manifest::parse(&serde_json::to_vec(&altered).unwrap(), &tag).is_err());
}

#[test]
fn manifest_accepts_optional_metadata_but_requires_unambiguous_installation_fields() -> Result<()> {
    let (key, json, setup) = fixture();
    let tag = version(TAG)?;
    let mut data: serde_json::Value = serde_json::from_slice(&json)?;
    data["notes"] = "New release".into();
    data["pub_date"] = "2026-01-02T04:04:05.123+01:00".into();
    data["extra"] = serde_json::json!({"revision": 3});
    data["platforms"]["future"] = serde_json::json!({});
    data["platforms"]["windows-x86_64-nsis"]["size"] = setup.len().into();
    manifest::parse(&serde_json::to_vec(&data)?, &tag)?.verify_setup(
        setup.as_bytes(),
        &key,
        || Ok(()),
    )?;
    let object = data.as_object_mut().unwrap();
    object.remove("notes");
    object.remove("pub_date");
    let minimal = serde_json::to_string(&data)?;
    manifest::parse(minimal.as_bytes(), &tag)?;
    for invalid in [
        minimal.replace(r#""schemaVersion":2"#, r#""schemaVersion":3"#),
        minimal.replace(r#""version":"#, r#""version":"1.0.0","version":"#),
        minimal.replace(r#""url":"#, r#""url":"other","url":"#),
        minimal.replace("windows-x86_64-nsis", "unsupported"),
        format!("{minimal}{}", " ".repeat(manifest::MANIFEST_LIMIT)),
    ] {
        assert!(manifest::parse(invalid.as_bytes(), &tag).is_err());
    }
    Ok(())
}

#[test]
fn channels_advance_only_to_supported_newer_releases() {
    let (_key, json, _) = fixture();
    let beta = manifest::parse(&json, &version(TAG).unwrap()).unwrap();
    assert!(beta.eligible(&version("1.2.3-beta.9").unwrap(), true));
    for installed in ["1.2.3", "2.0.0", "1.2.3-rc.0", TAG] {
        assert!(!beta.eligible(&version(installed).unwrap(), true));
    }
    assert!(!beta.eligible(&version("0.1.0").unwrap(), false));
    for invalid in [
        "65536.0.0",
        "1.0.0+build",
        "1.0.0-beta.20000",
        "1.0.0-nightly.0",
        "v1.0.0",
    ] {
        assert!(version(invalid).is_err());
    }
}

#[test]
fn earlier_recording_recovery_errors_block_install_after_status_was_read() -> Result<()> {
    let root = tempfile::tempdir()?;
    let orphan = root.path().join("spool/jobs/Session-a-b-c");
    fs::create_dir_all(&orphan)?;
    let mut capture = crate::capture::Capture::new(root.path().to_owned(), root.path().to_owned())?;
    assert!(!capture.poll().is_empty());
    assert!(capture.check_update_exports(false).is_err());
    capture.stop()?;
    assert!(capture.check_update_exports(true).is_err());
    assert!(orphan.is_dir());
    Ok(())
}

#[test]
fn download_aborts_before_writing_into_recording_reserve() -> Result<()> {
    let runtime = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let mut file = tempfile::tempfile()?;
    for (before, streaming) in [(0, 0), (1000, 1)] {
        let response = http::Response::builder().body("setup payload")?.into();
        let mut available = [before, streaming].into_iter();
        let result = runtime.block_on(network::write_setup(
            response,
            &mut file,
            || Ok(crate::capture::FREE_SPACE_RESERVE + available.next().unwrap()),
            |_, _| {},
        ));
        assert!(result.is_err());
        assert_eq!(file.metadata()?.len(), 0);
    }
    Ok(())
}

#[test]
fn inert_child() {
    if std::env::var_os("CLIPP_INERT_UPDATE_TEST").is_some() {
        let _ = io::stdin().read(&mut [0]);
    }
}

#[test]
fn inert_coordinator() -> Result<()> {
    let args: Vec<_> = std::env::args().collect();
    let Some(events) = args
        .windows(2)
        .find(|a| a[0] == "--skip" && a[1].contains('.'))
    else {
        return Ok(());
    };
    let signals = launcher::Signals::inherited(&events[1])?;
    launcher::signal(&signals.ready)?;
    installation::wait_exit(&signals.commit, 10_000)?;
    launcher::signal(&signals.ready)?;
    Ok(())
}

#[test]
fn protected_coordinator_acknowledges_over_inherited_events() -> Result<()> {
    let staging = tempfile::tempdir()?;
    let exe = staged_test_image(staging.path())?;
    let (child, signals) =
        launcher::coordinator(&exe, "--exact updates::tests::inert_coordinator --skip")?;
    launcher::wait_signal(&signals.ready, &child, 10_000)?;
    launcher::reset(&signals.ready)?;
    launcher::signal(&signals.commit)?;
    installation::wait_exit(&child, 10_000)?;
    assert!(launcher::signalled(&signals.ready)?);
    Ok(())
}
pub(super) fn staged_test_image(dir: &Path) -> Result<PathBuf> {
    let image = dir.join("coordinator.exe");
    fs::copy(std::env::current_exe()?, &image)?;
    Ok(image.canonicalize()?)
}

#[test]
fn cleanup_removes_only_managed_files_and_respects_live_locks() -> Result<()> {
    let root = tempfile::tempdir()?;
    let cache = root.path().join("updates");
    let owned = cache.join("job-A12b3c");
    let foreign = cache.join("job-documents");
    fs::create_dir_all(&owned)?;
    fs::create_dir_all(&foreign)?;
    for path in [&owned, &foreign] {
        fs::write(path.join("setup.exe"), "fixture")?;
        fs::write(path.join("coordinator.exe"), "fixture")?;
    }
    let live = installation::lock(&owned.join("coordinator.exe"), false)?;
    installation::clean_staging(root.path());
    assert!(owned.join("setup.exe").is_file());
    drop(live);
    installation::clean_staging(root.path());
    assert!(!owned.exists());
    assert!(foreign.join("setup.exe").is_file());
    Ok(())
}

#[test]
fn verified_download_handoff_waits_for_exact_child_and_recovers_on_failure() -> Result<()> {
    let dir = tempfile::tempdir()?;
    let (key, json, setup) = fixture();
    let tag = version(TAG)?;
    let installed = version("1.0.0")?;
    let release = manifest::parse(&json, &tag)?;
    let rt = tokio::runtime::Builder::new_current_thread()
        .enable_all()
        .build()?;
    let cache = dir.path().join("updates");
    let (stop, cancelled) = watch::channel(false);
    let progress = Progress::default();
    let download = |body: String| {
        let response = http::Response::builder()
            .header("Content-Length", body.len())
            .body(body)
            .unwrap()
            .into();
        rt.block_on(stage(
            &cache,
            &release,
            &key,
            cancelled.clone(),
            &progress,
            response,
        ))
    };
    assert!(download("tampered".into()).is_err());
    stop.send_replace(true);
    assert!(download(setup.clone()).is_err());
    assert_eq!(fs::read_dir(&cache)?.count(), 0);
    stop.send_replace(false);
    let staged = download(setup.clone())?;
    assert_eq!(progress.received.load(Relaxed), setup.len() as u64);
    let path = staged.dir.path().join("setup.exe");
    assert!(File::create(&path).is_err());
    assert!(fs::remove_file(&path).is_err());
    fs::write(staged.dir.path().join("latest.json"), &json)?;
    assert!(helper::verified_setup(staged.dir.path(), &tag, &installed, false, &key).is_err());
    let guard = helper::verified_setup(staged.dir.path(), &tag, &installed, true, &key)?;
    let mut child = crate::media_process::media_command(&std::env::current_exe()?)
        .args(["--exact", "updates::tests::inert_child", "--nocapture"])
        .env("CLIPP_INERT_UPDATE_TEST", "1")
        .stdin(Stdio::piped())
        .stdout(Stdio::null())
        .spawn()?;
    let handle = child.as_handle().try_clone_to_owned()?;
    let mut dispatched = false;
    assert!(
        helper::authorized_install(
            || installation::wait_exit(&handle, 1),
            || Ok(true),
            || {
                dispatched = true;
                Ok(())
            }
        )
        .is_err()
    );
    assert!(!dispatched);
    child.stdin.take().unwrap().write_all(b"x")?;
    helper::authorized_install(
        || installation::wait_exit(&handle, 10_000),
        || Ok(true),
        || {
            assert!(child.try_wait()?.unwrap().success());
            dispatched = true;
            Ok(())
        },
    )?;
    assert!(dispatched);
    assert!(
        helper::authorized_install(|| Ok(()), || Ok(false), || panic!("unauthorized setup"))
            .is_err()
    );
    assert!(
        helper::authorized_install(|| Ok(()), || Ok(true), || bail!("simulated setup failure"))
            .is_err()
    );
    drop(guard);
    drop(staged.locked);
    fs::write(&path, "replaced")?;
    assert!(helper::verified_setup(staged.dir.path(), &tag, &installed, true, &key).is_err());
    helper::write_json(
        dir.path(),
        "update-result.json",
        &helper::Outcome {
            success: false,
            message: "simulated setup failure".into(),
        },
    )?;
    assert!(!helper::take_outcome(dir.path()).unwrap().success);
    assert!(helper::take_outcome(dir.path()).is_none());
    Ok(())
}

#[test]
fn preference_edits_keep_future_fields_and_preserve_unreadable_files() -> Result<()> {
    let root = tempfile::tempdir()?;
    let path = root.path().join(PREFS);
    let extra = r#"{"id":1234567890123456789012345}"#;
    fs::write(
        &path,
        format!("\u{feff}{{\"future\":{extra},\"auto_check\":false}}"),
    )?;
    let (events, _) = mpsc::sync_channel(2);
    let mut updater = Updates::new(root.path(), events);
    updater.preferences(Some(true), None)?;
    let prefs = Preferences::read(root.path())?;
    assert!(!prefs.auto_check && prefs.allow_prereleases);
    assert_eq!(prefs.extra["future"].get(), extra);

    for contents in [
        r#"{"auto_check":false,"auto_check":true}"#.to_owned(),
        r#"{"allow_prereleases":"yes"}"#.to_owned(),
        format!(r#"{{"future":"{}"}}"#, "x".repeat(4070)),
        " ".repeat(4097),
    ] {
        fs::write(&path, &contents)?;
        assert!(updater.preferences(Some(false), None).is_err());
        assert!(updater.status().allow_prereleases);
        assert_eq!(fs::read_to_string(&path)?, contents);
    }
    Ok(())
}

#[test]
fn cancelling_invalidates_completion_and_channel_change_discards_offer() -> Result<()> {
    let root = tempfile::tempdir()?;
    let (events, rx) = mpsc::sync_channel(2);
    let mut updater = Updates::new(root.path(), events);
    assert!(updater.status().auto_check);
    assert!(!updater.status().allow_prereleases);
    assert!(updater.install().is_err());
    assert!(updater.download().is_err());
    updater.start(Phase::Checking, 2, |_, _| std::future::pending())?;
    assert!(updater.preferences(Some(true), None).is_err());
    updater.cancel()?;
    let Event::Updated(outcome) = rx.recv_timeout(Duration::from_secs(3))? else {
        panic!("unexpected event")
    };
    assert!(updater.finish(*outcome).is_none());
    assert_eq!(updater.status().phase, Phase::Cancelled);
    let (_, signed, _) = fixture();
    updater.start(Phase::Checking, 2, move |_, _| async move {
        Ok(Completion::Checked(Some((version(TAG)?, signed))))
    })?;
    let Event::Updated(outcome) = rx.recv_timeout(Duration::from_secs(3))? else {
        panic!("unexpected event")
    };
    updater.finish(*outcome);
    assert_eq!(updater.status().phase, Phase::Available);
    updater.preferences(Some(true), Some(false))?;
    assert!(updater.offer.is_none());
    assert!(updater.install().is_err());
    let prefs = Preferences::read(root.path())?;
    assert!(!prefs.auto_check && prefs.allow_prereleases);
    Ok(())
}
