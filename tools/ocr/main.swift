// Reads one PDF path per stdin line and writes one JSON line per document to stdout.
import Foundation
import PDFKit
import Vision

let longestSide: CGFloat = 2200
let nativeTextThreshold = 200

struct Unreadable: Error, CustomStringConvertible { let description: String }

func render(_ page: PDFPage) throws -> CGImage {
  let box = page.bounds(for: .mediaBox)
  let turned = page.rotation % 180 != 0
  let width = turned ? box.height : box.width
  let height = turned ? box.width : box.height
  guard width >= 1, height >= 1 else { throw Unreadable(description: "empty page box") }
  let scale = longestSide / max(width, height)
  let size = CGSize(width: width * scale, height: height * scale)
  guard let context = CGContext(
    data: nil, width: max(1, Int(size.width)), height: max(1, Int(size.height)), bitsPerComponent: 8,
    bytesPerRow: 0, space: CGColorSpaceCreateDeviceGray(), bitmapInfo: 0)
  else { throw Unreadable(description: "cannot create bitmap") }
  context.setFillColor(gray: 1, alpha: 1)
  context.fill(CGRect(origin: .zero, size: size))
  context.scaleBy(x: scale, y: scale)
  page.draw(with: .mediaBox, to: context)
  guard let image = context.makeImage() else { throw Unreadable(description: "cannot render page") }
  return image
}

// Lines keep the order Vision returns them in.
func read(_ page: PDFPage) throws -> [String: Any] {
  if let native = page.string, native.count > nativeTextThreshold {
    return ["text": native, "confidence": 1.0, "native": true]
  }
  let request = VNRecognizeTextRequest()
  request.recognitionLevel = .accurate
  request.recognitionLanguages = ["es-ES"]
  request.usesLanguageCorrection = true
  try VNImageRequestHandler(cgImage: render(page)).perform([request])
  let lines = (request.results ?? []).compactMap { $0.topCandidates(1).first }
  let mean = lines.map { Double($0.confidence) }.reduce(0, +) / Double(max(lines.count, 1))
  return ["text": lines.map { $0.string }.joined(separator: "\n"), "confidence": (mean * 1000).rounded() / 1000]
}

func process(_ path: String) -> [String: Any] {
  do {
    guard let document = PDFDocument(url: URL(fileURLWithPath: path)), !document.isLocked, document.pageCount > 0
    else { throw Unreadable(description: "unreadable PDF") }
    var pages: [[String: Any]] = []
    for index in 0..<document.pageCount {
      try autoreleasepool {
        guard let page = document.page(at: index) else { throw Unreadable(description: "missing page \(index + 1)") }
        pages.append(try read(page))
      }
    }
    return ["path": path, "pages": pages]
  } catch {
    return ["path": path, "error": "\(error)"]
  }
}

// This runs for hours next to interactive work: it always gives way, and stays off the fast cores unless the caller
// saw the machine idle.
setpriority(PRIO_PROCESS, 0, 10)
if ProcessInfo.processInfo.environment["OCR_IDLE_MACHINE"] == nil {
  pthread_set_qos_class_self_np(QOS_CLASS_UTILITY, 0)
}

while let path = readLine() {
  if path.isEmpty { continue }
  autoreleasepool {
    guard var line = try? JSONSerialization.data(withJSONObject: process(path), options: [.withoutEscapingSlashes])
    else { return }
    line.append(0x0A)
    FileHandle.standardOutput.write(line)
  }
}
