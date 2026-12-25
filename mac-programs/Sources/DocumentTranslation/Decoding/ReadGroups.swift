/// Splits new rows into groups to read one after another, longest first. Rows read together are padded
/// to the longest of them, so keeping similar lengths together saves work.
///
/// - Returns: indices into `lengths`.
func groupsOfSimilarLength(_ lengths: [Int], groupSize: Int) -> [[Int]] {
    let longestFirst = lengths.indices.sorted {
        lengths[$0] == lengths[$1] ? $0 < $1 : lengths[$0] > lengths[$1]
    }
    return stride(from: 0, to: longestFirst.count, by: groupSize).map {
        Array(longestFirst[$0..<min($0 + groupSize, longestFirst.count)])
    }
}
