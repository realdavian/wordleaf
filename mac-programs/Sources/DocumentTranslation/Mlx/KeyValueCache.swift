import MLX
import MLXFast

/// One paragraph's keys and values for every layer, each of shape heads x length x head size.
struct CacheRow {
    var length: Int
    var keys: [MLXArray]
    var values: [MLXArray]

    static var empty: CacheRow { CacheRow(length: 0, keys: [], values: []) }
}

/// Keys and values of all running paragraphs, in one array per layer of shape
/// rows x heads x columns x head size. All rows write at the same column; a row that started later
/// has masked columns in front of its own tokens (see ``CacheLayout``).
final class KeyValueCache {
    private(set) var layout = CacheLayout()
    private var keys: [MLXArray?]
    private var values: [MLXArray?]
    private let heads: Int
    private let headSize: Int
    /// Columns are allocated this many at a time.
    var columnStep = 256
    /// Only ever set by ``InjectedFaults``.
    var attendsToPadding = false

    init(layerCount: Int, heads: Int, headSize: Int) {
        keys = Array(repeating: nil, count: layerCount)
        values = Array(repeating: nil, count: layerCount)
        self.heads = heads
        self.headSize = headSize
    }

    var rowCount: Int { layout.starts.count }

    /// The arrays to evaluate so that pending writes happen.
    var arrays: [MLXArray] { keys.compactMap { $0 } + values.compactMap { $0 } }

    /// The position in its own sequence of each row's next token.
    var positions: MLXArray {
        MLXArray(layout.positionsOfNextTokens.map(Int32.init))
    }

    /// Lets each row's query at `length` new columns see its own earlier tokens only.
    func attentionMask(length: Int) -> MLXFast.ScaledDotProductAttentionMaskMode {
        let starts = attendsToPadding ? Array(repeating: 0, count: layout.starts.count) : layout.starts
        if starts.allSatisfy({ $0 == 0 }) {
            if length == 1 { return .none }
            // Only with nothing cached: MLX 0.31's fused attention computes `.causal` wrongly when
            // there are more keys than queries. An explicit mask, as below, is computed correctly.
            if layout.writeColumn == 0 { return .causal }
        }
        let total = layout.writeColumn + length
        let columns = MLXArray(Int32(0)..<Int32(total))
        var mask = columns[.newAxis, 0...] .>= MLXArray(starts.map(Int32.init))[0..., .newAxis]
        mask = mask[0..., .newAxis, .newAxis, 0...]
        if length > 1 {
            let queries = MLXArray(Int32(layout.writeColumn)..<Int32(total))
            let causal = columns[.newAxis, 0...] .<= queries[0..., .newAxis]
            mask = mask & causal[.newAxis, .newAxis, 0..., 0...]
        }
        return .array(mask)
    }

    /// Writes the new columns of one layer and returns everything up to and including them.
    func append(layer: Int, keys newKeys: MLXArray, values newValues: MLXArray) -> (MLXArray, MLXArray) {
        let start = layout.writeColumn
        let end = start + newKeys.dim(2)
        ensureColumns(end, layer: layer, rows: newKeys.dim(0), like: newKeys)
        keys[layer]![.ellipsis, start..<end, 0...] = newKeys
        values[layer]![.ellipsis, start..<end, 0...] = newValues
        return (keys[layer]![.ellipsis, 0..<end, 0...], values[layer]![.ellipsis, 0..<end, 0...])
    }

    func advance(by columns: Int) {
        layout.advance(by: columns)
    }

    /// Removes rows and adds new ones in their places (see ``arrangeRows``).
    func rearrange(removing: [Int], adding: [CacheRow]) {
        let rowsBefore = rowCount
        let change = layout.rearrange(removing: removing, addingLengths: adding.map(\.length))
        let rows = change.sources.count
        let moved =
            rows != rowsBefore
            || change.sources.enumerated().contains { index, source in
                if case .kept(let old) = source { return old != index }
                return false
            }
        let order = MLXArray(
            change.sources.map { source -> Int32 in
                if case .kept(let old) = source { return Int32(old) }
                return 0
            })

        for layer in keys.indices {
            if let oldKeys = keys[layer], let oldValues = values[layer] {
                var newKeys = oldKeys
                var newValues = oldValues
                if change.columnsAddedInFront > 0 {
                    let shape = [rowsBefore, heads, change.columnsAddedInFront, headSize]
                    newKeys = concatenated([MLXArray.zeros(shape, dtype: oldKeys.dtype), newKeys], axis: 2)
                    newValues = concatenated([MLXArray.zeros(shape, dtype: oldValues.dtype), newValues], axis: 2)
                }
                if moved, rows > 0, rowsBefore > 0 {
                    newKeys = newKeys.take(order, axis: 0)
                    newValues = newValues.take(order, axis: 0)
                }
                keys[layer] = rows > 0 && rowsBefore > 0 ? newKeys : nil
                values[layer] = rows > 0 && rowsBefore > 0 ? newValues : nil
            }
        }

        for (index, source) in change.sources.enumerated() {
            guard case .added(let added) = source, adding[added].length > 0 else { continue }
            let row = adding[added]
            let columns = (layout.writeColumn - row.length)..<layout.writeColumn
            for layer in keys.indices {
                ensureColumns(layout.writeColumn, layer: layer, rows: rows, like: row.keys[layer])
                keys[layer]![index, 0..., columns, 0...] = row.keys[layer]
                values[layer]![index, 0..., columns, 0...] = row.values[layer]
            }
        }
    }

    /// Drops the columns no row uses, once there are at least `threshold` of them.
    func dropDeadColumns(atLeast threshold: Int) {
        let dead = layout.dropDeadColumns(atLeast: threshold)
        guard dead > 0 else { return }
        for layer in keys.indices where keys[layer] != nil {
            keys[layer] = contiguous(keys[layer]![.ellipsis, dead..., 0...])
            values[layer] = contiguous(values[layer]![.ellipsis, dead..., 0...])
        }
    }

    /// Copies out one row's own tokens.
    func row(_ index: Int, length: Int) -> CacheRow {
        let start = layout.starts[index]
        let columns = start..<(start + length)
        return CacheRow(
            length: length,
            keys: keys.map { $0![index, 0..., columns, 0...] },
            values: values.map { $0![index, 0..., columns, 0...] })
    }

    private func ensureColumns(_ needed: Int, layer: Int, rows: Int, like source: MLXArray) {
        let allocated = keys[layer]?.dim(2) ?? 0
        guard needed > allocated else { return }
        let capacity = (needed + columnStep - 1) / columnStep * columnStep
        let shape = [rows, heads, capacity - allocated, headSize]
        let more = MLXArray.zeros(shape, dtype: source.dtype)
        if let oldKeys = keys[layer], let oldValues = values[layer] {
            keys[layer] = concatenated([oldKeys, more], axis: 2)
            values[layer] = concatenated([oldValues, more], axis: 2)
        } else {
            keys[layer] = more
            values[layer] = MLXArray.zeros(shape, dtype: source.dtype)
        }
    }
}
