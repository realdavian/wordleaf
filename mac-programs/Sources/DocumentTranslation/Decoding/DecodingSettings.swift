/// How the local engine runs a batch.
public struct DecodingSettings: Sendable, Equatable {
    public enum QueueOrder: Sendable, Equatable {
        case longestFirst
        case asGiven
    }

    /// Most paragraphs decoded side by side.
    public var paragraphsAtOnce = 32
    /// Most tokens whose keys and values may be held: the shared prompt starts, plus paragraphs running
    /// times the longest prompt plus output limit among them. One token takes about 64 KiB with
    /// Hy-MT3-1.8B.
    ///
    /// The cache takes more memory than this, because its columns are not counted one by one. Every
    /// running paragraph has all of the cache's columns, and there can be up to 510 more of them than the
    /// longest paragraph needs: they are added 256 at a time, and those no paragraph uses any more are
    /// dropped once there are 256. With 32 paragraphs running that is up to about 1 GB on top. For a
    /// moment, while rows are read or rearranged, parts of the cache also exist twice. Measured with
    /// Hy-MT3-1.8B and paragraphs of up to about 1,000 tokens (prompt and output) on a 64 GB Mac, the
    /// whole process peaked at 4.3 GB for 32 of them, and at 5.1 GB for 96, where places are refilled.
    public var maximumHeldTokens = 32_768
    /// Divides the scores of tokens already in the prompt or output. `nil` switches it off.
    public var repetitionPenalty: Float?
    /// Read the start that prompts have in common only once.
    public var sharesPromptStart = true
    /// Shorter common starts are not worth reading separately.
    public var minimumSharedTokens = 8
    /// Most prompt tokens run through the model in one pass.
    public var readTokensPerPass = 4_096
    /// New paragraphs are read in groups of this many, of similar length, to spend less on padding.
    public var readGroupSize = 8
    /// Start each step before the one before it has been read. A finished paragraph's place is then
    /// refilled one step later, and more places are refilled together, which reads faster.
    public var startsStepsAhead = true
    /// Most bytes of freed GPU buffers MLX keeps for reuse; `nil` leaves MLX's own limit, which holds
    /// gigabytes more and is no faster. MLX has one limit for the whole process.
    public var bufferCacheLimit: Int? = 512 << 20
    public var queueOrder = QueueOrder.longestFirst
    public var repetitionRule = RepetitionDetector()

    public init() {}
}
