import Foundation
import Testing

@testable import DocumentTranslation

@Suite struct BytePairTokenizerTests {
    private let tokenizer = try! BytePairTokenizer(data: TinyTokenizer.json())
    private let merged = TinyTokenizer.mergedIDs

    @Test func mergesFollowTheirRankOrder() {
        #expect(tokenizer.encode("abcab") == [merged["abc"]!, merged["ab"]!])
        #expect(tokenizer.encode("cab") == [Int(UInt8(ascii: "c")), merged["ab"]!])
    }

    @Test func aNewPairOfLowerRankIsMergedBeforeTheNextMatchOfTheCurrentOne() throws {
        // As the reference tokenizer does it: after "ab" is formed, "ab" + "a" outranks the second "a" + "b".
        let merges = [("ab", "a"), ("a", "b")]
        let tokenizer = try BytePairTokenizer(data: TinyTokenizer.json(ownMerges: merges))
        let ids = TinyTokenizer.ids(ofOwnMerges: merges)

        #expect(tokenizer.encode("abab") == [ids["aba"]!, Int(UInt8(ascii: "b"))])
    }

    @Test func aLongUnbrokenStringIsMergedQuickly() throws {
        // Every pair of letters is a merge, so random letters need thousands of different merges.
        let letters = Array("abcdefghijklmnopqrstuvwxyzABCDEFGHIJKLMNOPQRSTUVWXYZ")
        let pairs = letters.flatMap { first in letters.map { (String(first), String($0)) } }
        let tokenizer = try BytePairTokenizer(data: TinyTokenizer.json(ownMerges: pairs))
        var state: UInt64 = 1
        let text = String(
            (0..<20_000).map { _ in
                state = state &* 6_364_136_223_846_793_005 &+ 1
                return letters[Int(state >> 33) % letters.count]
            })

        var ids: [Int] = []
        let duration = ContinuousClock().measure { ids = tokenizer.encode(text) }

        #expect(tokenizer.decode(ids) == text)
        #expect(ids.count < 15_000)
        // Far above what this takes (tens of milliseconds) and far below a rescan for every merge.
        #expect(duration < .seconds(2))
    }

    @Test func aLeadingSpaceStaysWithItsWord() {
        #expect(tokenizer.encode("the the") == [merged["the"]!, merged["Ġthe"]!])
    }

    @Test func pretokenizerPiecesAreNeverMerged() {
        // Digits split in groups of at most three, so "ab" and "c" around a digit stay apart.
        #expect(tokenizer.encode("ab1c") == [merged["ab"]!, Int(UInt8(ascii: "1")), Int(UInt8(ascii: "c"))])
    }

    @Test func textOutsideAsciiBecomesItsBytes() {
        #expect(tokenizer.encode("é") == [0xC3, 0xA9])
        #expect(tokenizer.encode("中") == [0xE4, 0xB8, 0xAD])
    }

    @Test func decodingJoinsTheBytesOfSplitCharacters() {
        let text = "Ünïcödé 中文 かな 1234, abc the"

        #expect(tokenizer.decode(tokenizer.encode(text)) == text)
    }

    @Test func anIncompleteCharacterDecodesAsAReplacement() {
        #expect(tokenizer.decode([0xE4, 0xB8]) == "\u{FFFD}")
    }

    @Test(arguments: [
        ([0x61, 0xE4, 0xB8], "a"), ([0xE4, 0xB8], ""), ([0xE4, 0xB8, 0xAD], "中"), ([0x61, 0xC3], "a"),
        ([0xF0, 0x9F, 0x98], ""), ([0xE4, 0x61], "\u{FFFD}a"), ([0x61, 0xB8], "a\u{FFFD}"), ([], ""),
    ])
    func aCharacterCutOffAtTheEndCanBeLeftOut(tokens: [Int], text: String) {
        #expect(tokenizer.decode(tokens, trimmingIncompleteEnd: true) == text)
    }

    @Test(arguments: [
        "https://example.com/thinking", "<answer>ab</answer>", "ab<think>ab", "/think", TinyTokenizer.userToken,
    ])
    func textThatSpellsAnAddedTokenStaysText(_ text: String) {
        let ids = tokenizer.encode(text)

        #expect(ids.allSatisfy { $0 < TinyTokenizer.firstAddedID })
        #expect(tokenizer.decode(ids) == text)
    }

    @Test func onlyTheChatFormatAddsAddedTokens() throws {
        let format = try ChatFormat(modelType: "hunyuan_v1_dense", tokenizer: tokenizer)

        let ids = format.promptTokens(for: "<answer> /think", tokenizer: tokenizer)

        #expect(
            ids.filter { $0 >= TinyTokenizer.firstAddedID }
                == [TinyTokenizer.beginID, TinyTokenizer.userID, TinyTokenizer.assistantID])
    }

    @Test func specialTokensCanBeLeftOutOfDecodedText() {
        let ids = [merged["ab"]!, TinyTokenizer.endID, TinyTokenizer.thinkID]

        #expect(tokenizer.decode(ids) == "ab<think>")
        #expect(tokenizer.id(ofAddedToken: TinyTokenizer.userToken) == TinyTokenizer.userID)
        #expect(tokenizer.id(ofAddedToken: "missing") == nil)
    }

    @Test func aByteWithoutATokenIsDroppedAsTheReferenceTokenizerDoes() throws {
        // The real vocabulary has no token for a carriage return.
        let tokenizer = try BytePairTokenizer(data: TinyTokenizer.json(bytesWithoutToken: [13]))

        #expect(tokenizer.encode("a\r\nb") == [Int(UInt8(ascii: "a")), 10, Int(UInt8(ascii: "b"))])
        #expect(tokenizer.encode("\r") == [])
    }

    @Test func charactersNewerThanUnicode15AreGivenBackUnchanged() {
        // Emoji and ideographs from Unicode 15.1 to 17, and code points not yet assigned.
        let text = "see \u{1FAE9} \u{2EBF0}\u{1CC00} \u{323B0} \u{105C0} \u{20C1}\u{1F8D8}."

        #expect(tokenizer.decode(tokenizer.encode(text)) == text)
    }

    @Test func emptyTextHasNoTokens() {
        #expect(tokenizer.encode("") == [])
        #expect(tokenizer.decode([]) == "")
    }

    @Test func layoutsItDoesNotReproduceAreRefused() {
        #expect(throws: UnsupportedTokenizerError.self) {
            try BytePairTokenizer(data: TinyTokenizer.json(normalizers: [["type": "NFC"]]))
        }
        #expect(throws: UnsupportedTokenizerError.self) {
            try BytePairTokenizer(data: TinyTokenizer.json(extraPreTokenizers: [["type": "Whitespace"]]))
        }
    }

    @Test func theChatFormatWrapsTheUserText() throws {
        let format = try ChatFormat(modelType: "hunyuan_v1_dense", tokenizer: tokenizer)

        #expect(
            format.promptTokens(for: "ab", tokenizer: tokenizer)
                == [TinyTokenizer.beginID, TinyTokenizer.userID, merged["ab"]!, TinyTokenizer.assistantID])
    }

    @Test func theLargerModelsChatFormatIsKnownByItsTokens() throws {
        let tokenizer = try BytePairTokenizer(
            data: TinyTokenizer.json(ownAddedTokens: TinyTokenizer.largerModelTokens))
        let format = try ChatFormat(modelType: "hunyuan_v1_dense", tokenizer: tokenizer)

        #expect(
            format.promptTokens(for: "ab", tokenizer: tokenizer)
                == [TinyTokenizer.beginID, merged["ab"]!, TinyTokenizer.userID])
    }

    @Test func aTokenizerWithTheTokensOfNoKnownFormatIsRefused() throws {
        let incomplete = Array(TinyTokenizer.largerModelTokens.prefix(1))
        let tokenizer = try BytePairTokenizer(data: TinyTokenizer.json(ownAddedTokens: incomplete))

        #expect(throws: EngineNotAvailableError.self) {
            try ChatFormat(modelType: "hunyuan_v1_dense", tokenizer: tokenizer)
        }
    }

    @Test(arguments: [(true, [900]), (false, [98, 97])])
    func aWholeWordOfTheVocabularyIsOneTokenIfTheFileAsksForIt(wholeWords: Bool, ids: [Int]) throws {
        let tokenizer = try BytePairTokenizer(
            data: TinyTokenizer.json(words: ["ba": 900], takesWholeWords: wholeWords))

        #expect(tokenizer.encode("ba") == ids)
        #expect(tokenizer.encode("bab") == [98, merged["ab"]!])
        #expect(tokenizer.decode(tokenizer.encode("ba ba")) == "ba ba")
    }

    @Test func aModelWithoutAKnownChatFormatIsRefused() {
        #expect(throws: EngineNotAvailableError.self) {
            try ChatFormat(modelType: "qwen3", tokenizer: tokenizer)
        }
    }
}
