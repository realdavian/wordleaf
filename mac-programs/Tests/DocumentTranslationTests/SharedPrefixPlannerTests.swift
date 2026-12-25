import Testing

@testable import DocumentTranslation

@Suite struct SharedPrefixPlannerTests {
    private func run(_ length: Int, then tail: [Int]) -> [Int] {
        Array(1...length) + tail
    }

    @Test func promptsThatStartAlikeShareThatStart() {
        let plan = SharedPrefixPlan(prompts: [run(10, then: [100, 101]), run(10, then: [200])], minimumLength: 4)

        #expect(plan.prefixes == [Array(1...10)])
        #expect(plan.prefixIndex == [0, 0])
    }

    @Test func aStartShorterThanTheMinimumIsNotShared() {
        let plan = SharedPrefixPlan(prompts: [[1, 2, 3, 7], [1, 2, 3, 8]], minimumLength: 4)

        #expect(plan.prefixes.isEmpty)
        #expect(plan.prefixIndex == [nil, nil])
    }

    @Test func aPromptAlwaysKeepsItsLastTokenToRead() {
        let plan = SharedPrefixPlan(prompts: [[1, 2, 3, 4, 5], [1, 2, 3, 4, 5]], minimumLength: 2)

        #expect(plan.prefixes == [[1, 2, 3, 4]])
    }

    @Test func differentFamiliesGetTheirOwnStartAndKeepRequestOrder() {
        let first = Array(repeating: 5, count: 8)
        let second = Array(repeating: 9, count: 12)
        let plan = SharedPrefixPlan(
            prompts: [second + [1], first + [2], second + [3], first + [4]], minimumLength: 4)

        let indices = plan.prefixIndex.compactMap { $0 }
        #expect(indices.count == 4)
        #expect(plan.prefixes[indices[0]] == second)
        #expect(plan.prefixes[indices[1]] == first)
        #expect(indices[0] == indices[2])
        #expect(indices[1] == indices[3])
    }

    @Test func manyPromptsSharingALongStartAreNotSplitByOneShorterOne() {
        let shared = Array(1...40)
        var prompts = (0..<50).map { shared + [1000, $0] }
        prompts.append(Array(1...39) + [999])

        let plan = SharedPrefixPlan(prompts: prompts, minimumLength: 8)

        #expect(plan.prefixes.contains { $0.count >= 40 })
    }

    @Test func aPromptUnlikeTheOthersSharesNothing() {
        let shared = Array(1...10)
        let plan = SharedPrefixPlan(prompts: [shared + [1], [77, 78, 79], shared + [2]], minimumLength: 4)

        #expect(plan.prefixIndex[1] == nil)
        #expect(plan.prefixIndex[0] == 0)
        #expect(plan.prefixIndex[2] == 0)
    }

    @Test func whenTheStartsAreTooLongToStoreOnlyTheOneMostPromptsShareIsKept() {
        let head = Array(1...10)
        let prompts = (0..<9).map { head + Array(repeating: 100 + $0 / 3, count: 30) + [200 + $0] }

        let free = SharedPrefixPlan(prompts: prompts, minimumLength: 4)
        let limited = SharedPrefixPlan(prompts: prompts, minimumLength: 4, maximumStoredTokens: 50)

        #expect(free.prefixes.map(\.count) == [40, 40, 40])
        #expect(free.storedTokenCount == 120)
        #expect(limited.prefixes == [head])
        #expect(limited.prefixIndex == Array(repeating: 0, count: 9))
    }

    @Test func nothingIsStoredWhenThereIsNoRoom() {
        let plan = SharedPrefixPlan(
            prompts: [run(10, then: [100]), run(10, then: [200])], minimumLength: 4, maximumStoredTokens: 0)

        #expect(plan.prefixes.isEmpty)
        #expect(plan.prefixIndex == [nil, nil])
    }

    @Test func manyLongPromptsWithALongCommonStartArePlannedQuickly() {
        // A glossary or context block in front of every paragraph of a document.
        let start = Array(0..<1_000)
        let prompts = (0..<400).map { start + [5_000 + $0, 1] }

        var plan: SharedPrefixPlan?
        let duration = ContinuousClock().measure { plan = SharedPrefixPlan(prompts: prompts, minimumLength: 8) }

        #expect(plan?.prefixes == [start])
        // Comparing each neighbouring pair once takes milliseconds; comparing them again for every run
        // of neighbours takes many seconds.
        #expect(duration < .seconds(1))
    }

    @Test func noPromptsGiveNoPlan() {
        let plan = SharedPrefixPlan(prompts: [], minimumLength: 4)

        #expect(plan.prefixes.isEmpty)
        #expect(plan.prefixIndex.isEmpty)
    }
}
