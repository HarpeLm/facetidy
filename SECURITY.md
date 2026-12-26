# 🔐 Security

Face Grouper runs on your own PC and handles private photos, so security and privacy problems matter a lot here.

## Reporting a problem

Please **do not** open a public issue for a security or privacy problem.
Use **"Report a vulnerability"** on the repository's **Security** tab (GitHub private vulnerability reporting). Say what you found and how to reproduce it — with made-up pictures only, never real photos.

## What the app is designed to do

- The page is served only on `127.0.0.1` (your own computer).
- Scanning only reads files; it never writes into photo folders.
- Moving and deleting act only on files that are in the library, after a preview.
- The editors save new files and never overwrite an original.
- Nothing is sent over the internet by the app.

## Good to know

- The released `.exe` is not code-signed. If you want to be sure what you run, build it from source.
- Blood, the language the app is written in, is pre-alpha software.
- Video features start FFmpeg, a separate program that you install yourself.

## Checked before the first public release

An independent review looked at the local server, file handling, started programs and the page. What it led to:

- The server answers only requests addressed to `127.0.0.1` or `localhost` (this stops "DNS rebinding", where another website points its own name at your PC).
- Changes are accepted only from the app's own page (the `Origin` must match); a request that does not say where it comes from is refused.
- Other websites cannot embed photos from the app (`Cross-Origin-Resource-Policy: same-origin`).
- Deleting to the Recycle Bin on a drive that has no Recycle Bin now makes Windows ask first instead of deleting silently.

## Known hardening ideas (help welcome 🙌)

- Start Windows tools (`explorer.exe`, `tasklist.exe`, `taskkill.exe`) by their full path instead of by name.
- Also require `Content-Type: application/json` on changes.
- A random port and a per-start secret in the page address would add another layer.
