import Foundation
import MLX
import MLXNN

@testable import DocumentTranslation

/// A folder holding a tiny, randomly initialised model in the layout of the real one: quantized
/// weights with a mixed number of bits, `config.json` and `tokenizer.json`.
final class TinyModelFolder: Sendable {
    static let shared: TinyModelFolder = {
        do {
            return try TinyModelFolder()
        } catch {
            fatalError("could not build the tiny model: \(error)")
        }
    }()

    let url: URL

    /// - Parameter weightType: the type of the stored scales, biases and norms. The real model's are
    ///   16-bit; the default is 32-bit, so that tests can demand near-exact agreement.
    init(seed: UInt64 = 7, modelType: String = "hunyuan_v1_dense", weightType: DType = .float32) throws {
        url = FileManager.default.temporaryDirectory
            .appendingPathComponent("tiny-model-\(UUID().uuidString)", isDirectory: true)
        try FileManager.default.createDirectory(at: url, withIntermediateDirectories: true)

        var layerBits: [String: Any] = ["group_size": 32, "bits": 4, "mode": "affine"]
        layerBits["model.layers.1.mlp.down_proj"] = ["group_size": 32, "bits": 8]
        let config: [String: Any] = [
            "model_type": modelType,
            "vocab_size": TinyTokenizer.vocabularySize,
            "hidden_size": 64,
            "num_hidden_layers": 2,
            "intermediate_size": 96,
            "num_attention_heads": 4,
            "num_key_value_heads": 2,
            // As large as the real model's: MLX picks its attention kernel by this size.
            "head_dim": 128,
            "rms_norm_eps": 1e-5,
            "rope_theta": 10_000.0,
            "rope_scaling": ["type": "dynamic", "factor": 1.0, "alpha": 1_000.0],
            "use_qk_norm": true,
            "tie_word_embeddings": true,
            "max_position_embeddings": 4_096,
            "eos_token_id": TinyTokenizer.endID,
            "quantization": layerBits,
        ]
        try JSONSerialization.data(withJSONObject: config).write(to: url.appendingPathComponent("config.json"))
        try TinyTokenizer.json().write(to: url.appendingPathComponent("tokenizer.json"))

        MLXRandom.seed(seed)
        let configuration = try HunyuanConfiguration(contentsOf: url.appendingPathComponent("config.json"))
        let model = HunyuanModel(configuration)
        quantize(model: model) { path, _ in configuration.quantization(for: path) }
        let weights = Dictionary(uniqueKeysWithValues: model.parameters().flattened())
            .mapValues { $0.dtype == .float32 ? $0.asType(weightType) : $0 }
        eval(Array(weights.values))
        try MLX.save(arrays: weights, url: url.appendingPathComponent("model.safetensors"))
    }

    deinit {
        try? FileManager.default.removeItem(at: url)
    }
}

/// A test double of the translation engine, for tests of code that uses engines.
actor FakeTranslationEngine: ITranslationEngine {
    nonisolated let info = EngineInfo(
        id: "fake", displayName: "Fake engine", location: .local, requirements: "none",
        languages: .notDeclared,
        capabilities: .init(
            structuredOutput: false, contextTokens: 1_000, acceptsInstructionsAndContext: true,
            placeholderFormat: nil, parallelRequests: 1))

    /// Thrown by the next call, when set.
    var failure: (any IEngineError)?
    private(set) var received: [TranslationRequest] = []

    init(failure: (any IEngineError)? = nil) {
        self.failure = failure
    }

    func availability() -> EngineAvailability {
        failure is EngineNotAvailableError ? .unavailable(reason: "fake") : .available
    }

    /// One token a word.
    func tokenCounts(of texts: [String]) -> [Int] {
        texts.map { $0.split(separator: " ").count }
    }

    nonisolated func translate(
        _ requests: [TranslationRequest]
    ) -> AsyncThrowingStream<TranslationOutcome, any Error> {
        Self.outcomeStream { deliver in
            try await self.translate(requests, deliver: deliver)
        }
    }

    private func translate(_ requests: [TranslationRequest], deliver: (TranslationOutcome) -> Void) throws {
        try Task.checkCancellation()
        if let failure { throw failure }
        for (index, request) in requests.enumerated() {
            let required = request.prompt.utf8.count + request.outputTokenLimit
            if required > 1_000 {
                let error = InputTooLongError(requestIndex: index, requiredTokens: required, maximumTokens: 1_000)
                deliver(TranslationOutcome(requestIndex: index, result: .failure(error)))
                continue
            }
            received.append(request)
            let words = request.prompt.split(separator: " ")
            let kept = words.prefix(max(0, request.outputTokenLimit))
            let result = TranslationResult(
                text: kept.joined(separator: " "),
                stopReason: kept.count < words.count || request.outputTokenLimit <= 0 ? .limitReached : .finished,
                promptTokenCount: words.count, outputTokenCount: kept.count,
                confidence: kept.isEmpty
                    ? nil : TranslationConfidence(averageLogProbability: -0.1, lowestWindowLogProbability: -0.2))
            deliver(TranslationOutcome(requestIndex: index, result: .success(result)))
        }
    }
}
