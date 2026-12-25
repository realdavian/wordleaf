<img src="app/src-tauri/icons/128x128@2x.png" width="128" alt="">

# Wordleaf

Translates documents and keeps their layout. The file that comes out is of the same type as the one that went in: PDF,
scanned PDF, Word, PowerPoint or Markdown.

![Page 3 of the BERT paper and its Chinese translation side by side in Wordleaf: figure, headings, columns, links and formulas are where they were](.github/pictures/side-by-side.png)

*The paper "[BERT](https://aclanthology.org/N19-1423/)" by Devlin, Chang, Lee and Toutanova (2019, [CC BY 4.0](https://creativecommons.org/licenses/by/4.0/)), translated
into Chinese on a MacBook Air by the local model. 254 of its 260 texts were translated; the app lists the other six.*

- **On your own Mac.** A small local model translates fast, and the text never leaves the computer.
- **Or with a model of your own,** for the best quality: any service with the common OpenAI format, with your own key. The
  text of a document goes there only when you choose that model for it.
- **Nothing is lost.** Every finished paragraph is saved at once. After a crash or a forced quit it goes on where it was.
- **It tells you what it could not do.** Texts that kept their original, or that are worth checking, are listed with
  their page and the reason.
- **No account, no tracking.** The app uses the network only to fetch the local model and to ask the services you add.

## Which computers

| | |
|---|---|
| **Mac** | Apple silicon, macOS 14 or later |
| **Windows, Linux** | In progress. The engine is written for them too, but the app has not been tested there, so there is nothing to download yet |

## Install

1. Open the disk image from the [releases](https://github.com/realdavian/wordleaf/releases) and drag Wordleaf onto Applications.
2. Open it. The app has no signature from Apple, so macOS stops it the first time. Choose **System Settings, Privacy &
   Security, Open Anyway**.
3. Wordleaf offers to fetch its local model (1.5 GB). You can also add a service with your own key in Settings, or use both.

What each version brings is in the [changelog](CHANGELOG.md).

## Build it yourself

| Folder | What it holds |
|---|---|
| [`app`](app/README.md) | The app and its window (Tauri, React). **How to build the app is described there** |
| [`engine`](engine/README.md) | Everything that happens to a document (Rust), and command-line tools to try it |
| [`mac-programs`](mac-programs/README.md) | The program that runs the local model on a Mac, and the one that asks the Mac's own text recognition (Swift, MLX) |

Would you like to change something? See [CONTRIBUTING](CONTRIBUTING.md).

## Licence

You may use Wordleaf for anything, also at work, and you may change it and pass it on, free of charge. **You may not sell
it**, nor a product or service that is in substance Wordleaf. In the words of the law it is the Apache License 2.0 with the
Commons Clause: see [LICENSE](LICENSE). Because of that condition it is "source available" and not "open source" in the
strict sense.

The documents you translate are yours. The licence says nothing about them.

What Wordleaf is made with keeps its own licences. The app shows all of them under Settings, Licences.
