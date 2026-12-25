/// Where each row of a batch comes from after rows were removed and added.
enum RowSource: Equatable {
    /// The row that was at this index.
    case kept(Int)
    /// The new row with this index among the added ones.
    case added(Int)
}

/// New rows take the places of removed ones; extra new rows go to the end, and places that nothing
/// takes are closed up. The decoder and the decoding model both arrange their rows with this.
func arrangeRows(rowCount: Int, removing: [Int], addingCount: Int) -> [RowSource] {
    let removed = Set(removing)
    var sources: [RowSource] = []
    var next = 0
    for index in 0..<rowCount {
        if !removed.contains(index) {
            sources.append(.kept(index))
        } else if next < addingCount {
            sources.append(.added(next))
            next += 1
        }
    }
    while next < addingCount {
        sources.append(.added(next))
        next += 1
    }
    return sources
}

/// The column arithmetic of the shared key/value cache. All rows write at the same column, so a row
/// that started later has masked columns in front of its own tokens.
struct CacheLayout: Equatable {
    struct Change: Equatable {
        var sources: [RowSource]
        /// Columns every row has to move right so that the longest new row fits.
        var columnsAddedInFront: Int
    }

    /// The column the next token of every row is written to.
    private(set) var writeColumn = 0
    /// The first column of each row's own tokens.
    private(set) var starts: [Int] = []

    /// The position in its own sequence of the next token of each row.
    var positionsOfNextTokens: [Int] {
        starts.map { writeColumn - $0 }
    }

    mutating func rearrange(removing: [Int], addingLengths: [Int]) -> Change {
        let sources = arrangeRows(
            rowCount: starts.count, removing: removing, addingCount: addingLengths.count)
        let shift = max(0, (addingLengths.max() ?? 0) - writeColumn)
        writeColumn += shift
        starts = sources.map { source in
            switch source {
            case .kept(let index): starts[index] + shift
            case .added(let index): writeColumn - addingLengths[index]
            }
        }
        return Change(sources: sources, columnsAddedInFront: shift)
    }

    mutating func advance(by columns: Int) {
        writeColumn += columns
    }

    /// Removes the columns no row uses, once there are at least `threshold` of them, and returns how
    /// many were removed.
    mutating func dropDeadColumns(atLeast threshold: Int) -> Int {
        guard let dead = starts.min(), dead >= max(1, threshold) else { return 0 }
        writeColumn -= dead
        starts = starts.map { $0 - dead }
        return dead
    }
}
