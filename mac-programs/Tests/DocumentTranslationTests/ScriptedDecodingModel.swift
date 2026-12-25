@testable import DocumentTranslation

/// A decoding model that writes scripted tokens. A job is recognised by the first token of its
/// prompt; the script of that job lists the tokens it writes, one per step.
final class ScriptedDecodingModel: IDecodingModel {
    struct Script {
        var tokens: [Int]
        var logProbability: Float = -0.25
    }

    static let endToken = 0

    let scripts: [Int: Script]
    private(set) var preparedPrefixes: [[Int]] = []
    private(set) var addedRows: [RowRequest] = []
    /// Prompt keys of the rows after every change of rows.
    private(set) var rowHistory: [[Int]] = []
    private(set) var stepCount = 0
    private(set) var largestRowCount = 0
    /// The calls in order: "rows", "start" and "finish".
    private(set) var calls: [String] = []
    /// Set when rows that stay were changed while a started step was still unread.
    private(set) var rowsChangedWithUnreadSteps = false
    /// Set when a step was started on anything but the latest step still unread.
    private(set) var startedFromTheWrongStep = false
    private var unreadSteps: [Int] = []
    var unreadStepCount: Int { unreadSteps.count }
    /// Called before each step, for tests that cancel part way.
    var beforeStep: ((Int) -> Void)?

    private var rows: [(key: Int, written: Int, forced: [Int]?)] = []

    init(_ scripts: [Int: Script]) {
        self.scripts = scripts
    }

    func preparePrefix(_ tokens: [Int]) throws -> Int {
        preparedPrefixes.append(tokens)
        return preparedPrefixes.count - 1
    }

    func updateRows(removing: [Int], adding: [RowRequest]) throws -> [TokenChoice] {
        calls.append("rows")
        if !unreadSteps.isEmpty { rowsChangedWithUnreadSteps = true }
        let sources = arrangeRows(rowCount: rows.count, removing: removing, addingCount: adding.count)
        var newRows: [(key: Int, written: Int, forced: [Int]?)] = []
        var choices = [TokenChoice?](repeating: nil, count: adding.count)
        for source in sources {
            switch source {
            case .kept(let index):
                newRows.append(rows[index])
            case .added(let index):
                var row = (key: adding[index].promptTokens[0], written: 0, forced: adding[index].forcedTokens)
                choices[index] = choose(&row)
                newRows.append(row)
            }
        }
        rows = newRows
        addedRows += adding
        largestRowCount = max(largestRowCount, rows.count)
        rowHistory.append(rows.map(\.key))
        return choices.compactMap { $0 }
    }

    func startStep(following unread: Int?) throws -> Int {
        calls.append("start")
        if unread != unreadSteps.last { startedFromTheWrongStep = true }
        beforeStep?(stepCount)
        stepCount += 1
        unreadSteps.append(stepCount)
        return stepCount
    }

    func finishStep(_ step: Int) throws -> [TokenChoice] {
        calls.append("finish")
        if step != unreadSteps.first { startedFromTheWrongStep = true }
        unreadSteps.removeAll { $0 == step }
        return rows.indices.map { choose(&rows[$0]) }
    }

    private func choose(_ row: inout (key: Int, written: Int, forced: [Int]?)) -> TokenChoice {
        let script = scripts[row.key] ?? Script(tokens: [])
        let scripted = row.written < script.tokens.count ? script.tokens[row.written] : Self.endToken
        let token = row.forced.map { $0[min(row.written, $0.count - 1)] } ?? scripted
        row.written += 1
        return TokenChoice(token: token, logProbability: script.logProbability)
    }
}
