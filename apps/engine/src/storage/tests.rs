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
fn pending_import_and_trash_survive_restart() {
    let root = std::env::temp_dir().join(format!("clipp-library-{}", unique_suffix()));
    let open = || Library::open(root.clone(), PathBuf::new(), PathBuf::new()).unwrap();
    let lib = open();
    let filename = "Import-a.mp4";
    let clip = Clip {
        id: "Import-a".into(),
        title: "Test".into(),
        path: root.join("media").join(filename),
        thumbnail: None,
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
    let reader = Library::open_reader(root.clone()).unwrap();
    let recovered = reader.detail(&clip.id).unwrap();
    assert_eq!(recovered.duration_ms, 1000);
    assert_eq!(
        reader.browse(false, 0, 24, "tEsT", "", true).unwrap().total,
        1
    );
    assert_eq!(
        reader
            .browse(false, 0, 24, "", "session", false)
            .unwrap()
            .total,
        0
    );
    assert_eq!(
        reader
            .browse(false, 1, 24, "Test", "import", false)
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
    let media = Path::new(env!("CARGO_MANIFEST_DIR")).join("../../tools/media");
    let ffmpeg = media.join("ffmpeg.exe");
    let ffprobe = media.join("ffprobe.exe");
    if !cfg!(windows) || !ffmpeg.is_file() || !ffprobe.is_file() {
        eprintln!("Media integration test requires tools/media/ffmpeg.exe and ffprobe.exe");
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
            ])
            .arg(&source),
        "FFmpeg",
        QUICK_JOB,
    )
    .unwrap();
    assert!(lib.import(&source).unwrap());
    let clip = lib.list(false, 0, 10).unwrap().remove(0);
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
