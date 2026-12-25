import Foundation
import Testing
import DocumentTranslation

@testable import translate_text

@Suite struct TranslateTextToolTests {
    @Test func readsOneRequestPerLine() throws {
        let text = """
            {"id":"a","prompt":"one","outputLimit":5}

            {"id":"b","prompt":"two"}
            """

        let requests = try InputLine.parse(text, defaultOutputLimit: 77)

        #expect(requests.map(\.id) == ["a", "b"])
        #expect(requests.map(\.request) == [
            TranslationRequest(prompt: "one", outputTokenLimit: 5),
            TranslationRequest(prompt: "two", outputTokenLimit: 77),
        ])
    }

    @Test func aBadLineIsNamedByItsNumber() {
        #expect(throws: InputLine.ParseError(line: 2)) {
            try InputLine.parse("{\"id\":\"a\",\"prompt\":\"x\"}\n{\"prompt\":1}", defaultOutputLimit: 1)
        }
    }

    @Test func writesEveryResultFieldAsOneLine() throws {
        let result = TranslationResult(
            text: "译\n文", stopReason: .limitReached, promptTokenCount: 3, outputTokenCount: 4,
            confidence: TranslationConfidence(averageLogProbability: -0.5, lowestWindowLogProbability: -1))

        let line = try OutputLine(id: "a", result: .success(result)).encoded()

        #expect(!line.contains("\n"))
        let object = try #require(try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        #expect(object["id"] as? String == "a")
        #expect(object["text"] as? String == "译\n文")
        #expect(object["stopReason"] as? String == "limitReached")
        #expect(object["promptTokens"] as? Int == 3)
        #expect(object["outputTokens"] as? Int == 4)
        #expect(object["averageLogProbability"] as? Double == -0.5)
        #expect(object["lowestWindowLogProbability"] as? Double == -1)
    }

    @Test func anOutputWithoutConfidenceLeavesThoseFieldsOut() throws {
        let result = TranslationResult(
            text: "", stopReason: .finished, promptTokenCount: 3, outputTokenCount: 1, confidence: nil)

        let line = try OutputLine(id: "a", result: .success(result)).encoded()

        #expect(!line.contains("LogProbability"))
    }

    @Test func aFailedRequestIsALineWithItsError() throws {
        let error = InputTooLongError(requestIndex: 3, requiredTokens: 9, maximumTokens: 8)

        let line = try OutputLine(id: "b", result: .failure(error)).encoded()

        let object = try #require(try JSONSerialization.jsonObject(with: Data(line.utf8)) as? [String: Any])
        #expect(object.keys.sorted() == ["error", "id"])
        #expect(object["error"] as? String == error.errorDescription)
    }

    @Test func theSummaryShowsRatesAndPeakMemory() {
        var statistics = DecodingStatistics()
        statistics.promptTokens = 1_000
        statistics.readTokens = 600
        statistics.readSeconds = 0.5
        statistics.outputTokens = 960
        statistics.stepOutputTokens = 900
        statistics.steps = 30
        statistics.writeSeconds = 2
        let run = RunTiming(
            statistics: statistics, totalSeconds: 3, peakMLXBytes: 2_000_000_000,
            peakProcessBytes: 3_000_000_000)

        let summary = run.summary

        #expect(summary.contains("read 600 of 1000 prompt tokens in 0.50 s = 1200 tok/s"))
        #expect(summary.contains("wrote 900 of 960 tokens in 2.00 s of steps = 450 tok/s (30 steps, 30.00 places busy)"))
        #expect(summary.contains("peak memory 2.00 GB MLX, 3.00 GB process"))
        #expect(summary.contains("total 3.00 s"))
    }
}
