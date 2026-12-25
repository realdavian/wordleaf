/// Which prompts read a common start once, and what that start is.
struct SharedPrefixPlan: Equatable {
    /// The common starts.
    var prefixes: [[Int]] = []
    /// For each prompt, its entry in ``prefixes``, or `nil` if it shares nothing.
    var prefixIndex: [Int?] = []

    var storedTokenCount: Int {
        prefixes.reduce(0) { $0 + $1.count }
    }

    /// - Parameter maximumStoredTokens: the most tokens the common starts may have together. Each
    ///   one is kept in memory while the batch runs.
    init(prompts: [[Int]], minimumLength: Int, maximumStoredTokens: Int = .max) {
        prefixIndex = Array(repeating: nil, count: prompts.count)
        guard !prompts.isEmpty else { return }
        // Prompts that start alike are neighbours when sorted, so only runs of neighbours can form a
        // group.
        let order = prompts.indices.sorted { prompts[$0].lexicographicallyPrecedes(prompts[$1]) }
        // How long a start each has in common with the one before it in that order.
        let withPrevious =
            [0] + order.indices.dropFirst().map { commonLength(prompts[order[$0 - 1]], prompts[order[$0]]) }

        // While the starts are too long to store, each group has to save more readings to be worth
        // storing its start. That ends with the groups that many prompts belong to, or with none.
        var costOfStoring = 0
        repeat {
            chooseGroups(
                prompts, sortedOrder: order, commonWithPrevious: withPrevious,
                minimumLength: max(1, minimumLength),
                costOfStoring: costOfStoring)
            costOfStoring = max(1, costOfStoring * 2)
        } while storedTokenCount > max(0, maximumStoredTokens)
    }

    /// Picks the runs of neighbours that save the most: (members - 1 - cost of storing) x shared
    /// length each.
    private mutating func chooseGroups(
        _ prompts: [[Int]], sortedOrder order: [Int], commonWithPrevious: [Int], minimumLength: Int,
        costOfStoring: Int
    ) {
        prefixes = []
        prefixIndex = Array(repeating: nil, count: prompts.count)
        var saved = Array(repeating: 0, count: order.count + 1)
        var runStart = Array(repeating: 0, count: order.count + 1)
        var runShared = Array(repeating: 0, count: order.count + 1)

        for end in 1...order.count {
            saved[end] = saved[end - 1]
            runStart[end] = end - 1
            // Every prompt keeps at least its last token to read, which gives its first output.
            var shared = prompts[order[end - 1]].count - 1
            for start in stride(from: end - 2, through: 0, by: -1) {
                shared = min(shared, prompts[order[start]].count - 1, commonWithPrevious[start + 1])
                if shared < minimumLength { break }
                let total = saved[start] + (end - 1 - start - costOfStoring) * shared
                if total > saved[end] {
                    saved[end] = total
                    runStart[end] = start
                    runShared[end] = shared
                }
            }
        }

        var end = order.count
        while end > 0 {
            let start = runStart[end]
            if runShared[end] > 0 {
                for member in order[start..<end] {
                    prefixIndex[member] = prefixes.count
                }
                prefixes.append(Array(prompts[order[start]].prefix(runShared[end])))
            }
            end = start
        }
    }
}

private func commonLength(_ first: [Int], _ second: [Int]) -> Int {
    var length = 0
    while length < first.count, length < second.count, first[length] == second[length] {
        length += 1
    }
    return length
}
