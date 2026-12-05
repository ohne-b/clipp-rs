use super::{
    Library,
    files::{open_import_source, unique_suffix},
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
fn game_filter_counts_before_paging_and_preserves_older_libraries() {
    let dir = tempfile::tempdir().unwrap();
    let root = dir.path().to_path_buf();
    let legacy = rusqlite::Connection::open(root.join("library.sqlite3")).unwrap();
    legacy.execute_batch("CREATE TABLE clips (id TEXT PRIMARY KEY, title TEXT NOT NULL, filename TEXT UNIQUE NOT NULL, kind TEXT NOT NULL, duration_ms INTEGER NOT NULL, created_ms INTEGER NOT NULL, bytes INTEGER NOT NULL, ready INTEGER NOT NULL, trashed INTEGER NOT NULL DEFAULT 0);
        INSERT INTO clips VALUES ('Import-a','Legacy','Import-a.mp4','import',10,1,1,1,0);").unwrap();
    drop(legacy);
    let lib = Library::open(root, PathBuf::new(), PathBuf::new()).unwrap();
    assert!(lib.detail("Import-a").unwrap().game.is_none());
    for i in 0..132 {
        let name = if i < 3 {
            "Game".into()
        } else {
            format!("Game {i:03}")
        };
        lib.db
            .execute(
                "INSERT INTO clips (id,title,filename,kind,duration_ms,created_ms,bytes,ready,game)
            VALUES (?1,'Replay clip',?1||'.mp4','clip',10,?2,1,1,?3)",
                rusqlite::params![format!("Clip-a-b-{i:x}"), i, name],
            )
            .unwrap();
    }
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
fn pending_import_and_trash_survive_restart() {
    let root = std::env::temp_dir().join(format!("clipp-library-{}", unique_suffix()));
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
    lib.insert(&clip, filename, false, None).unwrap();
    assert!(lib.list(false, 0, 10).unwrap().is_empty());
    fs::write(clip.path.with_extension("part"), b"mp4").unwrap();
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
    drop((lib, reader));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn video_import_export_thumbnail_and_recording_recovery() {
    let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../target/media");
    let ffmpeg = media.join("ffmpeg.exe");
    let ffprobe = media.join("ffprobe.exe");
    if !cfg!(windows) || !ffmpeg.is_file() || !ffprobe.is_file() {
        eprintln!("Media integration test requires target/media/ffmpeg.exe and ffprobe.exe");
        return;
    }
    let root = std::env::temp_dir().join(format!("clipp-media-{}", unique_suffix()));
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
    assert!(lib.import(&source).unwrap());
    let clip = lib.list(false, 0, 10).unwrap().remove(0);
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
    lib.recover().unwrap();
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
    let locked = open_import_source(&orphan).unwrap();
    assert!(lib.purge(&session.id).is_err());
    assert_eq!(lib.list(true, 0, 10).unwrap().len(), 1);
    assert!(lib.restore(&session.id).is_err());
    drop(locked);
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
    drop(lib);
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn storage_limit_removes_trash_first_and_protects_favorites_and_imports() {
    let dir = tempfile::tempdir().unwrap();
    let lib = Library::open(dir.path().into(), PathBuf::new(), PathBuf::new()).unwrap();
    let size = 1_i64 << 29;
    for (i, (id, kind)) in [
        ("Clip-a", "clip"),
        ("Import-b", "import"),
        ("Session-c", "session"),
        ("Clip-d", "clip"),
    ]
    .iter()
    .enumerate()
    {
        lib.db.execute("INSERT INTO clips(id,title,filename,kind,duration_ms,created_ms,bytes,ready) VALUES(?1,?1,?1||'.mp4',?2,1000,?3,?4,1)",rusqlite::params![id,kind,i as i64,size]).unwrap();
        fs::write(
            dir.path().join("media").join(format!("{id}.mp4")),
            b"fixture",
        )
        .unwrap();
    }
    lib.favorite("Clip-a", true).unwrap();
    lib.trash("Clip-d").unwrap();
    assert_eq!(lib.enforce_budget(0, "Clip-a").unwrap(), 4 * size as u64);
    assert_eq!(lib.enforce_budget(1, "Session-c").unwrap(), 3 * size as u64);
    assert!(!lib.has_clip("Clip-d").unwrap() && lib.has_clip("Session-c").unwrap());
    assert_eq!(lib.enforce_budget(1, "Clip-a").unwrap(), 2 * size as u64);
    assert!(lib.detail("Clip-a").unwrap().favorite && lib.detail("Import-b").is_ok());
    assert!(!lib.has_clip("Session-c").unwrap() && !lib.has_clip("Clip-d").unwrap());
}
