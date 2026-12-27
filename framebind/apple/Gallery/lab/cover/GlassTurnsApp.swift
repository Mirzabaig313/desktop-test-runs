import SwiftUI

/// Apple's own tab bar, toolbar button and glass capsules over a page whose colour a UI test steps
/// through (`GlassTurnsLab.swift`); lab only, no Framebind code. The arguments: `light` or `dark`, the theme,
/// and `swaps`, which steps between white and black alone, for the time a turn takes. Each
/// glass label's accessibility value is the colour scheme SwiftUI gives it.
@main
struct GlassTurnsApp: App {
    var body: some Scene {
        WindowGroup {
            if #available(iOS 26.0, *) { Probe() } else { Text("iOS 26 only") }
        }
    }
}

enum Page: Equatable {
    case flat(Color), beside(Color, Color), stacked(Color, Color), bands
}

let scenes: [(String, Page)] = {
    func grey(_ step: Int) -> Color { Color(white: Double(step) / 16) }
    if CommandLine.arguments.contains("swaps") {
        return (0..<25).map { ("swap\($0)", .flat($0 % 2 == 0 ? .white : .black)) }
    }
    var all: [(String, Page)] = [("white-first", .flat(.white)), ("black-first", .flat(.black))]
    for step in 0...16 { all.append(("up\(step)", .flat(grey(step)))) }
    for step in (0..<16).reversed() { all.append(("down\(step)", .flat(grey(step)))) }
    all += [
        ("white-beside-black", .beside(.white, .black)), ("black-beside-white", .beside(.black, .white)),
        ("white-over-black", .stacked(.white, .black)), ("black-over-white", .stacked(.black, .white)),
        ("blue", .flat(Color(red: 0, green: 0.48, blue: 1))), ("orange", .flat(Color(red: 1, green: 0.58, blue: 0))),
        ("yellow", .flat(Color(red: 1, green: 0.8, blue: 0))), ("end", .bands),
    ]
    return all
}()

@available(iOS 26.0, *)
struct Probe: View {
    @State private var step = 0
    private let dark = CommandLine.arguments.contains("dark")

    var body: some View {
        TabView {
            Tab("Notes", systemImage: "note.text") { page }
            Tab("Vault", systemImage: "lock") { page }
            Tab("Links", systemImage: "link") { page }
        }
        .preferredColorScheme(dark ? .dark : .light)
    }

    private var page: some View {
        NavigationStack {
            ScrollView { PageView(page: scenes[step].1).frame(height: 6000) }
                .scrollIndicators(.hidden)
                .ignoresSafeArea()
                .toolbar { ToolbarItem(placement: .primaryAction) { Button {} label: { Mark("toolbar") } } }
                .overlay {
                    VStack(spacing: 24) {
                        Mark("regular").padding(.horizontal, 60).padding(.vertical, 18).glassEffect(.regular, in: .capsule)
                        Mark("clear").padding(.horizontal, 60).padding(.vertical, 18).glassEffect(.clear, in: .capsule)
                        Button {} label: { Mark("button") }.buttonStyle(.glass)
                        Button("next") { step = min(step + 1, scenes.count - 1) }
                            .foregroundStyle(.gray)
                        Text(scenes[step].0).accessibilityIdentifier("scene").foregroundStyle(.gray)
                    }
                }
        }
    }
}

@available(iOS 26.0, *)
struct Mark: View {
    let name: String
    @Environment(\.colorScheme) private var scheme

    init(_ name: String) { self.name = name }

    var body: some View {
        Text(name).font(.system(size: 17, weight: .semibold))
            .accessibilityIdentifier(name).accessibilityValue(scheme == .dark ? "dark" : "light")
    }
}

struct PageView: View {
    let page: Page

    var body: some View {
        switch page {
        case .flat(let color): color
        case .beside(let left, let right): HStack(spacing: 0) { left; right }
        // Tall stripes would hide which half lies under the bar, so the halves meet every 50 points.
        case .stacked(let first, let second): stripes(first, second, height: 50)
        case .bands: stripes(.white, .black, height: 400)
        }
    }

    private func stripes(_ first: Color, _ second: Color, height: CGFloat) -> some View {
        VStack(spacing: 0) {
            ForEach(0..<Int(6000 / height), id: \.self) { index in
                (index % 2 == 0 ? first : second).frame(height: height)
            }
        }
    }
}
