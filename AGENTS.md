# Reference

Windows app for personal use: a reference board for images, GIFs, video and vector files. All UI text is English, even though the owner writes in Norwegian. Talk to the owner in Norwegian.

## Commands
- Format: `cargo fmt`
- Check (must pass before you finish): `cargo check --all-targets && cargo test`
- Run one test: `cargo test <name>`
- Drive the app without a person: `reference --check <out folder> <media files>` writes report.txt and pictures
- Windows without a PC: push to `experimental`; `.github/workflows/windows.yml` runs the app on real Windows

## Workflow
- Work on the `experimental` branch. Never push to `main` unless asked.
- The first line of a commit is one plain English sentence about what the owner will notice in the app.
- `main` is the Stable channel and `experimental` the Experimental one: the update button in the app installs from them. The owner's computer builds within seconds of a push, so never push what does not pass the check.
- Rebase, never merge.
- Read `GLOSSARY.md` before naming anything and `COMPONENTS.md` before drawing anything.

## Gotchas
- How the canvas and the keys behave follows the owner's video editor Create (repo `creator`, branch `prototype`, `src/keymap.js`). One key per action. A test fails when two actions share a key.
- A vector copied out must never come with pixels: Photoshop and Illustrator then pick the pixels. "Copy as image" is the separate command for that.
- Keys and copy/paste do not go through egui: see `raw_input_hook` in `src/app.rs`.
- The update button tries the build in `%LOCALAPPDATA%\ReferenceApp`. Test it only with `tools/update-test.ps1`, which has a home and a repository of its own, never there or on the owner's branches.
- A texture is freed two frames late (`Gpu::free`), because this frame may already use it.

## Decisions
- See `docs/decisions/`. Accepted decisions are binding. If a task conflicts with one, stop and say so.
