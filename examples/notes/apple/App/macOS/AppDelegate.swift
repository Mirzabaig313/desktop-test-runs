/// The app's delegate. Add your own code here.
final class AppDelegate: HostApp {}

/// Starts the app. Without a nib, nothing else would create the delegate.
@main
enum AppMain {
    @MainActor
    static func main() {
        HostApp.run(AppDelegate())
    }
}
