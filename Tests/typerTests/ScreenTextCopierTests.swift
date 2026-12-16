import AppKit
import Vision
import XCTest
@testable import typer

final class ScreenTextCopierTests: XCTestCase {
    func testNoObservationsProduceEmptyText() {
        XCTAssertEqual(recognizedScreenText([]), "")
    }

    func testRecognizesTextFromAnImage() throws {
        let observations = try recognizeImage(text: "COPY FROM SCREEN")
        XCTAssertEqual(recognizedScreenText(observations), "COPY FROM SCREEN")
        // Joining separate recognized observations must preserve line breaks.
        XCTAssertEqual(recognizedScreenText(observations + observations),
                       "COPY FROM SCREEN\nCOPY FROM SCREEN")
    }

    func testBlankImageHasNoText() throws {
        XCTAssertEqual(try recognizedScreenText(recognizeImage(text: "")), "")
    }

    private func recognizeImage(text: String) throws -> [VNRecognizedTextObservation] {
        let image = NSImage(size: NSSize(width: 800, height: 160), flipped: false) { rect in
            NSColor.white.setFill()
            rect.fill()
            (text as NSString).draw(at: NSPoint(x: 30, y: 55), withAttributes: [
                .font: NSFont.systemFont(ofSize: 44),
                .foregroundColor: NSColor.black
            ])
            return true
        }
        let cgImage = try XCTUnwrap(image.cgImage(forProposedRect: nil, context: nil, hints: nil))
        let request = VNRecognizeTextRequest()
        request.recognitionLevel = .accurate
        request.recognitionLanguages = ["en-US"]
        try VNImageRequestHandler(cgImage: cgImage).perform([request])
        return request.results ?? []
    }
}
