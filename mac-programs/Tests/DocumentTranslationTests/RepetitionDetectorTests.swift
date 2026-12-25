import Testing

@testable import DocumentTranslation

@Suite struct RepetitionDetectorTests {
    private let detector = RepetitionDetector()

    private func repeated(_ unit: [Int], _ times: Int) -> [Int] {
        Array(Array(repeating: unit, count: times).joined())
    }

    @Test(arguments: [
        ([7], 24), ([1, 2], 12), ([1, 2, 3], 8), (Array(1...10), 4), (Array(1...64), 4),
    ])
    func aUnitRepeatedEnoughTimesIsRepetition(unit: [Int], times: Int) {
        #expect(detector.endsInRepetition([500, 501] + repeated(unit, times)))
    }

    @Test(arguments: [([7], 23), ([1, 2], 11), ([1, 2, 3], 7), (Array(1...10), 3), (Array(1...65), 4)])
    func oneRepeatFewerIsNot(unit: [Int], times: Int) {
        #expect(!detector.endsInRepetition([500, 501] + repeated(unit, times)))
    }

    @Test func onlyTheEndOfTheOutputCounts() {
        #expect(!detector.endsInRepetition(repeated([7], 40) + [8]))
    }

    @Test func ordinaryTextIsNotRepetition() {
        #expect(!detector.endsInRepetition(Array(1...400)))
        #expect(!detector.endsInRepetition([]))
    }
}
