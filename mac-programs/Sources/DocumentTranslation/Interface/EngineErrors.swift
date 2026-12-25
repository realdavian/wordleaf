import Foundation

/// Engines report failures only with these types (cancellation is Swift's `CancellationError`).
public protocol IEngineError: LocalizedError, Sendable {}

public struct EngineNotAvailableError: IEngineError, Equatable {
    public var reason: String
    public init(reason: String) { self.reason = reason }
    public var errorDescription: String? { "The translation engine is not available: \(reason)" }
}

public struct InputTooLongError: IEngineError, Equatable {
    /// Index of the request in the batch.
    public var requestIndex: Int
    /// Prompt tokens plus output limit of that request.
    public var requiredTokens: Int
    public var maximumTokens: Int
    public init(requestIndex: Int, requiredTokens: Int, maximumTokens: Int) {
        self.requestIndex = requestIndex
        self.requiredTokens = requiredTokens
        self.maximumTokens = maximumTokens
    }
    public var errorDescription: String? {
        "Request \(requestIndex) needs \(requiredTokens) tokens (prompt plus output limit), "
            + "more than the \(maximumTokens) that can be held."
    }
}

public struct TemporaryEngineError: IEngineError, Equatable {
    public var reason: String
    public init(reason: String) { self.reason = reason }
    public var errorDescription: String? { "The engine failed and may work if retried: \(reason)" }
}

public struct InvalidOutputError: IEngineError, Equatable {
    public var reason: String
    public init(reason: String) { self.reason = reason }
    public var errorDescription: String? { "The engine produced invalid output: \(reason)" }
}
