/// Pairs of neighbouring symbols waiting to be merged, as a binary heap. The pair with the lowest
/// rank comes out first; of equal ranks, the leftmost.
struct MergeQueue {
    struct Pair: Equatable {
        var rank: Int
        /// Where the left symbol is.
        var position: Int
        var left: Int
        var right: Int
        /// The symbol the two become.
        var result: Int

        fileprivate func comesBefore(_ other: Pair) -> Bool {
            rank == other.rank ? position < other.position : rank < other.rank
        }
    }

    private var heap: [Pair] = []

    mutating func push(_ pair: Pair) {
        heap.append(pair)
        var index = heap.count - 1
        while index > 0 {
            let parent = (index - 1) / 2
            guard heap[index].comesBefore(heap[parent]) else { break }
            heap.swapAt(index, parent)
            index = parent
        }
    }

    mutating func pop() -> Pair? {
        guard let first = heap.first else { return nil }
        let last = heap.removeLast()
        guard !heap.isEmpty else { return first }
        heap[0] = last
        var index = 0
        while true {
            var smallest = index
            for child in [2 * index + 1, 2 * index + 2] where child < heap.count {
                if heap[child].comesBefore(heap[smallest]) { smallest = child }
            }
            guard smallest != index else { return first }
            heap.swapAt(index, smallest)
            index = smallest
        }
    }
}
