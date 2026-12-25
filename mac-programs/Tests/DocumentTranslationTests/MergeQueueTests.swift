import Testing

@testable import DocumentTranslation

@Suite struct MergeQueueTests {
    private func pair(rank: Int, position: Int) -> MergeQueue.Pair {
        MergeQueue.Pair(rank: rank, position: position, left: 0, right: 0, result: 0)
    }

    @Test func pairsComeOutByRankAndThenFromTheLeft() {
        var queue = MergeQueue()
        let pairs = (0..<200).map { pair(rank: $0 * 37 % 11, position: $0 * 53 % 200) }
        pairs.forEach { queue.push($0) }

        var out: [MergeQueue.Pair] = []
        while let next = queue.pop() { out.append(next) }

        #expect(out == pairs.sorted { ($0.rank, $0.position) < ($1.rank, $1.position) })
    }

    @Test func anEmptyQueueGivesNothing() {
        var queue = MergeQueue()

        #expect(queue.pop() == nil)
    }
}
