import MLX

/// ``IDecodingModel`` on the Hunyuan model: prefills new rows apart, moves their keys and values into
/// the shared cache, and steps all rows together.
final class MlxDecodingModel: IDecodingModel {
    struct PendingStep {
        var tokens: MLXArray
        var logProbabilities: MLXArray
        var topTokens: MLXArray
        var gaps: MLXArray?
    }

    private struct Row {
        var forced: [Int]?
        /// Prompt tokens followed by the tokens taken so far.
        var tokens: [Int]
        /// Tokens taken so far.
        var written = 0

        mutating func take(_ token: Int) {
            tokens.append(token)
            written += 1
        }
    }

    private let model: HunyuanModel
    private let settings: DecodingSettings
    private let recordsRunnerUp: Bool
    /// MLX reports an error to this and carries on, so it is looked at after every evaluation and before
    /// any value is read.
    private let errors: ErrorBox
    private let faults: InjectedFaults
    private var readCount = 0
    private var stepCount = 0
    private let cache: KeyValueCache
    private var rows: [Row] = []
    private var prefixes: [CacheRow] = []

    /// Dead columns are dropped once there are this many.
    private static let deadColumnLimit = 256

    init(
        model: HunyuanModel, settings: DecodingSettings, errors: ErrorBox, recordsRunnerUp: Bool = false,
        faults: InjectedFaults = InjectedFaults()
    ) {
        self.model = model
        self.settings = settings
        self.errors = errors
        self.recordsRunnerUp = recordsRunnerUp
        self.faults = faults
        cache = model.makeCache()
        cache.attendsToPadding = faults.attendsToPadding
    }

    func preparePrefix(_ tokens: [Int]) throws -> Int {
        let temporary = model.makeCache()
        // What is kept below is a view of this cache's arrays, so they get no spare columns.
        temporary.columnStep = 1
        temporary.rearrange(removing: [], adding: [.empty])
        for start in stride(from: 0, to: tokens.count, by: settings.readTokensPerPass) {
            let end = min(start + settings.readTokensPerPass, tokens.count)
            let hidden = model.hiddenStates(
                tokenArray([Array(tokens[start..<end])]), cache: temporary)
            eval([hidden] + temporary.arrays)
            try errors.check()
        }
        let prefix = temporary.row(0, length: tokens.count)
        eval(prefix.keys + prefix.values)
        try errors.check()
        prefixes.append(prefix)
        return prefixes.count - 1
    }

    func updateRows(removing: [Int], adding: [RowRequest]) throws -> [TokenChoice] {
        let sources = arrangeRows(rowCount: rows.count, removing: removing, addingCount: adding.count)

        var incoming = adding.map { Row(forced: $0.forcedTokens, tokens: $0.promptTokens) }
        var contents: [CacheRow] = []
        var taken: [TokenChoice] = []
        if !adding.isEmpty {
            var (hidden, cached) = try read(adding)
            readCount += 1
            if readCount == faults.failingRead {
                hidden = hidden + InjectedFaults.impossibleValue()
            }
            contents = cached
            taken = try choices(of: choose(model.logits(hidden), for: incoming))
            for index in incoming.indices {
                incoming[index].take(taken[index].token)
            }
        }

        rows = sources.map { source in
            switch source {
            case .kept(let index): rows[index]
            case .added(let index): incoming[index]
            }
        }
        cache.rearrange(removing: removing, adding: contents)
        cache.dropDeadColumns(atLeast: Self.deadColumnLimit)
        eval(cache.arrays)
        try errors.check()

        for (position, source) in sources.enumerated() {
            if case .added(let index) = source {
                taken[index].paddingColumns = cache.layout.starts[position]
            }
        }
        return taken
    }

    func startStep(following unread: PendingStep?) throws -> PendingStep {
        // The tokens of a step still unread are on the GPU; they feed the next one from there.
        let input =
            unread.map { $0.tokens[0..., .newAxis] }
            ?? tokenArray(rows.map { [$0.tokens[$0.tokens.count - 1]] })
        let hidden = model.hiddenStates(input, cache: cache)
        var step = choose(model.logits(hidden[0..., -1, 0...]), for: rows, after: unread?.tokens)
        stepCount += 1
        if stepCount == faults.failingStep {
            step.logProbabilities = step.logProbabilities + InjectedFaults.impossibleValue()
        }
        asyncEval([step.tokens, step.logProbabilities])
        try errors.check()
        return step
    }

    func finishStep(_ step: PendingStep) throws -> [TokenChoice] {
        var taken = try choices(of: step)
        for index in rows.indices {
            rows[index].take(taken[index].token)
            if recordsRunnerUp { taken[index].paddingColumns = cache.layout.starts[index] }
        }
        return taken
    }

    private func choices(of step: PendingStep) throws -> [TokenChoice] {
        eval([step.tokens, step.logProbabilities, step.topTokens] + [step.gaps].compactMap { $0 })
        try errors.check()
        let tokens = step.tokens.asArray(Int32.self)
        let logProbabilities = step.logProbabilities.asArray(Float.self)
        let topTokens = recordsRunnerUp ? step.topTokens.asArray(Int32.self) : nil
        let gaps = step.gaps?.asArray(Float.self)
        return tokens.indices.map { index in
            TokenChoice(
                token: Int(tokens[index]), logProbability: logProbabilities[index],
                topToken: topTokens.map { Int($0[index]) }, runnerUpGap: gaps?[index])
        }
    }

    // MARK: - Reading prompts

    /// Reads the part of each new prompt that is not shared, in caches of their own, and returns the
    /// hidden state after each prompt's last token with each row's keys and values.
    private func read(_ requests: [RowRequest]) throws -> (MLXArray, [CacheRow]) {
        let shared = requests.map { $0.prefix?.length ?? 0 }
        let suffixes = zip(requests, shared).map { Array($0.0.promptTokens.dropFirst($0.1)) }
        var last: [MLXArray?] = Array(repeating: nil, count: requests.count)
        var contents: [CacheRow?] = Array(repeating: nil, count: requests.count)

        for group in groupsOfSimilarLength(suffixes.map(\.count), groupSize: settings.readGroupSize) {
            let longest = suffixes[group[0]].count
            let temporary = model.makeCache()
            temporary.columnStep = 16
            temporary.rearrange(
                removing: [], adding: group.map { requests[$0].prefix.map { prefixes[$0.id] } ?? .empty })

            let padded = group.map { suffixes[$0] + Array(repeating: 0, count: longest - suffixes[$0].count) }
            let pass = max(1, settings.readTokensPerPass / group.count)
            for start in stride(from: 0, to: longest, by: pass) {
                let end = min(start + pass, longest)
                let tokens = tokenArray(padded.map { Array($0[start..<end]) })
                let hidden = model.hiddenStates(tokens, cache: temporary)
                for (row, index) in group.enumerated() where (start..<end).contains(suffixes[index].count - 1) {
                    last[index] = hidden[row, suffixes[index].count - 1 - start, 0...]
                }
                eval(temporary.arrays + group.compactMap { last[$0] })
                try errors.check()
            }

            for (row, index) in group.enumerated() {
                contents[index] = temporary.row(row, length: shared[index] + suffixes[index].count)
            }
        }
        return (stacked(last.map { $0! }), contents.map { $0! })
    }

    // MARK: - Choosing tokens

    /// The token for each row: the most likely one (after any repetition penalty), or the forced one.
    ///
    /// `unread` holds the tokens of a step the rows have not recorded yet, one for each row.
    private func choose(_ logits: MLXArray, for rows: [Row], after unread: MLXArray? = nil) -> PendingStep {
        let scores = logits.asType(.float32)
        var adjusted = scores
        if let penalty = settings.repetitionPenalty {
            let width = rows.map(\.tokens.count).max()!
            var seen = tokenArray(
                rows.map { $0.tokens + Array(repeating: $0.tokens[0], count: width - $0.tokens.count) })
            if let unread {
                seen = concatenated([seen, unread[0..., .newAxis]], axis: 1)
            }
            let current = takeAlong(scores, seen, axis: 1)
            let penalised = MLX.where(current .> 0, current / penalty, current * penalty)
            adjusted = putAlong(scores, seen, values: penalised, axis: 1)
        }

        let top = adjusted.argMax(axis: 1).asType(.int32)
        var tokens = top
        let ahead = unread == nil ? 0 : 1
        let forced = rows.map { row -> Int? in
            row.forced.map { $0[min(row.written + ahead, $0.count - 1)] }
        }
        if forced.contains(where: { $0 != nil }) {
            tokens = MLX.where(
                MLXArray(forced.map { $0 != nil }),
                MLXArray(forced.map { Int32($0 ?? 0) }),
                top)
        }

        let chosen = takeAlong(scores, tokens[0..., .newAxis], axis: 1)[0..., 0]
        let logProbabilities = (chosen - scores.logSumExp(axis: 1)).asType(.float32)

        var gaps: MLXArray?
        if recordsRunnerUp {
            let size = scores.dim(1)
            let highest = partitioned(scores, kth: size - 2, axis: 1)[0..., (size - 2)...]
            gaps = (highest.max(axis: 1) - highest.min(axis: 1)).asType(.float32)
        }
        return PendingStep(tokens: tokens, logProbabilities: logProbabilities, topTokens: top, gaps: gaps)
    }

    private func tokenArray(_ rows: [[Int]]) -> MLXArray {
        MLXArray(rows.flatMap { $0.map(Int32.init) }, [rows.count, rows[0].count])
    }
}
