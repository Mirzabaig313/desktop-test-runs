import ActivityKit

/// The activity's data, compiled into the app and into the widget extension.
struct ProbeAttributes: ActivityAttributes {
  struct ContentState: Codable, Hashable {
    /// Counts the updates: every surface shows it, so a test sees which update is on screen.
    var step: Int
  }

  var name: String
}
