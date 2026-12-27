// Check the optional bundled face directly, without registering a system font.
// The Python verifier supplies an operator sample and expected glyphs per row.
import CoreText
import Foundation

func fail(_ message: String) -> Never {
    FileHandle.standardError.write(Data((message + "\n").utf8))
    exit(1)
}

let file = URL(fileURLWithPath: CommandLine.arguments[1])
guard let provider = CGDataProvider(url: file as CFURL), let face = CGFont(provider) else {
    fail("Cannot open the generated face")
}
let font = CTFontCreateWithGraphicsFont(face, 15, nil, nil)
let style: [NSAttributedString.Key: Any] = [
    NSAttributedString.Key(kCTFontAttributeName as String): font,
    NSAttributedString.Key(kCTKernAttributeName as String): 0
]
var count = 0
while let row = readLine() {
    autoreleasepool {
        let fields = row.split(separator: "\t")
        guard fields.count == 2 else { fail("Invalid fixture") }
        let text = String(fields[0])
        let expected = fields[1].split(separator: ",").compactMap { CGGlyph($0) }
        let content = NSAttributedString(string: text, attributes: style)
        let line = CTLineCreateWithAttributedString(content as CFAttributedString)
        var actual = [CGGlyph]()
        for run in CTLineGetGlyphRuns(line) as! [CTRun] {
            var glyphs = [CGGlyph](repeating: 0, count: CTRunGetGlyphCount(run))
            CTRunGetGlyphs(run, CFRangeMake(0, 0), &glyphs)
            actual.append(contentsOf: glyphs)
        }
        let width = CTLineGetTypographicBounds(line, nil, nil, nil)
        if actual != expected || abs(width - 9 * Double(text.utf8.count)) > 0.01 {
            fail("CoreText mismatch for \(text), expected \(expected), found \(actual), width \(width)")
        }
        count += 1
    }
}
if count == 0 { fail("No operators checked") }
print("PASS \(count) CoreText glyph runs and advances at 15 pt")
