// Writes the text of a PDF to stdout, each page followed by a form feed. Usage: pdftext FILE.pdf
import Foundation
import PDFKit

guard CommandLine.arguments.count == 2,
  let document = PDFDocument(url: URL(fileURLWithPath: CommandLine.arguments[1])), !document.isLocked
else {
  FileHandle.standardError.write(Data("usage: pdftext FILE.pdf (readable, without a password)\n".utf8))
  exit(1)
}
let pages = (0..<document.pageCount).map { (document.page(at: $0)?.string ?? "") + "\n\u{0C}" }
FileHandle.standardOutput.write(Data(pages.joined().utf8))
