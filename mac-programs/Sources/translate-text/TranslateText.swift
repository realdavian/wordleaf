import ArgumentParser
import Foundation
import DocumentTranslation

@main
struct TranslateText: AsyncParsableCommand {
    static let configuration = CommandConfiguration(
        commandName: "translate-text",
        abstract: "Runs the local translation model over JSON lines, many paragraphs at once.",
        subcommands: [
            TranslateCommand.self, ServeCommand.self,
        ],
        defaultSubcommand: TranslateCommand.self)
}

struct ModelOption: ParsableArguments {
    @Option(name: .long, help: "Model folder. Default: the TRANSLATION_MODEL_FOLDER environment variable.")
    var model: String?

    /// The folder, or `nil` when none was named or it is not there.
    var folder: URL? {
        guard let path = model ?? ProcessInfo.processInfo.environment["TRANSLATION_MODEL_FOLDER"] else {
            return nil
        }
        let url = URL(filePath: path, directoryHint: .isDirectory)
        return FileManager.default.fileExists(atPath: url.appendingPathComponent("config.json").path)
            ? url : nil
    }

    func requiredFolder() throws -> URL {
        guard let folder else {
            throw ValidationError("no model folder with a config.json (--model or TRANSLATION_MODEL_FOLDER)")
        }
        return folder
    }
}

struct DecodingOptions: ParsableArguments {
    @Option(help: "Most paragraphs decoded side by side.")
    var paragraphsAtOnce = DecodingSettings().paragraphsAtOnce

    @Option(help: "Most tokens held in the key/value cache.")
    var maxHeldTokens = DecodingSettings().maximumHeldTokens

    @Option(help: "Divides the scores of tokens already used (the model card suggests 1.05).")
    var repetitionPenalty: Float?

    @Option(help: "New paragraphs read together, grouped by length.")
    var readGroupSize = DecodingSettings().readGroupSize

    @Flag(inversion: .prefixedNo, help: "Start each step before the one before it has been read.")
    var stepsAhead = DecodingSettings().startsStepsAhead

    @Option(help: "Most megabytes of freed GPU buffers kept for reuse.")
    var bufferCacheMb = (DecodingSettings().bufferCacheLimit ?? 0) >> 20

    @Flag(help: "Read every prompt in full instead of reading a shared start once.")
    var noPromptSharing = false

    var settings: DecodingSettings {
        var settings = DecodingSettings()
        settings.paragraphsAtOnce = paragraphsAtOnce
        settings.maximumHeldTokens = maxHeldTokens
        settings.readGroupSize = readGroupSize
        settings.startsStepsAhead = stepsAhead
        settings.bufferCacheLimit = bufferCacheMb << 20
        settings.repetitionPenalty = repetitionPenalty
        settings.sharesPromptStart = !noPromptSharing
        return settings
    }
}

func printToError(_ text: String) {
    FileHandle.standardError.write(Data((text + "\n").utf8))
}
