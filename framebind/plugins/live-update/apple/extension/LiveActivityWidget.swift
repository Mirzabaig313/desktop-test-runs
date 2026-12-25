import ActivityKit
import SwiftUI
import WidgetKit

/// The app's widget extension: the views of its live updates' Live Activity, and nothing else.
@main
struct LiveActivityWidgets: WidgetBundle {
    var body: some Widget {
        LiveActivityWidget()
    }
}

struct LiveActivityWidget: Widget {
    var body: some WidgetConfiguration {
        ActivityConfiguration(for: FramebindLiveUpdateAttributesV1.self) { context in
            LiveLockScreenView(snapshot: LiveSnapshot(context))
        } dynamicIsland: { context in
            let snapshot = LiveSnapshot(context)
            return DynamicIsland {
                DynamicIslandExpandedRegion(.leading) {
                    LiveAppIcon(name: snapshot.appName)
                }
                DynamicIslandExpandedRegion(.trailing) {
                    LiveExpandedCorner(snapshot: snapshot)
                }
                DynamicIslandExpandedRegion(.bottom) {
                    LiveExpandedView(snapshot: snapshot)
                }
            } compactLeading: {
                LiveAppIcon(name: snapshot.name(.compact))
            } compactTrailing: {
                LiveCompactView(snapshot: snapshot)
            } minimal: {
                LiveMinimalView(snapshot: snapshot)
            }
        }
    }
}

extension LiveSnapshot {
    fileprivate init(_ context: ActivityViewContext<FramebindLiveUpdateAttributesV1>) {
        var isStale = false
        // The app starts no activity before iOS 16.2.
        if #available(iOS 16.2, *) { isStale = context.isStale }
        self.init(state: context.state, appName: context.attributes.appName, isStale: isStale)
    }
}
