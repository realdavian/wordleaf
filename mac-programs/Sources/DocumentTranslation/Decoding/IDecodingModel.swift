/// Where a row's shared prompt start is.
struct PrefixReference: Equatable {
    var id: Int
    var length: Int
}

/// A paragraph to read into a row.
struct RowRequest: Equatable {
    var promptTokens: [Int]
    var prefix: PrefixReference?
    /// Fixed output tokens to take instead of the model's choices (used by the correctness checks).
    var forcedTokens: [Int]?
}

/// The token taken for one row at one position.
struct TokenChoice: Equatable {
    var token: Int
    /// Log-probability of the taken token, before any repetition penalty.
    var logProbability: Float
    /// For diagnostics: the most likely token and how far it is ahead of the second.
    var topToken: Int?
    var runnerUpGap: Float?
    /// Masked cache columns in front of a newly read row.
    var paddingColumns: Int?
}

/// The model side of batched decoding. It holds one row per running paragraph, in the order given by
/// ``arrangeRows(rowCount:removing:addingCount:)``.
protocol IDecodingModel: AnyObject {
    associatedtype PendingStep

    /// Reads a start shared by several prompts and returns its identifier.
    func preparePrefix(_ tokens: [Int]) throws -> Int

    /// Removes finished rows, reads new prompts and takes their first token. Returns one choice for
    /// each added row, in the order given. Every step started must have been finished.
    func updateRows(removing: [Int], adding: [RowRequest]) throws -> [TokenChoice]

    /// Starts feeding every row its last token. When the latest step started is still unread, it is
    /// passed as `unread` and the new step follows on from the tokens that one will choose.
    func startStep(following unread: PendingStep?) throws -> PendingStep

    /// Returns one choice per row for the oldest unread step.
    func finishStep(_ step: PendingStep) throws -> [TokenChoice]
}
