import XCTest

@testable import TwinModel

/// The Controls page's words against the gallery's Controls section (`control_states/`), read
/// as text.
final class ControlsStringsTests: XCTestCase {
    private func source(_ part: String) throws -> String {
        try rustSource("crates/framebind-gallery/src/control_states/\(part)/mod.rs")
    }

    func testSwitchStatesAreTheGallerys() throws {
        let found = try regexMatches(
            #"state\("([^"]*)", (true|false), (true|false)\)"#, in: try source("switch"))
        XCTAssertEqual(found.count, 4)
        XCTAssertEqual(
            found.map { "\($0[0]) \($0[1]) \($0[2])" },
            ControlsStrings.switches.map { "\($0.label) \($0.on) \($0.enabled)" })
    }

    func testChipFiltersAreTheGallerys() throws {
        let found = try regexMatches(#"const FILTERS: \[&str; \d+\] = \[([^\]]*)\]"#, in: try source("chip"))
        XCTAssertEqual(found.count, 1)
        let names = try regexMatches(#""([^"]*)""#, in: found[0][0]).map { $0[0] }
        XCTAssertEqual(names, ControlsStrings.filters)
    }

    func testPeopleAreTheGallerys() throws {
        let found = try regexMatches(
            #"list_row\("([^"]*)"\)\s*\.subtitle\("([^"]*)"\)\s*\.leading\(avatar\("([^"]*)"\)"#,
            in: try source("avatar"))
        XCTAssertEqual(found.count, 3)
        XCTAssertEqual(
            found.map { [$0[0], $0[1], $0[2]] },
            ControlsStrings.people.map { [$0.name, $0.subtitle, $0.initials] })
    }

    func testCardsFollowTheGallerysOrder() throws {
        let section = try rustSource("crates/framebind-gallery/src/control_states/mod.rs")
        let cards = try regexMatches(#"(\w+)::\w+_card\(\),"#, in: section).map { $0[0] }
        XCTAssertEqual(
            cards.count, ControlsStrings.builtCards.count + ControlsStrings.leftOutCards.count)
        // Every card is built or stated as left out, and the built ones keep the gallery's order.
        XCTAssertEqual(
            Set(cards), Set(ControlsStrings.builtCards + ControlsStrings.leftOutCards))
        XCTAssertEqual(cards.filter(ControlsStrings.builtCards.contains), ControlsStrings.builtCards)
    }

    func testGroupedListRowsAreTheGallerys() throws {
        let card = try source("grouped_list")
        let sections = try regexMatches(#"list_section\(\s*"([^"]*)""#, in: card).map { $0[0] }
        XCTAssertEqual(sections, [ControlsStrings.statesSection, ControlsStrings.switchSection])
        let rows = try regexMatches(#"list_row\("([^"]*)"\)\s*\.subtitle\("([^"]*)"\)"#, in: card)
        XCTAssertEqual(
            rows.map { [$0[0], $0[1]] },
            ControlsStrings.listStates.map { [$0.title, $0.subtitle] })
        let switches = try regexMatches(#"switch_row\("([^"]*)"\)"#, in: card).map { $0[0] }
        XCTAssertEqual(switches, [ControlsStrings.reduceMotion])
        let value = try regexMatches(#"list_row\("([^"]*)"\)\.value\("([^"]*)"\)\.chevron\(\)"#, in: card)
        XCTAssertEqual(value.map { [$0[0], $0[1]] }, [[ControlsStrings.themeRow, ControlsStrings.themeValue]])
    }

    func testChipStatesAreTheGallerys() throws {
        let found = try regexMatches(#"chip\("([^"]*)"\)"#, in: try source("chip")).map { $0[0] }
        XCTAssertEqual(found, ControlsStrings.chipStates)
    }

    func testSlidersAreTheGallerys() throws {
        let card = try source("slider")
        let sliders = ControlsStrings.sliders
        let title = try regexMatches(#"card_header\("([^"]*)""#, in: card).map { $0[0] }
        XCTAssertEqual(title, [ControlsStrings.sliderTitle])
        let captions = try regexMatches(#"column\(\(\s*caption\("([^"]*)"\)"#, in: card).map { $0[0] }
        XCTAssertEqual(captions, sliders.map(\.caption))

        // The continuous slider: its start value is a signal of its own, and it sets no range.
        let volume = try regexMatches(#"let volume = signal\(([\d.]+)_f32\)"#, in: card)
        XCTAssertEqual(volume.map { Double($0[0]) }, [sliders[0].value])
        XCTAssertEqual(try regexMatches(#"\bslider\("([^"]*)"\)"#, in: card), [[sliders[0].label]])
        XCTAssertEqual(sliders[0].range, 0...1)
        XCTAssertNil(sliders[0].step)
        XCTAssertTrue(sliders[0].enabled)

        // The other two: name, start value, enabled, and the range and step where one is set.
        let kept = try regexMatches(
            #"kept\("([^"]*)", signal\(([\d.]+)\), (true|false)\)(?:\.range\(([\d.]+), ([\d.]+)\)\.step\(([\d.]+)\))?"#,
            in: card)
        XCTAssertEqual(kept.count, 2)
        for (found, slider) in zip(kept, sliders.dropFirst()) {
            XCTAssertEqual(found[0], slider.label)
            XCTAssertEqual(Double(found[1]), slider.value, slider.label)
            XCTAssertEqual(found[2] == "true", slider.enabled, slider.label)
            XCTAssertEqual(Double(found[3]) ?? 0, slider.range.lowerBound, slider.label)
            XCTAssertEqual(Double(found[4]) ?? 1, slider.range.upperBound, slider.label)
            XCTAssertEqual(Double(found[5]), slider.step, slider.label)
        }
    }

    func testTheSliderValueLineIsTheGallerys() throws {
        XCTAssertTrue(try source("slider").contains(#"format!("Value {:.2}", volume.get())"#))
        XCTAssertEqual(ControlsStrings.sliderValue(ControlsStrings.sliders[0].value), "Value 0.40")
        XCTAssertEqual(ControlsStrings.sliderValue(1), "Value 1.00")
    }
}
