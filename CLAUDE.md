# Notes for AI coding helpers (and humans in a hurry)

Face Grouper = a Blood app (`app/`) + a Rust face engine (`engine/`), packed into one Windows exe.

## Commands
- `cd app; blood check; blood test` — type-check and test the Blood code (run after every edit).
- `.\scripts\get-models.ps1` — download the two face models into `models\`.
- `.\scripts\build.ps1` — build engine + app and pack `dist\FaceGrouper.exe`.
- `python tests\pretend.py <scratch> <exe> app\ui.html` — end-to-end test on made-up data.
- `python tests\craft_test.py <scratch> <exe> app\ui.html <engine exe> <models dir>` — editor tests on made-up pictures.

## Layout
- `app/main.blood` commands (`open`, `serve`, `pack`, `scan`, `arrange`), `app/server.blood` the local HTTP routes,
  `app/scan.blood`, `cluster.blood`, `arrange.blood`, `delete.blood`, `craft.blood` (pixel maths), `edit.blood`, `clip.blood` (FFmpeg),
  `app/pack.blood` (one-file packer), `app/ui.html` (the whole page: one file, no build step, no outside libraries).
- `engine/src/main.rs` commands of the engine; `scan.rs`, `engine.rs` (models), `video.rs`, `craft.rs` (pixels in, JPEG out).

## Rules that must not be broken
- Never commit real photos, faces, names or personal paths. Tests use made-up pictures.
- Anything that moves or deletes files: preview first, refuse paths outside the library, test on a throwaway folder only.
- Editors read the original and save a new file; never overwrite.
- Scanning only reads and must not make cloud-only files download.
- Blood: one namespace `facegrouper`; function names must be unique across files. See `app/AGENTS.md` for Blood's own guide commands.
