/// Decides how many waiting paragraphs may start now. A paragraph reserves its prompt tokens plus its
/// output limit, and the cache holds one row per running paragraph, each as wide as the longest.
struct AdmissionScheduler {
    var paragraphsAtOnce: Int
    var maximumHeldTokens: Int

    /// Paragraphs are admitted in queue order. A paragraph alone is always admitted; requests that
    /// could not be held even alone are rejected before decoding.
    func admissionCount(activeReservations: [Int], queuedReservations: some Sequence<Int>) -> Int {
        var rows = activeReservations.count
        var widest = activeReservations.max() ?? 0
        var count = 0
        for reservation in queuedReservations {
            guard rows < paragraphsAtOnce else { break }
            let width = max(widest, reservation)
            if rows > 0, (rows + 1) * width > maximumHeldTokens { break }
            widest = width
            rows += 1
            count += 1
        }
        return count
    }
}
