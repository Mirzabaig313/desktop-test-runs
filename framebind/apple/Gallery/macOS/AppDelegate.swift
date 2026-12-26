/// The gallery's Mac app delegate: the shared host delegate, with nothing of its own.
final class AppDelegate: HostApp {}

/// The program's entry. A Mac app made in code has no nib to name its delegate, so this makes the
/// delegate and starts the event loop.
@main
enum GalleryMain {
    @MainActor
    static func main() {
        HostApp.run(AppDelegate())
    }
}
