import SwiftUI

#if os(iOS)
import UIKit
#endif

// System colors, text styles and controls only: none of the gallery's tokens, on purpose.

#if os(iOS)
@MainActor
func usesTabBar() -> Bool {
    UIDevice.current.userInterfaceIdiom != .mac
}
#else
@MainActor
func usesTabBar() -> Bool { false }
#endif

extension View {
    @ViewBuilder
    func wordsCapitalised() -> some View {
        #if os(iOS)
        textInputAutocapitalization(.words)
        #else
        self
        #endif
    }

    @ViewBuilder
    func emailKeyboard() -> some View {
        #if os(iOS)
        keyboardType(.emailAddress).textInputAutocapitalization(.never)
        #else
        self
        #endif
    }

    @ViewBuilder
    func largeTitle() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.large)
        #else
        self
        #endif
    }

    @ViewBuilder
    func inlineTitle() -> some View {
        #if os(iOS)
        navigationBarTitleDisplayMode(.inline)
        #else
        self
        #endif
    }
}

enum ButtonVariant {
    case filled
    case tonal
    case plain
}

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

struct Footer: View {
    var body: some View {
        Text(GalleryStrings.footerPlaceholder)
            .font(.caption)
            .foregroundStyle(.secondary)
            .lineLimit(1)
            .padding(.horizontal)
            .padding(.vertical, 6)
            .frame(maxWidth: .infinity, alignment: .leading)
            .background(.bar)
            .accessibilityHidden(true)
    }
}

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

    @ViewBuilder
    private func capsule(_ button: some View) -> some View {
        if #available(macOS 14, *) {
            button.buttonBorderShape(.capsule)
        } else {
            button
        }
    }
}
