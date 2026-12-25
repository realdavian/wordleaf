import Foundation
import MLX
import MLXFast
import MLXNN

// The Hunyuan dense architecture (Hy-MT), following the reference implementation in mlx-lm (MIT,
// Apple Inc.; see core/NOTICE for the copyright line and licence text), with a position offset for each
// row so that rows can be at different places.

/// What every layer of one forward pass shares.
struct ForwardContext {
    var positions: MLXArray
    var mask: MLXFast.ScaledDotProductAttentionMaskMode
    var cache: KeyValueCache
}

/// Rotary position embedding with NTK scaling of the base.
struct RotaryEmbedding {
    private let size: Int
    private let frequencies: MLXArray

    init(size: Int, base: Float, alpha: Float) {
        self.size = size
        let scaledBase = base * pow(alpha, Float(size) / Float(size - 2))
        frequencies = pow(
            MLXArray(scaledBase),
            MLXArray(stride(from: Int32(0), to: Int32(size), by: 2)).asType(.float32) / Float(size))
    }

    func apply(_ x: MLXArray, positions: MLXArray) -> MLXArray {
        MLXFast.RoPE(
            x, dimensions: size, traditional: false, base: nil, scale: 1, offset: positions,
            freqs: frequencies)
    }
}

final class HunyuanAttention: Module {
    private let heads: Int
    private let keyValueHeads: Int
    private let headSize: Int
    private let scale: Float
    private let rotary: RotaryEmbedding

    @ModuleInfo(key: "q_proj") var queryProjection: Linear
    @ModuleInfo(key: "k_proj") var keyProjection: Linear
    @ModuleInfo(key: "v_proj") var valueProjection: Linear
    @ModuleInfo(key: "o_proj") var outputProjection: Linear
    @ModuleInfo(key: "query_layernorm") var queryNorm: RMSNorm?
    @ModuleInfo(key: "key_layernorm") var keyNorm: RMSNorm?

    init(_ configuration: HunyuanConfiguration, rotary: RotaryEmbedding) {
        heads = configuration.attentionHeads
        keyValueHeads = configuration.keyValueHeads
        headSize = configuration.headSize
        scale = pow(Float(headSize), -0.5)
        self.rotary = rotary

        let hidden = configuration.hiddenSize
        let bias = configuration.hasAttentionBias
        _queryProjection.wrappedValue = Linear(hidden, heads * headSize, bias: bias)
        _keyProjection.wrappedValue = Linear(hidden, keyValueHeads * headSize, bias: bias)
        _valueProjection.wrappedValue = Linear(hidden, keyValueHeads * headSize, bias: bias)
        _outputProjection.wrappedValue = Linear(heads * headSize, hidden, bias: bias)
        if configuration.usesQueryKeyNorm {
            _queryNorm.wrappedValue = RMSNorm(dimensions: headSize, eps: configuration.normEpsilon)
            _keyNorm.wrappedValue = RMSNorm(dimensions: headSize, eps: configuration.normEpsilon)
        }
    }

    func callAsFunction(_ x: MLXArray, layer: Int, context: ForwardContext) -> MLXArray {
        let (rows, length) = (x.dim(0), x.dim(1))
        func split(_ projected: MLXArray, into count: Int) -> MLXArray {
            projected.reshaped(rows, length, count, headSize).transposed(0, 2, 1, 3)
        }

        var queries = split(queryProjection(x), into: heads)
        var keys = split(keyProjection(x), into: keyValueHeads)
        let values = split(valueProjection(x), into: keyValueHeads)
        queries = rotary.apply(queries, positions: context.positions)
        keys = rotary.apply(keys, positions: context.positions)
        if let queryNorm, let keyNorm {
            queries = queryNorm(queries)
            keys = keyNorm(keys)
        }

        let (allKeys, allValues) = context.cache.append(layer: layer, keys: keys, values: values)
        let attended = MLXFast.scaledDotProductAttention(
            queries: queries, keys: allKeys, values: allValues, scale: scale, mask: context.mask)
        return outputProjection(attended.transposed(0, 2, 1, 3).reshaped(rows, length, heads * headSize))
    }
}

final class HunyuanFeedForward: Module {
    @ModuleInfo(key: "gate_proj") var gate: Linear
    @ModuleInfo(key: "down_proj") var down: Linear
    @ModuleInfo(key: "up_proj") var up: Linear

    init(_ configuration: HunyuanConfiguration) {
        _gate.wrappedValue = Linear(configuration.hiddenSize, configuration.intermediateSize, bias: false)
        _down.wrappedValue = Linear(configuration.intermediateSize, configuration.hiddenSize, bias: false)
        _up.wrappedValue = Linear(configuration.hiddenSize, configuration.intermediateSize, bias: false)
    }

    func callAsFunction(_ x: MLXArray) -> MLXArray {
        down(silu(gate(x)) * up(x))
    }
}

final class HunyuanLayer: Module {
    @ModuleInfo(key: "self_attn") var attention: HunyuanAttention
    let mlp: HunyuanFeedForward
    @ModuleInfo(key: "input_layernorm") var inputNorm: RMSNorm
    @ModuleInfo(key: "post_attention_layernorm") var feedForwardNorm: RMSNorm

    init(_ configuration: HunyuanConfiguration, rotary: RotaryEmbedding) {
        _attention.wrappedValue = HunyuanAttention(configuration, rotary: rotary)
        mlp = HunyuanFeedForward(configuration)
        _inputNorm.wrappedValue = RMSNorm(dimensions: configuration.hiddenSize, eps: configuration.normEpsilon)
        _feedForwardNorm.wrappedValue = RMSNorm(
            dimensions: configuration.hiddenSize, eps: configuration.normEpsilon)
    }

    func callAsFunction(_ x: MLXArray, layer: Int, context: ForwardContext) -> MLXArray {
        let attended = x + attention(inputNorm(x), layer: layer, context: context)
        return attended + mlp(feedForwardNorm(attended))
    }
}

final class HunyuanTransformer: Module {
    @ModuleInfo(key: "embed_tokens") var embedTokens: Embedding
    let layers: [HunyuanLayer]
    let norm: RMSNorm

    init(_ configuration: HunyuanConfiguration) {
        _embedTokens.wrappedValue = Embedding(
            embeddingCount: configuration.vocabularySize, dimensions: configuration.hiddenSize)
        let rotary = RotaryEmbedding(
            size: configuration.headSize, base: configuration.ropeTheta, alpha: configuration.ropeAlpha)
        layers = (0..<configuration.layerCount).map { _ in HunyuanLayer(configuration, rotary: rotary) }
        norm = RMSNorm(dimensions: configuration.hiddenSize, eps: configuration.normEpsilon)
    }
}

/// The model with its output layer, which shares the weights of the input embedding.
final class HunyuanModel: Module {
    let model: HunyuanTransformer
    let configuration: HunyuanConfiguration

    init(_ configuration: HunyuanConfiguration) {
        self.configuration = configuration
        model = HunyuanTransformer(configuration)
    }

    /// Feeds `tokens` (rows x length) after what the cache holds, and returns the hidden states.
    func hiddenStates(_ tokens: MLXArray, cache: KeyValueCache) -> MLXArray {
        let length = tokens.dim(1)
        let context = ForwardContext(
            positions: cache.positions, mask: cache.attentionMask(length: length), cache: cache)
        var x = model.embedTokens(tokens)
        for (index, layer) in model.layers.enumerated() {
            x = layer(x, layer: index, context: context)
        }
        cache.advance(by: length)
        return model.norm(x)
    }

    /// Scores over the vocabulary for hidden states of shape rows x hidden size.
    func logits(_ hidden: MLXArray) -> MLXArray {
        model.embedTokens.asLinear(hidden)
    }

    func makeCache() -> KeyValueCache {
        KeyValueCache(
            layerCount: configuration.layerCount, heads: configuration.keyValueHeads,
            headSize: configuration.headSize)
    }
}
