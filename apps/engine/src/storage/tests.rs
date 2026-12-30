use super::{
    Library,
    files::{copy_new, publish_new},
    queries::MAX_RETURNED_BOOKMARKS,
    video::QUICK_JOB,
};
use crate::media_process::{invoke, media_command};
use clipp_protocol::Clip;
use std::{
    fs,
    path::{Path, PathBuf},
};

#[test]
fn latest_clip_uses_only_available_published_clips_in_library_order() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let reader = Library::open_catalog(lib.root.clone()).unwrap();
    let media = lib.root.join("media");
    assert_eq!(reader.latest_clip().unwrap(), None);
    for (id, kind, created, ready) in [
        ("Edit-a", "clip", 1, true),
        ("Clip-a", "clip", 2, true),
        ("Clip-b", "clip", 2, true),
        ("Clip-c", "clip", 3, false),
        ("Clip-d", "clip", 4, true),
        ("Session-a", "session", 5, true),
        ("Import-a", "import", 6, true),
        ("Screenshot-a", "screenshot", 7, true),
    ] {
        let extension = if kind == "screenshot" { "png" } else { "mp4" };
        let filename = format!("{id}.{extension}");
        fs::write(media.join(&filename), b"x").unwrap();
        lib.db
            .execute(
                "INSERT INTO clips (id,title,filename,kind,duration_ms,created_ms,bytes,ready)
                 VALUES (?1,'Test',?2,?3,10,?4,1,?5)",
                rusqlite::params![id, filename, kind, created, ready],
            )
            .unwrap();
    }
    fs::write(lib.root.join("outside.mp4"), b"x").unwrap();
    lib.db
        .execute(
            "UPDATE clips SET filename='../outside.mp4' WHERE id='Clip-d'",
            [],
        )
        .unwrap();
    assert_eq!(
        reader.latest_clip().unwrap(),
        Some(media.join("Clip-b.mp4"))
    );
    lib.trash("Clip-b").unwrap();
    assert_eq!(
        reader.latest_clip().unwrap(),
        Some(media.join("Clip-a.mp4"))
    );
    fs::remove_file(media.join("Clip-a.mp4")).unwrap();
    assert_eq!(
        reader.latest_clip().unwrap(),
        Some(media.join("Edit-a.mp4"))
    );
    lib.trash("Edit-a").unwrap();
    assert_eq!(reader.latest_clip().unwrap(), None);
}

pub(super) fn media_tools() -> (PathBuf, PathBuf) {
    #[cfg(unix)]
    let dir = crate::media_process::media_dir().unwrap();
    #[cfg(windows)]
    let dir = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/media");
    let tool = |name| {
        let path = dir.join(clipp_protocol::media::executable(name));
        assert!(
            path.is_file(),
            "Missing {}. Fetch the media tools before running tests.",
            path.display()
        );
        path
    };
    (tool("ffmpeg"), tool("ffprobe"))
}

#[test]
fn game_filter_counts_before_paging_and_preserves_older_libraries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let legacy = rusqlite::Connection::open(root.join("library.sqlite3")).unwrap();
    legacy.execute_batch("CREATE TABLE clips (id TEXT PRIMARY KEY, title TEXT NOT NULL, filename TEXT UNIQUE NOT NULL, kind TEXT NOT NULL, duration_ms INTEGER NOT NULL, created_ms INTEGER NOT NULL, bytes INTEGER NOT NULL, ready INTEGER NOT NULL, trashed INTEGER NOT NULL DEFAULT 0);
        INSERT INTO clips VALUES ('Import-a','Legacy','Import-a.mp4','import',10,1,1,1,0);").unwrap();
    drop(legacy);
    let mut lib = Library::open(root, PathBuf::new(), PathBuf::new()).unwrap();
    assert!(lib.detail("Import-a").unwrap().game.is_none());
    let fixtures = lib.db.transaction().unwrap();
    for i in 0..132 {
        let name = if i < 3 {
            "Game".into()
        } else {
            format!("Game {i:03}")
        };
        fixtures
            .execute(
                "INSERT INTO clips (id,title,filename,kind,duration_ms,created_ms,bytes,ready,game)
            VALUES (?1,'Replay clip',?1||'.mp4','clip',10,?2,1,1,?3)",
                rusqlite::params![format!("Clip-a-b-{i:x}"), i, name],
            )
            .unwrap();
    }
    fixtures.commit().unwrap();
    let page = lib
        .browse(
            false,
            1,
            1,
            "replay",
            ("clip", &["Game".into()]),
            (true, false),
        )
        .unwrap();
    assert_eq!(page.total, 3);
    assert_eq!(page.clips[0].id, "Clip-a-b-1");
    assert_eq!(page.games.len(), clipp_protocol::GAME_PAGE_SIZE);
    assert_eq!(
        lib.game_names(false, page.games.last().unwrap())
            .unwrap()
            .len(),
        2
    );
    let combined = lib
        .browse(
            false,
            2,
            2,
            "replay",
            ("clip", &["Game".into(), "Game 004".into()]),
            (true, false),
        )
        .unwrap();
    assert_eq!(combined.total, 4);
    assert_eq!(
        combined
            .clips
            .iter()
            .map(|clip| clip.id.as_str())
            .collect::<Vec<_>>(),
        ["Clip-a-b-2", "Clip-a-b-4"]
    );
    lib.trash("Clip-a-b-1").unwrap();
    assert_eq!(
        lib.browse(true, 0, 24, "", ("", &["Game".into()]), (false, false))
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        lib.browse(false, 0, 24, "", ("", &["Game".into()]), (false, false))
            .unwrap()
            .total,
        2
    );
    assert_eq!(
        lib.browse(false, 0, 24, "", ("", &[]), (false, false))
            .unwrap()
            .total,
        132
    );
}

#[test]
fn unmarked_sessions_require_known_empty_bookmarks() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let session = |id: &str, game: &str| {
        lib.db
            .execute(
                "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready,game)
                 VALUES(?1,?1,?1||'.mp4','session',10,1,1,1,?2)",
                [id, game],
            )
            .unwrap();
        dir.path().join(format!("media/{id}.bookmarks.json"))
    };
    session("Session-1", "Arena"); // Legacy recording without a sidecar.
    // The same empty JSON at the byte limit and one byte over it.
    let mut empty = br#"{"timestamps_ms":[]}"#.to_vec();
    empty.resize(MAX_RETURNED_BOOKMARKS * 21 + 1024, b' ');
    fs::write(session("Session-2", "Arena"), &empty).unwrap();
    empty.push(b' ');
    fs::write(session("Session-6", "Arena"), empty).unwrap();
    fs::write(session("Session-3", "Other"), r#"{"timestamps_ms":[11]}"#).unwrap();
    let mut times = vec![11];
    times.extend([10; MAX_RETURNED_BOOKMARKS + 1]);
    fs::write(
        session("Session-4", "Arena"),
        serde_json::json!({"timestamps_ms": times}).to_string(),
    )
    .unwrap();
    fs::write(session("Session-5", "Arena"), r#"{"timestamps_ms":["#).unwrap();
    fs::create_dir(session("Session-7", "Arena")).unwrap();
    #[cfg(unix)]
    std::os::unix::fs::symlink("missing.json", session("Session-8", "Arena")).unwrap();
    #[cfg(windows)]
    let _lock = {
        use std::os::windows::fs::OpenOptionsExt;
        let path = session("Session-8", "Arena");
        fs::write(&path, r#"{"timestamps_ms":[5]}"#).unwrap();
        fs::File::options()
            .read(true)
            .share_mode(0)
            .open(path)
            .unwrap()
    };

    let catalog = Library::open_catalog(dir.path().into()).unwrap();
    let browse = |kind, games: &[String], offset, limit| {
        catalog
            .browse(false, offset, limit, "", (kind, games), (true, false))
            .unwrap()
    };
    let all = browse("session", &[], 0, 10);
    assert_eq!(all.total, 8);
    assert_eq!(all.clips.len(), 8);
    for clip in all.clips {
        let marks = catalog.detail(&clip.id).unwrap().bookmarks_ms;
        if clip.id == "Session-4" {
            assert_eq!(marks, vec![10; MAX_RETURNED_BOOKMARKS]);
        } else {
            assert!(marks.is_empty(), "{}", clip.id);
        }
    }

    assert_unmarked_sessions(&catalog, &["Session-1", "Session-2", "Session-3"]);
    let page = browse("unmarked_sessions", &["Arena".into()], 1, 1);
    assert_eq!(page.total, 2);
    assert_eq!(page.clips.len(), 1);
    assert_eq!(page.clips[0].id, "Session-2");
}

#[test]
fn unmarked_sessions_exclude_an_unavailable_media_directory() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = bookmark_catalog(dir.path());
    let media = dir.path().join("media");
    let offline = dir.path().join("offline");
    let sidecar = media.join("Session-a.bookmarks.json");
    fs::write(&sidecar, r#"{"timestamps_ms":[5]}"#).unwrap();
    assert_eq!(catalog.detail("Session-a").unwrap().bookmarks_ms, [5]);

    fs::rename(&media, &offline).unwrap();
    assert!(catalog.detail("Session-a").unwrap().bookmarks_ms.is_empty());
    assert_unmarked_sessions(&catalog, &[]);

    fs::rename(&offline, &media).unwrap();
    assert_eq!(catalog.detail("Session-a").unwrap().bookmarks_ms, [5]);
    assert_unmarked_sessions(&catalog, &[]);
    fs::remove_file(sidecar).unwrap();
    assert_unmarked_sessions(&catalog, &["Session-a"]);
}

#[test]
fn unmarked_sessions_require_a_bookmark_object() {
    let dir = tempfile::tempdir().unwrap();
    let catalog = bookmark_catalog(dir.path());
    let sidecar = dir.path().join("media/Session-a.bookmarks.json");
    fs::write(&sidecar, "[[5]]").unwrap();
    assert_eq!(catalog.detail("Session-a").unwrap().bookmarks_ms, [5]);
    assert_unmarked_sessions(&catalog, &[]);
    fs::write(&sidecar, r#"  {"timestamps_ms":[]}"#).unwrap();
    assert_unmarked_sessions(&catalog, &["Session-a"]);

    fs::write(&sidecar, "[[]]").unwrap();
    assert!(catalog.detail("Session-a").unwrap().bookmarks_ms.is_empty());
    assert_unmarked_sessions(&catalog, &[]);
}

fn bookmark_catalog(root: &Path) -> Library {
    let lib = Library::open(root.into(), PathBuf::new(), PathBuf::new()).unwrap();
    lib.db
        .execute(
            "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
             VALUES('Session-a','Test','Session-a.mp4','session',10,1,1,1)",
            [],
        )
        .unwrap();
    Library::open_catalog(root.into()).unwrap()
}

#[track_caller]
fn assert_unmarked_sessions(catalog: &Library, expected: &[&str]) {
    let page = catalog
        .browse(false, 0, 10, "", ("unmarked_sessions", &[]), (true, false))
        .unwrap();
    assert_eq!(page.total, expected.len() as u64);
    assert_eq!(
        page.clips
            .iter()
            .map(|clip| clip.id.as_str())
            .collect::<Vec<_>>(),
        expected
    );
}

#[test]
fn games_page_counts_visible_videos_and_uses_the_latest_thumbnail() {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let fixtures = lib.db.transaction().unwrap();
    for (id, kind, created, ready, trashed, game) in [
        ("Session-z", "session", 1, 1, 0, Some("Arena")),
        ("Session-b", "session", 2, 1, 0, Some("Arena")),
        ("Clip-a", "clip", 2, 1, 0, Some("Arena")),
        ("Screenshot-c", "screenshot", 3, 1, 0, Some("Arena")),
        ("Clip-d", "clip", 4, 1, 1, Some("Arena")),
        ("Clip-e", "clip", 5, 0, 0, Some("Arena")),
        ("Import-f", "import", 6, 1, 0, Some("arena")),
        ("Clip-g", "clip", 7, 1, 0, Some("Zone 100%")),
        ("Clip-h", "clip", 8, 1, 2, Some("Deleted")),
        ("Screenshot-i", "screenshot", 9, 1, 0, Some("Photo")),
        ("Clip-j", "clip", 10, 1, 0, Some("")),
        ("Clip-k", "clip", 11, 1, 0, None),
        ("Clip-l", "clip", 12, 0, 0, Some("Pending")),
    ] {
        fixtures
            .execute(
                "INSERT INTO clips (id,title,filename,kind,duration_ms,created_ms,bytes,ready,trashed,game)
                 VALUES (?1,'Test',?1||'.mp4',?2,10,?3,1,?4,?5,?6)",
                rusqlite::params![id, kind, created, ready, trashed, game],
            )
            .unwrap();
    }
    fixtures.commit().unwrap();
    let thumbnail = lib.thumbnail_path("Session-b");
    fs::write(&thumbnail, b"jpg").unwrap();
    let catalog = Library::open_catalog(dir.path().into()).unwrap();
    let (total, games) = catalog.games("", 0, 2).unwrap();
    assert_eq!(total, 3);
    assert_eq!(games.len(), 2);
    assert_eq!(games[0].name, "Arena");
    assert_eq!(games[0].count, 3);
    assert_eq!(games[0].thumbnail, Some(thumbnail));
    assert_eq!(games[1].name, "arena");
    assert_eq!(games[1].count, 1);
    assert!(games[1].thumbnail.is_none());

    let (total, page) = catalog.games("rEN", 1, 1).unwrap();
    assert_eq!(total, 2);
    assert_eq!(page, games[1..]);
    assert_eq!(catalog.games("rEN", 2, 1).unwrap(), (2, Vec::new()));
    assert_eq!(catalog.games("missing", 0, 1).unwrap(), (0, Vec::new()));
    let (total, page) = catalog.games("%", 0, 1).unwrap();
    assert_eq!(total, 1);
    assert_eq!(page[0].name, "Zone 100%");
    lib.trash("Clip-g").unwrap();
    assert_eq!(catalog.games("%", 0, 1).unwrap(), (0, Vec::new()));
}

#[test]
fn pending_import_and_trash_survive_restart() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let open = || Library::open(root.clone(), PathBuf::new(), PathBuf::new()).unwrap();
    let lib = open();
    let filename = "Import-a.mp4";
    let clip = Clip {
        favorite: false,
        id: "Import-a".into(),
        title: "Test".into(),
        path: root.join("media").join(filename),
        thumbnail: None,
        game: None,
        game_icon: None,
        kind: "import".into(),
        duration_ms: 1000,
        created_ms: 1000,
        bytes: 3,
        trashed: false,
        bookmarks_ms: Vec::new(),
    };
    let staging = clip.path.with_extension("part");
    lib.db
        .execute_batch(
            "CREATE TEMP TRIGGER fail_insert BEFORE INSERT ON clips
         BEGIN SELECT RAISE(ABORT,'insert failed'); END;",
        )
        .unwrap();
    fs::write(&staging, b"mp4").unwrap();
    assert!(lib.journal(&clip, filename, &staging, None).is_err());
    assert!(!staging.exists());
    lib.db.execute_batch("DROP TRIGGER fail_insert").unwrap();
    fs::write(&staging, b"mp4").unwrap();
    lib.journal(&clip, filename, &staging, None).unwrap();
    assert!(lib.list(false, 0, 10).unwrap().is_empty());
    fs::write(lib.thumbnail_path(&clip.id), b"jpg").unwrap();
    drop(lib);

    let lib = open();
    lib.recover().unwrap();
    let reader = Library::open_catalog(root.clone()).unwrap();
    reader.favorite(&clip.id, true).unwrap();
    assert!(lib.detail(&clip.id).unwrap().favorite);
    reader.favorite(&clip.id, false).unwrap();
    let recovered = reader.detail(&clip.id).unwrap();
    assert_eq!(recovered.duration_ms, 1000);
    assert_eq!(
        reader
            .browse(false, 0, 24, "tEsT", ("", &[]), (true, false))
            .unwrap()
            .total,
        1
    );
    assert_eq!(
        reader
            .browse(false, 0, 24, "", ("session", &[]), (false, false))
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        reader
            .browse(false, 1, 24, "Test", ("import", &[]), (false, false))
            .unwrap()
            .clips
            .len(),
        0
    );
    assert!(recovered.thumbnail.is_some());
    lib.trash(&clip.id).unwrap();
    drop(lib);

    let lib = open();
    assert!(reader.list(false, 0, 10).unwrap().is_empty());
    assert_eq!(reader.list(true, 0, 10).unwrap().len(), 1);
    lib.restore(&clip.id).unwrap();
    assert_eq!(reader.list(false, 0, 10).unwrap().len(), 1);
    assert!(clip.path.exists());
    assert!(lib.purge(&clip.id).is_err());
    let outside = root.join("outside.mp4");
    fs::write(&outside, b"keep").unwrap();
    lib.trash(&clip.id).unwrap();
    lib.db
        .execute(
            "UPDATE clips SET filename='../outside.mp4' WHERE id=?1",
            [&clip.id],
        )
        .unwrap();
    assert!(lib.purge(&clip.id).is_err());
    assert_eq!(fs::read(outside).unwrap(), b"keep");
}

#[test]
fn recovery_retries_blocked_stages_without_adopting_another_file() {
    let dir = tempfile::tempdir().unwrap();
    let open = || Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let lib = open();
    let media = dir.path().join("media");
    let import = media.join("Import-a.mp4");
    let edit = media.join("Edit-b.mp4");
    let published = media.join("Import-c.mp4");
    for id in ["Import-a", "Edit-b", "Import-c", "Edit-d"] {
        lib.db
            .execute(
                "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
                 VALUES(?1,?1,?1||'.mp4','clip',1000,1,3,0)",
                [id],
            )
            .unwrap();
        fs::write(lib.thumbnail_path(id), b"jpg").unwrap();
    }
    fs::write(import.with_extension("part"), b"mp4").unwrap();
    fs::write(edit.with_extension("part"), b"mp4").unwrap();
    fs::write(
        edit.with_extension("bookmarks.json"),
        r#"{"timestamps_ms":[100]}"#,
    )
    .unwrap();
    fs::create_dir(&import).unwrap();
    fs::write(&edit, b"mp4").unwrap(); // Identical bytes, distinct files.
    fs::write(&published, b"mp4").unwrap();
    lib.db
        .execute(
            "UPDATE clips SET media_sha256=?1 WHERE id='Import-c'",
            [super::files::VerifiedMedia::open(&published, 3)
                .unwrap()
                .digest],
        )
        .unwrap();
    drop(lib);

    let lib = open();
    lib.recover().unwrap();
    assert!(lib.detail("Import-c").is_ok());
    assert!(!lib.has_clip("Edit-d").unwrap());
    for (id, path) in [("Import-a", &import), ("Edit-b", &edit)] {
        assert!(lib.has_clip(id).unwrap());
        assert!(lib.detail(id).is_err());
        assert_eq!(fs::read(path.with_extension("part")).unwrap(), b"mp4");
    }
    assert!(import.is_dir());
    assert_eq!(fs::read(&edit).unwrap(), b"mp4");
    fs::remove_dir(&import).unwrap();
    fs::remove_file(&edit).unwrap();
    #[cfg(unix)]
    {
        // A symlink can resolve to the right inode without being a publication.
        std::os::unix::fs::symlink(import.with_extension("part"), &import).unwrap();
        lib.recover().unwrap();
        assert!(lib.detail("Import-a").is_err());
        assert!(import.is_symlink());
        assert_eq!(fs::read(import.with_extension("part")).unwrap(), b"mp4");
        fs::remove_file(&import).unwrap();
    }
    drop(lib);

    let lib = open();
    lib.recover().unwrap();
    assert_eq!(lib.detail("Edit-b").unwrap().bookmarks_ms, [100]);
    assert_eq!(lib.detail("Import-a").unwrap().path, import);
    for path in [import, edit] {
        assert!(!path.with_extension("part").exists());
        assert_eq!(fs::read(path).unwrap(), b"mp4");
    }
}

#[test]
fn malformed_rows_and_case_only_conflicts_do_not_lose_stages_or_block_other_saves() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let media = dir.path().join("media");
    for (id, bytes) in [
        ("Import-0", -1),
        ("Edit-a", 3),
        ("Import-b", 3),
        ("Edit-c", 3),
    ] {
        lib.db
            .execute(
                "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
             VALUES(?1,?1,?1||'.mp4','clip',1000,1,?2,0)",
                rusqlite::params![id, bytes],
            )
            .unwrap();
        fs::write(lib.thumbnail_path(id), b"jpg").unwrap();
    }
    let conflict = media.join("Edit-a.mp4");
    let renamed = media.join("Edit-A.part");
    fs::create_dir(&conflict).unwrap();
    fs::write(&renamed, b"mp4").unwrap();
    fs::write(media.join("Import-0.part"), b"bad").unwrap();
    fs::write(media.join("Import-b.part"), b"mp4").unwrap();
    fs::write(media.join("Edit-c.mp4"), b"old").unwrap();
    fs::write(media.join("Import-d.part"), b"abandoned").unwrap();
    lib.recover().unwrap();
    assert_eq!(fs::read(&renamed).unwrap(), b"mp4");
    assert_eq!(fs::read(media.join("Import-0.part")).unwrap(), b"bad");
    assert!(lib.has_clip("Import-0").unwrap());
    assert!(lib.detail("Import-b").is_ok());
    assert_eq!(fs::read(media.join("Import-d.part")).unwrap(), b"abandoned");
    // A final-only legacy row cannot prove that the name is still its own.
    assert!(lib.has_clip("Edit-c").unwrap() && lib.detail("Edit-c").is_err());
    assert_eq!(fs::read(media.join("Edit-c.mp4")).unwrap(), b"old");
    fs::remove_dir(&conflict).unwrap();
    if !conflict.with_extension("part").exists() {
        lib.recover().unwrap();
        assert!(lib.has_clip("Edit-a").unwrap());
        fs::rename(renamed, conflict.with_extension("part")).unwrap();
    }
    lib.recover().unwrap();
    assert!(lib.detail("Edit-a").is_ok());
}

#[test]
fn stage_ownership_uses_indexed_lookups_and_counts_each_row_once() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    lib.db.execute_batch(
        "WITH RECURSIVE n(i) AS (VALUES(1) UNION ALL SELECT i+1 FROM n WHERE i<1024)
         INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
         SELECT printf('Screenshot-%x',i),'Test',printf('Screenshot-%x.png',i),'screenshot',0,i,10,1 FROM n;
         ANALYZE;"
    ).unwrap();
    let sql = format!("EXPLAIN QUERY PLAN {}", super::recovery::STAGE_OWNERS);
    let mut statement = lib.db.prepare(&sql).unwrap();
    let plan = statement
        .query_map(["Screenshot-A"], |row| row.get::<_, String>(3))
        .unwrap()
        .collect::<Result<Vec<_>, _>>()
        .unwrap()
        .join("\n");
    assert_eq!(lib.stage_owners("Screenshot-A").unwrap(), 1);
    assert_eq!(lib.stage_owners("Screenshot-ffff").unwrap(), 0);
    assert!(!plan.contains("SCAN clips"), "{plan}");
    for index in ["clips_stage_id", "clips_stage_name"] {
        assert!(plan.contains(index), "{plan}");
    }
}

#[test]
fn malformed_journal_ids_and_oversized_pending_totals_allow_recovery() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let media = dir.path().join("media");
    lib.db.execute_batch(
        "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready,trashed,media_sha256)
         VALUES(NULL,'Lost ID','Edit-a.mp4','clip',1,1,3,0,0,NULL),
               (NULL,'Lost ID','Edit-b.mp4','clip',1,1,3,1,2,NULL),
               ('Edit-c','Large','Edit-c.mp4','clip',1,1,9223372036854775807,0,0,zeroblob(32)),
               ('Edit-d','Large','Edit-d.mp4','clip',1,1,9223372036854775807,0,0,zeroblob(32)),
               ('Import-e','Valid','Import-e.mp4','import',1,1,3,0,0,NULL);"
    ).unwrap();
    for id in ["Edit-a", "Edit-c", "Edit-d", "Import-e"] {
        fs::write(media.join(format!("{id}.part")), b"mp4").unwrap();
    }
    lib.db
        .execute(
            "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
         VALUES('Edit-f','Empty','Edit-f.mp4','clip',1,1,0,0)",
            [],
        )
        .unwrap();
    fs::write(media.join("Edit-f.part"), []).unwrap();
    fs::write(lib.thumbnail_path("Import-e"), b"jpg").unwrap();
    lib.recover().unwrap();
    assert!(lib.detail("Import-e").is_ok());
    assert!(lib.has_clip("Edit-f").unwrap() && lib.detail("Edit-f").is_err());
    assert!(media.join("Edit-f.part").is_file());
    assert_eq!(fs::read(media.join("Edit-a.part")).unwrap(), b"mp4");
    assert_eq!(lib.used_bytes().unwrap(), u64::MAX);
    assert_eq!(lib.enforce_budget(1, "Import-e").unwrap(), u64::MAX);
}

#[test]
fn original_export_rejects_an_occupied_name_before_copy_and_at_publication() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.mp4");
    let staging = dir.path().join("export.part");
    let target = dir.path().join("export.mp4");
    fs::write(&source, b"original").unwrap();

    copy_new(&source, &staging, Some(&target)).unwrap();
    fs::write(&target, b"keep").unwrap();
    let late = publish_new(&staging, &target).unwrap_err();
    assert_eq!(fs::read(&staging).unwrap(), b"original");
    fs::remove_file(&staging).unwrap();

    let early = copy_new(&source, &staging, Some(&target)).unwrap_err();
    assert_eq!(early.raw_os_error(), late.raw_os_error());
    assert!(!staging.exists());
    assert_eq!(fs::read(&target).unwrap(), b"keep");
}

#[test]
#[cfg(unix)]
fn original_export_treats_a_dangling_symlink_as_occupied() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.png");
    let target = dir.path().join("export.png");
    let missing = dir.path().join("missing");
    fs::write(&source, b"original").unwrap();
    std::os::unix::fs::symlink(&missing, &target).unwrap();
    let error = copy_new(&source, &dir.path().join("export.part"), Some(&target)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::AlreadyExists);
    assert_eq!(fs::read_link(target).unwrap(), missing);
    assert!(!missing.exists());
}

#[test]
fn original_export_conflict_does_not_hide_source_or_staging_errors() {
    let dir = tempfile::tempdir().unwrap();
    let source = dir.path().join("source.png");
    let staging = dir.path().join("export.part");
    let target = dir.path().join("export.png");
    fs::write(&target, b"keep").unwrap();
    let error = copy_new(&source, &staging, Some(&target)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);

    fs::write(&source, b"original").unwrap();
    let missing = dir.path().join("missing/export.part");
    let error = copy_new(&source, &missing, Some(&target)).unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::NotFound);
    assert_eq!(fs::read(&target).unwrap(), b"keep");
}

// The stage is verified when the writer lock prevents the journal insert.
// Rename it away and put an unrelated file at the same path before rollback.
fn failed_insert_preserves_replacements(lib: &Library, save: impl FnOnce(&Library) -> String) {
    let open = || Library::open(lib.root.clone(), lib.ffmpeg.clone(), lib.ffprobe.clone()).unwrap();
    let mut worker = open();
    let media = lib.root.join("media");
    let (tx, rx) = std::sync::mpsc::channel();
    lib.db.execute_batch("BEGIN IMMEDIATE").unwrap();
    worker
        .db
        .busy_handler(Some(move |_| {
            let stage = fs::read_dir(&media)
                .unwrap()
                .map(|entry| entry.unwrap().path())
                .find(|path| path.extension().is_some_and(|ext| ext == "part"))
                .unwrap();
            for path in [stage.clone(), stage.with_extension("bookmarks.json")] {
                if path.exists() {
                    let bytes = vec![42; fs::metadata(&path).unwrap().len() as usize];
                    fs::rename(&path, path.with_added_extension("old")).unwrap();
                    fs::write(&path, &bytes).unwrap();
                    tx.send((path, bytes)).unwrap();
                }
            }
            false
        }))
        .unwrap();
    assert!(save(&worker).contains("database is locked"));
    lib.db.execute_batch("ROLLBACK").unwrap();
    drop(worker);
    let replacements: Vec<_> = rx.try_iter().collect();
    assert!(!replacements.is_empty());
    for (path, bytes) in &replacements {
        assert_eq!(fs::read(path).unwrap(), *bytes);
    }
    open().recover().unwrap();
    for (path, bytes) in replacements {
        assert_eq!(fs::read(&path).unwrap(), bytes);
        assert!(path.with_added_extension("old").is_file());
    }
}

// Occupy the generated filename after the journal insert, before publication.
fn block_publication(lib: &Library) {
    let media = lib.root.join("media");
    lib.db
        .create_scalar_function(
            "block_publication",
            1,
            rusqlite::functions::FunctionFlags::default(),
            move |ctx| {
                let filename: String = ctx.get(0)?;
                fs::create_dir(media.join(filename)).unwrap();
                Ok(true)
            },
        )
        .unwrap();
    lib.db
        .execute_batch(
            "CREATE TEMP TRIGGER block_save AFTER INSERT ON clips WHEN NEW.ready=0
         BEGIN SELECT block_publication(NEW.filename); END;",
        )
        .unwrap();
}

fn unblock_publication(lib: &Library) -> String {
    lib.db.execute_batch("DROP TRIGGER block_save").unwrap();
    let (id, name): (String, String) = lib
        .db
        .query_row("SELECT id,filename FROM clips WHERE ready=0", [], |row| {
            Ok((row.get(0)?, row.get(1)?))
        })
        .unwrap();
    let path = lib.root.join("media").join(name);
    assert!(path.with_extension("part").is_file());
    fs::remove_dir(path).unwrap();
    id
}

#[test]
fn import_keeps_the_hashed_video_when_its_name_is_replaced() {
    let (ffmpeg, ffprobe) = media_tools();
    let dir = tempfile::tempdir().unwrap();
    let original = dir.path().join("original.mp4");
    invoke(
        media_command(&ffmpeg)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=64x64:r=5:d=1",
                "-c:v",
                "libx264",
                "-metadata",
                "clipp_game=Original",
                "-metadata",
                "title=Video-A",
                "-movflags",
                "use_metadata_tags",
            ])
            .arg(&original),
        "FFmpeg",
        QUICK_JOB,
    )
    .unwrap();
    let bytes = fs::read(&original).unwrap();
    let mut other = bytes.clone();
    let offset = other.windows(8).position(|w| w == b"Original").unwrap();
    other[offset..offset + 8].copy_from_slice(b"Replaced");
    let offset = other.windows(7).position(|w| w == b"Video-A").unwrap();
    other[offset..offset + 7].copy_from_slice(b"Video-B");
    for extension in ["MP4", "mov"] {
        let root = dir.path().join(extension);
        fs::create_dir(&root).unwrap();
        let source = root.join("Incoming").with_extension(extension);
        fs::write(&source, &bytes).unwrap();
        let swap = root.join("replacement");
        fs::write(&swap, &other).unwrap();
        let lib = Library::open(root.clone(), ffmpeg.clone(), ffprobe.clone()).unwrap();
        #[cfg(unix)]
        let lib = {
            use std::os::unix::fs::PermissionsExt;
            // The very first probe runs after hashing and before either the
            // copy or FFmpeg. Swap equal-size, equal-duration inputs there.
            let mut lib = lib;
            lib.ffprobe = root.join("swap-and-probe");
            fs::write(
                &lib.ffprobe,
                format!(
                    r#"#!/bin/sh
set -eu
cd "${{0%/*}}"
if test -f replacement; then mv replacement Incoming.{extension}; fi
exec ffprobe "$@"
"#
                ),
            )
            .unwrap();
            fs::set_permissions(&lib.ffprobe, fs::Permissions::from_mode(0o700)).unwrap();
            lib
        };
        #[cfg(windows)]
        {
            let from = swap.clone();
            let to = source.clone();
            lib.db
                .create_scalar_function("try_swap", 0, Default::default(), move |_| {
                    assert!(fs::rename(&from, &to).is_err());
                    Ok(true)
                })
                .unwrap();
            lib.db
                .execute_batch(
                    "CREATE TEMP TRIGGER swap BEFORE INSERT ON clips BEGIN SELECT try_swap(); END;",
                )
                .unwrap();
        }
        assert!(lib.import(&source).unwrap());
        #[cfg(windows)]
        {
            lib.db.execute_batch("DROP TRIGGER swap").unwrap();
            fs::rename(&swap, &source).unwrap();
        }
        let clip = lib.list(false, 0, 1).unwrap().remove(0);
        let published = fs::read(&clip.path).unwrap();
        assert_eq!(fs::read(&source).unwrap(), other);
        assert_eq!(clip.title, "Incoming");
        assert_eq!(clip.game.as_deref(), Some("Original"));
        // The game is assigned from the probe, the title follows the media
        // consumed by FFmpeg even when remuxing the MOV.
        assert!(published.windows(7).any(|w| w == b"Video-A"));
        assert_eq!(published == bytes, extension == "MP4");
        assert!(!lib.import(&original).unwrap());
        assert!(lib.import(&source).unwrap());
    }
}

#[test]
fn video_import_export_thumbnail_and_recording_recovery() {
    let (ffmpeg, ffprobe) = media_tools();
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_owned();
    let open = || Library::open(root.clone(), ffmpeg.clone(), ffprobe.clone()).unwrap();
    let lib = open();
    let source = root.join("Fixture å.mkv");
    invoke(
        media_command(&ffmpeg)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=160x90:r=15:d=1",
                "-f",
                "lavfi",
                "-i",
                "sine=d=1",
                "-c:v",
                "mpeg4",
                "-c:a",
                "pcm_s16le",
                "-metadata",
                "clipp_game=Fixture game",
            ])
            .arg(&source),
        "FFmpeg",
        QUICK_JOB,
    )
    .unwrap();
    failed_insert_preserves_replacements(&lib, |worker| worker.import(&source).unwrap_err());
    block_publication(&lib);
    assert!(lib.import(&source).unwrap_err().contains("Save pending"));
    assert!(lib.import(&source).unwrap_err().contains("still pending"));
    let pending = unblock_publication(&lib);
    assert!(lib.import(&source).unwrap());
    let clip = lib.list(false, 0, 10).unwrap().remove(0);
    assert_eq!(clip.id, pending);
    assert_eq!(clip.game.as_deref(), Some("Fixture game"));
    assert_eq!(clip.title, "Fixture å");
    assert!((900..=1100).contains(&clip.duration_ms));
    assert!(clip.thumbnail.unwrap().is_file());
    let same_bytes = root.join("Different name.mkv");
    fs::copy(&source, &same_bytes).unwrap();
    assert!(!lib.import(&same_bytes).unwrap());
    lib.trash(&clip.id).unwrap();
    assert!(
        lib.import(&same_bytes)
            .unwrap_err()
            .contains("already in Trash")
    );
    lib.restore(&clip.id).unwrap();
    let orphan = root.join("media").join("Session-abcd-ef-1.mp4");
    lib.export(&clip.id, &orphan).unwrap();
    let destination = tempfile::tempdir().unwrap();
    let second = Library::open(destination.path().into(), ffmpeg.clone(), ffprobe.clone()).unwrap();
    assert!(second.import(&orphan).unwrap());
    assert_eq!(
        second.list(false, 0, 1).unwrap()[0].game.as_deref(),
        Some("Fixture game")
    );
    let shared_file = root.join("another-copy.mp4");
    fs::hard_link(&orphan, &shared_file).unwrap();
    assert!(lib.export(&clip.id, &orphan).is_err());
    assert_eq!(fs::read(&orphan).unwrap(), fs::read(&clip.path).unwrap());
    let sidecar = orphan.with_extension("bookmarks.json");
    fs::write(
        &sidecar,
        serde_json::json!({"timestamps_ms": vec![250; MAX_RETURNED_BOOKMARKS + 1]}).to_string(),
    )
    .unwrap();
    assert!(lib.import(&lib.root.join("library.sqlite3")).is_err());
    assert_eq!(lib.list(false, 0, 10).unwrap().len(), 1);
    drop(lib);

    let lib = open();
    let spool = root.join("spool");
    let jobs = spool.join("jobs");
    for parent in [&spool, &jobs] {
        fs::write(parent, b"not a directory").unwrap();
        assert_eq!(
            lib.ingest_recording(&orphan, "session").unwrap_err(),
            "Cannot verify the capture jobs directory"
        );
        fs::remove_file(parent).unwrap();
        #[cfg(unix)]
        {
            std::os::unix::fs::symlink(destination.path(), parent).unwrap();
            assert!(lib.ingest_recording(&orphan, "session").is_err());
            fs::remove_file(parent).unwrap();
        }
        fs::create_dir(parent).unwrap();
    }
    // Missing jobs or spool directories are normal before the first capture.
    fs::remove_dir(&jobs).unwrap();
    lib.recover().unwrap();
    assert!(lib.has_clip("Session-abcd-ef-1").unwrap());
    fs::remove_dir(&spool).unwrap();
    lib.ingest_recording(&orphan, "session").unwrap();
    assert_eq!(lib.list(false, 0, 10).unwrap().len(), 2);
    let session = lib.detail("Session-abcd-ef-1").unwrap();
    assert_eq!(session.kind, "session");
    assert_eq!(session.game.as_deref(), Some("Fixture game"));
    assert_eq!(session.bookmarks_ms.len(), MAX_RETURNED_BOOKMARKS);
    assert!(
        lib.list(false, 0, 10)
            .unwrap()
            .iter()
            .all(|clip| clip.bookmarks_ms.is_empty())
    );
    lib.trash(&session.id).unwrap();
    #[cfg(windows)]
    {
        // Windows holds the import source without delete sharing.
        let _locked = super::files::open_import_source(&orphan).unwrap();
        assert!(lib.purge(&session.id).is_err());
        assert_eq!(lib.list(true, 0, 10).unwrap().len(), 1);
        assert!(lib.restore(&session.id).is_err());
    }
    #[cfg(unix)]
    lib.purge(&session.id).unwrap();
    drop(lib);

    let lib = open();
    lib.recover().unwrap();
    assert!(lib.list(true, 0, 10).unwrap().is_empty());
    assert!(!orphan.exists());
    assert!(!sidecar.exists());
    assert!(!session.thumbnail.unwrap().exists());
    assert!(source.is_file());
    assert_eq!(
        fs::read(shared_file).unwrap(),
        fs::read(&clip.path).unwrap()
    );
}

#[test]
fn storage_limit_removes_trash_first_and_protects_favorites_and_imports() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let size = 1_i64 << 29;
    let fixture = b"fixture";
    // Let the import pass file-size verification and keep the protected pair at 1 GiB.
    let import_size = fixture.len() as i64;
    for (i, (id, kind, bytes)) in [
        ("Clip-a", "clip", 2 * size - import_size),
        ("Import-b", "import", import_size),
        ("Clip-e", "clip", size),
        ("Session-c", "session", size),
        ("Clip-d", "clip", size),
    ]
    .iter()
    .enumerate()
    {
        lib.db
            .execute(
                "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
                 VALUES(?1,?1,?1||'.mp4',?2,1000,?3,?4,1)",
                rusqlite::params![id, kind, i as i64, bytes],
            )
            .unwrap();
        fs::write(dir.path().join("media").join(format!("{id}.mp4")), fixture).unwrap();
    }
    lib.favorite("Clip-a", true).unwrap();
    // A favorite can be added after a candidate was chosen for eviction.
    assert_eq!(
        lib.purge_item("Clip-a", true, &Default::default()).unwrap(),
        None
    );
    lib.trash("Clip-d").unwrap();
    assert_eq!(lib.enforce_budget(0, "Clip-a").unwrap(), 5 * size as u64);
    // Only one item needs to go. Clip-e is older, but Clip-d is in Trash.
    assert_eq!(lib.enforce_budget(2, "Session-c").unwrap(), 4 * size as u64);
    assert!(!lib.has_clip("Clip-d").unwrap() && lib.has_clip("Clip-e").unwrap());
    assert_eq!(lib.enforce_budget(1, "Session-c").unwrap(), 3 * size as u64);
    assert!(!lib.has_clip("Clip-e").unwrap() && lib.has_clip("Session-c").unwrap());
    assert_eq!(lib.enforce_budget(1, "Clip-a").unwrap(), 2 * size as u64);
    assert!(lib.detail("Clip-a").unwrap().favorite && lib.detail("Import-b").is_ok());
    assert!(!lib.has_clip("Session-c").unwrap() && !lib.has_clip("Clip-d").unwrap());

    lib.favorite("Clip-a", false).unwrap();
    lib.db.execute(
        "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready,media_sha256)
         VALUES('Edit-e','Pending','Edit-e.mp4','clip',10,1,7,0,zeroblob(32))", []
    ).unwrap();
    assert_eq!(lib.enforce_budget(1, "Import-b").unwrap(), (1 << 30) + 7);
    assert!(lib.has_clip("Clip-a").unwrap());
}

#[test]
fn unverifiable_deletions_do_not_block_other_budget_evictions() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    lib.db
        .execute_batch(
            "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready,trashed)
         VALUES('Screenshot-a','Old','Screenshot-a.png','screenshot',0,1,5,1,2),
               ('Clip-b','Older','Clip-b.mp4','clip',1,2,1,1,0),
               ('Screenshot-d','Changed','Screenshot-d.png','screenshot',0,1,5,1,0),
               ('Screenshot-e','Resized','Screenshot-e.png','screenshot',0,1,5,1,0),
               ('Clip-c','Latest','Clip-c.mp4','clip',1,3,(1<<30)-15,1,0);
         UPDATE clips SET media_sha256=zeroblob(32) WHERE id IN ('Screenshot-d','Screenshot-e');",
        )
        .unwrap();
    let legacy = dir.path().join("media/Screenshot-a.png");
    fs::write(&legacy, b"saved").unwrap();
    let replaced = legacy.with_file_name("Screenshot-d.png");
    let resized = legacy.with_file_name("Screenshot-e.png");
    fs::write(&replaced, b"other").unwrap();
    fs::write(&resized, b"longer").unwrap();
    lib.recover().unwrap();
    assert_eq!(lib.enforce_budget(1, "Clip-c").unwrap(), 1 << 30);
    assert_eq!(fs::read(legacy).unwrap(), b"saved");
    assert_eq!(fs::read(replaced).unwrap(), b"other");
    assert_eq!(fs::read(resized).unwrap(), b"longer");
    assert!(lib.has_clip("Screenshot-a").unwrap());
    assert!(!lib.has_clip("Clip-b").unwrap());
}

#[test]
fn indexed_recording_waits_for_capture_retirement_before_any_purge() {
    for (id, trashed) in [("Clip-a", 0), ("Session-b", 1), ("Session-c", 2)] {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
        let jobs = dir.path().join("spool/jobs");
        let job = jobs.join(id);
        fs::create_dir_all(&job).unwrap();
        fs::write(job.join("intent.json"), b"unresolved").unwrap();
        let media = dir.path().join("media").join(format!("{id}.mp4"));
        let marks = media.with_extension("bookmarks.json");
        fs::write(&media, b"other").unwrap();
        fs::write(&marks, b"marks").unwrap();
        fs::write(lib.thumbnail_path(id), b"jpg").unwrap();
        lib.db.execute(
            "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready,trashed,trashed_ms)
             VALUES(?1,'Old',?1||'.mp4',?2,1,1,5,1,?3,1),
                   ('Clip-d','Latest','Clip-d.mp4','clip',1,2,1<<30,1,0,NULL)",
            rusqlite::params![id, if trashed == 0 { "clip" } else { "session" }, trashed]
        ).unwrap();
        if trashed == 1 {
            assert!(lib.expire_trash_at(1, 86_400_002).is_err());
            assert!(lib.purge(id).is_err());
        }
        lib.recover().unwrap();
        assert!(lib.enforce_budget(1, "Clip-d").is_err());
        assert_eq!(
            lib.db
                .query_row("SELECT trashed FROM clips WHERE id=?1", [id], |r| r
                    .get::<_, i64>(0))
                .unwrap(),
            trashed
        );
        assert_eq!(fs::read(&media).unwrap(), b"other");
        assert_eq!(fs::read(&marks).unwrap(), b"marks");
        assert!(lib.thumbnail_path(id).is_file());
        fs::rename(&job, jobs.join("retired")).unwrap();
        assert_eq!(lib.enforce_budget(1, "Clip-d").unwrap(), 1 << 30);
        assert!(!lib.has_clip(id).unwrap());
        assert!(!media.exists() && !lib.thumbnail_path(id).exists());
        assert_eq!(marks.exists(), id.starts_with("Clip-"));
    }
}

#[test]
fn recording_purge_rechecks_the_job_after_waiting_for_sqlite() {
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let jobs = dir.path().join("spool/jobs");
    fs::create_dir_all(jobs.parent().unwrap()).unwrap();
    fs::write(&jobs, b"not a directory").unwrap();
    let path = dir.path().join("media/Session-a.mp4");
    let marks = path.with_extension("bookmarks.json");
    fs::write(&path, b"other").unwrap();
    fs::write(&marks, b"marks").unwrap();
    lib.db
        .execute_batch(
            "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready,trashed)
         VALUES('Session-a','Old','Session-a.mp4','session',1,1,5,1,1);",
        )
        .unwrap();
    assert!(lib.purge("Session-a").is_err());
    fs::remove_file(&jobs).unwrap();
    let job = jobs.join("Session-a");
    let writer = Library::open_catalog(lib.root.clone()).unwrap();
    writer.db.execute_batch("BEGIN IMMEDIATE").unwrap();
    lib.db
        .busy_handler(Some(move |_| {
            fs::create_dir_all(&job).unwrap();
            writer.db.execute_batch("COMMIT").unwrap();
            true
        }))
        .unwrap();
    assert!(lib.purge("Session-a").is_err());
    lib.recover().unwrap();
    assert_eq!(fs::read(&path).unwrap(), b"other");
    assert_eq!(fs::read(&marks).unwrap(), b"marks");
    fs::rename(jobs.join("Session-a"), jobs.join("retired")).unwrap();
    lib.recover().unwrap();
    assert!(!path.exists() && !marks.exists());
}

#[cfg(windows)]
#[test]
fn budget_retries_locked_media_and_thumbnail_before_evicting_another_clip() {
    for (lock_thumbnail, manual) in [(false, false), (true, false), (true, true)] {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
        lib.db
            .execute_batch(
                "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
             VALUES('Screenshot-a','Old','Screenshot-a.png','screenshot',0,1,5,1),
                   ('Clip-b','Healthy','Clip-b.mp4','clip',1,2,5,1),
                   ('Clip-c','Latest','Clip-c.mp4','clip',1,3,(1<<30)-5,1);",
            )
            .unwrap();
        let path = dir.path().join("media/Screenshot-a.png");
        let thumb = lib.thumbnail_path("Screenshot-a");
        let healthy = dir.path().join("media/Clip-b.mp4");
        for file in [&path, &thumb, &healthy] {
            fs::write(file, b"saved").unwrap();
        }
        let lock =
            super::files::open_import_source(if lock_thumbnail { &thumb } else { &path }).unwrap();
        if manual {
            // An explicit purge can be interrupted even for a favorite.
            lib.favorite("Screenshot-a", true).unwrap();
            lib.trash("Screenshot-a").unwrap();
            assert!(lib.purge("Screenshot-a").is_err());
        } else {
            assert!(lib.enforce_budget(1, "Clip-c").is_err());
        }
        assert!(lib.enforce_budget(1, "Clip-c").is_err());
        assert_eq!(path.exists(), !lock_thumbnail);
        assert!(lib.has_clip("Screenshot-a").unwrap());
        drop(lock);
        assert_eq!(lib.enforce_budget(1, "Clip-c").unwrap(), 1 << 30);
        assert!(!lib.has_clip("Screenshot-a").unwrap() && !path.exists() && !thumb.exists());
        assert_eq!(fs::read(healthy).unwrap(), b"saved");
    }
}

#[cfg(windows)]
#[test]
fn locked_legacy_screenshot_can_retry_budget_eviction() {
    use std::os::windows::fs::OpenOptionsExt;
    let dir = tempfile::tempdir().unwrap();
    let open = || Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let lib = open();
    lib.db
        .execute_batch(
            "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
         VALUES('Screenshot-a','Old','Screenshot-a.png','screenshot',0,1,5,1),
               ('Clip-b','Latest','Clip-b.mp4','clip',1,2,1<<30,1);",
        )
        .unwrap();
    let path = dir.path().join("media/Screenshot-a.png");
    fs::write(&path, b"saved").unwrap();
    let lock = fs::File::options()
        .read(true)
        .share_mode(0)
        .open(&path)
        .unwrap();
    assert!(lib.enforce_budget(1, "Clip-b").is_err());
    drop((lock, lib));
    let lib = open();
    lib.recover().unwrap();
    assert!(!lib.detail("Screenshot-a").unwrap().trashed);
    assert_eq!(lib.enforce_budget(1, "Clip-b").unwrap(), 1 << 30);
    assert!(!lib.has_clip("Screenshot-a").unwrap() && !path.exists());
}

#[test]
fn edits_keep_sources_and_only_publish_verified_outputs() {
    use crate::work::Render;
    use clipp_protocol::{ClipEdit, Crop, CropAspect, EditAudio, EditOutput, Quality, RenderState};
    let (ffmpeg, ffprobe) = media_tools();
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), ffmpeg.clone(), ffprobe.clone()).unwrap();
    let original = dir.path().join("media/Session-a.mp4");
    invoke(
        media_command(&ffmpeg)
            .args([
                "-nostdin",
                "-v",
                "error",
                "-f",
                "lavfi",
                "-i",
                "testsrc2=s=640x360:r=30:d=6",
                "-f",
                "lavfi",
                "-i",
                "sine=d=6:r=48000",
                "-f",
                "lavfi",
                "-i",
                "sine=d=6:r=48000:f=880",
                "-map",
                "0:v",
                "-map",
                "1:a",
                "-map",
                "2:a",
                "-c:v",
                "libx264",
                "-g",
                "150",
                "-c:a",
                "aac",
                "-ac",
                "2",
                "-metadata:s:a:0",
                "handler_name=Recording mix",
                "-metadata:s:a:1",
                "handler_name=/private/Chat.app/Contents/MacOS/Chat",
                "-metadata",
                "clipp_game=Test game",
                "-movflags",
                "use_metadata_tags",
            ])
            .arg(&original),
        "fixture",
        QUICK_JOB,
    )
    .unwrap();
    let original_bytes = fs::read(&original).unwrap();
    fs::write(
        original.with_extension("bookmarks.json"),
        r#"{"timestamps_ms":[100,500,1300,4500,5100]}"#,
    )
    .unwrap();
    lib.ingest_recording(&original, "session").unwrap();
    let job = Render::default();
    let mut edit = ClipEdit {
        id: "Session-a".into(),
        start_us: 500_000,
        end_us: 4_500_000,
        audio: Some(EditAudio::Track(1)),
        crop: None,
        levels: vec![],
        quality: Quality::High,
        limit_mb: Some(1),
        output: EditOutput::Library {
            title: "Highlight".into(),
        },
    };
    failed_insert_preserves_replacements(&lib, |worker| worker.render(&edit, &job).unwrap_err());
    block_publication(&lib);
    assert!(
        lib.render(&edit, &job)
            .unwrap_err()
            .contains("Save pending")
    );
    let deferred = unblock_publication(&lib);
    let staged_size = fs::metadata(dir.path().join(format!("media/{deferred}.part")))
        .unwrap()
        .len();
    assert_eq!(
        lib.used_bytes().unwrap(),
        original_bytes.len() as u64 + staged_size
    );
    lib.recover().unwrap();
    assert_eq!(lib.detail(&deferred).unwrap().bookmarks_ms, [0, 800]);
    let RenderState::Saved(id) = lib.render(&edit, &job).unwrap() else {
        panic!()
    };
    let copy = lib.detail(&id).unwrap();
    assert_eq!(copy.bookmarks_ms, vec![0, 800]);
    assert_eq!(copy.title, "Highlight");
    assert_eq!(copy.game.as_deref(), Some("Test game"));
    assert!(copy.bytes <= 1_000_000);
    assert!(copy.duration_ms.abs_diff(4000) <= 35);
    let streams = |path: &Path| {
        let json = invoke(
            media_command(&ffprobe)
                .args([
                    "-v",
                    "error",
                    "-count_frames",
                    "-show_entries",
                    "stream=codec_name,nb_read_frames",
                    "-of",
                    "json",
                    "-i",
                ])
                .arg(path),
            "probe",
            QUICK_JOB,
        )
        .unwrap();
        let mut result: serde_json::Value = serde_json::from_slice(&json).unwrap();
        std::mem::take(result["streams"].as_array_mut().unwrap())
    };
    let tracks = streams(&copy.path);
    assert_eq!(tracks.len(), 2);
    assert_eq!(tracks[0]["nb_read_frames"], "120");
    assert_eq!(tracks[1]["codec_name"], "aac");
    // Only the second input (880 Hz) should be audible. Counting tracks alone
    // would not detect accidentally retaining the default recording mix.
    let samples = invoke(
        media_command(&ffmpeg)
            .args(["-nostdin", "-v", "error", "-ss", "1", "-i"])
            .arg(&copy.path)
            .args([
                "-map", "0:a:0", "-t", "0.25", "-ac", "1", "-ar", "16000", "-f", "s16le", "pipe:1",
            ]),
        "audio verification",
        QUICK_JOB,
    )
    .unwrap();
    let crossings = samples
        .chunks_exact(2)
        .map(|pair| i16::from_le_bytes([pair[0], pair[1]]) > 0)
        .collect::<Vec<_>>()
        .windows(2)
        .filter(|pair| pair[0] != pair[1])
        .count();
    assert!(
        (435..=445).contains(&crossings),
        "unexpected tone: {crossings} crossings"
    );
    edit.audio = Some(EditAudio::All);
    edit.output = EditOutput::Clipboard;
    let RenderState::Clipboard(trim) = lib.render(&edit, &job).unwrap() else {
        panic!()
    };
    let info = lib.probe(&trim).unwrap();
    assert_eq!(info.audio_tracks.len(), 2);
    assert_eq!(info.audio_tracks[0].name, "Recording mix");
    assert!(info.audio_tracks[0].default && !info.audio_tracks[1].default);
    assert_eq!(info.audio_tracks[1].name, "Track 2");
    assert!(info.duration_ms.abs_diff(4000) <= 35);
    assert!(trim.metadata().unwrap().len() <= 1_000_000);
    assert!(info.game.is_none());
    edit.limit_mb = None;
    edit.start_us = 0;
    edit.end_us = 6_000_000;
    let RenderState::Clipboard(full) = lib.render(&edit, &job).unwrap() else {
        panic!()
    };
    let audio_hash = |path: &Path| {
        invoke(
            media_command(&ffmpeg)
                .args(["-nostdin", "-v", "error", "-i"])
                .arg(path)
                .args(["-map", "0:a", "-c", "copy", "-f", "streamhash", "pipe:1"]),
            "audio stream hashes",
            QUICK_JOB,
        )
        .unwrap()
    };
    assert_eq!(audio_hash(&full), audio_hash(&original));
    assert_eq!(lib.probe(&full).unwrap().audio_tracks[1].name, "Track 2");
    // A full-length crop must bypass H.264 stream copy, but can still copy AAC.
    let portrait = Crop {
        x: 438,
        y: 0,
        width: 202,
        height: 360,
        aspect: CropAspect::Portrait,
    };
    edit.crop = Some(Crop { x: 440, ..portrait });
    assert_eq!(lib.render(&edit, &job).unwrap_err(), "Invalid video crop");
    edit.crop = Some(portrait);
    let RenderState::Clipboard(path) = lib.render(&edit, &job).unwrap() else {
        panic!()
    };
    let size = lib.probe(&path).unwrap().size;
    assert_eq!((size.width, size.height), (202, 360));
    assert!((size.width as f32 * size.pixel_aspect / size.height as f32 - 9. / 16.).abs() < 0.001);
    assert_eq!(audio_hash(&path), audio_hash(&original));

    edit.limit_mb = Some(1);
    edit.end_us = 2_000_000;
    for (aspect, width, height) in [(CropAspect::Square, 240, 240), (CropAspect::Free, 414, 282)] {
        edit.crop = Some(Crop {
            x: 64,
            y: 28,
            width,
            height,
            aspect,
        });
        let RenderState::Clipboard(path) = lib.render(&edit, &job).unwrap() else {
            panic!()
        };
        let size = lib.probe(&path).unwrap().size;
        assert_eq!(
            (size.width, size.height, size.pixel_aspect),
            (width, height, 1.)
        );
    }
    edit.crop = None;
    edit.audio = None;
    edit.limit_mb = None;
    edit.quality = Quality::Compact;
    edit.output = EditOutput::Clipboard;
    edit.start_us = 1_033_333;
    edit.end_us = 1_066_667;
    let RenderState::Clipboard(path) = lib.render(&edit, &job).unwrap() else {
        panic!()
    };
    let tracks = streams(&path);
    assert_eq!(tracks.len(), 1);
    assert_eq!(tracks[0]["nb_read_frames"], "1");
    assert_eq!(lib.probe(&path).unwrap().game, None);
    lib.clean_share_cache();
    assert!(path.exists());
    let export = dir.path().join("edited.mp4");
    edit.output = EditOutput::Export {
        path: export.clone(),
    };
    edit.audio = Some(EditAudio::Track(8));
    assert!(lib.render(&edit, &job).is_err());
    assert!(!export.exists());
    edit.audio = Some(EditAudio::Track(0));
    edit.end_us = 3_033_333;
    edit.quality = Quality::Balanced;
    assert_eq!(lib.render(&edit, &job).unwrap(), RenderState::Exported);
    assert_eq!(streams(&export)[0]["nb_read_frames"], "60");
    assert!(lib.render(&edit, &job).is_err());
    edit.output = EditOutput::Clipboard;
    edit.end_us = edit.start_us;
    assert!(lib.render(&edit, &job).is_err());
    edit.end_us = 7_000_000;
    assert!(lib.render(&edit, &job).is_err());
    lib.trash(&id).unwrap();
    lib.purge(&id).unwrap();
    assert!(!copy.path.with_extension("bookmarks.json").exists());
    assert_eq!(fs::read(&original).unwrap(), original_bytes);
}

#[test]
fn trash_batches_span_pages_and_keep_live_and_unfinished_media() {
    use crate::{
        runtime::Event,
        work::{Media, MediaJob},
    };
    use clipp_protocol::TrashAction;
    use std::sync::{atomic::Ordering, mpsc};
    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let ids: Vec<_> = (0..32).map(|i| format!("Clip-{i:x}")).collect();
    let fixtures = lib.db.transaction().unwrap();
    for id in &ids {
        fixtures
            .execute(
                "INSERT INTO clips (id,title,filename,kind,duration_ms,created_ms,bytes,ready)
            VALUES (?1,'Replay',?1||'.mp4','clip',10,1,1,1)",
                [id],
            )
            .unwrap();
        fs::write(dir.path().join(format!("media/{id}.mp4")), b"x").unwrap();
    }
    fixtures.commit().unwrap();
    lib.trash_batch(TrashAction::Move(ids.clone())).unwrap();
    lib.trash_batch(TrashAction::Restore(ids[..2].to_vec()))
        .unwrap();
    let (events, rx) = mpsc::sync_channel(4);
    let mut media = Media::new(lib, events, 0).unwrap();
    media.flush().unwrap();
    assert_eq!(media.used_bytes.load(Ordering::Acquire), 32);
    let delete = TrashAction::Delete(ids[1..4].to_vec());
    media.enqueue(MediaJob::TrashBatch(delete)).unwrap();
    media.flush().unwrap();
    assert!(matches!(rx.try_recv(), Ok(Event::Notice(msg)) if msg.contains("1 of 3 failed")));
    assert_eq!(media.used_bytes.load(Ordering::Acquire), 30);
    media.finish();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let exists = |i: usize| dir.path().join(format!("media/{}.mp4", ids[i])).exists();
    assert!(exists(0) && exists(1) && !exists(2) && !exists(3) && exists(4));
    lib.db
        .execute("UPDATE clips SET ready=0 WHERE id=?1", [&ids[4]])
        .unwrap();
    lib.trash_batch(TrashAction::Empty).unwrap();
    for i in 0..ids.len() {
        assert_eq!(exists(i), matches!(i, 0 | 1 | 4));
    }
}

#[test]
fn trash_batches_keep_successful_items_after_statement_and_commit_errors() {
    use clipp_protocol::TrashAction;

    for (reject, message) in [
        ("SELECT RAISE(ABORT,'aborted')", "aborted"),
        ("SELECT RAISE(ROLLBACK,'rolled back')", "rolled back"),
        (
            "INSERT INTO checks VALUES('missing')",
            "FOREIGN KEY constraint failed",
        ),
    ] {
        let dir = tempfile::tempdir().unwrap();
        let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
        lib.db
            .execute_batch(&format!(
                "PRAGMA foreign_keys=ON;
                 CREATE TABLE checks (id TEXT REFERENCES clips(id) DEFERRABLE INITIALLY DEFERRED);
                 INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready,trashed,trashed_ms)
                 VALUES ('Clip-a','A','Clip-a.mp4','clip',10,1,1,1,0,NULL),
                        ('Clip-b','B','Clip-b.mp4','clip',10,1,1,1,1,12),
                        ('Clip-c','C','Clip-c.mp4','clip',10,1,1,1,0,NULL),
                        ('Clip-d','D','Clip-d.mp4','clip',10,1,1,1,1,34);
                 CREATE TRIGGER reject BEFORE UPDATE OF trashed ON clips WHEN old.id='Clip-b'
                 BEGIN {reject}; END;"
            ))
            .unwrap();
        let reader = Library::open_catalog(dir.path().into()).unwrap();
        let state = |id: &str| {
            reader
                .db
                .query_row(
                    "SELECT trashed,trashed_ms FROM clips WHERE id=?1",
                    [id],
                    |row| Ok((row.get::<_, bool>(0)?, row.get::<_, Option<i64>>(1)?)),
                )
                .unwrap()
        };
        let ids = || {
            ["Clip-a", "Clip-b", "missing", "Clip-c", "Clip-d"]
                .map(String::from)
                .to_vec()
        };
        let error = format!("2 of 5 failed. {message}");
        assert_eq!(
            lib.trash_batch(TrashAction::Move(ids())).unwrap_err(),
            error
        );
        assert!(matches!(state("Clip-a"), (true, Some(1..))));
        assert_eq!(state("Clip-b"), (true, Some(12)));
        assert!(matches!(state("Clip-c"), (true, Some(1..))));
        assert_eq!(state("Clip-d"), (true, Some(34)));
        assert_eq!(
            lib.trash_batch(TrashAction::Restore(ids())).unwrap_err(),
            error
        );
        for id in ["Clip-a", "Clip-c", "Clip-d"] {
            assert_eq!(state(id), (false, None));
        }
        assert_eq!(state("Clip-b"), (true, Some(12)));
        assert!(lib.db.is_autocommit());
    }
}

#[test]
fn trash_batch_continues_after_a_busy_writer_releases_the_lock() {
    use clipp_protocol::TrashAction;

    let dir = tempfile::tempdir().unwrap();
    let mut lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let writer = Library::open_catalog(dir.path().into()).unwrap();
    writer
        .db
        .execute_batch(
            "BEGIN IMMEDIATE;
             INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
             VALUES ('Clip-a','A','Clip-a.mp4','clip',10,1,1,1),
                    ('Clip-b','B','Clip-b.mp4','clip',10,1,1,1);",
        )
        .unwrap();
    // Fail the first write without waiting for a real busy timeout.
    lib.db
        .busy_handler(Some(move |_| {
            writer.db.execute_batch("COMMIT").unwrap();
            false
        }))
        .unwrap();
    let action = TrashAction::Move(vec!["Clip-a".into(), "Clip-b".into()]);
    assert_eq!(
        lib.trash_batch(action).unwrap_err(),
        "1 of 2 failed. database is locked"
    );
    assert!(!lib.detail("Clip-a").unwrap().trashed);
    assert!(lib.detail("Clip-b").unwrap().trashed);
}

#[test]
fn trash_retention_starts_at_migration_and_resets_after_restore() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let open = || Library::open(root.clone(), PathBuf::new(), PathBuf::new()).unwrap();
    let old = rusqlite::Connection::open(root.join("library.sqlite3")).unwrap();
    old.execute_batch("CREATE TABLE clips (id TEXT PRIMARY KEY, title TEXT NOT NULL, filename TEXT UNIQUE NOT NULL, kind TEXT NOT NULL, duration_ms INTEGER NOT NULL, created_ms INTEGER NOT NULL, bytes INTEGER NOT NULL, ready INTEGER NOT NULL, trashed INTEGER NOT NULL DEFAULT 0);
        INSERT INTO clips VALUES ('Import-a','Legacy','Import-a.mp4','import',10,1,1,1,1);").unwrap();
    drop(old);
    let lib = open();
    let path = root.join("media/Import-a.mp4");
    fs::write(&path, b"x").unwrap();
    let timestamp = |lib: &Library| {
        lib.db
            .query_row("SELECT trashed_ms FROM clips", [], |row| {
                row.get::<_, Option<i64>>(0)
            })
            .unwrap()
    };
    let start = timestamp(&lib).unwrap();
    assert!(start > 1);
    lib.db.execute("UPDATE clips SET trashed_ms=2", []).unwrap();
    drop(lib);
    let lib = open();
    assert_eq!(timestamp(&lib), Some(2));
    lib.restore("Import-a").unwrap();
    assert_eq!(timestamp(&lib), None);
    assert!(!lib.expire_trash_at(7, start).unwrap());
    lib.trash("Import-a").unwrap();
    let moved = timestamp(&lib).unwrap();
    assert!(moved >= start);
    let deadline = moved + 30 * 86_400_000;
    assert!(!lib.expire_trash_at(0, deadline).unwrap());
    assert!(!lib.expire_trash_at(30, deadline - 1).unwrap());
    assert!(path.exists());
    assert!(lib.expire_trash_at(30, deadline).unwrap());
    assert!(!path.exists());
}

#[test]
fn recorder_expires_only_overdue_trash_without_a_dashboard() {
    use crate::work::Media;
    use std::sync::{atomic::Ordering, mpsc};
    let dir = tempfile::tempdir().unwrap();
    let open = || Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let lib = open();
    for id in ["Import-a", "Import-b", "Import-c"] {
        lib.db
            .execute(
                "INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready)
            VALUES(?1,?1,?1||'.mp4','import',10,1,1,1)",
                [id],
            )
            .unwrap();
        fs::write(dir.path().join(format!("media/{id}.mp4")), b"x").unwrap();
    }
    lib.trash("Import-a").unwrap();
    lib.trash("Import-b").unwrap();
    lib.db
        .execute("UPDATE clips SET trashed_ms=1 WHERE id='Import-a'", [])
        .unwrap();
    drop(lib);
    for (days, expected) in [(0, 3), (30, 2)] {
        let (events, _rx) = mpsc::sync_channel(4);
        let mut media = Media::new(open(), events, days).unwrap();
        media.flush().unwrap();
        assert_eq!(media.used_bytes.load(Ordering::Acquire), expected);
        media.finish();
    }
    let lib = open();
    assert!(!lib.has_clip("Import-a").unwrap());
    assert!(lib.detail("Import-b").unwrap().trashed);
    assert!(!lib.detail("Import-c").unwrap().trashed);
}
