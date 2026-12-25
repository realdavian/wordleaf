# The engine

Everything that happens to a document, in Rust, for the Mac, Windows and Linux. A job runs a flow, a saved list of
steps. Each finished piece of work (a unit: a page, a paragraph) is saved at once, so a job that is killed at any moment
goes on where it was.

| Crate | What it holds |
|---|---|
| `document-model` | The common form of a document, as plain values. |
| `file-formats` | A reader and a writer for each file type: Markdown, Word, PowerPoint, and PDF, also with pages that are pictures. |
| `document-steps` | The two steps every file type shares, "read the document" and "write the document". |
| `flows` | What a step is (`IStep`, `StepType`, `StepFailure`, `JobStop`), saved flows and their check. |
| `storage` | Jobs in SQLite and files. Only this crate uses SQL or writes job files. It also puts a finished file where the user asked for it. |
| `jobs` | `JobRunner`, which runs a job's flow. |
| `translation` | The step that translates: prompts, marks, checks, and `ITranslationEngine`, which runs a model. `HelperEngine` runs one in a process of its own, `ServiceEngine` asks one at a service. |
| `page-pictures` | Two steps that look at pictures of pages. One reads the pages that are pictures, with `ITextRecogniser`, which finds the lines in a picture. The other finds the parts of each page (paragraphs, tables, figures, formulas), with `ILayoutFinder`. Both ask programs of their own: `mac-programs/Sources/recognise-text` on the Mac or `recognise-text-paddleocr`, and `find-layout-paddleocr`. |
| `paddleocr` | Two programs for every platform, with models of PaddlePaddle: `recognise-text-paddleocr` finds and reads lines, `find-layout-paddleocr` finds the parts of a page with PP-DocLayoutV4. |
| `network-access` | The only crate that makes network connections. |
| `model-download` | Fetches the files of a model through `network-access`, goes on after an interruption, and checks each file against its fingerprint. |
| `user-settings` | What the user has set: models of their own, words for terms, hidden warnings. Keys are kept by `IKeyStore`, which the app fills with the key store of the system. |
| `translation-library` | Everything the app's window asks: looking at a file, starting, following, pausing, going on, the report, the settings. One document runs at a time, the others wait in their order. |
| `run-flow` | A command-line tool: a job of stand-in steps that can be killed and run again. |
| `translate-file` | A command-line tool: a file read, translated by a local model, one of your own or a stand-in and written, as one job. |
| `stand-in-translators` | Translators without a model, well-behaved and not, for tests. |

## Build and test

Needs [rustup](https://rustup.rs) and a C compiler, for SQLite (the Xcode command line tools on the Mac,
`build-essential` on Linux, the Visual Studio Build Tools on Windows). The Rust version is fixed in
`rust-toolchain.toml` and rustup installs it on first use.

Run everything from this `engine/` folder.

```sh
cargo build --locked
cargo test --locked
cargo fmt --all --check
cargo clippy --all-targets --locked -- -D warnings
```

The tests of `translation-library` also write the types of its answers for the window, to `app/src/core/generated/engine.ts`.

The tests of `run-flow` start real processes and kill them. To see what they measured:

```sh
cargo test --locked -p run-flow --test crash -- --nocapture
```

To try the tool by hand (run it again with the same folder and the job goes on):

```sh
cargo run -p run-flow -- --data <folder> --pages 3 --paragraphs 4
```

To translate a file with the local model on a Mac (`translate-text` is built in `mac-programs/`, see its README):

```sh
cargo run --release -p translate-file -- README.md --to <folder or file> --data <folder> \
  --model <model folder> --model-program <path of translate-text> --from en --into zh
```

To translate it with a model of your own, at a service that speaks the common chat format of OpenAI:

```sh
security add-generic-password -U -s "Wordleaf" -a api.deepseek.com -w   # once; it asks for the key
security find-generic-password -s "Wordleaf" -a api.deepseek.com -w |
  cargo run --release -p translate-file -- README.md --to <folder or file> --data <folder> \
    --service https://api.deepseek.com --service-model deepseek-flash --key-from-input --from en --into zh
```

The text of the file is sent to that service. For Ollama or LM Studio on this computer give their address, such as
`http://localhost:11434/v1`, and leave out `--key-from-input`.

Either way `--glossary <file>` names a text file with your own words for terms, one in each line: `hose = Schlauch`, or
with a tab between the two, as a spreadsheet copies them. A line with only a term, such as `The Silver Searcher`,
keeps it as it is. A single word with a capital letter, such as `Go`, is only found with it. Another glossary starts a
new job.

A PDF is written with the fonts in the folder `fonts` beside the program, or in the one `--fonts` names. They are made
once, by a script that fetches their originals (about 300 MB of disk; it needs `uv`):

```sh
uv run engine/fonts/make_fonts.py        # from the root of the repository, to engine/fonts/files
```

Pages that are pictures are read by `recognise-text` or `recognise-text-paddleocr` beside the program, or by the program that `--text-recogniser`
names. The parts of each page are found by `find-layout-paddleocr` beside the program, or by the one that `--layout-finder` names; with `--fast` the
rules do without it. The programs of PaddlePaddle need their models in the folder `text-models` beside them. They are made once (about 150 MB of disk; it needs `uv`):

```sh
uv run engine/text-models/make_text_models.py      # from the root of the repository, to engine/text-models/files
cargo build --release -p paddleocr                 # in engine/
cargo test -p paddleocr -- --include-ignored       # the test that needs the models too
```

To translate it with a stand-in for a model:

```sh
cargo run -p translate-file -- README.md --to <folder or file> --data <folder> --stand-in well-behaved
```

It writes no file over unless given `--replace` with a file's name in `--to`: else it takes a free name, such
as `README.translated.md`. Run again, it goes on with the job it has for the same file and stand-in. It ends
with 0 when every text is translated, 3 when some kept their original, 4 when it paused and is to be run
again, 1 when it cannot be done, and 2 for wrong arguments. The stand-ins are `unchanged`, `well-behaved` and
seven that misbehave. On a disk without hard links, such as most USB sticks, a run killed at the last instant
can leave an empty file under the new name.

`jobs/tests/worlds.rs` plays thousands of made-up jobs, with bad units, outages, pauses and kills, and
checks that none gets stuck, blames a healthy unit or does finished work again. One that fails can be played
by itself, with everything that happened in it:

```sh
WORLD=<number> cargo test --locked -p jobs --test worlds -- --nocapture
```

GitHub runs the tests on the Mac, Windows and Linux for every pull request (`.github/workflows/checks.yml`).

## A new sort of step

A type that implements `IStep`, described by a `StepType` and put into the `StepCatalog`; the runner does
not change. A step must:

- list its units with their size and section, and say in `StepInfo` how many requests it takes at once, how
  many units and how large a total go into one request. A request is what it does in one go: a paragraph for
  a local model, a numbered group for a cloud model, a page for text recognition;
- hand over each unit as soon as it is done (a file may carry data about it, such as a report);
- pass on what it was told as a `StepFailure` (the table below) and guess nothing of its own;
- say in `check_service` how to ask whether its service, helper or model is working, or `None` if it uses none;
- be ready to do a finished unit again: the runner may ask for one to see whether real work still goes through,
  and throws the result away;
- change `StepInfo::version` only when saved results can no longer be used. Better wording or a new model
  file belongs in `made_by`, which keeps them;
- say `redoing_is_costly` if doing its work again costs the user much time or money;
- give every setting that is added later a default that means "as before": saved jobs do not have it;
- not let a setting that can change for the rest of the work (the model) change the list of units;
- keep text of the document out of unit keys and out of reasons, which are logged or shown;
- be ready to be dropped at any `.await`: that is how a job is paused or cancelled. Work on a blocking thread
  goes on after that, so an engine must hold its own lock on its model.

## Translating a document

A flow is "read the document", one or more steps that translate, "write the document". The first gives a
`DocumentText` (`document_steps::DOCUMENT_TEXT`), which later steps get with `document_text`: all the units
of the latest step that gives it, so that one may read page by page. A translating step gives one unit for
each text of `texts_to_translate`, named by the element's id and holding a `Translated`, or skips it with a
reason. That is a `MarkedText`, or one with doubts: sentences that say what may be wrong with it. The writing step takes what the latest such step gave, so a step that looks over translations can be
put before it. It hands the elements to the file type's writer, which finds in them what the original does
not say itself, such as the text of a scan, and refuses elements that are not of this file. Its result is the
written file and a `Report` of every text that kept its original, lost formatting or is worth checking.

The translating step asks up to twice for a text and keeps the better answer. An answer that is empty, cut off, far too
long or short, in the wrong script or without a link is not used. What may only be wrong is used and reported: numbers
that one side has and the other has not, a long text that became shorter and has a sentence fewer, words that came back
unchanged, a term of the glossary that is not there. Numbers are compared by value, so "5 million" and "500万" are the
same; what is known of the words for numbers is in `number_words.rs`, for English, German and French. A text longer
than `ModelProfile::longest_text` goes in parts, divided at the ends of sentences, and comes back as one.

## What a step reports

| The step gets | It reports | What the runner does |
|---|---|---|
| 503 or 529; a helper or model that is still loading | `WaitAndRetry`, with the time named or zero | Waits. Nobody is blamed |
| 429, too many requests | `WaitAndRetry` | The same, then half as many run at once |
| Its own helper is not running or not listening yet | Starts it, or `WaitAndRetry`; never the refused connection itself | |
| 401 or 403, or a 400 that names the key (Google: `API_KEY_INVALID`) | `StopJob` (`KeyRejected`) | Pauses the job |
| 402, or a 400 or 429 that names money or a limit of the account (Anthropic: 400 at a spend limit, 429 with `enforced_spend_limit_reached`) | `StopJob` (`NoCredit`) | Pauses the job |
| 404, no such model or address; a 400 that names another setting of the account | `StopJob` (`NeedsAttention`) | Pauses the job |
| A cloud service that cannot be reached | `StopJob` (`NoConnection`); an unsorted refused or unreachable connection does the same | Pauses the job |
| Any other 400, 413 or 422: text too long, or refused | `SkipUnit` | The unit's, once it is refused a second time; several units are tried alone first |
| An answer with a number missing, an empty text, anything else that cannot be used | `UnusableAnswer` | The unit's: four tries, then its original |
| 408, 502, 504, a plain 500, a time-out, a connection closed in the middle | `NoClearAnswer` | Finds out; see below |
| Out of memory | `ReduceLoad` | Smaller load or settings; see below |
| A full disk | The error as it is | Pauses the job at once |

A step that does not know a message of its service is still safe: the runner makes sure of every refusal.

**`check_service`** sends one small request of the step's own. It must be a real piece of the same work, with
the same key, model and address, such as a sentence to translate: a health page may answer while the model does
not. A step whose helper process has died starts it first. The request must not have to wait behind the step's
own, so a local server needs one place more than `requests_at_once`. It answers `Ok` when it is working, and
else in the same words: `WaitAndRetry` (not ready yet), `SkipUnit` (it refuses even this, so a setting is wrong),
`StopJob`, or anything else (not working). It has 30 s.

## Making and continuing a job

`JobRunner::create_job` makes a job: it checks the flow and saves it with every setting written out. To
change a setting of a saved job, change its saved flow; a new flow built from scratch may leave out settings
that the job has, and its work would count as other work.

**Before quitting, the app must pause its jobs**, and wait until their runs have returned. A run that is
cut off looks at the next start like a death: its units in flight are tried last, and a unit that was alone
in flight is counted against, to be skipped after three.

A run can try the skipped units again (`RunOptions::trying_skipped_units_again`), also in a job that is
done, and perhaps after a change of model. Later steps are done again where their input changed. Units that
fail again are skipped again with the new reason, so that trying costs no finished job; trouble with the
whole job stops it as ever, and the next run goes on. The app asks about costly work *before* it starts
such a run: a later step that may not be redone stops it there, and the job is no longer done.

Finished work is never done again without being asked. Where a change would redo the work of a step that
says redoing is costly, the run stops and says how many parts; `RunOptions::redoing_costly_work` allows it.

## What happens after a failure

A unit keeps its original only for what is known to be its own. One rule says what that is (`jobs/src/blame.rs`):

> A failure counts against a unit only once real work has gone through after it, and until then the unit is not
> sent again. After four of them it keeps its original, after two if it was refused.

- **Which failures.** Those of a unit in a request of its own with nothing beside it: what ran beside it can have
  brought the service down. A refusal is an answer to that very request, so others may run beside it. A unit that
  failed beside others is tried once more as before and then with nothing beside it.
- **Real work** is another unit, at least as large, that was sent after the failure and is finished. When nothing
  else is left to send, or five different requests in a row have failed, a finished unit is done again for this,
  and its result is thrown away. If that does not go through either, the job pauses and nobody is blamed, and
  the next run begins by trying it again.
- **The small request** (`check_service`) comes first, after every failure with nothing finished since the request
  was sent. It finds an outage without sending the user's text. *Not working:* nothing new is sent, it is asked again
  after 1, 2, 4, 8 and 16 s, and at the sixth such answer the job pauses. *Working:* the others go on. It says
  nothing about the unit.
- **While nothing at all is finished** there is no real work to go by. The units then go one at a time; after five
  that failed the job pauses, and when it is resumed the others have their turn first. When every unit left has
  failed four times, the job fails: nothing could be done. Only a refusal counts there as soon as the small request
  goes through.
- **A step without a service** has nothing else to blame: its failures count at once, and a unit that it skips
  itself keeps its original at once.

What each sort of trouble does:

- **The process died.** The units that were in flight are tried again, last, one request at a time. A death
  counts against a unit only when it was the only one in flight, and after three it keeps its original. The units
  of one large request go together once more, and one by one only after a second death.
- **An answer that cannot be used** counts against its unit at once, as an answer did come. When five units have
  been given up and none is finished, the job pauses once, so that a model whose answers are never usable is not
  paid for the whole document.
- **Too many requests, or not ready.** The runner starts no new request for as long as it was told (with no
  time named: 1 s, then twice as long each time), then lets half as many run at once, and one more again after
  as many successful ones as are allowed. After 30 such waits with nothing finished, a finished unit is done again:
  if it goes through, the waits were about the unit that met them and count as a refusal of it; if not, the job
  pauses.
- **Out of memory.** The request is tried again by itself. If it then goes through, the job takes a smaller
  load from then on; if not, that request gets smaller settings, and then its units are tried one by one. A unit
  that does not fit even so has failed as above, and the small request is made with the smallest settings: if that
  does not fit either, the job pauses (`NotEnoughMemory`).
- **The whole job has to stop** (a refused key, no credit, no connection, or any of the pauses above). No new
  request is started; those in flight may still end, for up to a minute, because their answers may be paid for.
  Pause, cancel and a full disk drop everything at once.
- **The end of a step.** A step with anything done is done, however many units keep their original
  (`JobRunner::kept_original` says how many). A step in which nothing could be done fails with a reason, and
  its units wait again for the job to be resumed, with nothing held against them.

What is held against a unit is saved with it and counts on when the job is resumed. Another model, or trying the
skipped units again, starts anew.

What is left: a healthy unit loses its translation if it was by itself at the start of four separate outages, or was
refused in two. And when the app dies while a finished unit is being done again, that is counted against nobody.
