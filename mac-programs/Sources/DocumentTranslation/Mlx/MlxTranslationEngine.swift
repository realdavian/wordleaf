import CryptoKit
import Foundation
import MLX

/// Runs the local translation model on the Mac's GPU, many paragraphs at once.
public actor MlxTranslationEngine: ITranslationEngine {
    public nonisolated let info: EngineInfo
    private nonisolated let modelFolder: URL
    private let settings: DecodingSettings
    private var loaded: LoadedModel?
    /// For counting tokens while the model is not loaded: the tokenizer alone takes little memory.
    private var countingTokenizer: BytePairTokenizer?
    private let computesInFloat32: Bool
    private var faults = InjectedFaults()

    /// Decoding blocks its thread while the GPU works, so the engine runs on a queue of its own.
    private nonisolated let queue = DispatchSerialQueue(label: "wordleaf.translation-engine")

    public nonisolated var unownedExecutor: UnownedSerialExecutor {
        queue.asUnownedSerialExecutor()
    }

    public init(
        modelFolder: URL, settings: DecodingSettings = DecodingSettings(),
        languages: EngineInfo.Languages = .notDeclared
    ) throws {
        try self.init(modelFolder: modelFolder, settings: settings, languages: languages, computesInFloat32: false)
    }

    /// `computesInFloat32` is for the correctness checks: see ``LoadedModel/load(from:computesInFloat32:)``.
    package init(
        modelFolder: URL, settings: DecodingSettings, languages: EngineInfo.Languages = .notDeclared,
        computesInFloat32: Bool
    ) throws {
        if let problem = Self.problem(with: settings) {
            throw EngineNotAvailableError(reason: problem)
        }
        self.modelFolder = modelFolder
        self.settings = settings
        self.computesInFloat32 = computesInFloat32

        let configuration = try? HunyuanConfiguration(
            contentsOf: modelFolder.appendingPathComponent("config.json"))
        info = EngineInfo(
            id: "mlx-local",
            displayName: "Local model (\(modelFolder.lastPathComponent))",
            location: .local,
            requirements: "Apple silicon Mac with macOS 14 or later; memory for the model files plus "
                + "about 64 KB for each token held",
            languages: languages,
            capabilities: .init(
                // One request can use the model's context only as far as its tokens can be held.
                structuredOutput: false,
                contextTokens: configuration.map { min($0.contextTokens, settings.maximumHeldTokens) },
                acceptsInstructionsAndContext: true, placeholderFormat: nil,
                parallelRequests: settings.paragraphsAtOnce),
            version: Self.version(of: modelFolder, settings: settings))
    }

    /// The version of the engine's results: the model's files and the settings that change what is written.
    static func version(of modelFolder: URL, settings: DecodingSettings) -> String {
        var hash = SHA256()
        let configuration = try? Data(contentsOf: modelFolder.appendingPathComponent("config.json"))
        hash.update(data: configuration ?? Data())
        // The weights and the tokenizer are too large to read here; their names, sizes and dates tell them
        // apart.
        let files = LoadedModel.weightFiles(in: modelFolder) + [
            modelFolder.appendingPathComponent("tokenizer.json"),
            modelFolder.appendingPathComponent("generation_config.json"),
        ]
        for file in files {
            let attributes = try? FileManager.default.attributesOfItem(atPath: file.path)
            let size = (attributes?[.size] as? Int) ?? -1
            let date = (attributes?[.modificationDate] as? Date)?.timeIntervalSince1970 ?? 0
            hash.update(data: Data("\(file.lastPathComponent) \(size) \(Int(date))\n".utf8))
        }
        let penalty = settings.repetitionPenalty.map { String($0) } ?? "none"
        hash.update(data: Data("penalty \(penalty) repetition \(settings.repetitionRule)".utf8))
        let digest = hash.finalize().prefix(8).map { String(format: "%02x", $0) }.joined()
        return "\(modelFolder.lastPathComponent)-\(digest)"
    }

    /// Judged from the files alone, so the answer comes at once, also while a batch is running.
    public nonisolated func availability() -> EngineAvailability {
        if let problem = LoadedModel.problem(with: modelFolder) {
            return .unavailable(reason: problem)
        }
        do {
            let configuration = try HunyuanConfiguration(
                contentsOf: modelFolder.appendingPathComponent("config.json"))
            guard configuration.modelType == "hunyuan_v1_dense" else {
                return .unavailable(reason: "model type \(configuration.modelType) is not supported")
            }
        } catch {
            return .unavailable(reason: "config.json cannot be read: \(error.localizedDescription)")
        }
        return .available
    }

    /// Reads the model now instead of with the first batch.
    public func load() throws {
        if loaded == nil {
            loaded = try LoadedModel.load(from: modelFolder, computesInFloat32: computesInFloat32)
        }
    }

    /// Releases the model and its memory.
    public func unload() {
        loaded = nil
        countingTokenizer = nil
        Self.emptyBufferCache()
    }

    public func prepare() throws {
        try load()
    }

    public func releaseMemory() {
        unload()
    }

    public func tokenCounts(of texts: [String]) throws -> [Int] {
        guard !texts.isEmpty else { return [] }
        let tokenizer = try loaded?.tokenizer ?? tokenizerOnItsOwn()
        return texts.map { tokenizer.encode($0).count }
    }

    private func tokenizerOnItsOwn() throws -> BytePairTokenizer {
        if let countingTokenizer { return countingTokenizer }
        do {
            let tokenizer = try BytePairTokenizer(
                contentsOf: modelFolder.appendingPathComponent("tokenizer.json"))
            countingTokenizer = tokenizer
            return tokenizer
        } catch {
            throw EngineNotAvailableError(reason: "the tokenizer could not be read: \(error.localizedDescription)")
        }
    }

    public nonisolated func translate(
        _ requests: [TranslationRequest]
    ) -> AsyncThrowingStream<TranslationOutcome, any Error> {
        Self.outcomeStream { deliver in
            _ = try await self.run(requests, deliver: deliver)
        }
    }

    /// Like ``translateAll(_:)``, and also reports what the batch cost.
    public func translateMeasured(
        _ requests: [TranslationRequest]
    ) async throws -> (results: [Result<TranslationResult, any Error>], statistics: DecodingStatistics) {
        var results = [Result<TranslationResult, any Error>?](repeating: nil, count: requests.count)
        let statistics = try run(requests) { results[$0.requestIndex] = $0.result }
        return (results.compactMap { $0 }, statistics)
    }

    /// Translates a batch, handing over each request's result or error as soon as it is there.
    private func run(
        _ requests: [TranslationRequest], deliver: (TranslationOutcome) -> Void
    ) throws -> DecodingStatistics {
        try Task.checkCancellation()
        guard !requests.isEmpty else { return DecodingStatistics() }
        let loaded = try loadedModel()
        let outcome = try decode(jobs(for: requests, loaded: loaded)) { index, paragraph in
            let result = paragraph.map {
                TranslationResult($0, tokenizer: loaded.tokenizer, endTokens: loaded.endTokens)
            }
            deliver(TranslationOutcome(requestIndex: index, result: result.mapError { $0 }))
        }
        return outcome.statistics
    }

    /// For tests: the mistakes the following batches make.
    func inject(_ faults: InjectedFaults) {
        self.faults = faults
    }

    /// The token ids the model reads for a prompt.
    func promptTokens(for prompt: String) throws -> [Int] {
        let loaded = try loadedModel()
        return loaded.chatFormat.promptTokens(for: prompt, tokenizer: loaded.tokenizer)
    }

    /// Token-level results, for the correctness checks.
    ///
    /// - Parameters:
    ///   - forcedTokens: for each request, output tokens to feed instead of the model's choices.
    ///   - recordsRunnerUp: also record the most likely token and its lead over the second.
    func trace(
        _ requests: [TranslationRequest], forcedTokens: [[Int]]? = nil, recordsRunnerUp: Bool = false
    ) throws -> DecodingOutcome {
        try Task.checkCancellation()
        let loaded = try loadedModel()
        let outcome = try decode(
            jobs(for: requests, forcedTokens: forcedTokens, loaded: loaded), recordsRunnerUp: recordsRunnerUp)
        // The checks compare every paragraph, so one that does not fit is an error for them.
        if let error = outcome.rejected.first { throw error }
        return outcome
    }

    private func jobs(
        for requests: [TranslationRequest], forcedTokens: [[Int]]? = nil, loaded: LoadedModel
    ) -> [DecodingJob] {
        requests.enumerated().map { index, request in
            DecodingJob(
                promptTokens: loaded.chatFormat.promptTokens(for: request.prompt, tokenizer: loaded.tokenizer),
                outputTokenLimit: request.outputTokenLimit,
                forcedTokens: forcedTokens?[index])
        }
    }

    private func decode(
        _ jobs: [DecodingJob], recordsRunnerUp: Bool = false,
        onFinished: (Int, Result<DecodedParagraph, InputTooLongError>) -> Void = { _, _ in }
    ) throws -> DecodingOutcome {
        let loaded = try loadedModel()
        if let limit = settings.bufferCacheLimit {
            Memory.cacheLimit = limit
        }
        // The decoding model and its cache are gone when this returns, so their memory can go too.
        defer { Self.emptyBufferCache() }
        do {
            return try withError { errors in
                let model = MlxDecodingModel(
                    model: loaded.model, settings: settings, errors: errors, recordsRunnerUp: recordsRunnerUp,
                    faults: faults)
                let decoder = BatchDecoder(
                    settings: settings, endTokens: loaded.endTokens,
                    contextTokens: info.capabilities.contextTokens ?? .max)
                return try decoder.decode(
                    jobs, using: model, isCancelled: { Task.isCancelled }, onFinished: onFinished)
            }
        } catch let error as MLXError {
            throw TemporaryEngineError(reason: error.localizedDescription)
        }
    }

    private func loadedModel() throws -> LoadedModel {
        try load()
        return loaded!
    }

    /// Returns the memory MLX keeps for reuse to the system.
    private static func emptyBufferCache() {
        // In an error scope of its own, since this also runs after a failed batch: outside a scope MLX
        // stops the process on an error.
        try? withError {
            // A GPU command gives its buffers back in its completion handler, which can run after the
            // results are already here. Waiting for the stream first leaves nothing on the way.
            Stream().synchronize()
            Memory.clearCache()
        }
    }

    private static func problem(with settings: DecodingSettings) -> String? {
        if settings.paragraphsAtOnce < 1 { return "paragraphsAtOnce must be at least 1" }
        if settings.maximumHeldTokens < 1 { return "maximumHeldTokens must be at least 1" }
        if settings.readTokensPerPass < 1 { return "readTokensPerPass must be at least 1" }
        if settings.readGroupSize < 1 { return "readGroupSize must be at least 1" }
        if let limit = settings.bufferCacheLimit, limit < 0 { return "bufferCacheLimit must not be negative" }
        if let penalty = settings.repetitionPenalty, !(penalty > 0) {
            return "repetitionPenalty must be above 0"
        }
        return nil
    }
}

extension TranslationResult {
    init(_ paragraph: DecodedParagraph, tokenizer: BytePairTokenizer, endTokens: Set<Int>) {
        var tokens = paragraph.tokens
        if let last = tokens.last, endTokens.contains(last) {
            tokens.removeLast()
        }
        // Where the output was stopped rather than ended by the model, the last character may be half.
        let text = tokenizer.decode(tokens, trimmingIncompleteEnd: paragraph.stopReason != .finished)
        self.init(
            text: text,
            stopReason: paragraph.stopReason,
            promptTokenCount: paragraph.promptTokenCount,
            outputTokenCount: paragraph.tokens.count,
            confidence: text.isEmpty ? nil : TranslationConfidence(logProbabilities: paragraph.logProbabilities))
    }
}
