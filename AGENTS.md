# Agent instructions

Read [Contributing](docs/CONTRIBUTING.md) and the affected section of
[Architecture](docs/architecture.md) before changing code.

The engine owns capture, hotkeys and saved data. The dashboard can exit at any
point during a recording. Test changes with a separate library, and leave the
user’s desktop input and recordings alone.

Prefer `feat/` or `fix/` branches and use Conventional Commits for commits and
PR titles. Check the diff before staging and preserve unrelated work.
For agent-assisted changes, end the PR description with the model and harness.

Keep conversation text, assistant branding and private details out of commits.
Keep the root README short and put user instructions in `docs/`. Follow the
[contributor guide](docs/CONTRIBUTING.md) for pull requests and validation.
