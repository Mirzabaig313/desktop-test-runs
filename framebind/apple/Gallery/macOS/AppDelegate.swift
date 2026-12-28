final class AppDelegate: HostApp {}

/// A Mac app without a nib needs an entry that makes its delegate.
@main
enum GalleryMain {
    @MainActor
    static func main() {
        HostApp.run(AppDelegate())
    }
}
