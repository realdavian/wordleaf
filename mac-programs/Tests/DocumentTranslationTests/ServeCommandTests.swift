import Foundation
import Testing

@testable import translate_text

@Suite struct ServeCommandTests {
    @Test func aBatchIsReadFromOneLine() throws {
        let batch = try Batch(#"{"requests":[{"id":"0","prompt":"a\nb"},{"id":"1","prompt":"c","outputLimit":9}]}"#)

        #expect(batch.requests.map(\.id) == ["0", "1"])
        #expect(batch.requests[0].prompt == "a\nb")
        #expect(batch.requests.map(\.outputLimit) == [nil, 9])
        #expect(throws: (any Error).self) { try Batch("not a batch") }
    }

    @Test func aNoticeSaysOneThing() throws {
        #expect(String(decoding: try JSONEncoder().encode(Notice(ready: true)), as: UTF8.self) == #"{"ready":true}"#)
        #expect(
            String(decoding: try JSONEncoder().encode(Notice(failed: "no")), as: UTF8.self) == #"{"failed":"no"}"#)
    }
}
