// Use PDFKit to inspect the saved file independently of the renderer.
import PDFKit

func check(_ ok: Bool, _ reason: String) {
    if !ok {
        FileHandle.standardError.write(Data((reason + "\n").utf8))
        exit(1)
    }
}

let url = URL(fileURLWithPath: CommandLine.arguments[1])
guard let document = PDFDocument(url: url) else { exit(1) }
// Inspect the exported structure directly. PDFKit's plain string does not
// expose every ActualText replacement, especially for ligatures and emoji.
func taggedLines(_ document: PDFDocument) -> [String] {
    var root: CGPDFDictionaryRef?
    var body: CGPDFDictionaryRef?
    var list: CGPDFArrayRef?
    guard let file = document.documentRef, let catalog = file.catalog,
          CGPDFDictionaryGetDictionary(catalog, "StructTreeRoot", &root),
          CGPDFDictionaryGetDictionary(root!, "K", &body),
          CGPDFDictionaryGetArray(body!, "K", &list), let list = list else { return [] }
    var result: [String] = []
    for i in 0..<CGPDFArrayGetCount(list) {
        var element: CGPDFDictionaryRef?
        var value: CGPDFStringRef?
        guard CGPDFArrayGetDictionary(list, i, &element),
              CGPDFDictionaryGetString(element!, "ActualText", &value),
              let line = CGPDFStringCopyTextString(value!) else { continue }
        result.append(line as String)
    }
    return result
}

if url.lastPathComponent.hasPrefix("pdf-busy-") {
    check(document.pageCount == 120, "Expected 120 pages")
    for page in 0..<document.pageCount {
        let text = document.page(at: page)?.string ?? ""
        for line in [page * 60 + 1, (page + 1) * 60] {
            check(text.contains(String(format: "%04d", line)), "Missing row \(line) on page \(page + 1)")
        }
        check(!text.contains("Edited after export"), "Document edit leaked into export")
    }
    print("PASS 120 pages with the expected first and last rows and no subsequent edits")
    exit(0)
}
// Core Text includes an explicit ActualText element for every row. The FLTK
// printer emits positioned glyphs. Require an explicit switch for its separate
// extraction test, so losing a tag in a Core Text file still fails the check.
if CommandLine.arguments.dropFirst(2).contains("--fltk") {
    let rows: [String]
    switch url.lastPathComponent {
    case let name where name.hasPrefix("pdf-folded-"):
        rows = ["# First", "Café", "## Nested", "東京", "# Last", "Final line", "Page 1 of 1"]
    case let name where name.hasPrefix("pdf-selection-"):
        rows = ["Selected passage", "Café 한국어 東京", "नमस्ते କି தமிழ்", "Page 1 of 1"]
    default:
        check(false, "Unknown FLTK selection fixture")
        exit(1)
    }
    check(document.pageCount == 1, "Expected one FLTK selection page")
    // PDF readers can coalesce spaces when reconstructing positioned text.
    let actual = (document.string ?? "").split(whereSeparator: { $0.isNewline }).map {
        $0.split(whereSeparator: { $0.isWhitespace }).joined(separator: " ")
    }
    check(actual == rows, "Unexpected FLTK selection rows or footer")
    print("PASS FLTK selected text and footer in order with no extra rows")
    exit(0)
}
if url.lastPathComponent.hasPrefix("pdf-folded-") {
    check(document.pageCount == 1, "Expected one folded selection page")
    check(taggedLines(document) == ["# First", "Café", "## Nested", "東京", "# Last", "Final line", "Page 1 of 1"],
          "The PDF lost hidden text or included a subsequent edit")
    print("PASS all six original lines, including nested and trailing folds")
    exit(0)
}
if url.lastPathComponent.hasPrefix("pdf-selection-") {
    check(document.pageCount == 1, "Expected one selection page")
    let text = document.string ?? ""
    check(text.contains("Selected passage") && !text.contains("Exclude") && !text.contains("after export"),
          "Exported text outside the selection")
    check(taggedLines(document) == ["Selected passage", "Café   한국어   東京", "नमस्ते   କି   தமிழ்", "Page 1 of 1"],
          "Select-only export included unexpected content in its structure")
    print("PASS selection only, three exact tagged rows, no later edits or adjacent content")
    exit(0)
}
if url.lastPathComponent == "export.pdf" {
    let tags = taggedLines(document)
    for line in ["नमस्ते   କି   தமிழ்   क्ष", "עברית   العربية   English", "👩🏽‍💻  🇮🇳", "Page 1 of 2", "Page 2 of 2"] {
        check(tags.contains(line), "Missing original text tag for \(line)")
    }
    print("PASS Tamil, Indic, Arabic, Hebrew and emoji preserved in the tagged structure")
}
check(document.pageCount == 2, "Expected two pages")
var contents = ""
for number in 1...2 {
    guard let page = document.page(at: number - 1),
          let text = page.string,
          let selection = page.selection(for: NSRange(location: 0, length: page.numberOfCharacters))
    else { exit(1) }
    let paper = page.bounds(for: .mediaBox)
    check(paper.width == 595 && paper.height == 842, "Wrong page size")
    check(paper.insetBy(dx: 10, dy: 10).contains(selection.bounds(for: page)),
          "Text reaches a page edge")
    check(text.contains("Page \(number) of 2"), "Incorrect footer on page \(number)")
    contents += text + "\n"
}

let rows = contents.split(separator: "\n").filter { $0.contains("Entry-") }
check(rows.count == 68, "Missing or repeated lines")
for (offset, line) in rows.enumerated() {
    check(line.contains(String(format: "Entry-%02d", offset+1)) && line.contains("427.50"),
          "Out of order or incomplete shipment line \(offset+1)")
}
check(contents.contains("End of document"), "Last line missing")
check(contents.filter { $0 == "W" }.count == 180, "Truncated wide Latin run")
check(contents.filter { $0 == "東" }.count == 44 && contents.filter { $0 == "京" }.count == 44,
      "Truncated Japanese run")
for sample in ["Café", "한국어", "नमस्ते", "עברית", "କି"] {
    check(contents.contains(sample), "Missing \(sample)")
}
print("PASS two A4 pages, both footers, safe margins, 68 ordered rows, long runs and final line")
for sample in ["தமிழ்", "👩🏽‍💻", "العربية"] where !contents.contains(sample) {
    print("Check visual glyphs separately. PDFKit did not extract \(sample) verbatim.")
}
