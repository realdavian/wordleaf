import Testing

@testable import DocumentTranslation

/// What every ``ITranslationEngine`` must do.
enum EngineUnderTest: String, CaseIterable, Sendable {
    case mlx
    case fake

    /// The engines this build can run.
    static let runnable = metalLibraryIsBuilt ? allCases : [.fake]

    func make() throws -> any ITranslationEngine {
        switch self {
        case .mlx: try MlxTranslationEngine(modelFolder: TinyModelFolder.shared.url)
        case .fake: FakeTranslationEngine()
        }
    }
}

extension EngineTests {
    @Suite struct TranslationEngineContractTests {
        @Test(arguments: EngineUnderTest.runnable)
        func describesItselfAndIsAvailable(_ kind: EngineUnderTest) async throws {
            let engine = try kind.make()

            #expect(!engine.info.id.isEmpty)
            #expect(!engine.info.displayName.isEmpty)
            #expect(engine.info.capabilities.parallelRequests >= 1)
            #expect(await engine.availability() == .available)
        }

        @Test(arguments: EngineUnderTest.runnable)
        func returnsOneResultPerRequestInOrder(_ kind: EngineUnderTest) async throws {
            let engine = try kind.make()
            let requests = [
                TranslationRequest(prompt: "a b c", outputTokenLimit: 6),
                TranslationRequest(prompt: "the the the the the", outputTokenLimit: 3),
                TranslationRequest(prompt: "ab", outputTokenLimit: 0),
            ]

            let results = try await engine.translateAll(requests).map { try $0.get() }

            #expect(results.count == 3)
            for (request, result) in zip(requests, results) {
                #expect(result.outputTokenCount <= request.outputTokenLimit)
                #expect(result.promptTokenCount > 0)
                #expect((result.confidence == nil) == result.text.isEmpty)
                if let confidence = result.confidence {
                    #expect(confidence.averageLogProbability <= 0)
                    #expect(confidence.lowestWindowLogProbability <= confidence.averageLogProbability)
                }
            }
            #expect(results[2].text.isEmpty)
            #expect(results[2].stopReason == .limitReached)
        }

        @Test(arguments: EngineUnderTest.runnable)
        func deliversEveryResultOnceWithItsIndex(_ kind: EngineUnderTest) async throws {
            let requests = (0..<5).map { TranslationRequest(prompt: "a b c", outputTokenLimit: $0 + 1) }
            var indexes: [Int] = []

            for try await outcome in try kind.make().translate(requests) {
                indexes.append(outcome.requestIndex)
                #expect(try outcome.result.get().outputTokenCount <= outcome.requestIndex + 1)
            }

            #expect(indexes.sorted() == [0, 1, 2, 3, 4])
        }

        @Test(arguments: EngineUnderTest.runnable)
        func anEmptyBatchHasNoResults(_ kind: EngineUnderTest) async throws {
            #expect(try await kind.make().translateAll([]).isEmpty)
        }

        @Test(arguments: EngineUnderTest.runnable)
        func aRequestThatCannotFitFailsAloneWithAStandardError(_ kind: EngineUnderTest) async throws {
            let requests = [("a b c", 6), ("a", 10_000_000), ("ab", 4)].map {
                TranslationRequest(prompt: $0.0, outputTokenLimit: $0.1)
            }

            let results = try await kind.make().translateAll(requests)

            #expect(results.count == 3)
            #expect(throws: InputTooLongError.self) { try results[1].get() }
            if case .failure(let error) = results[1] {
                #expect((error as? InputTooLongError)?.requestIndex == 1)
            }
            #expect(try results[0].get().outputTokenCount > 0)
            #expect(try results[2].get().outputTokenCount > 0)
        }

        @Test(arguments: EngineUnderTest.runnable)
        func countsTheTokensOfEachTextWithoutTheChatFormat(_ kind: EngineUnderTest) async throws {
            let engine = try kind.make()

            let counts = try await engine.tokenCounts(of: ["a b c", "", "a b c a b c a b c"])

            #expect(counts.count == 3)
            #expect(counts[0] > 0)
            #expect(counts[1] == 0)
            #expect(counts[2] > counts[0])
            #expect(try await engine.tokenCounts(of: []).isEmpty)
        }

        @Test(arguments: EngineUnderTest.runnable)
        func translatesTheSameAfterItsMemoryIsReleasedAndAfterItIsPreparedAgain(_ kind: EngineUnderTest) async throws {
            let engine = try kind.make()
            let request = [TranslationRequest(prompt: "a b c", outputTokenLimit: 5)]

            try await engine.prepare()
            let first = try await engine.translateAll(request).map { try $0.get() }
            await engine.releaseMemory()
            let second = try await engine.translateAll(request).map { try $0.get() }
            await engine.releaseMemory()
            try await engine.prepare()
            let third = try await engine.translateAll(request).map { try $0.get() }

            #expect(second == first)
            #expect(third == first)
        }

        @Test(arguments: EngineUnderTest.runnable)
        func aCancelledTaskStopsWithACancellationError(_ kind: EngineUnderTest) async throws {
            let engine = try kind.make()

            let task = Task {
                withUnsafeCurrentTask { $0?.cancel() }
                return try await engine.translateAll([TranslationRequest(prompt: "a b c", outputTokenLimit: 50)])
            }

            await #expect(throws: CancellationError.self) {
                _ = try await task.value
            }
        }
    }
}

@Suite struct FakeTranslationEngineTests {
    @Test func aFailureOfTheWholeEngineEndsTheStreamByThrowing() async {
        let engine = FakeTranslationEngine(failure: EngineNotAvailableError(reason: "switched off"))

        #expect(await engine.availability() == .unavailable(reason: "fake"))
        await #expect(throws: EngineNotAvailableError.self) {
            for try await _ in engine.translate([TranslationRequest(prompt: "a", outputTokenLimit: 1)]) {}
        }
    }
}
