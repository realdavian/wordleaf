/// A paragraph as the decoder sees it: prompt tokens in, output tokens out.
struct DecodingJob: Equatable {
    var promptTokens: [Int]
    var outputTokenLimit: Int
    /// Fixed output tokens to feed instead of the model's choices (used by the correctness checks).
    var forcedTokens: [Int]?
}

struct DecodedParagraph: Equatable {
    var promptTokenCount = 0
    /// Every token written, including the end-of-text token.
    var tokens: [Int] = []
    var logProbabilities: [Float] = []
    var choices: [TokenChoice] = []
    var stopReason = StopReason.limitReached
    var sharedPrefixLength = 0
    /// Position in the queue: 0 is read first.
    var admissionIndex = 0
}

/// What a batch cost, for benchmarks and logs. Holds no text.
public struct DecodingStatistics: Sendable, Equatable {
    /// Tokens of all prompts.
    public var promptTokens = 0
    /// Prompt tokens actually run through the model; a shared start counts once.
    public var readTokens = 0
    public var outputTokens = 0
    /// Output tokens produced by decoding steps: all but each paragraph's first, which comes out of
    /// reading its prompt. The writing speed is this over ``writeSeconds``.
    public var stepOutputTokens = 0
    public var steps = 0
    public var readSeconds = 0.0
    public var writeSeconds = 0.0

    public init() {}
}

struct DecodingOutcome {
    var paragraphs: [DecodedParagraph]
    /// The jobs that never ran because they do not fit; their paragraphs are empty.
    var rejected: [InputTooLongError]
    var statistics: DecodingStatistics
}

/// Runs a batch of paragraphs through a decoding model: several side by side, a new one starting as
/// soon as one ends.
struct BatchDecoder {
    var settings: DecodingSettings
    var endTokens: Set<Int>
    /// The most tokens the model takes: prompt and output together.
    var contextTokens = Int.max

    private struct Row {
        var job: Int
        var reservation: Int
        var isFinished = false
    }

    /// - Parameter onFinished: called once for each job, with its index, as soon as it has ended or been
    ///   turned down.
    func decode<Model: IDecodingModel>(
        _ jobs: [DecodingJob], using model: Model, isCancelled: () -> Bool = { false },
        onFinished: (_ job: Int, _ paragraph: Result<DecodedParagraph, InputTooLongError>) -> Void = { _, _ in }
    ) throws -> DecodingOutcome {
        let longestAllowed = min(settings.maximumHeldTokens, contextTokens)
        let rejected = jobs.enumerated().compactMap { index, job -> InputTooLongError? in
            let required = reservation(of: job)
            guard required > longestAllowed else { return nil }
            return InputTooLongError(
                requestIndex: index, requiredTokens: required, maximumTokens: longestAllowed)
        }

        var paragraphs = jobs.map { DecodedParagraph(promptTokenCount: $0.promptTokens.count) }
        var statistics = DecodingStatistics()
        let clock = ContinuousClock()

        let turnedDown = Set(rejected.map(\.requestIndex))
        for error in rejected {
            onFinished(error.requestIndex, .failure(error))
        }
        // A job allowed no output is done without running.
        for index in jobs.indices where jobs[index].outputTokenLimit <= 0 && !turnedDown.contains(index) {
            onFinished(index, .success(paragraphs[index]))
        }
        let queue = orderedQueue(jobs).filter { !turnedDown.contains($0) }
        // Shared starts are stored beside the rows until the batch ends, so they come out of the same
        // limit: at most a quarter of it, and never the room the longest paragraph needs alone.
        let longest = queue.map { reservation(of: jobs[$0]) }.max() ?? 0
        let plan = SharedPrefixPlan(
            prompts: settings.sharesPromptStart ? queue.map { jobs[$0].promptTokens } : [],
            minimumLength: settings.minimumSharedTokens,
            maximumStoredTokens: min(settings.maximumHeldTokens / 4, settings.maximumHeldTokens - longest))
        var preparedPrefixes: [Int: PrefixReference] = [:]
        let scheduler = AdmissionScheduler(
            paragraphsAtOnce: settings.paragraphsAtOnce,
            maximumHeldTokens: settings.maximumHeldTokens - plan.storedTokenCount)

        var rows: [Row] = []
        var next = 0
        /// A step started ahead of being needed.
        var unread: Model.PendingStep?

        /// Reads a step and records each unfinished row's token.
        func read(_ step: Model.PendingStep) throws {
            let choices = try model.finishStep(step)
            statistics.steps += 1
            for index in rows.indices where !rows[index].isFinished {
                statistics.stepOutputTokens += 1
                let job = rows[index].job
                rows[index].isFinished = take(choices[index], for: jobs[job], into: &paragraphs[job])
                if rows[index].isFinished { onFinished(job, .success(paragraphs[job])) }
            }
        }

        while next < queue.count || rows.contains(where: { !$0.isFinished }) {
            if isCancelled() {
                if let unread { _ = try model.finishStep(unread) }
                throw CancellationError()
            }

            let finished = rows.indices.filter { rows[$0].isFinished }
            let count = scheduler.admissionCount(
                activeReservations: rows.filter { !$0.isFinished }.map(\.reservation),
                queuedReservations: queue[next...].lazy.map { reservation(of: jobs[$0]) })

            if count > 0 || !finished.isEmpty {
                let start = clock.now
                var requests: [RowRequest] = []
                for position in next..<(next + count) {
                    let job = jobs[queue[position]]
                    var prefix: PrefixReference?
                    if settings.sharesPromptStart, let group = plan.prefixIndex[position] {
                        if preparedPrefixes[group] == nil {
                            let tokens = plan.prefixes[group]
                            let id = try model.preparePrefix(tokens)
                            preparedPrefixes[group] = PrefixReference(id: id, length: tokens.count)
                            statistics.readTokens += tokens.count
                        }
                        prefix = preparedPrefixes[group]
                    }
                    let job_ = queue[position]
                    paragraphs[job_].sharedPrefixLength = prefix?.length ?? 0
                    paragraphs[job_].admissionIndex = position
                    statistics.promptTokens += job.promptTokens.count
                    statistics.readTokens += job.promptTokens.count - (prefix?.length ?? 0)
                    requests.append(
                        RowRequest(
                            promptTokens: job.promptTokens, prefix: prefix,
                            forcedTokens: job.forcedTokens))
                }

                let choices = try model.updateRows(removing: finished, adding: requests)
                let sources = arrangeRows(
                    rowCount: rows.count, removing: finished, addingCount: requests.count)
                rows = sources.map { source in
                    switch source {
                    case .kept(let index):
                        return rows[index]
                    case .added(let index):
                        let job = queue[next + index]
                        var row = Row(job: job, reservation: reservation(of: jobs[job]))
                        row.isFinished = take(choices[index], for: jobs[job], into: &paragraphs[job])
                        if row.isFinished { onFinished(job, .success(paragraphs[job])) }
                        return row
                    }
                }
                next += count
                statistics.readSeconds += (clock.now - start).seconds
                // Rows that ended with their first token leave before the next step.
                if rows.contains(where: \.isFinished) { continue }
            }

            let start = clock.now
            let step = try unread ?? model.startStep(following: nil)
            unread = settings.startsStepsAhead ? try model.startStep(following: step) : nil
            try read(step)
            // Rows are about to change, so the step under way is read now. Every step is read, so that none
            // is still running when this returns.
            if let ahead = unread, rows.contains(where: \.isFinished) {
                if rows.contains(where: { !$0.isFinished }) {
                    try read(ahead)
                } else {
                    _ = try model.finishStep(ahead)
                }
                unread = nil
            }
            statistics.writeSeconds += (clock.now - start).seconds
        }

        statistics.outputTokens = paragraphs.reduce(0) { $0 + $1.tokens.count }
        return DecodingOutcome(paragraphs: paragraphs, rejected: rejected, statistics: statistics)
    }

    /// The tokens a paragraph needs room for; `Int.max` when the sum does not fit in an `Int`.
    private func reservation(of job: DecodingJob) -> Int {
        let (sum, overflowed) = job.promptTokens.count.addingReportingOverflow(max(0, job.outputTokenLimit))
        return overflowed ? .max : sum
    }

    /// The jobs to run, in the order they start. A job allowed no output never runs.
    private func orderedQueue(_ jobs: [DecodingJob]) -> [Int] {
        let queue = jobs.indices.filter { jobs[$0].outputTokenLimit > 0 }
        switch settings.queueOrder {
        case .asGiven:
            return queue
        case .longestFirst:
            return queue.sorted {
                let first = jobs[$0].promptTokens.count
                let second = jobs[$1].promptTokens.count
                return first == second ? $0 < $1 : first > second
            }
        }
    }

    /// Records a taken token and returns whether the paragraph has ended.
    private func take(
        _ choice: TokenChoice, for job: DecodingJob, into paragraph: inout DecodedParagraph
    ) -> Bool {
        paragraph.tokens.append(choice.token)
        paragraph.logProbabilities.append(choice.logProbability)
        paragraph.choices.append(choice)

        if let forced = job.forcedTokens {
            return paragraph.tokens.count >= min(forced.count, job.outputTokenLimit)
        }
        if endTokens.contains(choice.token) {
            paragraph.stopReason = .finished
        } else if paragraph.tokens.count >= job.outputTokenLimit {
            paragraph.stopReason = .limitReached
        } else if settings.repetitionRule.endsInRepetition(paragraph.tokens) {
            paragraph.stopReason = .repeating
        } else {
            return false
        }
        return true
    }
}

extension Duration {
    var seconds: Double {
        let (seconds, attoseconds) = components
        return Double(seconds) + Double(attoseconds) * 1e-18
    }
}
