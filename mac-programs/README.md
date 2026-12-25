# Programs for the Mac

Two command-line programs in Swift, for what only a Mac has. The app comes with both and runs them as helpers.

- `translate-text` runs the local model (Hy-MT3 1.8B or 7B, `hunyuan_v1_dense`, MLX format) on many paragraphs at once.
- `recognise-text` finds and reads the lines in a picture with the Mac's own text recognition.

Needs an Apple silicon Mac, macOS 14 or later, and Xcode 26.2 (Swift 6.2). `mlx-swift` is pinned to 0.31.4: newer
versions need Swift 6.3. Run everything below from this folder.

## Build

```sh
xcodebuild build -scheme translate-text -configuration Release \
  -destination 'platform=macOS,arch=arm64' -derivedDataPath /private/tmp/wordleaf-build
swift build -c release --product recognise-text
```

`translate-text` is then in `/private/tmp/wordleaf-build/Build/Products/Release`. MLX puts the names of its source files into
the program, so it is built in a folder that says nothing about your computer. Keep `mlx-swift_Cmlx.bundle` next to it: it
holds the compiled Metal library. `swift build` cannot compile Metal shaders, so a `translate-text` that it builds cannot run
the model.

## Test

```sh
# Everything. Uses a tiny random model that the tests create; nothing is downloaded.
xcodebuild test -scheme MacPrograms-Package \
  -destination 'platform=macOS,arch=arm64' -derivedDataPath /private/tmp/wordleaf-build

# Quick run of the tests that need no GPU (the others report themselves as skipped).
swift test
```

To include the test on the real model, put `TEST_RUNNER_TRANSLATION_MODEL_FOLDER=<model folder>` in front of the
`xcodebuild test` command.

## Translate

```sh
MODEL=<model folder>            # or set TRANSLATION_MODEL_FOLDER
echo '{"id":"1","prompt":"Translate the following text into Chinese. Note that you must ONLY output the translated result without any additional explanation:\n\nGood morning.","outputLimit":64}' \
  | translate-text --model "$MODEL"
```

A request's `prompt` is the text of the user's turn (instructions and paragraph); the program adds the model's chat format.
Each output line has `id`, `text`, `stopReason` (`finished`, `limitReached`, `repeating`), `promptTokens`, `outputTokens`,
`averageLogProbability` and `lowestWindowLogProbability` (the lowest average over any 8 tokens in a row). The last two are left
out when `text` is empty. They are no measure of correctness: looping text scores as confident (look at `stopReason`). A
request that cannot run gets a line with `id` and `error`; the others are still translated. Timing goes to standard error, and
`--benchmark <times>` repeats the batch.

An error that MLX reports fails the batch and leaves the model usable. Running out of GPU memory is not one of them: Swift
cannot catch it and the process stops, which is why the app runs the model in a process of its own.

`translate-text --help` lists the settings. The defaults are the fastest of those measured on a MacBook Air: 32 paragraphs at
once, read in groups of 8, one step started ahead, and at most 512 MB of freed GPU buffers kept for reuse.

## Serve the app

`translate-text serve --model "$MODEL"` keeps the model loaded and answers one batch after another. The engine
(`engine/crates/translation`) runs it like this. Each input line is a batch, `{"requests":[{"id":"0","prompt":"..."}]}`. It
prints `{"ready":true}` once the model is loaded, then one line for each request as soon as it is done, and `{"done":true}` or
`{"failed":"reason"}` after the last. It ends with its input.
