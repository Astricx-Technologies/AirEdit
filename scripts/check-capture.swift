// swift scripts/check-capture.swift /path/to/desktop-qa-binary /path/to/fixture
// Briefly brings two disposable test windows to the front. No event injection.
import AppKit

guard CommandLine.arguments.count == 3 else { exit(2) }
let app = NSApplication.shared
let previous = NSWorkspace.shared.frontmostApplication
let root = FileManager.default.temporaryDirectory.appendingPathComponent(UUID().uuidString)
try FileManager.default.createDirectory(at: root, withIntermediateDirectories: false)
let test = Process()
test.executableURL = URL(fileURLWithPath: CommandLine.arguments[1])
test.arguments = ["--visual-qa", "scratch-return", "white", CommandLine.arguments[2],
                  root.appendingPathComponent("client.ppm").path]
var env = ProcessInfo.processInfo.environment
env["AIREDIT_STATE_DIR"] = root.appendingPathComponent("state").path
env["AIREDIT_CAPTURE_PEER"] = String(getpid())
env.removeValue(forKey: "AIREDIT_QA_BACKGROUND")
test.environment = env
app.setActivationPolicy(.regular)
let peer = NSWindow(contentRect: NSRect(x: 0, y: 0, width: 340, height: 100),
                    styleMask: [.titled], backing: .buffered, defer: false)
peer.title = "AirEdit focus check"
peer.center()
let label = NSTextField(labelWithString: "Testing Quick Capture…")
label.frame.origin = NSPoint(x: 30, y: 40)
peer.contentView?.addSubview(label)
func finish(_ status: Int32) -> Never {
    if app.isActive { previous?.activate(options: []) }
    try? FileManager.default.removeItem(at: root)
    exit(status)
}
DispatchQueue.main.async {
    peer.makeKeyAndOrderFront(nil)
    test.terminationHandler = { child in
        DispatchQueue.main.async {
            finish(child.terminationStatus == 0 && app.isActive ? 0 : 1)
        }
    }
    do { try test.run() } catch { print(error); finish(1) }
    DispatchQueue.main.asyncAfter(deadline: .now() + 20) {
        if test.isRunning { test.terminate() }
    }
}
app.run()
