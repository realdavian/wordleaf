/// The special tokens a model expects around one user turn. Only formats listed here are supported.
struct ChatFormat {
    private var before: [Int]
    private var after: [Int]

    /// Hy-MT3-1.8B and Hy-MT3-7B share a model type but not a tokenizer, so the tokens tell them apart.
    private static let known: [(before: [String], after: [String])] = [
        (["<｜hy_begin▁of▁sentence｜>", "<｜hy_User｜>"], ["<｜hy_Assistant｜>"]),
        (["<|startoftext|>"], ["<|extra_0|>"]),
    ]

    init(modelType: String, tokenizer: BytePairTokenizer) throws {
        guard modelType == "hunyuan_v1_dense" else {
            throw EngineNotAvailableError(reason: "no chat format is known for model type \(modelType)")
        }
        for format in Self.known {
            let before = format.before.compactMap(tokenizer.id(ofAddedToken:))
            let after = format.after.compactMap(tokenizer.id(ofAddedToken:))
            if before.count == format.before.count, after.count == format.after.count {
                self.before = before
                self.after = after
                return
            }
        }
        throw EngineNotAvailableError(reason: "the tokenizer has the special tokens of no known chat format")
    }

    func promptTokens(for content: String, tokenizer: BytePairTokenizer) -> [Int] {
        before + tokenizer.encode(content) + after
    }
}
