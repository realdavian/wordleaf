import Foundation

/// A very small byte-level BPE tokenizer in the `tokenizer.json` layout of the real model.
enum TinyTokenizer {
    static let beginToken = "<｜hy_begin▁of▁sentence｜>"
    static let userToken = "<｜hy_User｜>"
    static let assistantToken = "<｜hy_Assistant｜>"
    static let endToken = "<｜hy_place▁holder▁no▁2｜>"

    /// The GPT-2 table that writes each byte as a printable character.
    static let byteCharacters: [Character] = {
        var printable = Array(33...126) + Array(161...172) + Array(174...255)
        var scalars = [Int: Int]()
        for byte in printable { scalars[byte] = byte }
        var extra = 0
        for byte in 0..<256 where scalars[byte] == nil {
            scalars[byte] = 256 + extra
            extra += 1
        }
        printable = []
        return (0..<256).map { Character(Unicode.Scalar(scalars[$0]!)!) }
    }()

    /// Ids 0-255 are single bytes; 256 onwards are the merges; added tokens follow.
    static let merges: [(String, String)] = [("a", "b"), ("ab", "c"), ("t", "h"), ("th", "e"), ("Ġ", "the")]

    static var mergedIDs: [String: Int] {
        var ids: [String: Int] = [:]
        for (index, pair) in merges.enumerated() {
            ids[pair.0 + pair.1] = 256 + index
        }
        return ids
    }

    static func ids(ofOwnMerges merges: [(String, String)]) -> [String: Int] {
        Dictionary(uniqueKeysWithValues: merges.enumerated().map { ($1.0 + $1.1, 1_000 + $0) })
    }

    static let firstAddedID = 256 + 5
    static let beginID = firstAddedID
    static let userID = firstAddedID + 1
    static let assistantID = firstAddedID + 2
    static let endID = firstAddedID + 3
    static let thinkID = firstAddedID + 4
    static let vocabularySize = firstAddedID + 7

    /// The special tokens of the 7B model, which has a tokenizer of its own.
    static let largerModelTokens: [(Int, String, Bool)] = [
        (beginID, "<|startoftext|>", true), (userID, "<|extra_0|>", true), (endID, "<|eos|>", true),
    ]

    /// - Parameters:
    ///   - ownMerges: merges to use instead of ``merges``, in rank order; their ids start at 1000.
    ///   - ownAddedTokens: added tokens to use instead of those of the 1.8B model.
    ///   - words: further entries of the vocabulary that no merge leads to.
    ///   - takesWholeWords: a piece of text that is in the vocabulary is one token, whatever the merges say.
    static func json(
        normalizers: [Any] = [], extraPreTokenizers: [[String: Any]] = [], bytesWithoutToken: Set<Int> = [],
        ownMerges: [(String, String)]? = nil, ownAddedTokens: [(Int, String, Bool)]? = nil,
        words: [String: Int] = [:], takesWholeWords: Bool = false
    ) throws -> Data {
        var vocabulary: [String: Int] = [:]
        for byte in 0..<256 where !bytesWithoutToken.contains(byte) {
            vocabulary[String(byteCharacters[byte])] = byte
        }
        for (token, id) in ownMerges.map(ids(ofOwnMerges:)) ?? mergedIDs {
            vocabulary[token] = id
        }
        vocabulary.merge(words) { _, new in new }
        let added: [(Int, String, Bool)] = [
            (beginID, beginToken, true), (userID, userToken, true), (assistantID, assistantToken, true),
            (endID, endToken, true), (thinkID, "<think>", false),
            (thinkID + 1, "/think", false), (thinkID + 2, "<answer>", false),
        ]
        let split: (String) -> [String: Any] = { pattern in
            ["type": "Split", "pattern": ["Regex": pattern], "behavior": "Isolated", "invert": false]
        }
        let document: [String: Any] = [
            "added_tokens": (ownAddedTokens ?? added).map { ["id": $0.0, "content": $0.1, "special": $0.2] as [String: Any] },
            "normalizer": ["type": "Sequence", "normalizers": normalizers],
            "pre_tokenizer": [
                "type": "Sequence",
                "pretokenizers": [
                    split(#"\p{N}{1,3}"#),
                    split("[一-龥\u{3040}-ゟ゠-ヿ]+"),
                    split(
                        ##"[!"\#$%&'()*+,\-./:;<=>?@\[\\\]^_`{|}~][A-Za-z]+|[^\r\n\p{L}\p{P}\p{S}]?[\p{L}\p{M}]+| ?[\p{P}\p{S}]+[\r\n]*|\s*[\r\n]+|\s+(?!\S)|\s+"##
                    ),
                ] + extraPreTokenizers + [["type": "ByteLevel", "add_prefix_space": false, "use_regex": false]],
            ],
            "model": [
                "type": "BPE", "vocab": vocabulary, "merges": (ownMerges ?? merges).map { [$0.0, $0.1] },
                "ignore_merges": takesWholeWords,
            ] as [String: Any],
        ]
        return try JSONSerialization.data(withJSONObject: document)
    }
}
