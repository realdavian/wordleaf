# The app

The window and what is around it. It decides nothing about documents: every question goes to the engine's
`translation-library`, and every answer is shown as it comes.

| Folder                                                            | What it holds                                                                                                                                                                                |
| ----------------------------------------------------------------- | -------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------------- |
| `src/core`                                                        | What the window can ask (`ICore`): `TauriCore` asks the engine, `StandInCore` answers from memory, for a browser and for tests. The types in `generated/` are written by the engine's tests. |
| `src/translate`, `src/translation`, `src/library`, `src/settings` | One folder for each page.                                                                                                                                                                    |
| `src/reader`                                                      | The viewer. Each type of file has its own way to be drawn (`IReadableDocument`), in a shadow tree, so that the document and the window do not affect each other's looks.                     |
| `src/mascot`                                                      | The sprout that reads while the app looks at the pages: its parts as rows of letters (`drawings`), and what it does one moment after another (`scenes`).                                     |
| `src/shared`                                                      | Buttons, menus, switches, toasts, the question with its "Don't show this again", pixel icons, words for numbers and times.                                                                   |
| `src-tauri`                                                       | The app itself, with [Tauri](https://tauri.app): the window, the commands, the key store of the system, and where files are kept. A Cargo workspace of its own.                              |
| `scripts`                                                         | Collects what the app comes with, and draws the icon.                                                                                                                                        |
| `tests`                                                           | The pages with the stand-in engine.                                                                                                                                                          |

Run everything from this `app/` folder. It needs Node 22 or later and what the engine needs (`engine/README.md`).

```sh
npm ci
npm run check     # types, lints and format
npm test          # the pages, with the stand-in engine
npm run dev       # the pages in a browser; /?show=ready, running, stopped or done fills them with examples
```

## Build the app on a Mac

What the viewer needs for PDF files (letters and decoders of PDF.js) is copied into `public/pdf` by `npm run dev` and
`npm run build`. The rest is made elsewhere in the repository and is collected once (256 MB, not in git):

- `translate-text`, which runs the local model, and its `mlx-swift_Cmlx.bundle`, and `recognise-text`, which reads scanned
  pages: see `mac-programs/README.md`;
- `recognise-text-paddleocr`, which reads them on every platform, and `find-layout-paddleocr`, which finds the paragraphs, figures,
  tables and formulas on pages, with their models: `cargo build --release -p paddleocr` in `engine/`, and
  `uv run engine/text-models/make_text_models.py` from the root of the repository;
- the fonts for PDF files: `uv run engine/fonts/make_fonts.py` from there too.

```sh
# Collects them, and the licences of everything that the app is made with.
scripts/collect-helpers.sh /private/tmp/wordleaf-build/Build/Products/Release ../mac-programs/.build/release/recognise-text
npx tauri dev                 # the app, with the pages from the dev server
scripts/build-release.sh <folder>   # the app as others get it: a disk image, without the folder names of this computer
```

The local model is not part of the app. The app fetches it into
`~/Library/Application Support/io.github.realdavian.wordleaf/models/Hy-MT3-1.8B-6bit`; which files these are, and where they come from,
is in `src-tauri/src/local_model.rs`. Files put into the folder by hand work as well. Without the model, models
of the user's own work.

In a debug build `WORDLEAF_MODEL_ADDRESS=<address>` has it fetched from another place, such as a server on this computer.
In a debug build `WORDLEAF_DATA=<folder>` keeps everything in another folder, so that trying it leaves your own
translations alone. In `src-tauri/`, `cargo clippy --all-targets -- -D warnings` checks the Rust side.

## What the window may do

- The page may ask the app's own commands, open the system's windows for choosing and saving a file, listen to events, and
  move the window (`src-tauri/capabilities/main.json`). It cannot read files or reach the network.
- A document in the viewer cannot run scripts, load anything from the network or lead the window to another page.
- Files are opened and shown by the id of a translation, never by a path that the page gives. The one exception is the
  place for a copy, which the user has just chosen.
- A key goes from the page to the key store of the system when it is saved. It comes back only when the user asks to see it, with the
  eye in its field. Otherwise the page knows its first three and last four letters, which are kept with the settings.
