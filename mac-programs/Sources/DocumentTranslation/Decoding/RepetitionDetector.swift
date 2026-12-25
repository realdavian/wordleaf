/// Notices a paragraph whose output has started to go round in a loop: the same run of tokens,
/// several times in a row, at the end of the output.
public struct RepetitionDetector: Sendable, Equatable {
    /// Longest repeated run that is looked for.
    public var maximumPeriod = 64
    public var minimumRepeats = 4
    /// Short runs need more repeats, so that at least this many tokens are repeating.
    public var minimumRepeatedTokens = 24

    public init() {}

    func endsInRepetition(_ tokens: [Int]) -> Bool {
        guard maximumPeriod > 0 else { return false }
        for period in 1...maximumPeriod {
            let repeats = max(minimumRepeats, (minimumRepeatedTokens + period - 1) / period)
            let length = period * repeats
            guard tokens.count >= length else { continue }

            var index = tokens.count - 1
            let first = tokens.count - length + period
            while index >= first, tokens[index] == tokens[index - period] {
                index -= 1
            }
            if index < first { return true }
        }
        return false
    }
}
