import SwiftUI

#if canImport(UIKit)
    import UIKit
#endif

/// One Live Activity as the views see it.
struct LiveSnapshot: Sendable {
    let state: FramebindLiveUpdateAttributesV1.ContentState
    let appName: String
    let isStale: Bool

    func content(_ place: LivePlace) -> LiveViewContent {
        LiveViewContent(place, state, appName: appName, isStale: isStale)
    }

    func name(_ place: LivePlace) -> String {
        LiveViewContent.name(of: place, state, appName: appName, isStale: isStale)
    }
}

/// The Lock Screen's view.
///
/// The system cuts a Live Activity off at 160 points. A title, two lines of text and a bar fit in that
/// up to the type size each large view stops at; the open Dynamic Island has its corners above them.
struct LiveLockScreenView: View {
    let snapshot: LiveSnapshot

    var body: some View {
        let content = snapshot.content(.lockScreen)
        VStack(alignment: .leading, spacing: 6) {
            HStack(alignment: .firstTextBaseline, spacing: 8) {
                LiveTitle(title: content.title)
                Spacer(minLength: 0)
                LiveCorner(content: content)
            }
            LiveDetails(content: content)
        }
        .foregroundStyle(snapshot.isStale ? .secondary : .primary)
        .padding(16)
        .dynamicTypeSize(...DynamicTypeSize.accessibility1)
    }
}

/// The part of the open Dynamic Island under the camera: everything but what is in its corners.
struct LiveExpandedView: View {
    let snapshot: LiveSnapshot

    var body: some View {
        let content = snapshot.content(.expanded)
        VStack(alignment: .leading, spacing: 6) {
            LiveTitle(title: content.title)
            LiveDetails(content: content)
        }
        .foregroundStyle(snapshot.isStale ? .secondary : .primary)
        .frame(maxWidth: .infinity, alignment: .leading)
        .padding(.horizontal, 4)
        .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }
}

/// The end corner of the open Dynamic Island.
struct LiveExpandedCorner: View {
    let snapshot: LiveSnapshot

    var body: some View {
        LiveCorner(content: snapshot.content(.expanded))
            .dynamicTypeSize(...DynamicTypeSize.xxxLarge)
    }
}

/// The end of the closed Dynamic Island: the chip text, else the countdown, else the progress.
struct LiveCompactView: View {
    let snapshot: LiveSnapshot

    var body: some View {
        let content = snapshot.content(.compact)
        if let bar = content.bar {
            LiveRing(bar: bar, name: snapshot.name(.compact))
        } else {
            LiveCorner(content: content)
        }
    }
}

/// The smallest view: the progress, else the app's icon.
struct LiveMinimalView: View {
    let snapshot: LiveSnapshot

    var body: some View {
        if let bar = snapshot.content(.minimal).bar {
            LiveRing(bar: bar, name: snapshot.name(.minimal))
        } else {
            LiveAppIcon(name: snapshot.name(.minimal))
        }
    }
}

// MARK: Parts

private struct LiveTitle: View {
    let title: String?

    var body: some View {
        if let title {
            Text(verbatim: title)
                .font(.headline)
                .lineLimit(1)
                .minimumScaleFactor(0.8)
        }
    }
}

/// The text and the bar.
private struct LiveDetails: View {
    let content: LiveViewContent

    var body: some View {
        if let text = content.text {
            Text(verbatim: text)
                .font(.subheadline)
                .foregroundStyle(.secondary)
                .lineLimit(2)
        }
        if let bar = content.bar {
            LiveBarView(bar: bar).padding(.top, 2)
        }
    }
}

/// The chip text and the countdown, side by side where both show.
private struct LiveCorner: View {
    let content: LiveViewContent
    @ScaledMetric(relativeTo: .subheadline) private var countdownWidth = 62

    var body: some View {
        HStack(alignment: .firstTextBaseline, spacing: 6) {
            if let chipText = content.chipText {
                Text(verbatim: chipText).minimumScaleFactor(0.7)
            }
            if let end = content.countdownEnd {
                // The system counts, also while the app is suspended. A countdown is a day at most,
                // and the start is before the end whatever the time is now. The text takes all the
                // width it can get, so it is given one.
                Text(timerInterval: end.addingTimeInterval(-86_400)...end, countsDown: true)
                    .monospacedDigit()
                    .multilineTextAlignment(.trailing)
                    .frame(maxWidth: countdownWidth, alignment: .trailing)
                    .minimumScaleFactor(0.7)
            }
        }
        .font(.subheadline.weight(.semibold))
        .lineLimit(1)
    }
}

/// The bar. Its parts are drawn whole and faint, then as far as the progress goes.
struct LiveBarView: View {
    let bar: LiveBar

    var body: some View {
        GeometryReader { place in
            let width = place.size.width
            ZStack(alignment: .leading) {
                ForEach(bar.parts.indices, id: \.self) { index in
                    let part = bar.parts[index]
                    piece(part.start, part.end).fill(part.tint.opacity(0.3))
                    piece(part.start, min(part.end, done)).fill(part.tint)
                }
                ForEach(bar.points.indices, id: \.self) { index in
                    let point = bar.points[index]
                    Circle()
                        .fill(Color(rgba: point.color))
                        // The app cannot know whether the card is light or dark: the outline keeps a
                        // point of the card's own colour in sight.
                        .overlay(Circle().strokeBorder(.primary.opacity(0.6), lineWidth: 1))
                        .frame(width: Self.height + 4, height: Self.height + 4)
                        .position(
                            x: min(max(width * point.at, Self.height), width - Self.height),
                            y: place.size.height / 2)
                }
            }
            // Drawn from left to right, and turned round as a whole for right-to-left text.
            .environment(\.layoutDirection, .leftToRight)
            .flipsForRightToLeftLayoutDirection(true)
        }
        .frame(height: Self.height + 4)
        .accessibilityElement()
        .accessibilityValue(bar.spoken)
        .accessibilityAddTraits(.updatesFrequently)
    }

    private static let height = 6.0

    /// How far the solid part goes. With no known end the bar is faint alone: a Live Activity's view
    /// does not animate.
    private var done: Double { bar.fraction ?? 0 }

    private func piece(_ start: Double, _ end: Double) -> LiveBarPiece {
        LiveBarPiece(start: start, end: end, height: Self.height)
    }
}

/// A part of the bar's length, with a gap before the next.
private struct LiveBarPiece: Shape {
    let start: Double
    let end: Double
    let height: Double

    func path(in bounds: CGRect) -> Path {
        let gap = end < 1 ? 2.0 : 0
        let width = bounds.width * (end - start) - gap
        guard width > 0 else { return Path() }
        let piece = CGRect(
            x: bounds.width * start, y: bounds.midY - height / 2, width: width, height: height)
        return Path(roundedRect: piece, cornerRadius: height / 2)
    }
}

/// The progress as a ring, for the two small views.
private struct LiveRing: View {
    let bar: LiveBar
    let name: String

    var body: some View {
        ZStack {
            Circle().stroke(.primary.opacity(0.3), lineWidth: 3)
            if let fraction = bar.fraction {
                Circle()
                    .trim(from: 0, to: fraction)
                    .stroke(.tint, style: StrokeStyle(lineWidth: 3, lineCap: .round))
                    .rotationEffect(.degrees(-90))
            } else {
                Image(systemName: "ellipsis").font(.caption2.weight(.bold))
            }
        }
        .padding(1.5)
        .frame(width: 20, height: 20)
        .accessibilityElement()
        .accessibilityLabel(Text(verbatim: name))
        .accessibilityValue(bar.spoken)
        .accessibilityAddTraits(.updatesFrequently)
    }
}

/// The app's icon, or a plain sign where it cannot be read.
struct LiveAppIcon: View {
    /// What a screen reader says; the icon itself has no text.
    let name: String

    var body: some View {
        icon
            .frame(width: Self.size, height: Self.size)
            .clipShape(RoundedRectangle(cornerRadius: Self.size * 0.225, style: .continuous))
            .accessibilityElement()
            .accessibilityLabel(Text(verbatim: name))
            .accessibilityAddTraits(.isImage)
    }

    private static let size = 22.0

    @ViewBuilder private var icon: some View {
        #if canImport(UIKit)
            if let image = Self.image {
                Image(uiImage: image).resizable()
            } else {
                sign
            }
        #else
            sign
        #endif
    }

    private var sign: some View {
        Image(systemName: "app.fill").resizable().scaledToFit()
    }

    #if canImport(UIKit)
        /// The icon of the app that holds the extension (`App.app/PlugIns/X.appex`), drawn small:
        /// Apple says that an image larger than its view can stop the Live Activity from starting.
        @MainActor private static let image: UIImage? = {
            let app = Bundle.main.bundleURL.deletingLastPathComponent().deletingLastPathComponent()
            guard let bundle = Bundle(url: app),
                let icons = bundle.object(forInfoDictionaryKey: "CFBundleIcons") as? [String: Any],
                let primary = icons["CFBundlePrimaryIcon"] as? [String: Any],
                let name = (primary["CFBundleIconFiles"] as? [String])?.last,
                let icon = UIImage(named: name, in: bundle, compatibleWith: nil)
            else { return nil }
            let size = CGSize(width: Self.size, height: Self.size)
            return UIGraphicsImageRenderer(size: size).image { _ in
                icon.draw(in: CGRect(origin: .zero, size: size))
            }
        }()
    #endif
}

extension LiveBar {
    /// The progress in words, in the user's language; none when the end is not known.
    fileprivate var spoken: Text {
        fraction.map { Text($0, format: .percent.precision(.fractionLength(0))) } ?? Text(verbatim: "")
    }
}

extension LiveBar.Part {
    fileprivate var tint: Color { color.map(Color.init(rgba:)) ?? .accentColor }
}

extension Color {
    /// 0xRRGGBBAA, sRGB.
    fileprivate init(rgba: UInt32) {
        let part = { (shift: UInt32) in Double((rgba >> shift) & 0xFF) / 255 }
        self.init(.sRGB, red: part(24), green: part(16), blue: part(8), opacity: part(0))
    }
}
