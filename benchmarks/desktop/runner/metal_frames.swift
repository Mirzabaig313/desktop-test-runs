// Draws 40 frames a second with Metal for three seconds, for the test that counts frames.
import AppKit
import Metal
import QuartzCore

func say(_ mark: String) {
    print(mark)
    fflush(stdout)
}

let application = NSApplication.shared
application.setActivationPolicy(.regular)
let window = NSWindow(
    contentRect: NSRect(x: 100, y: 100, width: 400, height: 300), styleMask: [.titled],
    backing: .buffered, defer: false)
let layer = CAMetalLayer()
layer.device = MTLCreateSystemDefaultDevice()
layer.drawableSize = CGSize(width: 400, height: 300)
let view = NSView(frame: window.contentView!.bounds)
view.layer = layer
view.wantsLayer = true
window.contentView = view
window.makeKeyAndOrderFront(nil)
let queue = layer.device!.makeCommandQueue()!

func draw(_ shade: Double) {
    guard let drawable = layer.nextDrawable(), let buffer = queue.makeCommandBuffer() else { return }
    let pass = MTLRenderPassDescriptor()
    pass.colorAttachments[0].texture = drawable.texture
    pass.colorAttachments[0].loadAction = .clear
    pass.colorAttachments[0].clearColor = MTLClearColor(red: shade, green: 0, blue: 0, alpha: 1)
    buffer.makeRenderCommandEncoder(descriptor: pass)!.endEncoding()
    buffer.present(drawable)
    buffer.commit()
}

var frame = 0
DispatchQueue.main.asyncAfter(deadline: .now() + 0.5) {
    draw(0)
    say("first-frame")
}
DispatchQueue.main.asyncAfter(deadline: .now() + 1) {
    say("begin")
    Timer.scheduledTimer(withTimeInterval: 1.0 / 40, repeats: true) { timer in
        frame += 1
        draw(Double(frame % 40) / 40)
        guard frame == 120 else { return }
        timer.invalidate()
        DispatchQueue.main.asyncAfter(deadline: .now() + 0.05) { say("end") }
        DispatchQueue.main.asyncAfter(deadline: .now() + 1) { exit(0) }
    }
}
application.run()
