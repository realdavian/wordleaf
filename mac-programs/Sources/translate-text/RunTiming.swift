import Darwin
import Foundation
import DocumentTranslation

/// What one run of a batch took.
struct RunTiming {
    var statistics: DecodingStatistics
    var totalSeconds: Double
    var peakMLXBytes: Int
    var peakProcessBytes: Int

    var readTokensPerSecond: Double {
        statistics.readSeconds > 0 ? Double(statistics.readTokens) / statistics.readSeconds : 0
    }

    var writeTokensPerSecond: Double {
        statistics.writeSeconds > 0 ? Double(statistics.stepOutputTokens) / statistics.writeSeconds : 0
    }

    var rowsPerStep: Double {
        statistics.steps > 0 ? Double(statistics.stepOutputTokens) / Double(statistics.steps) : 0
    }

    var summary: String {
        let s = statistics
        return """
            read \(s.readTokens) of \(s.promptTokens) prompt tokens in \(fixed(s.readSeconds)) s = \
            \(Int(readTokensPerSecond.rounded())) tok/s
            wrote \(s.stepOutputTokens) of \(s.outputTokens) tokens in \(fixed(s.writeSeconds)) s of steps = \
            \(Int(writeTokensPerSecond.rounded())) tok/s (\(s.steps) steps, \(fixed(rowsPerStep)) places busy)
            peak memory \(gigabytes(peakMLXBytes)) GB MLX, \(gigabytes(peakProcessBytes)) GB process
            total \(fixed(totalSeconds)) s
            """
    }

    private func fixed(_ value: Double) -> String {
        String(format: "%.2f", value)
    }

    private func gigabytes(_ bytes: Int) -> String {
        String(format: "%.2f", Double(bytes) / 1e9)
    }

    /// The largest physical footprint the process has had, as macOS counts it.
    static func peakProcessFootprint() -> Int {
        var info = rusage_info_v4()
        let status = withUnsafeMutablePointer(to: &info) { pointer in
            pointer.withMemoryRebound(to: rusage_info_t?.self, capacity: 1) {
                proc_pid_rusage(getpid(), RUSAGE_INFO_V4, $0)
            }
        }
        return status == 0 ? Int(info.ri_lifetime_max_phys_footprint) : 0
    }
}
