import Testing

@testable import DocumentTranslation

@Suite struct ReadGroupsTests {
    @Test func rowsOfSimilarLengthAreReadTogether() {
        #expect(groupsOfSimilarLength([5, 100, 7, 90, 6], groupSize: 2) == [[1, 3], [2, 4], [0]])
    }

    @Test func oneGroupHoldsEveryRowWhenItIsLargeEnough() {
        #expect(groupsOfSimilarLength([2, 3, 1], groupSize: 8) == [[1, 0, 2]])
    }

    @Test func rowsOfEqualLengthKeepTheirOrder() {
        #expect(groupsOfSimilarLength([4, 4, 4], groupSize: 2) == [[0, 1], [2]])
    }

    @Test func nothingMakesNoGroups() {
        #expect(groupsOfSimilarLength([], groupSize: 3).isEmpty)
    }
}
