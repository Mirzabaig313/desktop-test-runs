import SwiftUI

#if os(iOS)
import UIKit
#endif

// The pieces the pages share. Every colour, font and shape is the system's: system colours,
// text styles, the system's button styles, `Form` and `List`. The twin keeps no token of the
// gallery's here. The same files build for Mac Catalyst (iOS) and as a macOS app; what only one
// of the two has is under `#if os(iOS)`.

#if os(iOS)
/// Whether the app shows the tab form: on every idiom but the Mac's, since the gallery shows its
/// tab bar on every device. The Catalyst build runs in the Mac idiom (`UIDeviceFamily` 6) and keeps
/// the split view; an iPhone and an iPad show the tabs.
@MainActor
func usesTabBar() -> Bool {
    UIDevice.current.userInterfaceIdiom != .mac
}
#else
@MainActor
func usesTabBar() -> Bool { false }
#endif

extension View {
    /// What a name field asks of the keyboard: words capitalised. Only an iPhone or iPad has a
    /// software keyboard and the modifier.
    @ViewBuilder
    func wordsCapitalised() -> some View {
        #if os(iOS)
        textInputAutocapitalization(.words)
        #else
        self
        #endif
    }

    /// What an email field asks of the keyboard: the email layout and no capitals.
    @ViewBuilder
    func emailKeyboard() -> some View {
        #if os(iOS)
        keyboardType(.emailAddress).textInputAutocapitalization(.never)
        #else
        self
        #endif
    }

    /// The system's large title, which scrolls up into the bar; a Mac window has no navigation
    /// bar title style.
    @ViewBuilder
    func largeTitle() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.large)
        #else
        self
        #endif
    }

    /// The system's own inline title; a Mac window has no navigation bar title style.
    @ViewBuilder
    func inlineTitle() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.inline)
        #else
        self
        #endif
    }
}

/// How strongly a button stands out, as the gallery's `ButtonVariant`.
enum ButtonVariant {
    case filled
    case tonal
    case plain
}

/// A button in the system's style for its variant: Filled is `.borderedProminent`, Tonal
/// `.bordered` and Plain `.borderless`, the system's text button. This is the one place that
/// maps a variant to a style.
struct AppButton: View {
    let title: String
    var variant = ButtonVariant.filled
    let action: () -> Void

    @ViewBuilder
    var body: some View {
        let button = Button(title, action: action)
        switch variant {
        case .filled: button.buttonStyle(.borderedProminent)
        case .tonal: button.buttonStyle(.bordered)
        case .plain: button.buttonStyle(.borderless)
        }
    }
}

/// A section's title (Headline) with a short Caption status on the right, one line. The
/// strings are the gallery's card headers, so the system's upper-casing of a header is off.
struct SectionTitle: View {
    let title: String
    let status: String

    var body: some View {
        HStack(spacing: 8) {
            Text(title).font(.headline).foregroundStyle(.primary)
            Spacer(minLength: 0)
            Text(status).font(.caption).lineLimit(1)
        }
        .textCase(nil)
    }
}

/// The gallery's footer line under every page: Caption, secondary, one line, hidden from
/// accessibility. It always shows the placeholder; only the gallery's footer is fed statistics.
struct Footer: View {
    var body: some View {
        Text(GalleryStrings.footerPlaceholder)
            .font(.caption)
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .padding(.horizontal)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            // The footer sits over the end of a scrolling page, so it needs a bar's own backdrop.
            .background(.bar)
            .accessibilityHidden(true)
    }
}

/// The neutral avatar: the initials in a circle of the system's fourth fill, or of the accent
/// colour with white initials while selected. Composed: SwiftUI has no avatar view. Its 40
/// points are the Glass look's `avatar_size` on the iPhone, one of the twin's two sizes set by
/// hand.
struct Avatar: View {
    let initials: String
    let selected: Bool

    var body: some View {
        Text(initials)
            .font(.subheadline.weight(.semibold))
            .foregroundStyle(selected ? Color.white : Color.primary)
            .frame(width: 40, height: 40)
            .background(Circle().fill(selected ? AnyShapeStyle(.tint) : AnyShapeStyle(.quaternary)))
            .accessibilityHidden(true)
    }
}

/// A filter chip: a capsule button, prominent while chosen, with an SF Symbol before its title
/// when it has one. Composed from the system's button styles: SwiftUI has no chip.
struct Chip: View {
    let title: String
    var symbol: String?
    let chosen: Bool
    let action: () -> Void

    var body: some View {
        capsule(styled(Button(action: action) { label }))
            .accessibilityAddTraits(chosen ? .isSelected : [])
    }

    @ViewBuilder
    private var label: some View {
        if let symbol {
            Label(title, systemImage: symbol)
        } else {
            Text(title)
        }
    }

    @ViewBuilder
    private func styled(_ button: some View) -> some View {
        if chosen {
            button.buttonStyle(.borderedProminent)
        } else {
            button.buttonStyle(.bordered)
        }
    }

    /// The capsule shape where the system has it for a button (macOS 14; iOS 15).
    @ViewBuilder
    private func capsule(_ button: some View) -> some View {
        if #available(macOS 14, *) {
            button.buttonBorderShape(.capsule)
        } else {
            button
        }
    }
}
