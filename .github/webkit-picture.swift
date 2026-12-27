// Takes a picture of a page with macOS's own WebKit, the engine of Safari, without the screen.
// Usage: webkit-picture URL PICTURE.png
import AppKit
import WebKit

let url = URL(string: CommandLine.arguments[1])!
let file = URL(fileURLWithPath: CommandLine.arguments[2])
let app = NSApplication.shared
app.setActivationPolicy(.accessory)
let frame = NSRect(x: 0, y: 0, width: 1024, height: 700)
let view = WKWebView(frame: frame)
let window = NSWindow(contentRect: frame, styleMask: [.titled], backing: .buffered, defer: false)
window.contentView = view
window.orderFrontRegardless()
view.load(URLRequest(url: url))

DispatchQueue.main.asyncAfter(deadline: .now() + 6) {
    view.evaluateJavaScript("document.title + ': ' + document.querySelector('svg').childElementCount + ' parts, ' + document.visibilityState") { value, error in
        print(value ?? error ?? "no answer")
        view.takeSnapshot(with: nil) { image, error in
            guard let data = image?.tiffRepresentation, let png = NSBitmapImageRep(data: data)?.representation(using: .png, properties: [:]) else {
                print("no picture: \(String(describing: error))")
                exit(1)
            }
            try! png.write(to: file)
            exit(0)
        }
    }
}
DispatchQueue.main.asyncAfter(deadline: .now() + 25) {
    print("no answer from WebKit")
    exit(1)
}
app.run()
