/// Translates a batch of prepared requests. Engines stay thin: context, words for terms, marks, checks
/// and second tries belong to the caller.
public protocol ITranslationEngine: Sendable {
    var info: EngineInfo { get }

    /// Whether the engine can run now, and why not if it cannot.
    func availability() async -> EngineAvailability

    /// How many tokens the engine's model makes of each text, without any chat format around it. The
    /// caller sizes output limits with it, so that it need not know about tokenizers. This need not load
    /// the model. Fails only as a whole, with an ``IEngineError``.
    func tokenCounts(of texts: [String]) async throws -> [Int]

    /// Loads what the engine needs now, rather than with the first batch.
    func prepare() async throws

    /// Gives back the memory the engine holds, as far as it can. The next call loads it again.
    func releaseMemory() async

    /// Delivers each request's result or error, with its index in `requests`, as soon as it is there:
    /// once per request, in the order they finish.
    ///
    /// An error of one request is a value in the stream, and the others still run. The stream itself
    /// ends by throwing only when the engine fails as a whole (an ``IEngineError``) or when the task
    /// reading it is cancelled (`CancellationError`); what was already delivered stays valid. Dropping
    /// the stream stops the work as cancelling does. If all the work was done before the cancellation,
    /// there is nothing to cancel and the stream may just end; ``translateAll(_:)`` still throws.
    func translate(_ requests: [TranslationRequest]) -> AsyncThrowingStream<TranslationOutcome, any Error>
}

/// What became of one request of a batch.
public struct TranslationOutcome: Sendable {
    public var requestIndex: Int
    /// The translation, or why this request has none (an ``IEngineError``).
    public var result: Result<TranslationResult, any Error>

    public init(requestIndex: Int, result: Result<TranslationResult, any Error>) {
        self.requestIndex = requestIndex
        self.result = result
    }
}

extension ITranslationEngine {
    /// For engines that hold no model in this process.
    public func prepare() async throws {}
    public func releaseMemory() async {}

    /// Every request's result or error, in the order of the requests, once all are there. Throws when
    /// the engine fails as a whole or the calling task is cancelled.
    public func translateAll(
        _ requests: [TranslationRequest]
    ) async throws -> [Result<TranslationResult, any Error>] {
        var results = [Result<TranslationResult, any Error>?](repeating: nil, count: requests.count)
        for try await outcome in translate(requests) {
            results[outcome.requestIndex] = outcome.result
        }
        try Task.checkCancellation()
        return try results.map { result in
            guard let result else { throw InvalidOutputError(reason: "a request got no result") }
            return result
        }
    }

    /// For engines: the stream ``translate(_:)`` returns, fed by `work`, which runs in a task of its
    /// own. Cancelling the reader of the stream, or dropping the stream, cancels that task.
    public static func outcomeStream(
        _ work: @escaping @Sendable (
            _ deliver: @escaping @Sendable (TranslationOutcome) -> Void
        ) async throws -> Void
    ) -> AsyncThrowingStream<TranslationOutcome, any Error> {
        let (stream, continuation) = AsyncThrowingStream.makeStream(
            of: TranslationOutcome.self, throwing: (any Error).self)
        let task = Task {
            do {
                try await work { continuation.yield($0) }
                continuation.finish()
            } catch {
                continuation.finish(throwing: error)
            }
        }
        continuation.onTermination = { termination in
            guard case .cancelled = termination else { return }
            // Left to itself the stream would just end, as if everything had been delivered.
            continuation.finish(throwing: CancellationError())
            task.cancel()
        }
        return stream
    }
}

/// One prepared request.
public struct TranslationRequest: Sendable, Equatable {
    /// The text of the user turn. The engine wraps it in the model's chat format.
    public var prompt: String
    /// The most tokens the model may write, counting its end-of-text token.
    public var outputTokenLimit: Int

    public init(prompt: String, outputTokenLimit: Int) {
        self.prompt = prompt
        self.outputTokenLimit = outputTokenLimit
    }
}

/// Why the model stopped writing.
public enum StopReason: String, Sendable, Codable {
    /// The model ended the text itself.
    case finished
    /// The output token limit was reached.
    case limitReached
    /// The output kept repeating itself and was stopped.
    case repeating
}

/// How sure the model was, from the log-probability of each token it wrote. It says nothing about
/// whether the translation is right, and two things limit what can be read from it:
///
/// - A model that repeats itself is sure of every repeat, so looping text scores as confident. Look at
///   ``TranslationResult/stopReason``: it is `repeating` when a loop was stopped.
/// - The lowest window depends on length: a long output has more windows, so its lowest is likely to be
///   lower than a short one's. One threshold does not fit both.
public struct TranslationConfidence: Sendable, Equatable {
    public var averageLogProbability: Double
    /// The lowest average over any 8 tokens in a row (all tokens when there are fewer).
    public var lowestWindowLogProbability: Double

    public init(averageLogProbability: Double, lowestWindowLogProbability: Double) {
        self.averageLogProbability = averageLogProbability
        self.lowestWindowLogProbability = lowestWindowLogProbability
    }
}

public struct TranslationResult: Sendable, Equatable {
    public var text: String
    public var stopReason: StopReason
    /// Tokens of the whole prompt, including the chat format around it.
    public var promptTokenCount: Int
    /// Tokens the model wrote, including its end-of-text token.
    public var outputTokenCount: Int
    /// `nil` when `text` is empty: there is nothing to be sure about.
    public var confidence: TranslationConfidence?

    public init(
        text: String, stopReason: StopReason, promptTokenCount: Int, outputTokenCount: Int,
        confidence: TranslationConfidence?
    ) {
        self.text = text
        self.stopReason = stopReason
        self.promptTokenCount = promptTokenCount
        self.outputTokenCount = outputTokenCount
        self.confidence = confidence
    }
}
