import AppKit
import Vision

/// Uses the system selection UI, including crosshairs, drag selection, and Escape to cancel.
/// All recognition stays on the Mac; captured images are deleted after recognition.
final class ScreenTextCopier {
    private(set) var isBusy = false
    private let queue = DispatchQueue(label: "AutoTyper.screenOCR", qos: .userInitiated)

    func copyFromScreen() {
        guard !isBusy else { return }
        isBusy = true
        guard CGPreflightScreenCaptureAccess() else {
            CGRequestScreenCaptureAccess()
            let alert = NSAlert()
            alert.messageText = "Screen Recording Permission Required"
            alert.informativeText = "Allow typer in System Settings → Privacy & Security → Screen Recording (or Screen & System Audio Recording), then restart typer and try again."
            alert.addButton(withTitle: "Open Settings")
            alert.addButton(withTitle: "Cancel")
            NSApp.activate(ignoringOtherApps: true)
            if alert.runModal() == .alertFirstButtonReturn,
               let url = URL(string: "x-apple.systempreferences:com.apple.preference.security?Privacy_ScreenCapture") {
                NSWorkspace.shared.open(url)
            }
            isBusy = false
            return
        }

        // Let the menu close before starting the system capture interface.
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.25) { [self] in
            queue.async { [self] in
                let imageURL = FileManager.default.temporaryDirectory
                    .appendingPathComponent("typer-screen-\(UUID().uuidString).png")
                defer { try? FileManager.default.removeItem(at: imageURL) }
                do {
                    let capture = Process()
                    capture.executableURL = URL(fileURLWithPath: "/usr/sbin/screencapture")
                    capture.arguments = ["-i", "-s", "-x", "-t", "png", imageURL.path]
                    try capture.run()
                    capture.waitUntilExit()
                    // Escape produces no image. Leave the existing clipboard untouched.
                    guard FileManager.default.fileExists(atPath: imageURL.path) else {
                        DispatchQueue.main.async { self.isBusy = false }
                        return
                    }
                    guard capture.terminationStatus == 0 else {
                        throw ScreenTextError.captureFailed
                    }
                    let request = VNRecognizeTextRequest()
                    request.recognitionLevel = .accurate
                    request.usesLanguageCorrection = true
                    if #available(macOS 13.0, *) {
                        request.automaticallyDetectsLanguage = true
                    }
                    try VNImageRequestHandler(url: imageURL).perform([request])
                    let text = recognizedScreenText(request.results ?? [])
                    DispatchQueue.main.async {
                        self.isBusy = false
                        guard !text.isEmpty else {
                            self.showMessage("No Text Found", "Try selecting a larger or clearer area. Your clipboard has not changed.")
                            return
                        }
                        NSPasteboard.general.clearContents()
                        if !NSPasteboard.general.setString(text, forType: .string) {
                            self.showMessage("Could Not Copy Text", "The clipboard could not be updated. Please try again.")
                        }
                    }
                } catch {
                    DispatchQueue.main.async {
                        self.isBusy = false
                        self.showMessage("Could Not Copy from Screen", error.localizedDescription)
                    }
                }
            }
        }
    }

    private func showMessage(_ title: String, _ detail: String) {
        let alert = NSAlert()
        alert.messageText = title
        alert.informativeText = detail
        NSApp.activate(ignoringOtherApps: true)
        alert.runModal()
    }
}

private enum ScreenTextError: LocalizedError {
    case captureFailed

    var errorDescription: String? {
        "Screen capture failed. Check Screen Recording permission in System Settings and try again."
    }
}

/// Vision returns observations in reading order. Keep its line breaks for pasting.
func recognizedScreenText(_ observations: [VNRecognizedTextObservation]) -> String {
    observations.compactMap { $0.topCandidates(1).first?.string }
        .joined(separator: "\n")
        .trimmingCharacters(in: .whitespacesAndNewlines)
}
