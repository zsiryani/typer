import XCTest
@testable import typer

final class ClipboardTextTests: XCTestCase {
    func testRemovesExactlyOneFinalReturn() {
        for lineEnding in ["\r", "\n", "\r\n"] {
            let text = "first\r\nsecond\n" + lineEnding
            XCTAssertEqual(prepareClipboardText(text, removeFinalReturn: true), "first\nsecond\n")
            XCTAssertEqual(prepareClipboardText(text, removeFinalReturn: false), "first\nsecond\n\n")
        }
    }

    func testPreservesTextWithoutFinalReturn() {
        XCTAssertEqual(prepareClipboardText("text\r\n ", removeFinalReturn: true), "text\n ")
    }

    func testRemovingOnlyReturnLeavesEmptyText() {
        XCTAssertEqual(prepareClipboardText("\r\n", removeFinalReturn: true), "")
    }
}
