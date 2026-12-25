import ArgumentParser
import Foundation
import MLX
import DocumentTranslation

struct TranslateCommand: AsyncParsableCommand {
    static let configuration = CommandConfiguration(
        commandName: "run",
        abstract: "Translate JSON lines and report timing on standard error.")

    @OptionGroup var model: ModelOption
    @OptionGroup var decoding: DecodingOptions

    @Option(help: "Input file of JSON lines. Default: standard input.")
    var input: String?

    @Option(help: "Output file of JSON lines. Default: standard output.")
    var output: String?

    @Option(help: "Output limit for lines that give none.")
    var defaultOutputLimit = 512

    @Option(help: "Run the batch this many times and report each run.")
    var benchmark: Int?

    @Option(help: "Idle seconds before each benchmark run (the fanless Mac needs about 90).")
    var restSeconds = 0.0

    func run() async throws {
        let text = try input.map { try String(contentsOfFile: $0, encoding: .utf8) } ?? readStandardInput()
        let lines = try InputLine.parse(text, defaultOutputLimit: defaultOutputLimit)
        let engine = try MlxTranslationEngine(modelFolder: model.requiredFolder(), settings: decoding.settings)

        let clock = ContinuousClock()
        let loadStart = clock.now
        try await engine.load()
        let loadSeconds = seconds(since: loadStart, clock: clock)
        printToError(String(format: "load %.2f s", loadSeconds))

        let runs = max(1, benchmark ?? 1)
        var timings: [RunTiming] = []
        for run in 1...runs {
            if restSeconds > 0 {
                printToError("resting \(Int(restSeconds)) s")
                try await Task.sleep(for: .seconds(restSeconds))
            }
            GPU.resetPeakMemory()
            let start = clock.now
            let (results, statistics) = try await engine.translateMeasured(lines.map(\.request))
            let timing = RunTiming(
                statistics: statistics, totalSeconds: seconds(since: start, clock: clock),
                peakMLXBytes: Memory.peakMemory, peakProcessBytes: RunTiming.peakProcessFootprint())
            timings.append(timing)
            if benchmark != nil {
                printToError("run \(run) of \(runs)")
            }
            printToError(timing.summary)
            if run == 1 {
                try write(zip(lines, results).map { try OutputLine(id: $0.id, result: $1).encoded() })
            }
        }
        if benchmark != nil {
            printToError("run  read tok/s  write tok/s  total s  MLX GB")
            for (index, timing) in timings.enumerated() {
                printToError(
                    String(
                        format: "%3d  %10.0f  %11.0f  %7.2f  %6.2f", index + 1, timing.readTokensPerSecond,
                        timing.writeTokensPerSecond, timing.totalSeconds, Double(timing.peakMLXBytes) / 1e9))
            }
        }
    }

    private func write(_ lines: [String]) throws {
        let text = lines.map { $0 + "\n" }.joined()
        if let output {
            // Not atomic, so that a device such as /dev/null can be named.
            try text.write(toFile: output, atomically: false, encoding: .utf8)
        } else {
            FileHandle.standardOutput.write(Data(text.utf8))
        }
    }

    private func readStandardInput() throws -> String {
        String(decoding: try FileHandle.standardInput.readToEnd() ?? Data(), as: UTF8.self)
    }

    private func seconds(since start: ContinuousClock.Instant, clock: ContinuousClock) -> Double {
        let (seconds, attoseconds) = (clock.now - start).components
        return Double(seconds) + Double(attoseconds) * 1e-18
    }
}
