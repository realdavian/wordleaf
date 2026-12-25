import Foundation
import MLX

/// The parts of a Hy-MT / Hunyuan dense `config.json` that the model needs.
struct HunyuanConfiguration: Sendable, Equatable {
    struct Quantization: Sendable, Equatable {
        var groupSize: Int
        var bits: Int
    }

    var modelType: String
    var vocabularySize: Int
    var hiddenSize: Int
    var layerCount: Int
    var intermediateSize: Int
    var attentionHeads: Int
    var keyValueHeads: Int
    var headSize: Int
    var normEpsilon: Float
    var ropeTheta: Float
    var ropeAlpha: Float
    var usesQueryKeyNorm: Bool
    var hasAttentionBias: Bool
    var contextTokens: Int
    var endTokens: Set<Int>
    private var defaultQuantization: Quantization?
    private var layerQuantization: [String: Quantization]

    init(contentsOf url: URL) throws {
        try self.init(data: Data(contentsOf: url))
    }

    init(data: Data) throws {
        guard let config = try JSONSerialization.jsonObject(with: data) as? [String: Any] else {
            throw EngineNotAvailableError(reason: "config.json is not a JSON object")
        }
        func number(_ key: String) throws -> NSNumber {
            guard let value = config[key] as? NSNumber else {
                throw EngineNotAvailableError(reason: "config.json has no \(key)")
            }
            return value
        }

        modelType = config["model_type"] as? String ?? ""
        vocabularySize = try number("vocab_size").intValue
        hiddenSize = try number("hidden_size").intValue
        layerCount = try number("num_hidden_layers").intValue
        intermediateSize = try number("intermediate_size").intValue
        attentionHeads = try number("num_attention_heads").intValue
        keyValueHeads = try number("num_key_value_heads").intValue
        headSize =
            (config["head_dim"] as? NSNumber ?? config["attention_head_dim"] as? NSNumber)?.intValue
            ?? hiddenSize / attentionHeads
        normEpsilon = try number("rms_norm_eps").floatValue
        ropeTheta = (config["rope_theta"] as? NSNumber)?.floatValue ?? 10_000
        ropeAlpha = ((config["rope_scaling"] as? [String: Any])?["alpha"] as? NSNumber)?.floatValue ?? 1
        usesQueryKeyNorm = config["use_qk_norm"] as? Bool ?? true
        hasAttentionBias = config["attention_bias"] as? Bool ?? false
        contextTokens = try number("max_position_embeddings").intValue

        guard config["tie_word_embeddings"] as? Bool == true else {
            throw EngineNotAvailableError(reason: "only models with tied word embeddings are supported")
        }
        endTokens = Self.tokenList(config["eos_token_id"])

        if let block = (config["quantization"] ?? config["quantization_config"]) as? [String: Any] {
            func quantization(_ value: Any?) -> Quantization? {
                guard let entry = value as? [String: Any], let bits = entry["bits"] as? Int,
                    let groupSize = entry["group_size"] as? Int
                else { return nil }
                return Quantization(groupSize: groupSize, bits: bits)
            }
            defaultQuantization = quantization(block)
            layerQuantization = block.compactMapValues(quantization)
        } else {
            layerQuantization = [:]
        }
    }

    /// An end token id or a list of them, as `config.json` and `generation_config.json` write them.
    static func tokenList(_ value: Any?) -> Set<Int> {
        if let one = value as? Int { return [one] }
        return Set(value as? [Int] ?? [])
    }

    /// How the weights at a module path are quantized.
    func quantization(for path: String) -> (groupSize: Int, bits: Int, mode: QuantizationMode)? {
        (layerQuantization[path] ?? defaultQuantization).map { ($0.groupSize, $0.bits, .affine) }
    }
}
