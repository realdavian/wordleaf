# Contributing

Faults, ideas and changes are welcome.

## Reporting a fault

Open an [issue](https://github.com/realdavian/wordleaf/issues) and say what you did, what happened, and which versions of
Wordleaf and macOS you have. A document that shows the fault helps most, but an issue is public: use one that you may
share, or describe it.

## Changing something

For more than a small fix, open an issue first, so that nobody works in vain. Then:

1. Build what you need: [`app`](app/README.md), [`engine`](engine/README.md), [`mac-programs`](mac-programs/README.md). Most of
   the window can be worked on in a browser, without the engine and without a Mac.
2. Add tests for what you change.
3. Run the checks of the folders you touched, and open a pull request:

   ```sh
   cd app && npm run check && npm test
   cd engine && cargo fmt --all --check && cargo clippy --all-targets --locked -- -D warnings && cargo test --locked
   ```

## How the code is written

- Names say what a thing is, in plain words.
- Interfaces begin with `I` (`ITranslationEngine`), in every language.
- Something that goes wrong is an answer with a reason that a user understands, never a crash. `unwrap` and `expect` are for
  tests only, and there is no `unsafe` Rust.
- Only `network-access` uses the network, and only `storage` uses the database.
- The text of a document never goes into a log, an error message or a place the user has not chosen.

## Licence of what you add

What you contribute is under the [licence](LICENSE) of Wordleaf: the Apache License 2.0 with the Commons Clause. Add only what
you have written yourself, or what may be used under it, and say where it comes from.
