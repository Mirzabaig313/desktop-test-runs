// The Controls page's words (crates/framebind-gallery/src/control_states/: the switch, chip,
// avatar, grouped list and slider cards). Plain Swift, so `swift test` can read it.

import Foundation

enum ControlsStrings {
    /// A switch of the switch card: its label, whether it starts on, and whether it is enabled.
    struct SwitchState {
        let label: String
        let on: Bool
        let enabled: Bool
    }

    /// A row of the avatar card.
    struct Person {
        let name: String
        let subtitle: String
        let initials: String
    }

    static let switches = [
        SwitchState(label: "Off", on: false, enabled: true),
        SwitchState(label: "On", on: true, enabled: true),
        SwitchState(label: "Disabled off", on: false, enabled: false),
        SwitchState(label: "Disabled on", on: true, enabled: false),
    ]

    /// The chip card's four filters, one chosen at a time (the List's filters).
    static let filters = ["All", "Today", "Starred", "Archived"]

    static let people = [
        Person(name: "Ana Brown", subtitle: "Tap to select", initials: "AB"),
        Person(name: "Ben Cole", subtitle: "At rest", initials: "BC"),
        Person(name: "Cy Diaz", subtitle: "Always selected", initials: "CD"),
    ]

    /// A row of the grouped list card: its title and subtitle.
    struct ListRowWords {
        let title: String
        let subtitle: String
    }

    /// The gallery's Controls cards the page builds, in the gallery's order (`control_states/`'s
    /// folders). The segmented control comes first: it is Home's control, in no card.
    static let builtCards = ["switch", "chip", "avatar", "grouped_list", "slider"]

    /// The cards the page leaves out: the tokens card holds no control, the system draws the top
    /// bar and the tab bar, the search field is the page's `.searchable` field, and SwiftUI on iOS
    /// has no checkbox and no radio group (`CheckboxToggleStyle` and `RadioGroupPickerStyle` are
    /// unavailable on iOS).
    static let leftOutCards = ["tokens", "top_bar", "search_field", "tab_bar", "checkbox", "radio"]

    /// The grouped list card's two sections.
    static let statesSection = "States"
    static let switchSection = "With a switch"

    /// The States section's rows: at rest, selectable, plain text, disabled.
    static let listStates = [
        ListRowWords(title: "Rest", subtitle: "Tile, subtitle, value, chevron"),
        ListRowWords(title: "Selectable", subtitle: "A tap chooses it"),
        ListRowWords(title: "Plain text", subtitle: "No tap, no focus stop"),
        ListRowWords(title: "Disabled", subtitle: "Faint text, no tap"),
    ]

    /// The switch row of the "With a switch" section, and its Theme row with its value.
    static let reduceMotion = "Reduce motion"
    static let themeRow = "Theme"
    static let themeValue = "System"

    /// The chip card's second row: a chip at rest, chosen, chosen with an icon, and disabled.
    static let chipStates = ["Rest", "Chosen", "Favourites", "Disabled"]

    /// A slider of the slider card: the caption over it, its name, the value it starts at, its
    /// range, its step (nil: continuous) and whether it is enabled.
    struct SliderState {
        let caption: String
        let label: String
        let value: Double
        var range: ClosedRange<Double> = 0...1
        var step: Double?
        var enabled = true
    }

    static let sliderTitle = "Slider"

    /// The slider card's three sliders. The first writes its value under it (`sliderValue`).
    static let sliders = [
        SliderState(caption: "Continuous", label: "Volume", value: 0.4),
        SliderState(
            caption: "Stepped, 0 to 10 by 1", label: "Rating", value: 3, range: 0...10, step: 1),
        SliderState(caption: "Disabled", label: "Brightness", value: 0.6, enabled: false),
    ]

    /// The line under the continuous slider: its value with two decimals.
    static func sliderValue(_ value: Double) -> String { String(format: "Value %.2f", value) }
}
