# 🤝 Contributing to Face Grouper

Thank you for wanting to help! This project is open to everyone, beginners included.

## 💬 Ways to help

- 🐞 **Report a bug** — open an issue and say what you did, what you expected and what happened.
- 💡 **Suggest an idea** — open an issue and describe the problem it would solve.
- 🛠️ **Send a change** — fork the repository, make a branch, and open a pull request.
- 📝 **Improve the words** — clearer text in the page or in these documents is always welcome.

## 🔒 The privacy rule (please read)

Face Grouper handles very personal things: photos, faces and names. So:

- **Never** attach real photos of people, face thumbnails, name lists or data files (`people.json`, `faces.jsonl`, `thumbs.bin`) to an issue or pull request.
- **Never** paste real file paths that show a person's name or user name.
- For screenshots, use drawings, made-up pictures, or blur everything personal.
- Tests must make their own pictures (see `tests/craft_test.py`) or use made-up data (see `tests/pretend.py`).

Pull requests that contain personal data will be closed and the data removed.

## 🧰 Set up

See "Build it yourself" in the [README](README.md). In short:

```powershell
.\scripts\get-models.ps1
.\scripts\build.ps1
```

## ✅ Before you open a pull request

```powershell
cd app; blood check; blood test; cd ..
python tests\pretend.py    .\scratch .\dist\FaceGrouper.exe .\app\ui.html
python tests\craft_test.py .\scratch .\dist\FaceGrouper.exe .\app\ui.html .\dist\face-grouper.exe .\models
```

- Keep changes small and focused; one idea per pull request.
- Say in plain words what the change does and how you tested it.
- If you change what the user sees, add a before/after picture (made-up content only).

## 🧭 House rules for the code

- **Safety first.** Anything that moves or deletes files must show a preview first, must refuse paths outside the library, and must have a test that runs on a throwaway folder.
- **Originals are sacred.** The editors only read the original and save a new file next to it. Never overwrite.
- **Scanning only reads.** It must never write into photo folders or force cloud-only files to download.
- **Plain words in the page.** Write for someone who is not a programmer.
- **Blood code** lives in one namespace (`facegrouper`), so function names must be unique across files.
- The page (`app/ui.html`) is one plain HTML file with no build step and no outside libraries. Please keep it that way.

## 📜 Licence

By contributing you agree that your work is released under the [MIT licence](LICENSE).
