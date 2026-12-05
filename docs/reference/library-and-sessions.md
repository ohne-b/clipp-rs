# Library and session traces

All 14 artifact hashes matched the supplied build. REA 7.0.0 inspected the application archive, managed recorder assembly and native wrapper without launching the client.

| Evidence in Medal | clipp-rs implementation | What remains unknown |
| --- | --- | --- |
| REA parsed five library chunks without a parse failure. The selected graph contains 26,824 semantic nodes and 29,820 relations. Direct reads of the digest-matched members locate the sidebar width setting, Sessions, Trash, import, thumbnails, date grouping, and newest/oldest order. | The native dashboard has a persistent navigation rail, a thumbnail library, local Sessions and Trash views, dates, search, ordering and import. Crosshair RS supplied the charcoal palette and compact control spacing. | These are structural and interaction observations. The package does not establish exact rendered colors, spacing, runtime feature flags, or pixel parity. The green accent is an original design choice. |
| In three recorder types, REA projected 67 methods and 839 call edges. Clip checks integrity and the buffered range. Its writer resolves a container and calls an export routine. Its analysis path probes media. | The engine owns a bounded replay, validates save length, produces a local MP4, probes the output and only then inserts it in the library. | Call edges do not establish native scheduling, timestamp math, or exact keyframe policy. |
| The full-session output's stop path detaches a session buffer, builds an export and probes the completed clip. Its bookmark method calls SaveBookmark and OnBookmarkSaved. | Session stop and tray Quit finalize media. Bookmarks persist monotonic playback offsets and survive recovery with completed session footage. | The reference's metadata uses time and capture-target information. clipp-rs's sidecar schema is independent. |
| The wrapper declares 196 native imports. These include file writers, disk buffers, exportable time ranges, and export from timestamp. | Capture and encoding have an explicit boundary, separate from the Slint client. | Import declarations identify operations. They do not prove which GPU encoder the reference selected on this PC. |

The initial focused passes also inspected recorder settings, audio endpoint enumeration, hotkey settings, storage, and import. The local implementations and differences are documented against these findings. [Complete workflow traces](workflows.md)

Three unpacked companion integrity contradictions remain recorded by REA. The selected packed UI members matched their own archive entry digests. The native hooking components were outside the implementation path. [Original integrity analysis](windows-build.md)
