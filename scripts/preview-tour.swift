// Run from the project root after generating both native capture suites.
// swift scripts/preview-tour.swift <directory with input and appearance> <new .mp4 path>
import AppKit
import AVFoundation
import CoreText

func require(_ ok: Bool, _ failure: String) {
    guard ok else {
        FileHandle.standardError.write(Data((failure + "\n").utf8))
        exit(1)
    }
}

require(CommandLine.arguments.count == 3, "Expected the QA root and a new output file")
let root = URL(fileURLWithPath: CommandLine.arguments[1], isDirectory: true)
let output = URL(fileURLWithPath: CommandLine.arguments[2])
require(!FileManager.default.fileExists(atPath: output.path), "Choose a new output file")
let scenes: [(String, String, String)] = [
    ("input/editor-white.png", "Editing", "Find matches in the current file"),
    ("appearance/workspace-white.png", "Navigation", "Browse project files beside the editor"),
    ("appearance/quick-white.png", "Navigation", "Jump to a file with Quick Open"),
    ("appearance/everywhere-white.png", "Navigation", "Search across files, tabs and tools"),
    ("input/folding-white.png", "Editing", "Collapse a block in the line-number gutter"),
    ("input/multi-move-white.png", "Editing", "Select text on several lines at once"),
    ("input/split-white.png", "Editing", "Keep two documents in view"),
    ("appearance/find-files-white.png", "Search", "Review matches grouped by file"),
    ("appearance/replace-files-white.png", "Search", "Preview changes before replacing text"),
    ("appearance/edit-results-white.png", "Search", "Edit matching lines together"),
    ("appearance/timeline-blocks-white.png", "Undo", "Choose individual changes to restore"),
    ("input/compare-prices-white.png", "Compare", "Copy a change in either direction"),
    ("input/code-review-slate.png", "Compare", "Review large source files side by side"),
    ("input/code-unified-slate.png", "Compare", "Follow both versions in a single view"),
    ("appearance/history-slate.png", "Git", "Browse commits and inspect a patch"),
    ("appearance/git-hunks-slate.png", "Git", "Review individual changes before staging"),
    ("appearance/live-log-slate.png", "Logs", "Follow new lines in a running log"),
    ("input/page-find-slate.png", "Logs", "Find one of a million matches in a 129 MiB file"),
    ("input/hex-slate.png", "Data", "Inspect file bytes in the read-only hex viewer"),
    ("appearance/json-tree-slate.png", "Data", "Navigate nested JSON values"),
    ("appearance/table-range-white.png", "Data", "Select a range of cells in a spreadsheet"),
    ("appearance/paste-special-white.png", "Data", "Choose a local transformation in Paste Special"),
    ("input/disk-conflict-white.png", "Recovery", "Review changes made outside the editor"),
    ("appearance/private-white.png", "Privacy", "Keep a private draft out of session recovery"),
    ("appearance/keyboard-shortcuts-white.png", "Settings", "Customize keyboard shortcuts"),
    ("appearance/settings-white.png", "Settings", "Choose your theme and typeface"),
]

let width = 2360, height = 1600, hold = 4
let colorSpace = CGColorSpace(name: CGColorSpace.sRGB)!
func loadImage(_ url: URL) -> CGImage {
    guard let source = CGImageSourceCreateWithURL(url as CFURL, nil),
          let image = CGImageSourceCreateImageAtIndex(source, 0, nil) else {
        require(false, "Cannot load \(url.lastPathComponent)")
        fatalError()
    }
    return image
}

let icon = loadImage(URL(fileURLWithPath: "assets/app-icon/airedit-128.png"))
let movie = try AVAssetWriter(outputURL: output, fileType: .mp4)
let video = AVAssetWriterInput(mediaType: .video, outputSettings: [
    AVVideoCodecKey: AVVideoCodecType.h264,
    AVVideoWidthKey: width,
    AVVideoHeightKey: height,
    AVVideoCompressionPropertiesKey: [
        AVVideoAverageBitRateKey: 8_000_000,
        AVVideoMaxKeyFrameIntervalKey: 4,
        AVVideoExpectedSourceFrameRateKey: 1,
        AVVideoAllowFrameReorderingKey: false
    ]
])
let adapter = AVAssetWriterInputPixelBufferAdaptor(assetWriterInput: video,
    sourcePixelBufferAttributes: [
        kCVPixelBufferPixelFormatTypeKey as String: kCVPixelFormatType_32BGRA,
        kCVPixelBufferWidthKey as String: width,
        kCVPixelBufferHeightKey as String: height,
        kCVPixelBufferCGImageCompatibilityKey as String: true,
        kCVPixelBufferCGBitmapContextCompatibilityKey as String: true
    ])
movie.add(video)
movie.shouldOptimizeForNetworkUse = true
require(movie.startWriting(), movie.error?.localizedDescription ?? "Encoder unavailable")
movie.startSession(atSourceTime: .zero)
func stamp(_ seconds: Int) -> CMTime { CMTime(value: CMTimeValue(seconds), timescale: 1) }

func drawFrame(_ buffer: CVPixelBuffer, _ index: Int) {
    let (file, chapter, caption) = scenes[index]
    let capture = loadImage(root.appendingPathComponent(file))
    require(capture.width == width && capture.height == height - 120,
            "Expected a native 1180 × 740 pt capture at 2× for \(file)")
    require(CVPixelBufferLockBaseAddress(buffer, []) == kCVReturnSuccess, "Cannot lock pixel buffer")
    defer { CVPixelBufferUnlockBaseAddress(buffer, []) }
    let info = CGBitmapInfo.byteOrder32Little.rawValue | CGImageAlphaInfo.premultipliedFirst.rawValue
    let ctx = CGContext(data: CVPixelBufferGetBaseAddress(buffer), width: width, height: height,
                        bitsPerComponent: 8, bytesPerRow: CVPixelBufferGetBytesPerRow(buffer),
                        space: colorSpace, bitmapInfo: info)!
    ctx.setFillColor(CGColor(srgbRed: 0.055, green: 0.07, blue: 0.115, alpha: 1))
    ctx.fill(CGRect(x: 0, y: 1480, width: width, height: 120))
    ctx.draw(capture, in: CGRect(x: 0, y: 0, width: width, height: 1480))
    ctx.draw(icon, in: CGRect(x: 28, y: 1500, width: 80, height: 80))
    func type(_ title: String, _ x: CGFloat, _ size: CGFloat, _ weight: NSFont.Weight,
              _ color: NSColor, limit: CGFloat) {
        let text = NSAttributedString(string: title, attributes: [
            .font: NSFont.systemFont(ofSize: size, weight: weight), .foregroundColor: color
        ])
        let line = CTLineCreateWithAttributedString(text)
        require(CTLineGetTypographicBounds(line, nil, nil, nil) < limit, "Caption too long")
        ctx.textPosition = CGPoint(x: x, y: 1540 - size * 0.35)
        CTLineDraw(line, ctx)
    }
    let accent = NSColor(srgbRed: 0.60, green: 0.76, blue: 1, alpha: 1)
    type("AirEdit", 128, 45, .bold, .white, limit: 187)
    type(chapter, 365, 35, .semibold, accent, limit: 234)
    type(caption, 622, 40, .medium, .white, limit: 1490)
    type(String(format: "%02d / %02d", index+1, scenes.count), 2175, 32, .medium, accent, limit: 171)
    ctx.setFillColor(accent.cgColor)
    ctx.fill(CGRect(x: 0, y: 1480, width: width * (index+1) / scenes.count, height: 4))
}

for i in scenes.indices {
    autoreleasepool {
        var next: CVPixelBuffer?
        require(CVPixelBufferPoolCreatePixelBuffer(nil, adapter.pixelBufferPool!, &next) == kCVReturnSuccess,
                "Cannot allocate the frame")
        let pixels = next!
        drawFrame(pixels, i)
        for second in 0..<hold {
            let deadline = ProcessInfo.processInfo.systemUptime + 10
            while !video.isReadyForMoreMediaData {
                require(movie.status == .writing && ProcessInfo.processInfo.systemUptime < deadline,
                        movie.error?.localizedDescription ?? "Video encoder stalled")
                Thread.sleep(forTimeInterval: 0.005)
            }
            require(adapter.append(pixels, withPresentationTime: stamp(i * hold + second)),
                    movie.error?.localizedDescription ?? "Frame rejected")
        }
    }
}
video.markAsFinished()
movie.endSession(atSourceTime: stamp(scenes.count * hold))
let done = DispatchSemaphore(value: 0)
movie.finishWriting { done.signal() }
require(done.wait(timeout: .now()+30) == .success && movie.status == .completed,
        movie.error?.localizedDescription ?? "Cannot finish movie")
print("\(scenes.count) views · \(scenes.count * hold) seconds · \(output.lastPathComponent)")
