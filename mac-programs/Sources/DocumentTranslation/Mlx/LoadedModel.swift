import Foundation
import MLX
import MLXNN

/// The model, tokenizer and chat format read from a model folder.
struct LoadedModel {
    var model: HunyuanModel
    var tokenizer: BytePairTokenizer
    var chatFormat: ChatFormat
    var endTokens: Set<Int>

    static let requiredFiles = ["config.json", "tokenizer.json"]

    /// Why a folder cannot be loaded, judging only from the files it holds.
    static func problem(with folder: URL) -> String? {
        let files = FileManager.default
        for name in requiredFiles where !files.fileExists(atPath: folder.appendingPathComponent(name).path) {
            return "\(name) is missing from \(folder.path)"
        }
        if weightFiles(in: folder).isEmpty {
            return "no .safetensors weight file in \(folder.path)"
        }
        return nil
    }

    static func weightFiles(in folder: URL) -> [URL] {
        let files = (try? FileManager.default.contentsOfDirectory(at: folder, includingPropertiesForKeys: nil)) ?? []
        return files.filter { $0.pathExtension == "safetensors" }.sorted { $0.path < $1.path }
    }

    /// - Parameter computesInFloat32: widen the 16-bit numbers in the weights, so that everything is
    ///   computed in 32 bits. Slower; used to tell rounding apart from a fault.
    static func load(from folder: URL, computesInFloat32: Bool = false) throws -> LoadedModel {
        if let problem = problem(with: folder) {
            throw EngineNotAvailableError(reason: problem)
        }
        do {
            return try withError {
                let configuration = try HunyuanConfiguration(
                    contentsOf: folder.appendingPathComponent("config.json"))
                let tokenizer = try BytePairTokenizer(
                    contentsOf: folder.appendingPathComponent("tokenizer.json"))
                let chatFormat = try ChatFormat(modelType: configuration.modelType, tokenizer: tokenizer)

                var weights: [String: MLXArray] = [:]
                for file in weightFiles(in: folder) {
                    weights.merge(try MLX.loadArrays(url: file)) { _, new in new }
                }
                let model = HunyuanModel(configuration)
                quantize(model: model) { path, _ in
                    weights["\(path).scales"] == nil ? nil : configuration.quantization(for: path)
                }
                if computesInFloat32 {
                    weights = weights.mapValues { [.float16, .bfloat16].contains($0.dtype) ? $0.asType(.float32) : $0 }
                }
                try model.update(parameters: ModuleParameters.unflattened(weights), verify: [.all])
                eval(model.parameters())

                var endTokens = configuration.endTokens
                if let data = try? Data(contentsOf: folder.appendingPathComponent("generation_config.json")),
                    let generation = try JSONSerialization.jsonObject(with: data) as? [String: Any]
                {
                    endTokens.formUnion(HunyuanConfiguration.tokenList(generation["eos_token_id"]))
                }
                return LoadedModel(
                    model: model, tokenizer: tokenizer, chatFormat: chatFormat, endTokens: endTokens)
            }
        } catch let error as EngineNotAvailableError {
            throw error
        } catch {
            throw EngineNotAvailableError(reason: "the model could not be loaded: \(error)")
        }
    }
}
