// The words of Home and the Pages page (crates/framebind-gallery/src/home_glass.rs and
// pages_glass.rs). Plain Swift, so `swift test` can read it.

enum HomeStrings {
    /// Home's large title.
    static let title = "Gallery"
    /// The line under the title.
    static let subtitle = "Every widget, drawn by Framebind"
    /// Home's sections, in order.
    static let sections = ["Counter", "Appearance", "Pages"]
    static let countLabel = "Count"
    static let addOne = "Add one"
    static let reset = "Reset"
    /// The theme control's name to accessibility services.
    static let themeLabel = "Theme choice"
    static let reduceMotion = "Reduce motion"
    static let reduceMotionSubtitle = "Shorter, simpler transitions"
    /// The Pages page's large title and the header of its one section.
    static let pagesTitle = "Pages"
}
