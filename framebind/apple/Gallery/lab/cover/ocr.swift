// Reads the words in pictures with Apple's Vision: `ocr <file>...` prints one JSON line for each file,
// {"file": ..., "words": [[text, x, y, w, h], ...]}, boxes in shares of the picture from its top left.
// A lab tool for a Mac (`swiftc -O ocr.swift`), used by read-cover.py.
import Foundation
import ImageIO
import Vision

for path in CommandLine.arguments.dropFirst() {
    guard let source = CGImageSourceCreateWithURL(URL(fileURLWithPath: path) as CFURL, nil),
        let image = CGImageSourceCreateImageAtIndex(source, 0, nil)
    else {
        fputs("not a picture: \(path)\n", stderr)
        exit(1)
    }
    let request = VNRecognizeTextRequest()
    request.recognitionLevel = .accurate
    request.usesLanguageCorrection = false
    do { try VNImageRequestHandler(cgImage: image).perform([request]) } catch {
        fputs("not read: \(path): \(error)\n", stderr)
        exit(1)
    }
    let words: [[Any]] = (request.results ?? []).compactMap { found in
        guard let best = found.topCandidates(1).first else { return nil }
        let box = found.boundingBox
        return [best.string, box.minX, 1 - box.maxY, box.width, box.height]
    }
    let line: [String: Any] = ["file": (path as NSString).lastPathComponent, "words": words]
    let data = try JSONSerialization.data(withJSONObject: line, options: [.sortedKeys])
    print(String(decoding: data, as: UTF8.self))
}
