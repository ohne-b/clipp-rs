"""Verify an unpacked clipp-rs build and its portable ZIP against the packaged hashes."""
import argparse
import hashlib
import json
from pathlib import Path
from zipfile import ZipFile


def digest(path):
    with path.open("rb") as stream:
        return hashlib.file_digest(stream, "sha256").hexdigest()


def verify(folder, archive):
    manifest = (folder / "SHA256SUMS").read_text(encoding="utf-8-sig")
    expected = {}
    for line in manifest.splitlines():
        value, name = line.split("  ", 1)
        assert name not in expected, f"Duplicate manifest entry {name}"
        expected[name] = value
    expected["SHA256SUMS"] = digest(folder / "SHA256SUMS")
    files = {f.relative_to(folder).as_posix() for f in folder.rglob("*") if f.is_file()}
    assert files == expected.keys(), "Portable folder differs from the manifest"
    with ZipFile(archive) as zipped:
        entries = [e.filename for e in zipped.infolist() if not e.is_dir()]
        assert sorted(entries) == sorted(folder.name + "/" + name for name in files), "ZIP file list differs"
        for name, value in expected.items():
            assert digest(folder / name) == value, f"Unpacked file hash mismatch for {name}"
            with zipped.open(folder.name + "/" + name) as member:
                assert hashlib.file_digest(member, "sha256").hexdigest() == value, f"ZIP hash mismatch for {name}"
    return {
        "archive_sha256": digest(archive),
        "archive_bytes": archive.stat().st_size,
        "verified_manifest_entries": len(expected) - 1,
        "verified_archived_files": len(files),
        "binaries": {name: expected[name] for name in ("clipp-engine.exe","clipp-dashboard.exe","media/clipp-media.dll")},
    }


if __name__ == "__main__":
    parser = argparse.ArgumentParser(description=__doc__)
    parser.add_argument("folder", type=Path)
    parser.add_argument("archive", type=Path)
    args = parser.parse_args()
    print(json.dumps(verify(args.folder, args.archive), indent=2))
