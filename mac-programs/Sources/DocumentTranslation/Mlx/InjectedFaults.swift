import MLX

/// Deliberate mistakes, so that tests can show that the engine and its checks notice them. None by
/// default, and only code inside this module can ask for one.
struct InjectedFaults: Sendable, Equatable {
    /// This reading of new rows asks MLX for something it cannot compute (1 is the first).
    var failingRead: Int?
    /// The same for this decoding step.
    var failingStep: Int?
    /// A wrong attention mask: rows that share a cache also attend to the padding in front of them.
    var attendsToPadding = false

    /// A value that cannot be computed: MLX fails to allocate the 4 TB it is made from.
    static func impossibleValue() -> MLXArray {
        (MLXArray.zeros([1 << 20, 1 << 20]) + 1).sum()
    }
}
