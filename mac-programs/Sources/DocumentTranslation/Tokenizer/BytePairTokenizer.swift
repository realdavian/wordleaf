import Foundation

/// The tokenizer file uses something this tokenizer does not reproduce exactly.
struct UnsupportedTokenizerError: Error, CustomStringConvertible {
    var description: String
}

/// A byte-level byte-pair tokenizer read from a `tokenizer.json`, as used by Hy-MT3: split text on the
/// file's regular expressions, then merge byte pairs by rank. Added tokens are never matched in text.
struct BytePairTokenizer: Sendable {
    private struct AddedToken: Sendable {
        var id: Int
        var content: String
        var isSpecial: Bool
    }

    /// Token id for the bytes of each entry of the vocabulary.
    private let ids: [[UInt8]: Int]
    private let bytes: [Int: [UInt8]]
    /// Rank and resulting id for a pair of ids, keyed by ``pairKey(_:_:)``.
    private let merges: [UInt64: (rank: Int, id: Int)]
    /// The token of each single byte; a few bytes have none.
    private let byteIDs: [Int?]
    private let addedByContent: [String: AddedToken]
    private let addedByID: [Int: AddedToken]
    private let splits: [NSRegularExpression]
    /// A piece of text that is in the vocabulary becomes its token without any merging. The file calls it
    /// `ignore_merges`; Hy-MT3-7B sets it.
    private let takesWholeWords: Bool

    init(contentsOf url: URL) throws {
        try self.init(data: Data(contentsOf: url))
    }

    init(data: Data) throws {
        guard let file = try JSONSerialization.jsonObject(with: data) as? [String: Any],
            let model = file["model"] as? [String: Any], model["type"] as? String == "BPE",
            let vocabulary = model["vocab"] as? [String: Int],
            let mergeList = model["merges"] as? [Any]
        else { throw UnsupportedTokenizerError(description: "expected a byte-pair (BPE) tokenizer.json") }

        takesWholeWords = model["ignore_merges"] as? Bool ?? false
        try Self.requireNoNormalizer(file["normalizer"])
        splits = try Self.splitPatterns(file["pre_tokenizer"])

        var byteOfCharacter: [Unicode.Scalar: UInt8] = [:]
        for (byte, scalar) in Self.byteScalars.enumerated() {
            byteOfCharacter[scalar] = UInt8(byte)
        }
        func byteSequence(_ text: String) throws -> [UInt8] {
            try text.unicodeScalars.map { scalar in
                guard let byte = byteOfCharacter[scalar] else {
                    throw UnsupportedTokenizerError(description: "vocabulary entry outside the byte table")
                }
                return byte
            }
        }

        var ids: [[UInt8]: Int] = [:]
        var bytes: [Int: [UInt8]] = [:]
        for (token, id) in vocabulary {
            let sequence = try byteSequence(token)
            ids[sequence] = id
            bytes[id] = sequence
        }
        self.ids = ids
        self.bytes = bytes
        byteIDs = (0..<256).map { ids[[UInt8($0)]] }

        var merges: [UInt64: (rank: Int, id: Int)] = [:]
        for (rank, entry) in mergeList.enumerated() {
            let parts = (entry as? [String]) ?? (entry as? String)?.components(separatedBy: " ")
            guard let parts, parts.count == 2 else {
                throw UnsupportedTokenizerError(description: "unreadable merge")
            }
            let first = try byteSequence(parts[0])
            let second = try byteSequence(parts[1])
            if let firstID = ids[first], let secondID = ids[second], let id = ids[first + second] {
                merges[Self.pairKey(firstID, secondID)] = (rank, id)
            }
        }
        self.merges = merges

        var added: [AddedToken] = []
        for entry in file["added_tokens"] as? [[String: Any]] ?? [] {
            guard let id = entry["id"] as? Int, let content = entry["content"] as? String else { continue }
            if ["single_word", "lstrip", "rstrip", "normalized"].contains(where: { entry[$0] as? Bool == true }) {
                throw UnsupportedTokenizerError(description: "added token with matching options")
            }
            added.append(AddedToken(id: id, content: content, isSpecial: entry["special"] as? Bool ?? false))
        }
        addedByContent = Dictionary(added.map { ($0.content, $0) }, uniquingKeysWith: { first, _ in first })
        addedByID = Dictionary(added.map { ($0.id, $0) }, uniquingKeysWith: { first, _ in first })
    }

    func id(ofAddedToken content: String) -> Int? {
        addedByContent[content]?.id
    }

    /// Token ids for text from a document. No added token is matched, marked special or not, so text that
    /// spells one (`<answer>`, `/think`) stays text. Only the chat format adds them, by id.
    func encode(_ text: String) -> [Int] {
        guard !text.isEmpty else { return [] }
        var pieces = [text as NSString]
        for pattern in splits {
            pieces = pieces.flatMap { Self.split($0, by: pattern) }
        }
        return pieces.flatMap { piece in
            let bytes = Array((piece as String).utf8)
            if takesWholeWords, let id = ids[bytes] { return [id] }
            return merge(bytes)
        }
    }

    /// Text for tokens. Special tokens are left out; a character cut in half becomes U+FFFD, unless it is
    /// the last one and `trimmingIncompleteEnd` asks to leave it out.
    func decode(_ tokens: [Int], trimmingIncompleteEnd: Bool = false) -> String {
        var data: [UInt8] = []
        for token in tokens {
            if let added = addedByID[token] {
                if !added.isSpecial { data += added.content.utf8 }
            } else if let sequence = bytes[token] {
                data += sequence
            }
        }
        if trimmingIncompleteEnd {
            data.removeLast(Self.incompleteEndLength(data))
        }
        return String(decoding: data, as: UTF8.self)
    }

    /// The number of bytes at the end that begin a UTF-8 character without finishing it.
    private static func incompleteEndLength(_ bytes: [UInt8]) -> Int {
        // The lead byte is at most three back: a character is at most four bytes.
        for length in 1...3 where length <= bytes.count {
            let byte = bytes[bytes.count - length]
            if byte & 0xC0 == 0x80 { continue }
            let needed = byte >= 0xF0 ? 4 : byte >= 0xE0 ? 3 : byte >= 0xC0 ? 2 : 1
            return length < needed ? length : 0
        }
        return 0
    }

    /// Splits into the matches and the text between them, keeping both.
    private static func split(_ text: NSString, by pattern: NSRegularExpression) -> [NSString] {
        var pieces: [NSString] = []
        var end = 0
        for match in pattern.matches(in: text as String, range: NSRange(location: 0, length: text.length)) {
            if match.range.location > end {
                pieces.append(text.substring(with: NSRange(location: end, length: match.range.location - end)) as NSString)
            }
            if match.range.length > 0 {
                pieces.append(text.substring(with: match.range) as NSString)
            }
            end = match.range.location + match.range.length
        }
        if end < text.length {
            pieces.append(text.substring(from: end) as NSString)
        }
        return pieces
    }

    /// Merges the lowest-ranked adjacent pair until no pair is in the merge list: the leftmost first
    /// where the same pair occurs more than once, which is the reference tokenizer library's order.
    private func merge(_ piece: [UInt8]) -> [Int] {
        // A byte without a token is left out, which is what the reference tokenizer library does.
        var symbols = piece.compactMap { byteIDs[Int($0)] }
        let count = symbols.count
        guard count > 1 else { return symbols }

        // The symbols form a linked list. One merged into its left neighbour is unlinked and set to -1.
        var previous = Array(-1..<count - 1)
        var next = Array(1...count)
        var queue = MergeQueue()
        func offer(_ position: Int) {
            let neighbour = next[position]
            guard neighbour < count,
                let merge = merges[Self.pairKey(symbols[position], symbols[neighbour])]
            else { return }
            queue.push(
                MergeQueue.Pair(
                    rank: merge.rank, position: position, left: symbols[position],
                    right: symbols[neighbour], result: merge.id))
        }
        for position in 0..<count {
            offer(position)
        }

        while let pair = queue.pop() {
            let neighbour = next[pair.position]
            // Out of date if either symbol has been merged since the pair was offered.
            guard symbols[pair.position] == pair.left, neighbour < count, symbols[neighbour] == pair.right
            else { continue }
            symbols[pair.position] = pair.result
            symbols[neighbour] = -1
            next[pair.position] = next[neighbour]
            if next[neighbour] < count { previous[next[neighbour]] = pair.position }
            if previous[pair.position] >= 0 { offer(previous[pair.position]) }
            offer(pair.position)
        }
        return symbols.filter { $0 >= 0 }
    }

    private static func pairKey(_ first: Int, _ second: Int) -> UInt64 {
        UInt64(first) << 32 | UInt64(second)
    }

    /// The GPT-2 table that writes each byte as a printable character.
    private static let byteScalars: [Unicode.Scalar] = {
        var extra = 256
        return (0..<256).map { byte in
            let isPrintable = (33...126).contains(byte) || (161...172).contains(byte) || (174...255).contains(byte)
            if isPrintable { return Unicode.Scalar(UInt8(byte)) }
            defer { extra += 1 }
            return Unicode.Scalar(extra)!
        }
    }()

    private static func requireNoNormalizer(_ value: Any?) throws {
        guard let normalizer = value as? [String: Any] else { return }
        if normalizer["type"] as? String == "Sequence", (normalizer["normalizers"] as? [Any])?.isEmpty == true {
            return
        }
        throw UnsupportedTokenizerError(description: "text normalizers are not supported")
    }

    private static func splitPatterns(_ value: Any?) throws -> [NSRegularExpression] {
        let unsupported = UnsupportedTokenizerError(
            description: "expected isolated regular-expression splits followed by ByteLevel")
        guard let sequence = value as? [String: Any], sequence["type"] as? String == "Sequence",
            var steps = sequence["pretokenizers"] as? [[String: Any]], let last = steps.popLast(),
            last["type"] as? String == "ByteLevel", last["add_prefix_space"] as? Bool == false,
            last["use_regex"] as? Bool == false
        else { throw unsupported }

        return try steps.map { step in
            guard step["type"] as? String == "Split", step["behavior"] as? String == "Isolated",
                step["invert"] as? Bool == false,
                let pattern = (step["pattern"] as? [String: Any])?["Regex"] as? String
            else { throw unsupported }
            // `\s` means Unicode White_Space to the original tokenizer library.
            let translated = pattern
                .replacingOccurrences(of: #"\s"#, with: #"\p{White_Space}"#)
                .replacingOccurrences(of: #"\S"#, with: #"\P{White_Space}"#)
            return try NSRegularExpression(pattern: translated)
        }
    }
}
