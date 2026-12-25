import Testing

@testable import DocumentTranslation

@Suite struct ConfidenceTests {
    @Test func averageAndLowestWindow() {
        let values: [Float] = Array(repeating: -0.5, count: 8) + Array(repeating: -2, count: 8)

        let confidence = TranslationConfidence(logProbabilities: values)

        #expect(confidence.averageLogProbability == -1.25)
        #expect(confidence.lowestWindowLogProbability == -2)
    }

    @Test func theWindowSlidesByOneToken() {
        let values: [Float] = [0, 0, 0, 0, -8, 0, 0, 0, 0, 0, 0, 0, 0]

        #expect(TranslationConfidence(logProbabilities: values).lowestWindowLogProbability == -1)
    }

    @Test func shortOutputsUseEveryToken() {
        let confidence = TranslationConfidence(logProbabilities: [-1, -3])

        #expect(confidence.averageLogProbability == -2)
        #expect(confidence.lowestWindowLogProbability == -2)
    }

    @Test func noTokensMeansZero() {
        let confidence = TranslationConfidence(logProbabilities: [])

        #expect(confidence.averageLogProbability == 0)
        #expect(confidence.lowestWindowLogProbability == 0)
    }
}
