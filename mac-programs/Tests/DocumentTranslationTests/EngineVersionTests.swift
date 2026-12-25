import Foundation
import Testing

@testable import DocumentTranslation

/// What an engine says about the version of its results, which the cache key holds. Needs no GPU.
@Suite struct EngineVersionTests {
    private func folder(_ config: String = "{}", weights: Int = 8) throws -> URL {
        let url = FileManager.default.temporaryDirectory
            .appendingPathComponent("engine-version-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)
        try Data(config.utf8).write(to: url.appendingPathComponent("config.json"))
        try Data(repeating: 1, count: weights).write(to: url.appendingPathComponent("model.safetensors"))
        return url
    }

    @Test func theSameFilesAndSettingsGiveTheSameVersion() throws {
        let model = try folder()
        defer { try? FileManager.default.removeItem(at: model) }

        let version = MlxTranslationEngine.version(of: model, settings: DecodingSettings())

        #expect(!version.isEmpty)
        #expect(version == MlxTranslationEngine.version(of: model, settings: DecodingSettings()))
    }

    @Test func otherWeightsAnotherConfigurationOrAnotherPenaltyGiveAnotherVersion() throws {
        let model = try folder()
        let otherWeights = try folder(weights: 9)
        let otherConfiguration = try folder("{\"bits\": 4}")
        defer { [model, otherWeights, otherConfiguration].forEach { try? FileManager.default.removeItem(at: $0) } }
        var penalty = DecodingSettings()
        penalty.repetitionPenalty = 1.05

        let version = MlxTranslationEngine.version(of: model, settings: DecodingSettings())

        #expect(version != MlxTranslationEngine.version(of: otherWeights, settings: DecodingSettings()))
        #expect(version != MlxTranslationEngine.version(of: otherConfiguration, settings: DecodingSettings()))
        #expect(version != MlxTranslationEngine.version(of: model, settings: penalty))
    }

    @Test func settingsThatOnlyChangeSpeedKeepTheVersion() throws {
        let model = try folder()
        defer { try? FileManager.default.removeItem(at: model) }
        var faster = DecodingSettings()
        faster.paragraphsAtOnce = 8
        faster.sharesPromptStart = false

        #expect(
            MlxTranslationEngine.version(of: model, settings: faster)
                == MlxTranslationEngine.version(of: model, settings: DecodingSettings()))
    }
}
