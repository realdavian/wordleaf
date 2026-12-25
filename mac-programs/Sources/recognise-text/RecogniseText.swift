import ArgumentParser
import Foundation
import ImageIO

/// Reads the text on pictures with the Mac's own text recognition. One run reads one page, or some parts of it, so
/// that whatever happens to it costs one page.
@main
struct RecogniseText: ParsableCommand {
    static let configuration = CommandConfiguration(
        commandName: "recognise-text",
        abstract: "Reads the text on pictures and writes the lines of each as JSON."
    )

    @Option(help: "The language of the text as a code, such as \"fr\". Without it, it is found out.")
    var language: String?

    @Flag(help: "Lists the languages it can read, one in each line, and does nothing else.")
    var listLanguages = false

    @Argument(help: "The pictures.")
    var pictures: [String] = []

    func validate() throws {
        if !listLanguages && pictures.isEmpty {
            throw ValidationError("Name a picture.")
        }
    }

    func run() throws {
        if listLanguages {
            print(try TextRecogniser.languages().joined(separator: "\n"))
            return
        }
        let images = try pictures.map(image)
        let found: [Recognition]
        do {
            found = try images.map { try TextRecogniser.recognise($0, language: language) }
        } catch let problem as RecognitionProblem {
            FileHandle.standardError.write(Data("\(problem)\n".utf8))
            throw ExitCode(3)
        }
        FileHandle.standardOutput.write(try JSONEncoder().encode(found))
    }

    private func image(_ file: String) throws -> CGImage {
        guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: file) as CFURL, nil),
            let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
        else {
            throw RecognitionProblem.notAPicture
        }
        return image
    }
}
