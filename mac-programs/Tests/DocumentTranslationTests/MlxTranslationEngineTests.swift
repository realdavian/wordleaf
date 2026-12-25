import Foundation
import MLX
import Testing

@testable import DocumentTranslation

/// The engine through its public boundary, on the tiny random model.
extension EngineTests {
    @Suite(.enabled(if: metalLibraryIsBuilt, "needs the Metal library of an xcodebuild build"))
    struct MlxTranslationEngineTests {
        private let folder = TinyModelFolder.shared.url

        /// Prompts of different lengths, several of them starting alike.
        private var requests: [TranslationRequest] {
            let shared = "the the the the the the abcabc the "
            return [
                "ab", shared + "cab", shared + "ab ab ab ab ab ab ab ab ab ab ab", "t h e 1234567", shared + "é",
                "abcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabcabc", "中文 かな", "c", shared + "th",
            ].map { TranslationRequest(prompt: $0, outputTokenLimit: 20) }
        }

        private func engine(_ change: (inout DecodingSettings) -> Void = { _ in }) throws -> MlxTranslationEngine {
            var settings = DecodingSettings()
            change(&settings)
            return try MlxTranslationEngine(modelFolder: folder, settings: settings)
        }

        private func translations(
            _ engine: MlxTranslationEngine, _ requests: [TranslationRequest]
        ) async throws -> [TranslationResult] {
            try await engine.translateAll(requests).map { try $0.get() }
        }

        /// Output tokens and log-probabilities of each request, translated on its own.
        private func alone(forced: [[Int]]? = nil) async throws -> [DecodedParagraph] {
            let engine = try engine { $0.paragraphsAtOnce = 1 }
            var paragraphs: [DecodedParagraph] = []
            for (index, request) in requests.enumerated() {
                let trace = try await engine.trace([request], forcedTokens: forced.map { [$0[index]] })
                paragraphs += trace.paragraphs
            }
            return paragraphs
        }

        private func largestDifference(_ first: [DecodedParagraph], _ second: [DecodedParagraph]) -> Float {
            zip(first, second).flatMap { a, b in
                zip(a.logProbabilities, b.logProbabilities).map { abs($0 - $1) }
            }.max() ?? 0
        }

        @Test(arguments: [2, 3, 8, 32])
        func outputsInAGroupMatchTranslatingEachAlone(paragraphsAtOnce: Int) async throws {
            let expected = try await alone()
            let engine = try engine { $0.paragraphsAtOnce = paragraphsAtOnce }

            let grouped = try await engine.trace(requests).paragraphs

            #expect(grouped.map(\.tokens) == expected.map(\.tokens))
            #expect(largestDifference(grouped, expected) < 1e-3)
            // The group really did put rows behind masked columns.
            #expect(grouped.contains { ($0.choices.first?.paddingColumns ?? 0) > 0 })
            #expect(Set(grouped.map(\.tokens)).count >= 3)
        }

        @Test(arguments: [DecodingSettings.QueueOrder.asGiven, .longestFirst])
        func forcedTokensHaveTheSameLogProbabilitiesInAnyGroup(order: DecodingSettings.QueueOrder) async throws {
            // Forced tokens of different lengths, so that places are refilled at different times.
            let forced = requests.indices.map { index in
                (0..<(3 + index * 4 % 17)).map { (index * 31 + $0 * 7) % TinyTokenizer.firstAddedID }
            }
            let expected = try await alone(forced: forced)
            let engine = try engine {
                $0.paragraphsAtOnce = 4
                $0.queueOrder = order
            }

            let grouped = try await engine.trace(requests, forcedTokens: forced).paragraphs

            #expect(grouped.map(\.tokens) == forced.map { Array($0.prefix(20)) })
            #expect(largestDifference(grouped, expected) < 1e-3)
        }

        @Test(arguments: [1, 2, 4])
        func readingNewRowsInGroupsChangesNothing(readGroupSize: Int) async throws {
            let expected = try await alone()
            let engine = try engine { $0.readGroupSize = readGroupSize }

            let grouped = try await engine.trace(requests).paragraphs

            #expect(grouped.map(\.tokens) == expected.map(\.tokens))
            #expect(largestDifference(grouped, expected) < 1e-3)
        }

        /// Each setting that exists for speed or memory alone, away from its default.
        enum SpeedSetting: String, CaseIterable, Sendable {
            case oneStepAtATime, smallBufferCache, mlxOwnBufferCache

            func apply(to settings: inout DecodingSettings) {
                switch self {
                case .oneStepAtATime: settings.startsStepsAhead = false
                case .smallBufferCache: settings.bufferCacheLimit = 1 << 20
                case .mlxOwnBufferCache: settings.bufferCacheLimit = nil
                }
            }
        }

        @Test(arguments: SpeedSetting.allCases)
        func aSpeedSettingLeavesTheTranslationsAlone(_ setting: SpeedSetting) async throws {
            let previousCacheLimit = Memory.cacheLimit
            defer { Memory.cacheLimit = previousCacheLimit }
            // Fewer places than requests, so that places are refilled with the setting on.
            let expected = try await translations(engine { $0.paragraphsAtOnce = 3 }, requests)
            let changed = try engine {
                $0.paragraphsAtOnce = 3
                setting.apply(to: &$0)
            }

            let results = try await translations(changed, requests)

            #expect(results.map(\.text) == expected.map(\.text))
            #expect(results.map(\.stopReason) == expected.map(\.stopReason))
            #expect(results.map(\.outputTokenCount) == expected.map(\.outputTokenCount))
            for (result, reference) in zip(results, expected) {
                let difference =
                    (result.confidence?.averageLogProbability ?? 0)
                    - (reference.confidence?.averageLogProbability ?? 0)
                #expect(abs(difference) < 1e-3)
            }
        }

        @Test func theBufferCacheLimitIsAppliedToMLX() async throws {
            let previous = Memory.cacheLimit
            defer { Memory.cacheLimit = previous }
            let engine = try engine { $0.bufferCacheLimit = 3 << 20 }

            _ = try await engine.translateAll([TranslationRequest(prompt: "a", outputTokenLimit: 2)])

            #expect(Memory.cacheLimit == 3 << 20)
        }

        @Test func unlessToldOtherwiseTheBufferCacheIsLimitedTo512Megabytes() async throws {
            let previous = Memory.cacheLimit
            defer { Memory.cacheLimit = previous }
            Memory.cacheLimit = 2 << 30

            _ = try await engine().translateAll([TranslationRequest(prompt: "a", outputTokenLimit: 2)])

            #expect(Memory.cacheLimit == 512 << 20)
        }

        @Test(arguments: [false, true])
        func stepsStartedAheadFeedForcedTokensAndPenaltiesCorrectly(penalty: Bool) async throws {
            let forced = requests.indices.map { index in
                (0..<(3 + index * 4 % 17)).map { (index * 31 + $0 * 7) % TinyTokenizer.firstAddedID }
            }
            func paragraphs(ahead: Bool) async throws -> [DecodedParagraph] {
                let engine = try engine {
                    $0.paragraphsAtOnce = 4
                    $0.startsStepsAhead = ahead
                    // Strong enough that forgetting one used token changes the next choice.
                    $0.repetitionPenalty = penalty ? 50 : nil
                }
                // Forced tokens check the values, free choices check the penalty's view of them.
                return try await engine.trace(requests, forcedTokens: penalty ? nil : forced).paragraphs
            }

            let expected = try await paragraphs(ahead: false)
            let ahead = try await paragraphs(ahead: true)

            #expect(ahead.map(\.tokens) == expected.map(\.tokens))
            #expect(largestDifference(ahead, expected) < 1e-3)
        }

        @Test func sharingTheStartOfPromptsChangesNothing() async throws {
            let shared = try await engine { $0.minimumSharedTokens = 4 }.trace(requests)
            let separate = try await engine { $0.sharesPromptStart = false }.trace(requests)

            #expect(shared.paragraphs.map(\.tokens) == separate.paragraphs.map(\.tokens))
            #expect(largestDifference(shared.paragraphs, separate.paragraphs) < 1e-3)
            #expect(shared.paragraphs.contains { $0.sharedPrefixLength >= 4 })
            #expect(shared.statistics.readTokens < separate.statistics.readTokens)
        }

        @Test func aPromptLongerThanOnePassIsReadInPieces() async throws {
            let long = TranslationRequest(prompt: String(repeating: "ab the c ", count: 200), outputTokenLimit: 6)
            // The second long prompt makes the first one a shared start that also takes several passes.
            let longer = TranslationRequest(prompt: long.prompt + "cab", outputTokenLimit: 6)
            let batch = [long, longer, requests[0]]
            let whole = try await engine { $0.readTokensPerPass = 10_000 }.trace(batch)
            let pieces = try await engine { $0.readTokensPerPass = 64 }.trace(batch)

            #expect(pieces.paragraphs[0].sharedPrefixLength > 64)
            #expect(whole.paragraphs.map(\.tokens) == pieces.paragraphs.map(\.tokens))
            #expect(largestDifference(whole.paragraphs, pieces.paragraphs) < 1e-3)
        }

        @Test func aRepetitionPenaltyChangesTheChoicesButNotTheMeaningOfConfidence() async throws {
            let forced = requests.map { _ in Array(repeating: 97, count: 10) }
            let plain = try await engine().trace(requests, forcedTokens: forced)
            let penalised = try await engine { $0.repetitionPenalty = 2 }.trace(requests, forcedTokens: forced)

            // Confidence is the model's own probability, so the penalty leaves it alone.
            #expect(largestDifference(plain.paragraphs, penalised.paragraphs) < 1e-3)
        }

        @Test func aRepetitionPenaltyGivesTheSameOutputAloneAndInAGroup() async throws {
            let engine1 = try engine {
                $0.paragraphsAtOnce = 1
                $0.repetitionPenalty = 1.3
            }
            var expected: [[Int]] = []
            for request in requests {
                expected += try await engine1.trace([request]).paragraphs.map(\.tokens)
            }

            let grouped = try await engine {
                $0.paragraphsAtOnce = 4
                $0.repetitionPenalty = 1.3
            }.trace(requests)
            let unpenalised = try await engine().trace(requests)

            #expect(grouped.paragraphs.map(\.tokens) == expected)
            #expect(grouped.paragraphs.map(\.tokens) != unpenalised.paragraphs.map(\.tokens))
        }

        @Test func publicResultsCarryCountsTextAndConfidence() async throws {
            let engine = try engine()

            let results = try await translations(engine, requests)
            let trace = try await engine.trace(requests)

            for (result, paragraph) in zip(results, trace.paragraphs) {
                #expect(result.outputTokenCount == paragraph.tokens.count)
                let expected = TranslationConfidence(logProbabilities: paragraph.logProbabilities)
                #expect(result.confidence == (result.text.isEmpty ? nil : expected))
                #expect(result.stopReason == paragraph.stopReason)
            }
            #expect(results[0].promptTokenCount == 4)
        }

        @Test(arguments: [DType.float16, .bfloat16])
        func canBeLoadedToComputeInThirtyTwoBits(weightType: DType) throws {
            let folder = try TinyModelFolder(weightType: weightType)
            let half = try LoadedModel.load(from: folder.url)
            let full = try LoadedModel.load(from: folder.url, computesInFloat32: true)

            #expect(half.model.parameters().flattened().contains { $0.1.dtype == weightType })
            #expect(!full.model.parameters().flattened().contains { $0.1.dtype == weightType })
        }

        /// MLX 0.31 computes a `.causal` mask wrongly when there are cached keys and the total length is
        /// a multiple of 16.
        @Test(arguments: [1, 7, 23])
        func readingBehindCachedTokensGivesTheSameResultAtEveryLength(cached: Int) throws {
            let model = try LoadedModel.load(from: folder, computesInFloat32: true).model
            var wrong: [Int] = []
            for length in 2...80 {
                let tokens = (0..<(cached + length)).map { Int32($0 * 7 % TinyTokenizer.firstAddedID) }
                func array(_ part: ArraySlice<Int32>) -> MLXArray {
                    MLXArray(Array(part), [1, part.count])
                }
                func cache() -> KeyValueCache {
                    let cache = model.makeCache()
                    cache.rearrange(removing: [], adding: [.empty])
                    return cache
                }
                let whole = model.hiddenStates(array(tokens[...]), cache: cache())
                let inParts = cache()
                eval(model.hiddenStates(array(tokens[..<cached]), cache: inParts))
                let behind = model.hiddenStates(array(tokens[cached...]), cache: inParts)

                let difference = abs(behind - whole[0..., cached..., 0...]).max().item(Float.self)
                if difference > 1e-3 { wrong.append(length) }
            }

            #expect(wrong == [])
        }

        @Test func aStoredSharedStartHoldsOnlyItsOwnTokens() throws {
            try withError { errors in try checkStoredSharedStart(errors: errors) }
        }

        private func checkStoredSharedStart(errors: ErrorBox) throws {
            let model = MlxDecodingModel(
                model: try LoadedModel.load(from: folder).model, settings: DecodingSettings(), errors: errors)
            func memoryInUse() -> Int {
                Stream().synchronize()
                Memory.clearCache()
                return Memory.activeMemory
            }
            _ = try model.preparePrefix(Array(repeating: 5, count: 20))
            let before = memoryInUse()

            _ = try model.preparePrefix(Array(repeating: 6, count: 20))

            // 20 tokens are about 80 KB here; the whole block of columns they were read into is 1 MB.
            #expect(memoryInUse() - before < 512 * 1_024)
            withExtendedLifetime(model) {}
        }

        @Test func theContextReportedIsWhatOneRequestCanUse() throws {
            // The tiny model's context is 4,096 tokens; the default limit on held tokens is larger.
            #expect(try engine().info.capabilities.contextTokens == 4_096)
            #expect(try engine { $0.maximumHeldTokens = 1_000 }.info.capabilities.contextTokens == 1_000)
        }

        @Test func memoryIsReturnedAfterABatch() async throws {
            let engine = try engine()
            try await engine.load()
            Stream().synchronize()
            let before = Memory.activeMemory

            _ = try await translations(engine, requests)

            #expect(Memory.cacheMemory == 0)
            #expect(Memory.activeMemory <= before)
        }

        /// Fixed output tokens of the given lengths, so that rows end and start at known times.
        private func forcedTokens(_ lengths: [Int]) -> [[Int]] {
            lengths.enumerated().map { index, length in
                (0..<length).map { (index * 31 + $0 * 7) % TinyTokenizer.firstAddedID }
            }
        }

        /// Each request with its fixed tokens in a group, and on its own.
        private func groupedAndAlone(
            _ requests: [TranslationRequest], forced: [[Int]], paragraphsAtOnce: Int
        ) async throws -> (grouped: [DecodedParagraph], alone: [DecodedParagraph]) {
            let single = try engine { $0.paragraphsAtOnce = 1 }
            var alone: [DecodedParagraph] = []
            for (index, request) in requests.enumerated() {
                alone += try await single.trace([request], forcedTokens: [forced[index]]).paragraphs
            }
            let group = try engine {
                $0.paragraphsAtOnce = paragraphsAtOnce
                $0.queueOrder = .asGiven
            }
            // Recording the runner-up also records the padding at every step.
            let grouped = try await group.trace(requests, forcedTokens: forced, recordsRunnerUp: true)
            return (grouped.paragraphs, alone)
        }

        private func paddingChanges(_ paragraph: DecodedParagraph) -> [Int] {
            let padding = paragraph.choices.map { $0.paddingColumns ?? 0 }
            return zip(padding.dropFirst(), padding).map { $0 - $1 }
        }

        @Test func droppingDeadColumnsChangesNothing() async throws {
            let requests = (0..<16).map {
                TranslationRequest(prompt: "ab \($0) cab", outputTokenLimit: 200)
            }
            let forced = forcedTokens((0..<16).map { 60 + $0 * 13 % 50 })

            let (grouped, alone) = try await groupedAndAlone(requests, forced: forced, paragraphsAtOnce: 2)

            // The padding in front of a running row shrank: columns were dropped while it ran.
            #expect(grouped.contains { paddingChanges($0).contains { $0 <= -256 } })
            #expect(grouped.map(\.tokens) == alone.map(\.tokens))
            #expect(largestDifference(grouped, alone) < 1e-3)
        }

        @Test func aLongPromptJoiningShortRowsChangesNothing() async throws {
            var requests = (0..<6).map { TranslationRequest(prompt: "ab \($0) cab", outputTokenLimit: 200) }
            requests[3].prompt = String(repeating: "the c abc ", count: 120)
            let forced = forcedTokens([4, 40, 40, 30, 12, 12])

            let (grouped, alone) = try await groupedAndAlone(requests, forced: forced, paragraphsAtOnce: 3)

            // Short rows were running when the long one arrived: their padding grew by hundreds.
            #expect(grouped[1...2].allSatisfy { paddingChanges($0).contains { $0 > 100 } })
            #expect(grouped.map(\.tokens) == alone.map(\.tokens))
            #expect(largestDifference(grouped, alone) < 1e-3)
        }

        @Test func twoCallsAtOnceEachGetTheirOwnResults() async throws {
            let engine = try engine { $0.paragraphsAtOnce = 3 }
            let first = requests
            let second = Array(requests.reversed().prefix(5))
            let expectedFirst = try await translations(engine, first)
            let expectedSecond = try await translations(engine, second)

            async let one = engine.translateAll(first)
            async let two = engine.translateAll(second)
            let (results, others) = try await (one, two)

            #expect(try results.map { try $0.get().text } == expectedFirst.map(\.text))
            #expect(try others.map { try $0.get().text } == expectedSecond.map(\.text))
        }

        /// MLX reports an error through a handler and carries on; the engine has to look for it, or goes on
        /// to read results that are not there and stops the process.
        @Test(arguments: [InjectedFaults(failingRead: 1), InjectedFaults(failingStep: 30)])
        func aFailureInTheMiddleOfABatchIsATemporaryErrorAndTheEngineRecovers(
            _ faults: InjectedFaults
        ) async throws {
            let engine = try engine { $0.paragraphsAtOnce = 2 }
            let expected = try await translations(engine, requests)
            await engine.inject(faults)
            var delivered: [TranslationOutcome] = []

            await #expect(throws: TemporaryEngineError.self) {
                for try await outcome in engine.translate(requests) {
                    delivered.append(outcome)
                }
            }

            // What was delivered before the failure is right and stays.
            #expect(delivered.count < requests.count)
            #expect(delivered.isEmpty == (faults.failingStep == nil))
            for outcome in delivered {
                #expect(try outcome.result.get().text == expected[outcome.requestIndex].text)
            }
            #expect(Memory.cacheMemory == 0)
            await engine.inject(InjectedFaults())
            let after = try await translations(engine, requests)
            #expect(after.map(\.text) == expected.map(\.text))
            #expect(after.map(\.stopReason) == expected.map(\.stopReason))
        }

        @Test(.timeLimit(.minutes(1)))
        func cancellingPartWayStopsAndReturnsTheMemory() async throws {
            // Far too much work to finish before the cancellation arrives.
            let engine = try engine { $0.repetitionRule.maximumPeriod = 0 }
            let long = (0..<8).map {
                TranslationRequest(prompt: "abc \($0)", outputTokenLimit: 3_000)
            }
            try await engine.load()

            let task = Task { for try await _ in engine.translate(long) {} }
            try await Task.sleep(for: .milliseconds(150))
            task.cancel()

            await #expect(throws: CancellationError.self) {
                try await task.value
            }
            // The engine stops at its next step; a call that waits for it finds the memory returned.
            try await engine.load()
            #expect(Memory.cacheMemory == 0)
            // The engine still works afterwards.
            let after = try await translations(engine, [TranslationRequest(prompt: "a", outputTokenLimit: 3)])
            #expect(after.count == 1)
        }

        @Test func aMissingFolderIsUnavailableWithAReason() async throws {
            let engine = try MlxTranslationEngine(modelFolder: URL(filePath: "/nowhere/at/all"))

            guard case .unavailable(let reason) = engine.availability() else {
                Issue.record("expected the engine to be unavailable")
                return
            }
            #expect(reason.contains("config.json"))
            await #expect(throws: EngineNotAvailableError.self) {
                _ = try await engine.translateAll([TranslationRequest(prompt: "a", outputTokenLimit: 1)])
            }
        }

        @Test func availabilityIsJudgedFromTheFilesWithoutWaitingForTheEngine() async throws {
            let own = try TinyModelFolder()
            let engine = try MlxTranslationEngine(modelFolder: own.url)
            try await engine.load()
            // No `await`: this compiles only because the answer does not queue behind the batches.
            #expect(engine.availability() == .available)

            try FileManager.default.removeItem(at: own.url.appending(path: "config.json"))

            #expect(engine.availability() != .available)
        }

        @Test func aModelItCannotRunIsUnavailable() async throws {
            let other = try TinyModelFolder(modelType: "qwen3")
            let engine = try MlxTranslationEngine(modelFolder: other.url)

            await #expect(throws: EngineNotAvailableError.self) {
                try await engine.load()
            }
        }

        @Test func impossibleSettingsAreRefused() {
            var settings = DecodingSettings()
            settings.paragraphsAtOnce = 0

            #expect(throws: EngineNotAvailableError.self) {
                try MlxTranslationEngine(modelFolder: folder, settings: settings)
            }
        }

        @Test func infoReportsTheContextAndGroupSizeWithoutLoading() throws {
            let engine = try engine { $0.paragraphsAtOnce = 24 }

            #expect(engine.info.capabilities.contextTokens == 4_096)
            #expect(engine.info.capabilities.parallelRequests == 24)
            #expect(engine.info.location == .local)
        }
    }
}
