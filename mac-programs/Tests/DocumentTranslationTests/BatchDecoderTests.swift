import Testing

@testable import DocumentTranslation

@Suite struct BatchDecoderTests {
    private typealias Script = ScriptedDecodingModel.Script

    private func job(_ key: Int, length: Int = 4, limit: Int = 100) -> DecodingJob {
        DecodingJob(promptTokens: [key] + Array(repeating: 1, count: length - 1), outputTokenLimit: limit)
    }

    private func decoder(_ settings: DecodingSettings = DecodingSettings()) -> BatchDecoder {
        BatchDecoder(settings: settings, endTokens: [ScriptedDecodingModel.endToken])
    }

    @Test func resultsComeBackInRequestOrder() throws {
        let model = ScriptedDecodingModel([
            10: Script(tokens: [11, 12]), 20: Script(tokens: [21]), 30: Script(tokens: [31, 32, 33]),
        ])

        let outcome = try decoder().decode(
            [job(10, length: 3), job(20, length: 9), job(30, length: 5)], using: model)

        #expect(outcome.paragraphs.map(\.tokens) == [[11, 12, 0], [21, 0], [31, 32, 33, 0]])
        #expect(outcome.paragraphs.allSatisfy { $0.stopReason == .finished })
        #expect(outcome.paragraphs[0].logProbabilities == [-0.25, -0.25, -0.25])
        // The longest prompt is read first.
        #expect(model.addedRows.map { $0.promptTokens[0] } == [20, 30, 10])
    }

    @Test func queueOrderCanBeKeptAsGiven() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: []), 20: Script(tokens: [])])
        var settings = DecodingSettings()
        settings.queueOrder = .asGiven

        _ = try decoder(settings).decode([job(10, length: 2), job(20, length: 9)], using: model)

        #expect(model.addedRows.map { $0.promptTokens[0] } == [10, 20])
    }

    @Test func theOutputLimitStopsAParagraph() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: Array(1...50))])

        // One step at a time, so that the steps counted are the steps needed.
        var settings = DecodingSettings()
        settings.startsStepsAhead = false
        let outcome = try decoder(settings).decode([job(10, limit: 4)], using: model)

        #expect(outcome.paragraphs[0].tokens == [1, 2, 3, 4])
        #expect(outcome.paragraphs[0].stopReason == .limitReached)
        #expect(model.stepCount == 3)
    }

    @Test func endingOnTheLastAllowedTokenCountsAsFinished() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: [5, 6])])

        let outcome = try decoder().decode([job(10, limit: 3)], using: model)

        #expect(outcome.paragraphs[0].stopReason == .finished)
    }

    @Test func aParagraphThatRepeatsItselfIsStopped() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: Array(repeating: 4, count: 200))])

        let outcome = try decoder().decode([job(10, limit: 200)], using: model)

        #expect(outcome.paragraphs[0].stopReason == .repeating)
        #expect(outcome.paragraphs[0].tokens.count == 24)
    }

    @Test func aPlaceIsRefilledAsSoonAsItsParagraphFinishes() throws {
        let model = ScriptedDecodingModel([
            10: Script(tokens: [1, 2, 3, 4, 5, 6]), 20: Script(tokens: [1]), 30: Script(tokens: [1, 2]),
            40: Script(tokens: [1]),
        ])
        var settings = DecodingSettings()
        settings.paragraphsAtOnce = 2
        settings.queueOrder = .asGiven
        settings.startsStepsAhead = false

        let outcome = try decoder(settings).decode([job(10), job(20), job(30), job(40)], using: model)

        // 20 leaves and 30 takes its place; then 30 leaves and 40 takes it; then only 10 is left.
        #expect(model.rowHistory == [[10, 20], [10, 30], [10, 40], [10]])
        #expect(model.largestRowCount == 2)
        #expect(outcome.paragraphs.map { $0.tokens.count } == [7, 2, 3, 2])
        #expect(outcome.paragraphs.map(\.admissionIndex) == [0, 1, 2, 3])
    }

    @Test func byDefaultAPlaceIsRefilledAfterTheStepAlreadyStarted() throws {
        let model = ScriptedDecodingModel([
            10: Script(tokens: [1, 2, 3, 4, 5, 6]), 20: Script(tokens: [1]), 30: Script(tokens: [1, 2]),
            40: Script(tokens: [1]),
        ])
        var settings = DecodingSettings()
        settings.paragraphsAtOnce = 2
        settings.queueOrder = .asGiven

        let outcome = try decoder(settings).decode([job(10), job(20), job(30), job(40)], using: model)

        #expect(model.calls.prefix(6) == ["rows", "start", "start", "finish", "finish", "rows"])
        #expect(model.rowHistory == [[10, 20], [10, 30], [10, 40]])
        #expect(outcome.paragraphs.map { $0.tokens.count } == [7, 2, 3, 2])
        #expect(model.unreadStepCount == 0)
    }

    @Test func tokensWrittenByStepsAreCountedApartFromFirstTokens() throws {
        // The first token of each paragraph comes out of reading its prompt, not out of a step.
        let model = ScriptedDecodingModel([1: .init(tokens: [5, 6, 7]), 2: .init(tokens: [8])])

        let outcome = try decoder().decode([job(1), job(2)], using: model)

        #expect(outcome.statistics.outputTokens == 6)
        #expect(outcome.statistics.stepOutputTokens == 4)
        #expect(outcome.statistics.steps == 3)
    }

    @Test func aParagraphCanEndWithItsFirstToken() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: []), 20: Script(tokens: [2])])
        var settings = DecodingSettings()
        settings.paragraphsAtOnce = 1

        let outcome = try decoder(settings).decode([job(10), job(20)], using: model)

        #expect(outcome.paragraphs.map(\.tokens) == [[0], [2, 0]])
    }

    @Test func forcedTokensAreFedUntilTheyRunOut() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: [])])
        var forced = job(10, limit: 100)
        forced.forcedTokens = [7, 0, 7, 7]

        let outcome = try decoder().decode([forced], using: model)

        #expect(outcome.paragraphs[0].tokens == [7, 0, 7, 7])
        #expect(outcome.paragraphs[0].stopReason == .limitReached)
    }

    @Test func everyParagraphKnowsItsPromptLengthEvenIfItNeverRuns() throws {
        let model = ScriptedDecodingModel([1: .init(tokens: [5])])

        let outcome = try decoder().decode([job(1, length: 6), job(2, length: 3, limit: 0)], using: model)

        #expect(outcome.paragraphs.map(\.promptTokenCount) == [6, 3])
    }

    @Test func anOutputLimitOfZeroWritesNothing() throws {
        let model = ScriptedDecodingModel([:])

        let outcome = try decoder().decode([job(10, limit: 0)], using: model)

        #expect(outcome.paragraphs[0].tokens.isEmpty)
        #expect(outcome.paragraphs[0].stopReason == .limitReached)
        #expect(model.addedRows.isEmpty)
    }

    @Test func aRequestTooLongToHoldFailsAloneAndTheOthersRun() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: [11, 0]), 30: Script(tokens: [31, 0])])
        var settings = DecodingSettings()
        settings.maximumHeldTokens = 100
        var reported: [Int] = []

        let outcome = try decoder(settings).decode(
            [job(10, limit: 4), job(20, limit: 100), job(30, limit: 4)], using: model,
            onFinished: { job, _ in reported.append(job) })

        #expect(outcome.rejected == [InputTooLongError(requestIndex: 1, requiredTokens: 104, maximumTokens: 100)])
        #expect(outcome.paragraphs.map(\.tokens) == [[11, 0], [], [31, 0]])
        // The rejected one is reported first, before any work.
        #expect(reported.first == 1)
        #expect(reported.sorted() == [0, 1, 2])
    }

    @Test func eachParagraphIsReportedOnceAsSoonAsItEnds() throws {
        let model = ScriptedDecodingModel([
            10: Script(tokens: [11, 12, 13, 14, 0]), 20: Script(tokens: [0]), 30: Script(tokens: [31, 32, 0]),
        ])
        var settings = DecodingSettings()
        settings.queueOrder = .asGiven
        var jobs: [Int] = []
        var tokens: [[Int]] = []

        _ = try decoder(settings).decode(
            [job(10), job(20), job(30), job(40, limit: 0)], using: model,
            onFinished: { job, paragraph in
                jobs.append(job)
                tokens.append((try? paragraph.get())?.tokens ?? [-1])
            })

        #expect(jobs == [3, 1, 2, 0])
        #expect(tokens == [[], [0], [31, 32, 0], [11, 12, 13, 14, 0]])
    }

    @Test func aRequestLongerThanTheModelsContextIsRejected() throws {
        let decoder = BatchDecoder(settings: DecodingSettings(), endTokens: [0], contextTokens: 10)
        let model = ScriptedDecodingModel([10: Script(tokens: [0])])

        let outcome = try decoder.decode([job(10, length: 4, limit: 6), job(20, length: 8, limit: 5)], using: model)

        #expect(outcome.rejected == [InputTooLongError(requestIndex: 1, requiredTokens: 13, maximumTokens: 10)])
    }

    @Test func anOutputLimitTooLargeToAddUpIsRejected() throws {
        let outcome = try decoder().decode([job(10, limit: .max)], using: ScriptedDecodingModel([:]))

        #expect(outcome.rejected == [InputTooLongError(requestIndex: 0, requiredTokens: .max, maximumTokens: 32_768)])
    }

    @Test func theHeldTokenLimitReducesTheParagraphsAtOnce() throws {
        let model = ScriptedDecodingModel([
            10: Script(tokens: [1]), 20: Script(tokens: [1]), 30: Script(tokens: [1]),
        ])
        var settings = DecodingSettings()
        settings.maximumHeldTokens = 210

        _ = try decoder(settings).decode(
            [job(10, limit: 96), job(20, limit: 96), job(30, limit: 96)], using: model)

        #expect(model.largestRowCount == 2)
    }

    @Test(arguments: [1, 2, 3, 8])
    func stepsStartedAheadGiveTheSameResults(paragraphsAtOnce: Int) throws {
        let scripts = [
            10: Script(tokens: [11]), 20: Script(tokens: [21, 22, 23, 24, 25]), 30: Script(tokens: []),
            40: Script(tokens: [41, 42]), 50: Script(tokens: Array(1...20)),
        ]
        let jobs = [job(10), job(20), job(30), job(40), job(50, limit: 6)]
        var settings = DecodingSettings()
        settings.paragraphsAtOnce = paragraphsAtOnce
        let expected = try decoder(settings).decode(jobs, using: ScriptedDecodingModel(scripts))
        settings.startsStepsAhead = true
        let model = ScriptedDecodingModel(scripts)

        let outcome = try decoder(settings).decode(jobs, using: model)

        #expect(outcome.paragraphs == expected.paragraphs)
        // A place is refilled one step later, because the step under way is read first.
        #expect(outcome.statistics.steps >= expected.statistics.steps)
        #expect(outcome.statistics.stepOutputTokens == expected.statistics.stepOutputTokens)
        #expect(!model.rowsChangedWithUnreadSteps)
        #expect(!model.startedFromTheWrongStep)
    }

    @Test func theNextStepIsStartedBeforeTheLastOneIsRead() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: [1, 2, 3])])
        var settings = DecodingSettings()
        settings.startsStepsAhead = true

        _ = try decoder(settings).decode([job(10)], using: model)

        #expect(
            model.calls == ["rows", "start", "start", "finish", "start", "finish", "start", "finish", "finish"])
    }

    // A step left unread would still be running, and holding memory, after the batch had returned.
    @Test(arguments: [false, true])
    func everyStartedStepIsReadEvenWhenTheBatchIsCancelled(cancel: Bool) {
        let model = ScriptedDecodingModel([10: Script(tokens: Array(1...6))])
        var cancelled = false
        model.beforeStep = { if cancel, $0 == 2 { cancelled = true } }
        var settings = DecodingSettings()
        settings.startsStepsAhead = true

        _ = try? decoder(settings).decode([job(10)], using: model, isCancelled: { cancelled })

        #expect(model.stepCount > 0)
        #expect(model.unreadStepCount == 0)
    }

    @Test func cancellingStopsBetweenSteps() {
        let model = ScriptedDecodingModel([10: Script(tokens: Array(1...50))])
        var cancelled = false
        model.beforeStep = { if $0 == 2 { cancelled = true } }

        #expect(throws: CancellationError.self) {
            try decoder().decode([job(10)], using: model, isCancelled: { cancelled })
        }
        #expect(model.stepCount == 3)
    }

    @Test func aSharedStartIsReadOnce() throws {
        let model = ScriptedDecodingModel([10: Script(tokens: [1]), 20: Script(tokens: [1])])
        let shared = Array(100..<130)
        let jobs = [
            DecodingJob(promptTokens: shared + [1], outputTokenLimit: 8),
            DecodingJob(promptTokens: shared + [2, 3], outputTokenLimit: 8),
        ]

        let outcome = try decoder().decode(jobs, using: model)

        #expect(model.preparedPrefixes == [shared])
        #expect(model.addedRows.allSatisfy { $0.prefix == PrefixReference(id: 0, length: 30) })
        #expect(outcome.statistics.promptTokens == 63)
        #expect(outcome.statistics.readTokens == 33)
        #expect(outcome.paragraphs.allSatisfy { $0.sharedPrefixLength == 30 })
    }

    @Test func storedSharedStartsAndRowsStayWithinTheHeldTokenLimit() throws {
        // Three families of three paragraphs: each shares a short head with all and a long start with
        // its own family. Storing all three long starts would take most of the limit.
        let head = Array(2...11)
        let jobs = (0..<9).map { index in
            let family = Array(repeating: 100 + index / 3, count: 30)
            return DecodingJob(promptTokens: [1] + head + family + [200 + index, 201, 202], outputTokenLimit: 16)
        }
        let model = ScriptedDecodingModel([1: Script(tokens: Array(repeating: 7, count: 3))])
        var settings = DecodingSettings()
        settings.maximumHeldTokens = 400

        let outcome = try decoder(settings).decode(jobs, using: model)

        let stored = model.preparedPrefixes.reduce(0) { $0 + $1.count }
        let rowWidth = 44 + 16
        #expect(outcome.paragraphs.allSatisfy { $0.stopReason == .finished })
        #expect(stored <= settings.maximumHeldTokens / 4)
        #expect(model.largestRowCount * rowWidth + stored <= settings.maximumHeldTokens)
        // What all of them share is still read once.
        #expect(model.preparedPrefixes == [[1] + head])
    }

    @Test func sharingCanBeSwitchedOff() throws {
        let model = ScriptedDecodingModel([:])
        var settings = DecodingSettings()
        settings.sharesPromptStart = false
        let shared = Array(100..<130)

        let outcome = try decoder(settings).decode(
            [DecodingJob(promptTokens: shared + [1], outputTokenLimit: 8),
             DecodingJob(promptTokens: shared + [2], outputTokenLimit: 8)], using: model)

        #expect(model.preparedPrefixes.isEmpty)
        #expect(outcome.statistics.readTokens == 62)
    }
}
