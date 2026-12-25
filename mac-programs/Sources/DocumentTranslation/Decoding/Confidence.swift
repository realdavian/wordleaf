extension TranslationConfidence {
    /// The number of tokens in the window of ``lowestWindowLogProbability``.
    static let windowLength = 8

    init(logProbabilities: [Float]) {
        guard !logProbabilities.isEmpty else {
            self.init(averageLogProbability: 0, lowestWindowLogProbability: 0)
            return
        }
        let values = logProbabilities.map(Double.init)
        let average = values.reduce(0, +) / Double(values.count)

        var lowest = average
        if values.count > Self.windowLength {
            var sum = values.prefix(Self.windowLength).reduce(0, +)
            var smallest = sum
            for index in Self.windowLength..<values.count {
                sum += values[index] - values[index - Self.windowLength]
                smallest = min(smallest, sum)
            }
            lowest = smallest / Double(Self.windowLength)
        }
        self.init(averageLogProbability: average, lowestWindowLogProbability: lowest)
    }
}
