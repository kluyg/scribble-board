import Foundation
import Testing
@testable import BoardCore

/// The examples that the board's tests use too.
private func vectors() throws -> [String: Any] {
    var file = URL(fileURLWithPath: #filePath)
    for _ in 0..<5 { file.deleteLastPathComponent() }
    let data = try Data(contentsOf: file.appendingPathComponent("protocol/vectors.json"))
    return try #require(try JSONSerialization.jsonObject(with: data) as? [String: Any])
}

private func version(_ value: Any?) throws -> Version? {
    guard var fields = value as? [String: Any] else { return nil }
    (fields["id"], fields["created"]) = ("1", 1)
    let note = try JSONDecoder().decode(Note.self, from: JSONSerialization.data(withJSONObject: fields))
    return Version(note: note, picture: fields["picture"] as? String)
}

@Test func mergesAsAgreed() throws {
    let cases = try #require(try vectors()["merge"] as? [[String: Any]])
    #expect(cases.count > 10)
    for example in cases {
        let here = try #require(try version(example["local"])), there = try #require(try version(example["remote"]))
        let result = try merge(base: version(example["base"]), here: here, there: there)
        #expect(try result == version(example["result"]), "\(example["name"] ?? "")")
    }
}

@Test func readsTheCode() throws {
    let example = try #require(try vectors()["pairing"] as? [String: String])
    let pairing = try #require(Pairing(link: example["link"]!))
    #expect(pairing.relay.absoluteString == example["relay"])
    #expect(pairing.key.base64URL == example["key"])
    let key = example["key"]!
    for wrong in [
        "", "https://relay.example", "scribbleboard://join",
        "scribbleboard://join?relay=http%3A%2F%2Frelay.example&key=\(key)",
        "scribbleboard://join?relay=https%3A%2F%2Frelay.example&key=\(key.dropLast(4))",
        "other://join?relay=https%3A%2F%2Frelay.example&key=\(key)",
    ] {
        #expect(Pairing(link: wrong) == nil, "\(wrong)")
    }
}

#if canImport(CryptoKit)
@Test func encryptsAsAgreed() throws {
    let all = try vectors()
    let pairing = try #require(all["pairing"] as? [String: String]), sealed = try #require(all["sealed"] as? [String: Any])
    let seal = BoardSeal(try #require(Pairing(link: pairing["link"]!)))
    #expect(seal.token == pairing["token"])
    let id = sealed["id"] as! String, data = sealed["data"] as! String
    let opened = try JSONSerialization.jsonObject(with: seal.open(data, id: id)) as? NSDictionary
    #expect(opened == sealed["opened"] as? NSDictionary)
    #expect(throws: (any Error).self) { try seal.open(data, id: "1") }
    #expect(throws: (any Error).self) { try seal.open("?", id: id) }
    #expect(try seal.open(seal.seal(Data("milk".utf8), id: "a"), id: "a") == Data("milk".utf8))
}
#endif
