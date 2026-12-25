# Changelog

## Not released yet

- The download of the local model has a plain progress bar beside its name.

## 1.0.0

The first public version, for Macs with Apple silicon and macOS 14 or later.

**What it does**

- Translates PDF, scanned PDF, Word, PowerPoint and Markdown files, one after another. The result has the type and the layout of
  the original and lies beside it, or in a folder of your choice. An existing file is never replaced.
- Translates with a local model, Hy-MT3 1.8B, which the app fetches by itself (1.5 GB), or with a model of your own at one of 22
  known services, at Ollama or LM Studio on your computer, or at any other address with the common OpenAI format. Keys are kept
  in the Keychain.
- Reads the pages of PDFs in two ways. "Accurate" finds paragraphs, tables, figures and formulas with a layout model on your
  computer; "Fast" does without it. Figures and formulas stay as they are in the accurate way.
- Reads scans with the Mac's own text recognition or with PaddleOCR, both on your computer.
- Shows the first page of a document before you start, every page as it fills in, and the result beside the original.
- Lists the texts that kept their original or are worth checking, with the reason.
- Pauses, resumes, and goes on with another model, also after a crash or a forced quit.
- Uses your own words for terms, for each language.
- Translates from Finder's right-click menu, keeps the Mac awake while it works, and tells you when everything has ended.

**What to know**

- The app has no signature from Apple, so macOS stops it the first time. The window of the disk image says how to go on. After
  an update macOS asks once for each saved key.
- Words within figures, and sideways words on scanned pages, stay in the original language.
- Small formulas within a line of a scan can be read as letters.
- The viewer draws Word and PowerPoint files itself, so line breaks and fonts can differ a little from Word and PowerPoint. The
  finished file is not affected.
