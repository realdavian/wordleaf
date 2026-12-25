import Foundation
import DocumentTranslation

/// One line of the tool's input: `{"id": ..., "prompt": ..., "outputLimit": ...}`.
struct InputLine: Equatable {
    var id: String
    var request: TranslationRequest

    struct ParseError: Error, Equatable, CustomStringConvertible {
        var line: Int
        var description: String { "line \(line) is not {\"id\": text, \"prompt\": text, \"outputLimit\": number}" }
    }

    private struct Fields: Decodable {
        var id: String
        var prompt: String
        var outputLimit: Int?
    }

    static func parse(_ text: String, defaultOutputLimit: Int) throws -> [InputLine] {
        let lines = text.split(separator: "\n", omittingEmptySubsequences: false)
        return try lines.enumerated().compactMap { index, line in
            if line.allSatisfy(\.isWhitespace) { return nil }
            guard let fields = try? JSONDecoder().decode(Fields.self, from: Data(line.utf8)) else {
                throw ParseError(line: index + 1)
            }
            let request = TranslationRequest(
                prompt: fields.prompt, outputTokenLimit: fields.outputLimit ?? defaultOutputLimit)
            return InputLine(id: fields.id, request: request)
        }
    }
}

/// One line of the tool's output: a translation, or the error of a request that has none.
struct OutputLine: Encodable {
    var id: String
    var text: String?
    var stopReason: StopReason?
    var promptTokens: Int?
    var outputTokens: Int?
    var averageLogProbability: Double?
    var lowestWindowLogProbability: Double?
    var error: String?

    init(id: String, result: Result<TranslationResult, any Error>) {
        self.id = id
        switch result {
        case .success(let translation):
            text = translation.text
            stopReason = translation.stopReason
            promptTokens = translation.promptTokenCount
            outputTokens = translation.outputTokenCount
            averageLogProbability = translation.confidence?.averageLogProbability
            lowestWindowLogProbability = translation.confidence?.lowestWindowLogProbability
        case .failure(let failure):
            error = failure.localizedDescription
        }
    }

    func encoded() throws -> String {
        let encoder = JSONEncoder()
        encoder.outputFormatting = [.sortedKeys, .withoutEscapingSlashes]
        return String(decoding: try encoder.encode(self), as: UTF8.self)
    }
}
