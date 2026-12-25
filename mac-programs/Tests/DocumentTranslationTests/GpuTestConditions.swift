import Foundation
import Testing

/// MLX needs its compiled Metal library. An `xcodebuild` build puts it inside the test bundle; a
/// plain `swift build` cannot compile it.
let metalLibraryIsBuilt: Bool = {
    let resources = Bundle(for: TinyModelFolder.self)
        .url(forResource: "mlx-swift_Cmlx", withExtension: "bundle")
    return resources.flatMap(Bundle.init(url:))?.url(forResource: "default", withExtension: "metallib") != nil
}()

/// The real model, when the environment names it. With `xcodebuild`, set
/// `TEST_RUNNER_TRANSLATION_MODEL_FOLDER`.
let realModelFolder: URL? = ProcessInfo.processInfo.environment["TRANSLATION_MODEL_FOLDER"]
    .map { URL(filePath: $0, directoryHint: .isDirectory) }
    .flatMap { FileManager.default.fileExists(atPath: $0.appendingPathComponent("config.json").path) ? $0 : nil }

/// Suites that may use the GPU are nested here, so that they run one test at a time: the GPU's memory
/// counters are shared by the whole process.
@Suite(.serialized) struct EngineTests {}
