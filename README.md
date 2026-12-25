<div align="center">
  <img src="app/src-tauri/icons/128x128@2x.png" width="128" alt="">
  <h1>Wordleaf</h1>
  <p><strong>Translate whole documents and keep their layout, privately on your own Mac.</strong></p>
  <p>PDF · scanned PDF · Word · PowerPoint · Markdown</p>
  <p>
    <a href="https://github.com/realdavian/wordleaf/releases/latest"><img src="https://img.shields.io/badge/download-latest-5b7f5e?style=flat-square" alt="Download the latest version"></a>
    <img src="https://img.shields.io/badge/macOS_14+-Apple_silicon-555?style=flat-square" alt="macOS 14 or later, Apple silicon">
    <a href="LICENSE"><img src="https://img.shields.io/badge/licence-Apache_2.0_+_Commons_Clause-555?style=flat-square" alt="Licence: Apache 2.0 with the Commons Clause"></a>
  </p>
</div>

![A page of a paper and its Chinese translation side by side in Wordleaf](.github/pictures/side-by-side.png)

<p align="center"><sub>A page of <a href="https://aclanthology.org/N19-1423/">BERT</a> (Devlin, Chang, Lee and Toutanova, 2019, <a href="https://creativecommons.org/licenses/by/4.0/">CC BY 4.0</a>), translated into Chinese by the local model.</sub></p>

## Features

- **The layout stays.** Columns, tables, figures, formulas and links keep their place, and the file keeps its type.
- **Private.** A local model translates between 38 languages, and your documents stay on your Mac.
- **Or bring your own model.** Add a key for OpenAI, Anthropic, Gemini, DeepSeek or one of 18 more providers, or use Ollama or
  LM Studio. Text goes there only for the documents you choose.
- **Reads scans,** right on your Mac.
- **Side by side.** Read the original and the translation next to each other, page by page.
- **Picks up where it stopped,** even after a crash.
- **Your own terms.** Decide how names and technical words are translated.
- **Right-click a file in Finder** to translate it.
- **No account, no tracking.**

## Install

1. Download the disk image from the [latest release](https://github.com/realdavian/wordleaf/releases/latest) and drag Wordleaf
   to Applications.
2. Open it and let it fetch the local model (1.5 GB), or add your own model in Settings.
3. Drop a document on the window.

> [!NOTE]
> Wordleaf is not notarised by Apple, so macOS stops it the first time. Allow it once in **System Settings → Privacy &
> Security → Open Anyway**.

Windows and Linux versions are in progress.

## Build from source

| Folder | What it is |
|---|---|
| [`app`](app/README.md) | The app and its window: Tauri, React. **Start here** |
| [`engine`](engine/README.md) | Reads, translates and writes documents: Rust |
| [`mac-programs`](mac-programs/README.md) | The local model and text recognition on a Mac: Swift, MLX |

## Contributing

Bug reports, ideas and pull requests are welcome. See [CONTRIBUTING](CONTRIBUTING.md).

## Acknowledgements

Wordleaf stands on [Tauri](https://github.com/tauri-apps/tauri), [MLX](https://github.com/ml-explore/mlx-swift),
[PaddleOCR](https://github.com/PaddlePaddle/PaddleOCR), [PDF.js](https://github.com/mozilla/pdf.js) and Tencent's
[Hy-MT3](https://huggingface.co/realDavian/Hy-MT3-1.8B-mlx-6bit) translation model.

## Licence

[Apache License 2.0 with the Commons Clause](LICENSE)
