import CoreGraphics
import Foundation
import Vision

/// What is read on one picture of a page. Places are shares of its width and height, from the upper left.
struct Recognition: Codable, Equatable {
    struct Word: Codable, Equatable {
        /// Which letters of the line it has, as a place in the text and a number, counted in Unicode scalars.
        var start: Int
        var length: Int
        var left: Double
        var right: Double
    }

    struct Line: Codable, Equatable {
        var text: String
        /// From 0 to 1.
        var sureness: Double
        /// Upper left, upper right, lower right, lower left: a crooked page has crooked lines.
        var corners: [[Double]]
        var words: [Word]
    }

    var lines: [Line]
}

enum RecognitionProblem: Error, CustomStringConvertible {
    case notAPicture
    case unknownLanguage(String)

    var description: String {
        switch self {
        case .notAPicture: "The file is not a picture."
        case .unknownLanguage(let language): "The Mac cannot read \(language)."
        }
    }
}

enum TextRecogniser {
    static func languages() throws -> [String] {
        try request().supportedRecognitionLanguages()
    }

    /// The Mac's own name for a language given as a code, such as "de-DE" for "de".
    static func name(of language: String, among known: [String]) -> String? {
        let wanted = language.replacingOccurrences(of: "_", with: "-").lowercased()
        let chinese = ["zh": "zh-hans", "zh-cn": "zh-hans", "zh-sg": "zh-hans", "zh-tw": "zh-hant", "zh-hk": "zh-hant"]
        let name = chinese[wanted] ?? wanted
        let first = name.prefix { $0 != "-" }
        return known.first { $0.lowercased() == name }
            ?? known.first { $0.lowercased().prefix { $0 != "-" } == first }
    }

    /// Without a language it finds out by itself which one it is.
    static func recognise(_ picture: CGImage, language: String?) throws -> Recognition {
        let request = request()
        if let language {
            guard let name = name(of: language, among: try request.supportedRecognitionLanguages()) else {
                throw RecognitionProblem.unknownLanguage(language)
            }
            request.recognitionLanguages = [name]
        } else {
            request.automaticallyDetectsLanguage = true
        }
        try VNImageRequestHandler(cgImage: picture).perform([request])
        return Recognition(lines: (request.results ?? []).compactMap(line))
    }

    private static func request() -> VNRecognizeTextRequest {
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.usesLanguageCorrection = true
        return request
    }

    private static func line(_ found: VNRecognizedTextObservation) -> Recognition.Line? {
        guard let best = found.topCandidates(1).first, !best.string.isEmpty else { return nil }
        let corners = [found.topLeft, found.topRight, found.bottomRight, found.bottomLeft]
        return Recognition.Line(
            text: best.string,
            sureness: Double(best.confidence),
            corners: corners.map { [Double($0.x), 1 - Double($0.y)] },
            words: words(of: best)
        )
    }

    private static func words(of line: VNRecognizedText) -> [Recognition.Word] {
        let text = line.string
        return text.split(separator: " ").compactMap { word in
            guard let place = try? line.boundingBox(for: word.startIndex..<word.endIndex) else { return nil }
            let scalars = text.unicodeScalars
            return Recognition.Word(
                start: scalars.distance(from: scalars.startIndex, to: word.startIndex),
                length: word.unicodeScalars.count,
                left: Double(min(place.topLeft.x, place.bottomLeft.x)),
                right: Double(max(place.topRight.x, place.bottomRight.x))
            )
        }
    }
}
