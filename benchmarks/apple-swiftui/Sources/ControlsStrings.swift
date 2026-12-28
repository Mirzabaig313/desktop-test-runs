import Foundation

enum ControlsStrings {
    struct SwitchState {
        let label: String
        let on: Bool
        let enabled: Bool
    }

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

    static let filters = ["All", "Today", "Starred", "Archived"]

    static let people = [
        Person(name: "Ana Brown", subtitle: "Tap to select", initials: "AB"),
        Person(name: "Ben Cole", subtitle: "At rest", initials: "BC"),
        Person(name: "Cy Diaz", subtitle: "Always selected", initials: "CD"),
    ]

    struct ListRowWords {
        let title: String
        let subtitle: String
    }

    static let builtCards = ["switch", "chip", "avatar", "grouped_list", "slider"]

    /// Cards left out: they hold no control, or SwiftUI has no such one or draws it itself.
    static let leftOutCards = ["tokens", "top_bar", "search_field", "tab_bar", "checkbox", "radio"]

    static let statesSection = "States"
    static let switchSection = "With a switch"

    static let listStates = [
        ListRowWords(title: "Rest", subtitle: "Tile, subtitle, value, chevron"),
        ListRowWords(title: "Selectable", subtitle: "A tap chooses it"),
        ListRowWords(title: "Plain text", subtitle: "No tap, no focus stop"),
        ListRowWords(title: "Disabled", subtitle: "Faint text, no tap"),
    ]

    static let reduceMotion = "Reduce motion"
    static let themeRow = "Theme"
    static let themeValue = "System"

    static let chipStates = ["Rest", "Chosen", "Favourites", "Disabled"]

    struct SliderState {
        let caption: String
        let label: String
        let value: Double
        var range: ClosedRange<Double> = 0...1
        var step: Double?
        var enabled = true
    }

    static let sliderTitle = "Slider"

    static let sliders = [
        SliderState(caption: "Continuous", label: "Volume", value: 0.4),
        SliderState(
            caption: "Stepped, 0 to 10 by 1", label: "Rating", value: 3, range: 0...10, step: 1),
        SliderState(caption: "Disabled", label: "Brightness", value: 0.6, enabled: false),
    ]

    static func sliderValue(_ value: Double) -> String { String(format: "Value %.2f", value) }
}
