import CoreGraphics
import CoreText
import Foundation
import Testing

@testable import recognise_text

/// A white page of 800 by 400 with these lines, each with where its baseline starts, from the upper left.
private func page(_ lines: [(text: String, x: Double, y: Double)]) throws -> CGImage {
    let context = try #require(
        CGContext(
            data: nil, width: 800, height: 400, bitsPerComponent: 8, bytesPerRow: 0,
            space: CGColorSpaceCreateDeviceGray(), bitmapInfo: CGImageAlphaInfo.none.rawValue))
    context.setFillColor(gray: 1, alpha: 1)
    context.fill(CGRect(x: 0, y: 0, width: 800, height: 400))
    let font = CTFontCreateWithName("Times New Roman" as CFString, 28, nil)
    for line in lines {
        let text = NSAttributedString(string: line.text, attributes: [.init(kCTFontAttributeName as String): font])
        context.textPosition = CGPoint(x: line.x, y: 400 - line.y)
        CTLineDraw(CTLineCreateWithAttributedString(text), context)
    }
    return try #require(context.makeImage())
}

@Test func linesComeWithTheirPlaces() throws {
    let picture = try page([
        ("The weather was cold and clear.", 80, 100), ("Nobody came to the harbour.", 80, 300),
    ])
    let found = try TextRecogniser.recognise(picture, language: "en")

    #expect(found.lines.map(\.text) == ["The weather was cold and clear.", "Nobody came to the harbour."])
    let line = try #require(found.lines.first)
    #expect(line.corners.count == 4)
    #expect(abs(line.corners[0][0] - 0.1) < 0.02)
    // The baseline is a quarter of the way down the page, and the line stands on it.
    #expect(line.corners[0][1] < 0.25 && line.corners[3][1] > 0.24 && line.corners[3][1] < 0.29)
    #expect(line.words.count == 6)
    let last = try #require(line.words.last)
    let scalars = Array(line.text.unicodeScalars)[last.start..<last.start + last.length]
    #expect(String(String.UnicodeScalarView(scalars)) == "clear.")
    #expect(last.left > line.words[4].right && last.right < line.corners[1][0] + 0.01)
}

@Test func anEmptyPageHasNoLines() throws {
    #expect(try TextRecogniser.recognise(page([]), language: nil).lines.isEmpty)
}

@Test func aLanguageIsFoundByItsCode() throws {
    let known = ["en-US", "de-DE", "pt-BR", "zh-Hans", "zh-Hant", "yue-Hans", "nb-NO"]
    let names = ["en", "de-AT", "pt", "zh", "zh-TW", "zh_Hant", "el"].map { TextRecogniser.name(of: $0, among: known) }
    #expect(names == ["en-US", "de-DE", "pt-BR", "zh-Hans", "zh-Hant", "zh-Hant", nil])
    #expect(throws: RecognitionProblem.self) { try TextRecogniser.recognise(page([]), language: "tlh") }
}
