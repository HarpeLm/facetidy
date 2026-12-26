# Engine command line

The engine is the program behind the app. Most people never need it, but it is
handy for testing and for seeing exactly what the app will do.

## The usual run

```text
facetidy-engine scan C:\Photos\Holiday --data C:\FaceTidy\data
facetidy-engine cluster --data C:\FaceTidy\data
facetidy-engine serve --data C:\FaceTidy\data --port 8765
```

`scan` looks through the folder and every folder inside it, finds faces and
saves what it found in the data folder. Your photos are only read, never
changed or moved. Running `scan` again skips files it has already done, so it
is safe to stop and start again.

`cluster` groups the faces it found into people. Run it after a scan. You can
run it again later, for example after scanning more photos.

`serve` starts the local page the app shows, on `http://127.0.0.1:8765` by
default. It only listens on your own computer.

## Other commands

- `stats` prints a short summary of the saved data, such as how many photos
  were scanned and how many people were found.
- `models` downloads the two model files into the models folder.
- `selftest` checks that the models load and can run.

## Options

Options can go before or after the command.

| Option | What it does | Default |
|---|---|---|
| `--data <folder>` | Where scan results and groups are saved | `data` next to the engine |
| `--models <folder>` | Where the model files live | `models` next to the engine |
| `--threads <n>` | How many files to work on at once | Your CPU cores minus two, at least one |
| `--limit <n>` | Stop after this many new files. Handy for a quick try | `0`, meaning no limit |
| `--threshold <n>` | How alike two faces must be to count as the same person. Higher is stricter | `0.60` |
| `--merge <n>` | How alike two groups must be to join them. Higher is stricter | `0.35` |
| `--port <n>` | Port for `serve` | `8765` |
| `--dry` | With `scan`, only count the files it would look at. Nothing is saved | Off |
| `--no-photos` | Skip photo files | Photos are included |
| `--no-videos` | Skip video files | Videos are included |
| `--ffmpeg <path>` | Where ffmpeg is, for video frames | Looked for next to the engine, then on your PATH |

## Trying it safely

To see what a scan would do without saving anything:

```text
facetidy-engine scan C:\Photos\Holiday --dry
```

To try a small batch first:

```text
facetidy-engine scan C:\Photos\Holiday --limit 20 --data C:\FaceTidy\test-data
```
