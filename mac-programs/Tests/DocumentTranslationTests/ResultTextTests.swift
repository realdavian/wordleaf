import Testing

@testable import DocumentTranslation

/// How a decoded paragraph becomes a result.
@Suite struct ResultTextTests {
    private let tokenizer = try! BytePairTokenizer(data: TinyTokenizer.json())

    private func result(_ tokens: [Int], _ stopReason: StopReason) -> TranslationResult {
        var paragraph = DecodedParagraph(promptTokenCount: 5)
        paragraph.tokens = tokens
        paragraph.logProbabilities = tokens.map { _ in -0.5 }
        paragraph.stopReason = stopReason
        return TranslationResult(paragraph, tokenizer: tokenizer, endTokens: [TinyTokenizer.endID])
    }

    @Test(arguments: [StopReason.limitReached, .repeating])
    func aStoppedOutputLosesTheCharacterItWasCutIn(_ stopReason: StopReason) {
        let result = result([0x61, 0xE4, 0xB8], stopReason)

        #expect(result.text == "a")
        #expect(result.outputTokenCount == 3)
    }

    @Test func anOutputWithNoTextHasNoConfidence() {
        #expect(result([TinyTokenizer.endID], .finished).confidence == nil)
        #expect(result([], .limitReached).confidence == nil)
        #expect(result([0xE4], .limitReached).confidence == nil)
        #expect(result([0x61, TinyTokenizer.endID], .finished).confidence != nil)
    }

    @Test func theModelsOwnEndKeepsWhatItWrote() {
        let result = result([0x61, 0xE4, 0xB8, TinyTokenizer.endID], .finished)

        #expect(result.text == "a\u{FFFD}")
        #expect(result.outputTokenCount == 4)
    }
}
