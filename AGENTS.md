# Agent instructions

Read [Contributing](docs/CONTRIBUTING.md) and the affected section of
[Architecture](docs/architecture.md) before changing code.

The engine owns capture, hotkeys and saved data. The dashboard can exit at any
point during a recording. Test changes with a separate library, and leave the
user’s desktop input and recordings alone.

Keep the root README short. Put user instructions in `docs/` and reference-client
findings in `docs/reference/`. Get an independent read-only review of changes to
recording, persistence or process lifetime. Follow the branch, draft PR,
independent review and merge conventions in Contributing for every change.
Merge and release each require separate authorization.
