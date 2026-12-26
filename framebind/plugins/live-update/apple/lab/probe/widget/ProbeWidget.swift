import ActivityKit
import SwiftUI
import WidgetKit

/// Each surface has a word of its own ("Lock", "Island", "chip"), so a text found in the home
/// screen's element tree says which of them is on screen.
struct ProbeWidget: Widget {
  var body: some WidgetConfiguration {
    ActivityConfiguration(for: ProbeAttributes.self) { context in
      VStack(alignment: .leading, spacing: 8) {
        Text("Lock step \(context.state.step)").font(.headline)
        ProgressView(value: Double(context.state.step), total: 4)
      }
      .padding()
    } dynamicIsland: { context in
      DynamicIsland {
        DynamicIslandExpandedRegion(.center) {
          Text("Island step \(context.state.step)")
        }
      } compactLeading: {
        Image(systemName: "hammer")
      } compactTrailing: {
        Text("chip \(context.state.step)")
      } minimal: {
        Text("\(context.state.step)")
      }
    }
  }
}

@main
struct ProbeWidgets: WidgetBundle {
  var body: some Widget {
    ProbeWidget()
  }
}
