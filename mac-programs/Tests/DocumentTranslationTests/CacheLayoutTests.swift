import Testing

@testable import DocumentTranslation

@Suite struct CacheLayoutTests {
    @Test func rowsKeepInPlaceAndNewOnesTakeFreedPlaces() {
        #expect(arrangeRows(rowCount: 3, removing: [1], addingCount: 1) == [.kept(0), .added(0), .kept(2)])
        #expect(
            arrangeRows(rowCount: 2, removing: [0], addingCount: 3)
                == [.added(0), .kept(1), .added(1), .added(2)])
        #expect(arrangeRows(rowCount: 4, removing: [0, 2], addingCount: 0) == [.kept(1), .kept(3)])
        #expect(arrangeRows(rowCount: 0, removing: [], addingCount: 2) == [.added(0), .added(1)])
    }

    @Test func firstRowsAreAlignedToTheSameWriteColumn() {
        var layout = CacheLayout()

        let change = layout.rearrange(removing: [], addingLengths: [5, 3])

        #expect(change.columnsAddedInFront == 5)
        #expect(layout.writeColumn == 5)
        #expect(layout.starts == [0, 2])
        #expect(layout.positionsOfNextTokens == [5, 3])
    }

    @Test func advancingGrowsEveryRow() {
        var layout = CacheLayout()
        _ = layout.rearrange(removing: [], addingLengths: [5, 3])

        layout.advance(by: 2)

        #expect(layout.writeColumn == 7)
        #expect(layout.positionsOfNextTokens == [7, 5])
    }

    @Test func aShorterRowTakesAFreedPlaceWithoutMovingAnything() {
        var layout = CacheLayout()
        _ = layout.rearrange(removing: [], addingLengths: [8, 6])

        let change = layout.rearrange(removing: [0], addingLengths: [2])

        #expect(change.columnsAddedInFront == 0)
        #expect(change.sources == [.added(0), .kept(1)])
        #expect(layout.starts == [6, 2])
        #expect(layout.writeColumn == 8)
    }

    @Test func aLongerRowPushesEveryoneRight() {
        var layout = CacheLayout()
        _ = layout.rearrange(removing: [], addingLengths: [4, 4])

        let change = layout.rearrange(removing: [1], addingLengths: [10])

        #expect(change.columnsAddedInFront == 6)
        #expect(layout.writeColumn == 10)
        #expect(layout.starts == [6, 0])
    }

    @Test func deadColumnsAtTheFrontAreDroppedOnceThereAreEnough() {
        var layout = CacheLayout()
        _ = layout.rearrange(removing: [], addingLengths: [500, 3])
        _ = layout.rearrange(removing: [0], addingLengths: [])
        #expect(layout.starts == [497])

        #expect(layout.dropDeadColumns(atLeast: 600) == 0)
        #expect(layout.dropDeadColumns(atLeast: 256) == 497)
        #expect(layout.writeColumn == 3)
        #expect(layout.starts == [0])
    }

    @Test func anEmptyLayoutHasNoDeadColumns() {
        var layout = CacheLayout()
        #expect(layout.dropDeadColumns(atLeast: 1) == 0)
    }
}
