# Engine command line

The engine is the program behind the app. Most people never need it, but it is
handy for testing and for seeing exactly what the app will do.

Run it without a command to see a short list of everything it can do.

Please try things on a throwaway folder first. The examples use made-up folders
such as `C:\Demo Photos`.

## The usual run

```text
facetidy-engine scan "C:\Demo Photos" --data C:\Demo\data
facetidy-engine scan-video "C:\Demo Photos" --data C:\Demo\data
facetidy-engine group --data C:\Demo\data
facetidy-engine serve --data C:\Demo\data --port 8765
```

`scan` looks through the folder and every folder inside it, finds the faces in
photos and saves what it found in the data folder. Your photos are only read,
never changed or moved. Running `scan` again skips photos it has already done,
so it is safe to stop and start again.

`scan-video` does the same for videos. It looks at one picture every few
seconds. It needs [FFmpeg](https://ffmpeg.org/) (both `ffmpeg` and `ffprobe`).

`group` puts the faces it found into groups, one per person. Run it after a
scan. You can run it again later, for example after scanning more photos.
People you already named keep their faces, and new faces that match are added
to them.

`serve` starts the People page on `http://127.0.0.1:8765`, where you can look
at the groups and name them. Only your own computer can open it. Press Ctrl+C
to stop it.

## Sorting photos into folders

⚠️ **`arrange` moves your files.** Always run it with `--dry` first, and close
FaceTidy before you start.

```text
facetidy-engine arrange "C:\Demo Photos\People" --data C:\Demo\data --dry
facetidy-engine arrange "C:\Demo Photos\People" --data C:\Demo\data
```

`arrange` moves photos and videos into one folder for each person you named.
Those that show two or more named people go into a folder called `_Together`.
Files without a named person stay where they are, and so do files on another
drive. With `--dry` it only counts and moves nothing.

Every run saves a list of its moves in the data folder, and prints the name of
that list at the end. Two commands use the list:

```text
facetidy-engine unarrange "C:\Demo\data\moved-2026-01-31-10-30-00.tsv" --data C:\Demo\data
facetidy-engine relink "C:\Demo\data\moved-2026-01-31-10-30-00.tsv" --data C:\Demo\data
```

`unarrange` puts the files of that run back where they were.

`relink` moves nothing. It only saves the new places of the files, for when
`arrange` was cut short after moving them.

## Checking things

```text
facetidy-engine stats --data C:\Demo\data
facetidy-engine info
facetidy-engine check "C:\Demo Photos\party.jpg"
```

`stats` prints a short summary of the saved data, such as how many photos were
scanned and how many people were found.

`info` loads the two face models and describes them, which shows that they work.

`check` looks for faces in one photo and prints numbers only. Nothing is saved.

## Options

Options go **after** the command.

| Option | Used by | What it does | Default |
|---|---|---|---|
| `--data <folder>` | all except `info` and `check` | Where scan results and groups are saved | `data` next to the engine |
| `--models <folder>` | `scan`, `scan-video`, `info`, `check` | Where the two model files are. `scripts\get-models.ps1` downloads them | `models` next to the engine |
| `--threads <n>` | `scan`, `scan-video` | How many photos to work on at once. Videos use half as many | Your processor's threads minus two, at least one |
| `--limit <n>` | `scan`, `scan-video` | Stop after this many new files. Handy for a quick try | `0`, meaning no limit |
| `--ffmpeg <path>` | `scan-video` | Where `ffmpeg.exe` is | Looked for next to the engine, then on your PATH |
| `--threshold <0..1>` | `group` | How alike two faces must be to be linked. Higher is stricter | `0.60` |
| `--merge <0..1>` | `group` | How alike two groups must be to join them. Higher is stricter | `0.35` |
| `--port <n>` | `serve`, `arrange`, `unarrange`, `relink` | Port of the People page. The last three use it to check that FaceTidy is closed | `8765` |
| `--dry` | `arrange` only | Only count, move nothing. **Other commands ignore it**, so `scan --dry` is a real scan | Off |

## Trying it safely

To try a small batch first, limit the scan and give it its own data folder:

```text
facetidy-engine scan "C:\Demo Photos" --limit 20 --data C:\Demo\test-data
```

Delete the test data folder afterwards if you do not need it.
