import ArgumentParser
import Foundation
import DocumentTranslation

/// Keeps the model loaded and answers one batch after another, for the app, which runs it as a helper process.
///
/// Each line of the input is one batch: `{"requests": [{"id": ..., "prompt": ..., "outputLimit": ...}]}`. The
/// first line of the output is `{"ready": true}`. Then comes one line for each request as soon as it is done, as
/// in ``OutputLine``, and `{"done": true}` after the last of the batch, or `{"failed": reason}` when the batch as
/// a whole failed. It ends when the input ends.
struct ServeCommand: AsyncParsableCommand {
    static let configuration = CommandConfiguration(
        commandName: "serve",
        abstract: "Keep the model loaded and answer batches of requests from standard input.")

    @OptionGroup var model: ModelOption
    @OptionGroup var decoding: DecodingOptions

    func run() async throws {
        let engine: MlxTranslationEngine
        do {
            engine = try MlxTranslationEngine(modelFolder: model.requiredFolder(), settings: decoding.settings)
            try await engine.load()
        } catch {
            try say(Notice(failed: (error as? ValidationError)?.message ?? error.localizedDescription))
            throw ExitCode.failure
        }
        try say(Notice(ready: true))
        while let line = readLine() {
            do {
                try await answer(Batch(line), with: engine)
                try say(Notice(done: true))
            } catch {
                try say(Notice(failed: error.localizedDescription))
            }
        }
    }

    private func answer(_ batch: Batch, with engine: MlxTranslationEngine) async throws {
        let counts = try await engine.tokenCounts(of: batch.requests.map(\.prompt))
        let requests = zip(batch.requests, counts).map { request, count in
            // A translation hardly ever takes more than three times the tokens of its source.
            TranslationRequest(prompt: request.prompt, outputTokenLimit: request.outputLimit ?? 32 + 3 * count)
        }
        for try await outcome in engine.translate(requests) {
            let line = OutputLine(id: batch.requests[outcome.requestIndex].id, result: outcome.result)
            try write(line.encoded())
        }
    }

    private func say(_ notice: Notice) throws {
        try write(String(decoding: JSONEncoder().encode(notice), as: UTF8.self))
    }

    private func write(_ line: String) throws {
        try FileHandle.standardOutput.write(contentsOf: Data((line + "\n").utf8))
    }
}

/// What the helper says besides answers.
struct Notice: Encodable, Equatable {
    var ready: Bool?
    var done: Bool?
    var failed: String?
}

/// One line of the helper's input.
struct Batch: Decodable, Equatable {
    struct Request: Decodable, Equatable {
        var id: String
        var prompt: String
        /// Left out, it is worked out from the length of the prompt.
        var outputLimit: Int?
    }

    var requests: [Request]

    init(_ line: String) throws {
        self = try JSONDecoder().decode(Self.self, from: Data(line.utf8))
    }
}
